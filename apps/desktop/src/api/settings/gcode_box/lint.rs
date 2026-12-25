//! The check of a custom G-code as it is typed: the text split into
//! pieces to colour, and what is wrong with it (libslic3r's
//! GCodeTemplateLint.cpp). It never changes the text and stops nothing.
//! Positions are bytes here; [`super`] gives the page UTF-16 units.

use std::collections::HashSet;

/// What a piece of the text is; what no piece covers is plain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Style {
    /// G1, M104, T0, or a macro's name at the start of a line.
    Command,
    /// X10.5, S200, `EXTRUDER=`.
    Param,
    Comment,
    /// `{ }` round an expression, `[ ]` round a placeholder.
    Brace,
    Keyword,
    /// A placeholder's name.
    Variable,
    Number,
    String,
    Operator,
}

impl Style {
    pub(super) fn name(self) -> &'static str {
        match self {
            Style::Command => "command",
            Style::Param => "param",
            Style::Comment => "comment",
            Style::Brace => "brace",
            Style::Keyword => "keyword",
            Style::Variable => "variable",
            Style::Number => "number",
            Style::String => "string",
            Style::Operator => "operator",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Code {
    /// The one warning: a name can also come from a value this list does
    /// not know. All the others are errors.
    UnknownPlaceholder,
    UnclosedBrace,
    StrayClosingBrace,
    /// `[` that opens neither `[name]` nor `[name[index]]`.
    MalformedLegacy,
    UnclosedString,
    UnbalancedBracket,
    IfWithoutEndif,
    ElseWithoutIf,
    EndifWithoutIf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub start: usize,
    pub length: usize,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Issue {
    pub start: usize,
    pub length: usize,
    /// From 1.
    pub line: usize,
    pub code: Code,
    /// The placeholder, or the word of the macro language.
    pub name: String,
}

impl Issue {
    pub(super) fn is_error(&self) -> bool {
        self.code != Code::UnknownPlaceholder
    }
}

/// Pieces and issues, each sorted by where they start.
#[derive(Debug, Default)]
pub(super) struct Checked {
    pub spans: Vec<Span>,
    pub issues: Vec<Issue>,
}

/// Splits and checks `text`. `known` says whether a name is a placeholder
/// the text may use, `keyword` whether it is a word of the macro language.
pub(super) fn check(
    text: &str,
    known: &dyn Fn(&str) -> bool,
    keyword: &dyn Fn(&str) -> bool,
) -> Checked {
    let mut reader = Reader {
        text,
        s: text.as_bytes(),
        known,
        is_keyword: keyword,
        made: Checked::default(),
        at: 0,
        line_start: true,
        in_comment: false,
        macros: 0,
        ifs: Vec::new(),
        declared: declarations(text),
    };
    reader.run();
    reader.made
}

/// An `if` still open: where it stands, the expression it is in, and
/// whether it is one `if ... then ... endif` inside that expression.
#[derive(Clone)]
struct If {
    at: usize,
    length: usize,
    expression: usize,
    inline: bool,
}

struct Reader<'a> {
    text: &'a str,
    s: &'a [u8],
    known: &'a dyn Fn(&str) -> bool,
    is_keyword: &'a dyn Fn(&str) -> bool,
    made: Checked,
    at: usize,
    line_start: bool,
    in_comment: bool,
    macros: usize,
    ifs: Vec<If>,
    declared: HashSet<&'a str>,
}

fn is_letter(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_word(c: u8) -> bool {
    is_letter(c) || c.is_ascii_digit()
}

/// What the C locale calls a space: the vertical tab too.
fn is_space(c: u8) -> bool {
    c.is_ascii_whitespace() || c == 0x0b
}

fn word_end(s: &[u8], from: usize) -> usize {
    from + s[from..].iter().take_while(|c| is_word(**c)).count()
}

fn digits_end(s: &[u8], from: usize) -> usize {
    from + s[from..].iter().take_while(|c| c.is_ascii_digit()).count()
}

/// Where a number that starts at `from` (after its sign) ends: digits, a
/// fraction, an exponent.
fn number_end(s: &[u8], from: usize) -> usize {
    let digit = |at: usize| s.get(at).is_some_and(u8::is_ascii_digit);
    let mut at = digits_end(s, from.min(s.len()));
    if s.get(at) == Some(&b'.') {
        at = digits_end(s, at + 1);
    }
    if matches!(s.get(at), Some(b'e' | b'E'))
        && (digit(at + 1) || (matches!(s.get(at + 1), Some(b'-' | b'+')) && digit(at + 2)))
    {
        at = digits_end(s, at + 2);
    }
    at
}

/// The names `local name` and `global name` make, for the whole text: which
/// branch of an `if` comes first is not something this can follow.
fn declarations(text: &str) -> HashSet<&str> {
    let s = text.as_bytes();
    let mut found = HashSet::new();
    let mut at = 0;
    while at < s.len() {
        if !is_letter(s[at]) || (at > 0 && is_word(s[at - 1])) {
            at += 1;
            continue;
        }
        let end = word_end(s, at);
        let word = &text[at..end];
        at = end;
        if word == "local" || word == "global" {
            let name = at + s[at..].iter().take_while(|c| is_space(**c)).count();
            if s.get(name).copied().is_some_and(is_letter) {
                at = word_end(s, name);
                found.insert(&text[name..at]);
            }
        }
    }
    found
}

impl Reader<'_> {
    fn byte(&self, at: usize) -> u8 {
        self.s.get(at).copied().unwrap_or(0)
    }

    /// Whether what stands at `at` begins a word.
    fn begins(&self, at: usize) -> bool {
        at == 0 || !is_word(self.s[at - 1])
    }

    fn span(&mut self, start: usize, end: usize, style: Style) {
        if end <= start {
            return;
        }
        if let Some(last) = self.made.spans.last_mut()
            && last.style == style
            && last.start + last.length == start
        {
            last.length += end - start;
            return;
        }
        self.made.spans.push(Span {
            start,
            length: end - start,
            style,
        });
    }

    fn issue(&mut self, start: usize, length: usize, code: Code, name: &str) {
        self.made.issues.push(Issue {
            start,
            length: length.max(1),
            line: 0,
            code,
            name: name.to_owned(),
        });
    }

    fn run(&mut self) {
        while self.at < self.s.len() {
            let (at, c) = (self.at, self.s[self.at]);
            match c {
                b'\n' => {
                    self.in_comment = false;
                    self.line_start = true;
                    self.at += 1;
                    continue;
                }
                b'{' => self.expression(),
                b'}' => {
                    self.span(at, at + 1, Style::Brace);
                    self.issue(at, 1, Code::StrayClosingBrace, "");
                    self.at += 1;
                }
                b'[' => self.legacy(),
                _ if self.in_comment || c == b';' => {
                    self.in_comment = true;
                    let end = at
                        + self.s[at..]
                            .iter()
                            .take_while(|c| !matches!(c, b'\n' | b'{' | b'}' | b'['))
                            .count();
                    self.span(at, end, Style::Comment);
                    self.at = end;
                    continue;
                }
                _ if is_space(c) => {
                    self.at += 1;
                    continue;
                }
                _ if is_letter(c) => self.word(),
                _ if c.is_ascii_digit()
                    || (matches!(c, b'-' | b'+' | b'.') && self.byte(at + 1).is_ascii_digit()) =>
                {
                    let signed = matches!(c, b'-' | b'+');
                    let end = number_end(self.s, at + usize::from(signed));
                    if self.begins(at) {
                        self.span(at, end, Style::Number);
                    }
                    self.at = end;
                }
                _ => self.at += 1,
            }
            self.line_start = false;
        }
        for open in std::mem::take(&mut self.ifs) {
            self.issue(open.at, open.length, Code::IfWithoutEndif, "if");
        }
        self.made.issues.sort_by_key(|issue| issue.start);
        let (mut line, mut read) = (1, 0);
        for issue in &mut self.made.issues {
            let to = issue.start.min(self.s.len());
            line += self.s[read..to].iter().filter(|c| **c == b'\n').count();
            read = to;
            issue.line = line;
        }
    }

    /// A word of G-code: a command at the start of a line, a parameter, or
    /// plain text.
    fn word(&mut self) {
        let at = self.at;
        let (c, next) = (self.s[at], self.byte(at + 1));
        let begins = self.begins(at);
        if self.line_start {
            let coded = matches!(c.to_ascii_uppercase(), b'G' | b'M' | b'T');
            let end = if coded && next.is_ascii_digit() {
                number_end(self.s, at + 1)
            } else if coded && matches!(next, b'{' | b'[') {
                at + 1
            } else {
                word_end(self.s, at)
            };
            self.span(at, end, Style::Command);
            self.at = end;
            return;
        }
        if begins && c != b'_' {
            // X-1.5, E.4, S{temp}, S[temp]
            let end = match next {
                b'.' => Some(number_end(self.s, at + 1)),
                b'-' | b'+' => Some(number_end(self.s, at + 2)),
                b'{' | b'[' => Some(at + 1),
                // X10, F3000.5: a letter and a number, and no more.
                _ if next.is_ascii_digit() => {
                    Some(number_end(self.s, at + 1)).filter(|end| !is_letter(self.byte(*end)))
                }
                _ => None,
            };
            if let Some(end) = end {
                self.span(at, end, Style::Param);
                self.at = end;
                return;
            }
        }
        let end = word_end(self.s, at);
        // Klipper's EXTRUDER=200.
        if begins && self.byte(end) == b'=' {
            self.span(at, end, Style::Param);
        }
        self.at = end;
    }

    /// `[name]` or `[name[index]]`.
    fn legacy(&mut self) {
        let open = self.at;
        let name = open + 1;
        if is_letter(self.byte(name)) {
            let end = word_end(self.s, name);
            if self.byte(end) == b']' {
                self.span(open, name, Style::Brace);
                self.span(name, end, Style::Variable);
                self.span(end, end + 1, Style::Brace);
                self.legacy_name(name, end);
                self.at = end + 1;
                return;
            }
            let index = end + 1;
            if self.byte(end) == b'[' && is_letter(self.byte(index)) {
                let close = word_end(self.s, index);
                if self.byte(close) == b']' && self.byte(close + 1) == b']' {
                    self.span(open, name, Style::Brace);
                    self.span(name, end, Style::Variable);
                    self.span(end, index, Style::Operator);
                    self.span(index, close, Style::Variable);
                    self.span(close, close + 1, Style::Operator);
                    self.span(close + 1, close + 2, Style::Brace);
                    self.legacy_name(name, end);
                    self.name(index, close);
                    self.at = close + 2;
                    return;
                }
            }
        }
        self.span(open, open + 1, Style::Brace);
        self.issue(open, 1, Code::MalformedLegacy, "");
        self.at = open + 1;
    }

    fn is_known(&self, name: &str) -> bool {
        self.declared.contains(name) || (self.known)(name)
    }

    fn name(&mut self, start: usize, end: usize) {
        let name = &self.text[start..end];
        if !self.is_known(name) {
            self.issue(start, end - start, Code::UnknownPlaceholder, name);
        }
    }

    /// In brackets a list's value may be named `name_N` too.
    fn legacy_name(&mut self, start: usize, end: usize) {
        let numbered = self.text[start..end]
            .rsplit_once('_')
            .filter(|(list, index)| {
                !list.is_empty() && !index.is_empty() && index.bytes().all(|c| c.is_ascii_digit())
            });
        if !numbered.is_some_and(|(list, _)| self.is_known(list)) {
            self.name(start, end);
        }
    }

    /// `{ expression }`. One that is never closed is one error, and what
    /// follows its `{` is read again as G-code, so that a missing `}` does
    /// not mark the rest of the text.
    fn expression(&mut self) {
        let open = self.at;
        self.macros += 1;
        let id = self.macros;
        self.span(open, open + 1, Style::Brace);
        self.at += 1;
        let marks = (self.made.spans.len(), self.made.issues.len());
        let ifs = self.ifs.clone();
        let mut brackets: Vec<(u8, usize)> = Vec::new();
        // What was read last, which tells a pattern from a division.
        let mut before: &str = "";
        let mut closed = false;
        while self.at < self.s.len() {
            let (at, c) = (self.at, self.s[self.at]);
            match c {
                b'}' => {
                    for (_, bracket) in &brackets {
                        self.issue(*bracket, 1, Code::UnbalancedBracket, "");
                    }
                    self.span(at, at + 1, Style::Brace);
                    self.at += 1;
                    closed = true;
                    break;
                }
                // Another expression begins: this one was never closed.
                b'{' => break,
                _ if is_space(c) => self.at += 1,
                b'"' => {
                    let Some(end) = self.quoted(at, b'"', false) else {
                        // The string swallowed the `}`: it is the mistake.
                        self.span(at, self.s.len(), Style::String);
                        self.issue(at, 1, Code::UnclosedString, "");
                        self.at = self.s.len();
                        while self
                            .ifs
                            .last()
                            .is_some_and(|open| open.expression == id && open.inline)
                        {
                            self.ifs.pop();
                        }
                        return;
                    };
                    self.span(at, end, Style::String);
                    self.at = end;
                    before = "\"";
                }
                b'/' if matches!(before, "=~" | "!~" | "," | "(") => {
                    if let Some(end) = self.quoted(at, b'/', true) {
                        self.span(at, end, Style::String);
                        self.at = end;
                        before = "/re/";
                    } else {
                        let end = at + self.s[at..].iter().take_while(|c| **c != b'\n').count();
                        self.span(at, end, Style::String);
                        self.issue(at, 1, Code::UnclosedString, "");
                        self.at = end;
                    }
                }
                _ if is_letter(c) => {
                    let end = word_end(self.s, at);
                    let text = self.text;
                    let word = &text[at..end];
                    if (self.is_keyword)(word) {
                        self.span(at, end, Style::Keyword);
                        self.keyword(word, at, id);
                    } else {
                        self.span(at, end, Style::Variable);
                        self.name(at, end);
                    }
                    before = "word";
                    self.at = end;
                }
                _ if c.is_ascii_digit() || (c == b'.' && self.byte(at + 1).is_ascii_digit()) => {
                    let end = number_end(self.s, at);
                    self.span(at, end, Style::Number);
                    before = "0";
                    self.at = end;
                }
                b'(' | b'[' => {
                    brackets.push((c, at));
                    self.span(at, at + 1, Style::Operator);
                    before = if c == b'(' { "(" } else { "[" };
                    self.at += 1;
                }
                b')' | b']' => {
                    let opens = if c == b')' { b'(' } else { b'[' };
                    if brackets
                        .last()
                        .is_some_and(|(bracket, _)| *bracket == opens)
                    {
                        brackets.pop();
                    } else {
                        self.issue(at, 1, Code::UnbalancedBracket, "");
                    }
                    self.span(at, at + 1, Style::Operator);
                    before = ")";
                    self.at += 1;
                }
                _ if b"+-*/%<>=!&|?:,;~".contains(&c) => {
                    const PAIRS: [&str; 9] = ["==", "!=", "<>", "<=", ">=", "&&", "||", "=~", "!~"];
                    let pair = PAIRS
                        .into_iter()
                        .find(|pair| self.s[at..].starts_with(pair.as_bytes()));
                    let end = at + pair.map_or(1, str::len);
                    self.span(at, end, Style::Operator);
                    before = pair.unwrap_or(if c == b',' { "," } else { "+" });
                    self.at = end;
                }
                _ => self.at += 1,
            }
        }
        if !closed {
            self.made.spans.truncate(marks.0);
            self.made.issues.truncate(marks.1);
            self.ifs = ifs;
            self.issue(open, 1, Code::UnclosedBrace, "");
            self.at = open + 1;
            return;
        }
        while let Some(open) = self.ifs.pop_if(|open| open.expression == id && open.inline) {
            self.issue(open.at, open.length, Code::IfWithoutEndif, "if");
        }
    }

    /// Where the string or pattern that opens at `from` ends, its closing
    /// mark included; a pattern (`in_line`) ends with its line at the most.
    fn quoted(&self, from: usize, mark: u8, in_line: bool) -> Option<usize> {
        let mut at = from + 1;
        while at < self.s.len() {
            match self.s[at] {
                c if c == mark => return Some(at + 1),
                b'\n' if in_line => return None,
                b'\\' => at += 2,
                _ => at += 1,
            }
        }
        None
    }

    fn keyword(&mut self, word: &str, at: usize, expression: usize) {
        match word {
            "if" => self.ifs.push(If {
                at,
                length: word.len(),
                expression,
                inline: false,
            }),
            "then" => {
                if let Some(open) = self.ifs.last_mut()
                    && open.expression == expression
                {
                    open.inline = true;
                }
            }
            "else" | "elsif" if self.ifs.is_empty() => {
                self.issue(at, word.len(), Code::ElseWithoutIf, word);
            }
            "endif" if self.ifs.pop().is_none() => {
                self.issue(at, word.len(), Code::EndifWithoutIf, word);
            }
            _ => {}
        }
    }
}
