//! The regular expressions templates match text against: the part of
//! Perl's that shipped profiles use, matched against the whole text as the
//! reference does (PlaceholderParser.cpp `regex_op`, `regex_match`).
//!
//! Letters, `.`, `[...]`, `(...)`, `(?:...)`, `|`, `^`, `$`, the repeats
//! `*`, `+`, `?` and `{n,m}`, and `\d`, `\w`, `\s` with their opposites.
//! Anything else is refused, never read as something it is not.

/// A letter of the text, or a class of them.
#[derive(Clone, Debug, PartialEq)]
enum Letter {
    Any,
    One(char),
    Of {
        ranges: Vec<(char, char)>,
        not: bool,
    },
}

impl Letter {
    fn takes(&self, letter: char) -> bool {
        match self {
            Letter::Any => true,
            Letter::One(own) => *own == letter,
            Letter::Of { ranges, not } => {
                (ranges.iter()).any(|(low, high)| (*low..=*high).contains(&letter)) != *not
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Letter(Letter),
    /// Where the text begins, or ends.
    Start,
    End,
    All(Vec<Node>),
    Any(Vec<Node>),
    Repeat(Box<Node>, usize, Option<usize>),
}

/// The most a pattern may ask something to be repeated.
const MOST: usize = 1000;

struct Reader<'a> {
    source: &'a [char],
    position: usize,
}

impl Reader<'_> {
    fn next_is(&mut self, wanted: char) -> bool {
        let found = self.source.get(self.position) == Some(&wanted);
        self.position += usize::from(found);
        found
    }

    fn letter(&mut self) -> Result<char, String> {
        let letter = (self.source.get(self.position)).ok_or("it ends too soon")?;
        self.position += 1;
        Ok(*letter)
    }

    fn choices(&mut self) -> Result<Node, String> {
        let mut choices = vec![self.run()?];
        while self.next_is('|') {
            choices.push(self.run()?);
        }
        Ok(match choices.len() {
            1 => choices.remove(0),
            _ => Node::Any(choices),
        })
    }

    fn run(&mut self) -> Result<Node, String> {
        let mut nodes = Vec::new();
        while !matches!(self.source.get(self.position), None | Some('|' | ')')) {
            let node = self.one()?;
            nodes.push(self.repeated(node)?);
        }
        Ok(Node::All(nodes))
    }

    fn one(&mut self) -> Result<Node, String> {
        Ok(match self.letter()? {
            '.' => Node::Letter(Letter::Any),
            '^' => Node::Start,
            '$' => Node::End,
            '(' => {
                if self.next_is('?') && !self.next_is(':') {
                    return Err("\"(?\" is not supported".into());
                }
                let node = self.choices()?;
                if !self.next_is(')') {
                    return Err("a \"(\" is never closed".into());
                }
                node
            }
            '[' => Node::Letter(self.class()?),
            '\\' => Node::Letter(self.escaped()?),
            letter @ ('*' | '+' | '?' | '{') => {
                return Err(format!("\"{letter}\" has nothing to repeat"));
            }
            letter => Node::Letter(Letter::One(letter)),
        })
    }

    fn escaped(&mut self) -> Result<Letter, String> {
        let of = |ranges: &[(char, char)], not| Letter::Of {
            ranges: ranges.to_vec(),
            not,
        };
        let letter = self.letter()?;
        let word = [('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')];
        let space = [(' ', ' '), ('\t', '\r')];
        Ok(match letter {
            'd' | 'D' => of(&[('0', '9')], letter == 'D'),
            'w' | 'W' => of(&word, letter == 'W'),
            's' | 'S' => of(&space, letter == 'S'),
            't' => Letter::One('\t'),
            'n' => Letter::One('\n'),
            'r' => Letter::One('\r'),
            other if other.is_alphanumeric() => {
                return Err(format!("\"\\{other}\" is not supported"));
            }
            other => Letter::One(other),
        })
    }

    fn class(&mut self) -> Result<Letter, String> {
        let not = self.next_is('^');
        let mut ranges = Vec::new();
        loop {
            let low = match self.letter()? {
                ']' if !ranges.is_empty() => return Ok(Letter::Of { ranges, not }),
                '[' if matches!(self.source.get(self.position), Some(':' | '.' | '=')) => {
                    return Err("a named class is not supported".into());
                }
                '\\' => match self.escaped()? {
                    Letter::One(letter) => letter,
                    Letter::Of { ranges: own, not } if !not => {
                        ranges.extend(own);
                        continue;
                    }
                    _ => return Err("an opposite inside a class is not supported".into()),
                },
                letter => letter,
            };
            let ranged = self.source.get(self.position) == Some(&'-')
                && (self.source.get(self.position + 1)).is_some_and(|next| *next != ']');
            if !ranged {
                ranges.push((low, low));
                continue;
            }
            self.position += 1;
            let high = match self.letter()? {
                '\\' => match self.escaped()? {
                    Letter::One(letter) => letter,
                    _ => return Err("a class cannot end a range".into()),
                },
                letter => letter,
            };
            if high < low {
                return Err(format!("the range {low}-{high} runs backwards"));
            }
            ranges.push((low, high));
        }
    }

    fn repeated(&mut self, node: Node) -> Result<Node, String> {
        let (least, most) = match self.source.get(self.position) {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => {
                self.position += 1;
                let least = self.count()?.ok_or("a \"{\" has no number")?;
                let most = match self.next_is(',') {
                    true => self.count()?,
                    false => Some(least),
                };
                if self.source.get(self.position) != Some(&'}')
                    || most.is_some_and(|most| most < least)
                {
                    return Err("a \"{\" is not a count".into());
                }
                (least, most)
            }
            _ => return Ok(node),
        };
        self.position += 1;
        // Lazy: which way it is tried makes no difference to whether the
        // whole matches.
        self.next_is('?');
        if let Some(letter @ ('*' | '+' | '?' | '{')) = self.source.get(self.position) {
            return Err(format!("\"{letter}\" repeats a repeat"));
        }
        Ok(Node::Repeat(Box::new(node), least, most))
    }

    fn count(&mut self) -> Result<Option<usize>, String> {
        let digits: String = (self.source[self.position..].iter())
            .take_while(|letter| letter.is_ascii_digit())
            .collect();
        self.position += digits.len();
        if digits.is_empty() {
            return Ok(None);
        }
        (digits.parse().ok())
            .filter(|count| *count <= MOST)
            .map(Some)
            .ok_or_else(|| format!("{digits} repeats are too many"))
    }
}

/// The places in `text` `node` can end at, begun at any of `from`: each
/// place once, so that no pattern takes long.
fn ends(node: &Node, text: &[char], from: &[bool]) -> Vec<bool> {
    let none = || vec![false; from.len()];
    let either = |mut a: Vec<bool>, b: Vec<bool>| {
        a.iter_mut().zip(b).for_each(|(a, b)| *a |= b);
        a
    };
    match node {
        Node::Letter(letter) => {
            let mut to = none();
            for (at, own) in text.iter().enumerate() {
                to[at + 1] = from[at] && letter.takes(*own);
            }
            to
        }
        Node::Start | Node::End => {
            let at = if *node == Node::Start { 0 } else { text.len() };
            let mut to = none();
            to[at] = from[at];
            to
        }
        Node::All(nodes) => {
            (nodes.iter()).fold(from.to_vec(), |from, node| ends(node, text, &from))
        }
        Node::Any(nodes) => {
            (nodes.iter()).fold(none(), |to, node| either(to, ends(node, text, from)))
        }
        Node::Repeat(node, least, most) => {
            let mut now = from.to_vec();
            for _ in 0..*least {
                now = ends(node, text, &now);
            }
            let mut to = now.clone();
            for _ in *least..most.unwrap_or(usize::MAX) {
                now = ends(node, text, &now);
                let before = to.clone();
                to = either(to, now.clone());
                if to == before {
                    break;
                }
            }
            to
        }
    }
}

/// Whether the whole of `text` matches `pattern`.
pub(crate) fn matches(pattern: &str, text: &str) -> Result<bool, String> {
    let source: Vec<char> = pattern.chars().collect();
    let mut reader = Reader {
        source: &source,
        position: 0,
    };
    let node = reader.choices().and_then(|node| match reader.position {
        at if at == source.len() => Ok(node),
        _ => Err("a \")\" closes nothing".into()),
    });
    let node = node.map_err(|why| format!("the regular expression /{pattern}/: {why}"))?;
    let text: Vec<char> = text.chars().collect();
    let mut from = vec![false; text.len() + 1];
    from[0] = true;
    Ok(ends(&node, &text, &from)[text.len()])
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn the_whole_text_has_to_match() {
        let on = |pattern, text| matches(pattern, text).unwrap();
        // Prusa's and Bambu Lab's own.
        let notes = "Do not remove.\nPRINTER_VENDOR_PRUSA3D\nPRINTER_MODEL_MK4S\n";
        assert!(on(".*(MK4IS|XLIS|MK4S|MK3.9S).*", notes));
        assert!(!on(".*PRINTER_MODEL_MINI.*", notes));
        assert!(!on("PRINTER_MODEL_MK4S", notes));
        assert!(on("PLA|PLA-CF|PLA-AERO|PVA", "PLA-CF"));
        assert!(!on("PLA|PLA-CF|PLA-AERO|PVA", "PLA-GF"));
        assert!(on(
            ".*(DETAIL @MK3S|@0.25 nozzle MK3).*",
            "0.10 DETAIL @MK3S"
        ));
        assert!(on("^a[b-d_]+\\d{2,3}$", "abd_c123"));
        assert!(!on("^a[b-d_]+\\d{2,3}$", "abd_c1234"));
        assert!(on("[^0-9]?(ab)*", "xababab"));
        assert!(on("", ""));
        assert!(!on("", "a"));
        // What could take for ever does not.
        assert!(!on("(a*)*b", &"a".repeat(500)));
    }

    #[test]
    fn what_it_does_not_know_is_refused() {
        for pattern in [
            "(a",
            "a)",
            "*a",
            "(?=a)",
            "\\bword",
            "a{2",
            "a**",
            "[[:digit:]]",
            "[a",
        ] {
            assert!(matches(pattern, "a").is_err(), "{pattern}");
        }
    }
}
