//! The tags of an SVG file, one after another. Lenient, as the reference's
//! NanoSVG is: what is not a well-formed tag is passed over rather than
//! refused. Nothing is run, fetched or expanded: entities stay as written,
//! links are plain attributes nobody follows.
//!
//! Not as NanoSVG: a comment, a `CDATA` section and a document type are
//! passed over whole (NanoSVG ends a comment at its first `>`, and so draws
//! the shapes of a commented-out group), and a `>` within quotes does not
//! end a tag.

/// An opening tag with its attributes, or a closing one.
pub(crate) enum Tag<'a> {
    Open {
        name: &'a str,
        attributes: Vec<(&'a str, &'a str)>,
        /// `<path/>`: it closes itself.
        closed: bool,
    },
    Close(&'a str),
}

pub(crate) struct Tags<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Tags<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self { text, at: 0 }
    }

    /// Passes over everything up to and with `end`, or to the end.
    fn skip_past(&mut self, end: &str) {
        self.at = match self.text[self.at..].find(end) {
            Some(found) => self.at + found + end.len(),
            None => self.text.len(),
        };
    }

    /// A document type: to its `>`, past the brackets of its own subset.
    fn skip_declaration(&mut self) {
        let bytes = self.text.as_bytes();
        let mut within = false;
        while self.at < bytes.len() {
            match bytes[self.at] {
                b'[' => within = true,
                b']' => within = false,
                b'>' if !within => {
                    self.at += 1;
                    return;
                }
                _ => {}
            }
            self.at += 1;
        }
    }

    fn skip_space(&mut self) {
        let bytes = self.text.as_bytes();
        while bytes.get(self.at).is_some_and(|b| is_space(*b)) {
            self.at += 1;
        }
    }

    /// The text from here to the first byte `ends` holds for.
    fn word(&mut self, ends: impl Fn(u8) -> bool) -> &'a str {
        let from = self.at;
        let bytes = self.text.as_bytes();
        while bytes.get(self.at).is_some_and(|b| !ends(*b)) {
            self.at += 1;
        }
        // Stops only at ASCII bytes or the end, so on a character's edge.
        &self.text[from..self.at]
    }
}

pub(crate) fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

impl<'a> Iterator for Tags<'a> {
    type Item = Tag<'a>;

    fn next(&mut self) -> Option<Tag<'a>> {
        loop {
            self.at += self.text[self.at..].find('<')?;
            let rest = &self.text[self.at..];
            if rest.starts_with("<!--") {
                self.at += 4;
                self.skip_past("-->");
                continue;
            }
            if rest.starts_with("<![CDATA[") {
                self.skip_past("]]>");
                continue;
            }
            if rest.starts_with("<?") {
                self.skip_past("?>");
                continue;
            }
            if rest.starts_with("<!") {
                self.skip_declaration();
                continue;
            }
            self.at += 1;
            self.skip_space();
            let bytes = self.text.as_bytes();
            if bytes.get(self.at) == Some(&b'/') {
                self.at += 1;
                self.skip_space();
                let name = self.word(|b| is_space(b) || b == b'>');
                self.skip_past(">");
                return Some(Tag::Close(name));
            }
            let name = self.word(|b| is_space(b) || b == b'>' || b == b'/');
            let mut attributes = Vec::new();
            let mut closed = false;
            loop {
                self.skip_space();
                match bytes.get(self.at) {
                    None => break,
                    Some(b'>') => {
                        self.at += 1;
                        break;
                    }
                    Some(b'/') => {
                        closed = true;
                        self.at += 1;
                        continue;
                    }
                    Some(_) => closed = false,
                }
                let key = self.word(|b| is_space(b) || matches!(b, b'=' | b'>' | b'/'));
                self.skip_space();
                if bytes.get(self.at) != Some(&b'=') {
                    if key.is_empty() {
                        self.word(|b| is_space(b) || b == b'>');
                    }
                    continue;
                }
                self.at += 1;
                self.skip_space();
                match bytes.get(self.at) {
                    Some(&quote @ (b'"' | b'\'')) => {
                        self.at += 1;
                        let value = self.word(|b| b == quote);
                        self.at = (self.at + 1).min(self.text.len());
                        attributes.push((key, value));
                    }
                    _ => {
                        self.word(|b| is_space(b) || b == b'>');
                    }
                }
            }
            return Some(Tag::Open {
                name,
                attributes,
                closed,
            });
        }
    }
}
