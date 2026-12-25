//! The text of a STEP file (ISO 10303-21): a header, then numbered
//! instances of entities, `#12=NAME(parameters);`, or of several at once,
//! `#12=(A(..)B(..));`.
//!
//! The file is first cut into statements, which has to be done from front
//! to back (a `;` inside a string or a comment ends nothing), and those are
//! then read side by side.

use std::sync::Arc;

use rayon::prelude::*;
use rustc_hash::FxHashMap;

use crate::StepError;

/// How deep lists may lie in one another. The deepest of the schemas read
/// here is three.
const DEEPEST: usize = 32;

/// One parameter of an entity.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `$`: left out.
    None,
    /// `*`: follows from the others.
    Derived,
    Int(i64),
    Real(f64),
    Text(Box<str>),
    /// `.T.`, `.UNSPECIFIED.`, without its dots.
    Enum(Box<str>),
    Ref(u64),
    List(Box<[Value]>),
    /// `LENGTH_MEASURE(2.5)`.
    Typed(Box<str>, Box<[Value]>),
}

impl Value {
    pub fn number(&self) -> Option<f64> {
        match self {
            Value::Int(whole) => Some(*whole as f64),
            Value::Real(real) => Some(*real),
            Value::Typed(_, inner) if inner.len() == 1 => inner[0].number(),
            _ => None,
        }
    }

    pub fn reference(&self) -> Option<u64> {
        match self {
            Value::Ref(id) => Some(*id),
            _ => None,
        }
    }

    pub fn list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn word(&self) -> Option<&str> {
        match self {
            Value::Enum(word) => Some(word),
            _ => None,
        }
    }
}

/// One entity of an instance, by its name in capitals.
#[derive(Clone, Debug)]
pub struct Record {
    pub name: Arc<str>,
    pub values: Box<[Value]>,
}

/// An instance: one entity, or the parts of a complex one.
#[derive(Clone, Debug)]
pub struct Instance {
    pub records: Box<[Record]>,
}

impl Instance {
    pub fn record(&self, name: &str) -> Option<&Record> {
        self.records.iter().find(|record| *record.name == *name)
    }

    /// What it is called in a message.
    pub fn name(&self) -> &str {
        // The parts of a complex one stand in the order of the alphabet, and
        // the longest name says the most.
        self.records
            .iter()
            .map(|record| &*record.name)
            .max_by_key(|name| name.len())
            .unwrap_or("nothing")
    }
}

/// The data of a file.
pub struct Data {
    pub instances: FxHashMap<u64, Instance>,
    /// The numbers of the instances as they stand in the file.
    pub order: Vec<u64>,
    /// Whether a string holds bytes that are not UTF-8.
    pub not_utf8: bool,
}

/// Reads the whole text.
pub fn read(bytes: &[u8]) -> Result<Data, StepError> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let statements = statements(bytes)?;
    let mut read: Vec<(u64, Instance, bool)> = statements
        .par_iter()
        .map(|&(start, end)| instance(bytes, start, end))
        .collect::<Result<_, _>>()?;
    // The names are held once each, not once for every point of the file.
    let mut names: FxHashMap<Arc<str>, Arc<str>> = FxHashMap::default();
    let mut instances = FxHashMap::default();
    instances.reserve(read.len());
    let mut order = Vec::with_capacity(read.len());
    let mut not_utf8 = false;
    for (id, mut instance, foreign) in read.drain(..) {
        for record in &mut instance.records {
            let held = names
                .entry(record.name.clone())
                .or_insert_with(|| record.name.clone());
            record.name = held.clone();
        }
        not_utf8 |= foreign;
        if instances.insert(id, instance).is_some() {
            return Err(StepError::Text(format!("#{id} is there twice")));
        }
        order.push(id);
    }
    Ok(Data {
        instances,
        order,
        not_utf8,
    })
}

/// The line a byte is in, for a message.
fn line_of(bytes: &[u8], at: usize) -> usize {
    1 + bytes[..at.min(bytes.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
}

fn broken(bytes: &[u8], at: usize, what: &str) -> StepError {
    StepError::Text(format!("line {}: {what}", line_of(bytes, at)))
}

/// Past the comment or string that starts at `at`; `at` itself when none
/// does.
fn past(bytes: &[u8], at: usize) -> Result<usize, StepError> {
    match bytes[at] {
        b'/' if bytes.get(at + 1) == Some(&b'*') => {
            let rest = &bytes[at + 2..];
            rest.windows(2)
                .position(|pair| pair == b"*/")
                .map(|found| at + 2 + found + 2)
                .ok_or_else(|| broken(bytes, at, "a comment without an end"))
        }
        // A quote inside a string is written twice, which reads as one
        // string ending and the next one starting.
        quote @ (b'\'' | b'"') => bytes[at + 1..]
            .iter()
            .position(|&b| b == quote)
            .map(|found| at + 1 + found + 1)
            .ok_or_else(|| broken(bytes, at, "a string without an end")),
        _ => Ok(at),
    }
}

/// Where each instance of the data starts and ends, without its `;`.
fn statements(bytes: &[u8]) -> Result<Vec<(usize, usize)>, StepError> {
    let mut found = Vec::new();
    let mut at = 0;
    let mut start = None;
    let mut in_data = false;
    let mut first = true;
    while at < bytes.len() {
        let next = past(bytes, at)?;
        if next != at {
            if bytes[at] != b'/' && start.is_none() {
                start = Some(at);
            }
            at = next;
            continue;
        }
        match bytes[at] {
            b';' => {
                if let Some(from) = start.take() {
                    let text = bytes[from..at].trim_ascii();
                    if first {
                        if !text.eq_ignore_ascii_case(b"ISO-10303-21") {
                            return Err(StepError::NotStep);
                        }
                        first = false;
                    } else if text.eq_ignore_ascii_case(b"ENDSEC") {
                        in_data = false;
                    } else if text.eq_ignore_ascii_case(b"END-ISO-10303-21") {
                        return Ok(found);
                    } else if in_data {
                        found.push((from, at));
                    } else if text.len() >= 4
                        && text[..4].eq_ignore_ascii_case(b"DATA")
                        // `DATA('name',('SCHEMA'));` in the third edition.
                        && text.get(4).is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_')
                    {
                        in_data = true;
                    }
                }
            }
            b if b.is_ascii_whitespace() || b == 0 => {}
            _ if start.is_none() => {
                if first && !bytes[at..].starts_with(b"ISO") && !bytes[at..].starts_with(b"iso") {
                    return Err(StepError::NotStep);
                }
                start = Some(at);
            }
            _ => {}
        }
        at += 1;
    }
    if first {
        return Err(StepError::NotStep);
    }
    if in_data {
        return Err(StepError::Text(
            "the file ends in the middle of its data; it is cut short".into(),
        ));
    }
    Ok(found)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    end: usize,
    not_utf8: bool,
}

fn instance(bytes: &[u8], start: usize, end: usize) -> Result<(u64, Instance, bool), StepError> {
    let mut reader = Reader {
        bytes,
        at: start,
        end,
        not_utf8: false,
    };
    if reader.peek()? != Some(b'#') {
        return Err(reader.wrong("an instance starts with #"));
    }
    let id = match reader.value(0)? {
        Value::Ref(id) => id,
        _ => return Err(reader.wrong("an instance starts with its number")),
    };
    reader.expect(b'=')?;
    let mut records = Vec::with_capacity(1);
    if reader.peek()? == Some(b'(') {
        reader.at += 1;
        while reader.peek()? != Some(b')') {
            records.push(reader.record()?);
        }
        reader.at += 1;
    } else {
        // The scope of an instance (first edition) is gone since 2002.
        records.push(reader.record()?);
    }
    if reader.peek()?.is_some() {
        return Err(reader.wrong("more after the end of an instance"));
    }
    Ok((
        id,
        Instance {
            records: records.into(),
        },
        reader.not_utf8,
    ))
}

impl<'a> Reader<'a> {
    fn wrong(&self, what: &str) -> StepError {
        broken(self.bytes, self.at, what)
    }

    /// The next byte that is neither space nor comment.
    fn peek(&mut self) -> Result<Option<u8>, StepError> {
        while self.at < self.end {
            let byte = self.bytes[self.at];
            if byte.is_ascii_whitespace() || byte == 0 {
                self.at += 1;
            } else if byte == b'/' && self.bytes.get(self.at + 1) == Some(&b'*') {
                self.at = past(self.bytes, self.at)?;
            } else {
                return Ok(Some(byte));
            }
        }
        Ok(None)
    }

    fn expect(&mut self, wanted: u8) -> Result<(), StepError> {
        if self.peek()? == Some(wanted) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.wrong(&format!("`{}` is missing", wanted as char)))
        }
    }

    fn keyword(&mut self) -> Result<String, StepError> {
        self.peek()?;
        let start = self.at;
        while self.at < self.end {
            let byte = self.bytes[self.at];
            // `!` starts a name of the writer's own.
            if byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'!' || byte == b'-' {
                self.at += 1;
            } else {
                break;
            }
        }
        if start == self.at {
            return Err(self.wrong("the name of an entity is missing"));
        }
        Ok(String::from_utf8_lossy(&self.bytes[start..self.at]).to_ascii_uppercase())
    }

    fn record(&mut self) -> Result<Record, StepError> {
        let name = self.keyword()?;
        self.expect(b'(')?;
        Ok(Record {
            name: name.into(),
            values: self.list(0)?,
        })
    }

    /// The values up to the closing bracket, whose opening one is behind.
    fn list(&mut self, depth: usize) -> Result<Box<[Value]>, StepError> {
        if depth > DEEPEST {
            return Err(self.wrong("lists lie too deep in one another"));
        }
        let mut values = Vec::new();
        if self.peek()? == Some(b')') {
            self.at += 1;
            return Ok(values.into());
        }
        loop {
            values.push(self.value(depth)?);
            match self.peek()? {
                Some(b',') => self.at += 1,
                Some(b')') => {
                    self.at += 1;
                    return Ok(values.into());
                }
                _ => return Err(self.wrong("a list without its closing bracket")),
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, StepError> {
        let Some(byte) = self.peek()? else {
            return Err(self.wrong("a value is missing"));
        };
        match byte {
            b'$' => {
                self.at += 1;
                Ok(Value::None)
            }
            b'*' => {
                self.at += 1;
                Ok(Value::Derived)
            }
            b'(' => {
                self.at += 1;
                Ok(Value::List(self.list(depth + 1)?))
            }
            b'#' => {
                self.at += 1;
                let digits = self.run(|b| b.is_ascii_digit());
                digits
                    .parse()
                    .map(Value::Ref)
                    .map_err(|_| self.wrong("a # without a number"))
            }
            b'.' => {
                self.at += 1;
                let word = self.run(|b| b.is_ascii_alphanumeric() || b == b'_');
                if self.bytes.get(self.at) != Some(&b'.') || self.at >= self.end {
                    return Err(self.wrong("a word between dots without its second dot"));
                }
                self.at += 1;
                Ok(Value::Enum(word.to_ascii_uppercase().into()))
            }
            b'\'' => self.string().map(Value::Text),
            b'"' => {
                // Bits written in hexadecimal; nothing here reads them.
                self.at = past(self.bytes, self.at)?.min(self.end);
                Ok(Value::Derived)
            }
            b'0'..=b'9' | b'+' | b'-' => {
                let text = self
                    .run(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'E' | b'e'));
                if let Ok(whole) = text.parse::<i64>() {
                    return Ok(Value::Int(whole));
                }
                match text.parse::<f64>() {
                    Ok(real) if real.is_finite() => Ok(Value::Real(real)),
                    _ => Err(self.wrong(&format!("`{text}` is no number"))),
                }
            }
            b if b.is_ascii_alphabetic() || b == b'!' => {
                let name = self.keyword()?;
                self.expect(b'(')?;
                Ok(Value::Typed(name.into(), self.list(depth + 1)?))
            }
            _ => Err(self.wrong("a value that cannot be read")),
        }
    }

    fn run(&mut self, part: impl Fn(u8) -> bool) -> &'a str {
        let start = self.at;
        while self.at < self.end && part(self.bytes[self.at]) {
            self.at += 1;
        }
        std::str::from_utf8(&self.bytes[start..self.at]).unwrap_or("")
    }

    /// A string: `''` is a quote, a line break inside it is only the end of
    /// the writer's line, and what is not ASCII stands behind a backslash.
    fn string(&mut self) -> Result<Box<str>, StepError> {
        let mut raw: Vec<u8> = Vec::new();
        loop {
            let end = past(self.bytes, self.at)?;
            raw.extend(
                self.bytes[self.at + 1..end - 1]
                    .iter()
                    .filter(|&&b| !matches!(b, b'\n' | b'\r')),
            );
            self.at = end;
            if self.at < self.end && self.bytes[self.at] == b'\'' {
                raw.push(b'\'');
            } else {
                break;
            }
        }
        let (text, foreign) = decoded(&raw);
        self.not_utf8 |= foreign;
        Ok(text.into())
    }
}

/// A string's text, with whether it held bytes that are not UTF-8 (which
/// are read as Latin-1, so that the name is still a name).
fn decoded(raw: &[u8]) -> (String, bool) {
    if !raw.contains(&b'\\') {
        return plain(raw);
    }
    let mut text = String::new();
    let mut foreign = false;
    let mut rest = raw;
    let mut push = |bytes: &[u8], text: &mut String| {
        let (part, other) = plain(bytes);
        text.push_str(&part);
        foreign |= other;
    };
    while let Some(slash) = rest.iter().position(|&b| b == b'\\') {
        push(&rest[..slash], &mut text);
        rest = &rest[slash..];
        let used = match rest {
            [_, b'\\', ..] => {
                text.push('\\');
                2
            }
            // The upper half of the page `\P.\` names; Latin-1 unless said
            // otherwise, and nobody says otherwise.
            [_, b'S' | b's', b'\\', low, ..] => {
                text.push(char::from(low | 0x80));
                4
            }
            [_, b'P' | b'p', _, b'\\', ..] => 4,
            [_, b'X' | b'x', b'\\', high, low, ..] => {
                match hex(&[*high, *low]) {
                    Some(code) => text.push(char::from(code as u8)),
                    None => text.push(char::REPLACEMENT_CHARACTER),
                }
                5
            }
            [_, b'X' | b'x', wide @ (b'2' | b'4'), b'\\', ..] => {
                let digits = if *wide == b'2' { 4 } else { 8 };
                let body = &rest[4..];
                let ends = body.iter().position(|&b| b == b'\\').unwrap_or(body.len());
                let codes = body[..ends].chunks(digits).map(hex);
                if *wide == b'2' {
                    let units = codes.map(|code| code.unwrap_or(0xfffd) as u16);
                    text.extend(
                        char::decode_utf16(units)
                            .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER)),
                    );
                } else {
                    text.extend(codes.map(|code| {
                        code.and_then(char::from_u32)
                            .unwrap_or(char::REPLACEMENT_CHARACTER)
                    }));
                }
                let closing = &body[ends..];
                4 + ends
                    + if closing.starts_with(b"\\X0\\") || closing.starts_with(b"\\x0\\") {
                        4
                    } else {
                        0
                    }
            }
            _ => {
                text.push('\\');
                1
            }
        };
        rest = &rest[used..];
    }
    push(rest, &mut text);
    (text, foreign)
}

fn hex(digits: &[u8]) -> Option<u32> {
    let text = std::str::from_utf8(digits).ok()?;
    if text.starts_with('+') {
        return None;
    }
    u32::from_str_radix(text, 16).ok()
}

fn plain(bytes: &[u8]) -> (String, bool) {
    match std::str::from_utf8(bytes) {
        Ok(text) => (text.to_owned(), false),
        Err(_) => (bytes.iter().copied().map(char::from).collect(), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(body: &str) -> Result<Data, StepError> {
        read(
            format!("ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n{body}\nENDSEC;\nEND-ISO-10303-21;\n")
                .as_bytes(),
        )
    }

    fn values(body: &str) -> Vec<Value> {
        let data = data(&format!("#1=A({body});")).unwrap();
        data.instances[&1].records[0].values.to_vec()
    }

    #[test]
    fn reads_every_kind_of_value() {
        assert_eq!(
            values("$,*,3,-2.5E-1,1.,'a''b;c',.T.,#12,(1,(2.)),LENGTH_MEASURE( 4.)/* x;' */"),
            vec![
                Value::None,
                Value::Derived,
                Value::Int(3),
                Value::Real(-0.25),
                Value::Real(1.0),
                Value::Text("a'b;c".into()),
                Value::Enum("T".into()),
                Value::Ref(12),
                Value::List(vec![Value::Int(1), Value::List(vec![Value::Real(2.0)].into())].into()),
                Value::Typed("LENGTH_MEASURE".into(), vec![Value::Real(4.0)].into()),
            ]
        );
    }

    #[test]
    fn reads_strings_in_each_of_their_encodings() {
        let text = |body: &str| match &values(&format!("'{body}'"))[0] {
            Value::Text(text) => text.to_string(),
            other => panic!("{other:?}"),
        };
        assert_eq!(text(r"Geh\X\E4use"), "Gehäuse");
        assert_eq!(text(r"Geh\S\duse"), "Gehäuse");
        assert_eq!(text(r"\PA\Geh\X2\00E4\X0\use"), "Gehäuse");
        assert_eq!(text(r"\X2\96F64EF6\X0\-1"), "零件-1");
        assert_eq!(text(r"\X4\0001F600\X0\"), "😀");
        assert_eq!(text(r"\X2\D83DDE00\X0\"), "😀");
        assert_eq!(text(r"C:\\part"), r"C:\part");
        assert_eq!(text("零件"), "零件");
        assert_eq!(text("a na\nme"), "a name");
        assert_eq!(text(r"\X2\zz"), "\u{fffd}");
        assert_eq!(text("\\"), "\\");
    }

    #[test]
    fn says_when_a_name_is_not_utf8() {
        let read = read(b"ISO-10303-21;DATA;#1=A('Geh\xe4use');ENDSEC;END-ISO-10303-21;").unwrap();
        assert!(read.not_utf8);
        assert_eq!(
            read.instances[&1].records[0].values[0].text(),
            Some("Gehäuse")
        );
    }

    #[test]
    fn reads_the_parts_of_a_complex_instance() {
        let data = data("#7=(LENGTH_UNIT()NAMED_UNIT(*)\n si_unit(.MILLI.,.METRE.));").unwrap();
        let unit = &data.instances[&7];
        assert_eq!(unit.records.len(), 3);
        assert_eq!(
            unit.record("SI_UNIT").unwrap().values[1].word(),
            Some("METRE")
        );
    }

    #[test]
    fn broken_text_is_an_error_with_its_line() {
        for (body, says) in [
            ("#1=A(1", "without its closing bracket"),
            ("#1=A(1));", "more after"),
            ("#1=A('x);", "without an end"),
            ("#1=A(1..2);", "no number"),
            ("#1=A(/* );", "comment"),
            ("#1=A(1);#1=A(2);", "twice"),
            ("A(1);", "starts with #"),
            ("#1=(A(1)", "missing"),
            ("#1=A(1e999);", "no number"),
            ("#99999999999999999999999=A();", "without a number"),
        ] {
            let error = data(body).map(|_| ()).unwrap_err().to_string();
            assert!(error.contains(says), "{body}: {error}");
        }
        let deep = format!("#1=A({}1{});", "(".repeat(100_000), ")".repeat(100_000));
        assert!(data(&deep).is_err());
        assert!(matches!(read(b"solid x\n"), Err(StepError::NotStep)));
        assert!(matches!(read(b""), Err(StepError::NotStep)));
        assert!(read(b"ISO-10303-21;HEADER;ENDSEC;DATA;#1=A();").is_err());
    }
}
