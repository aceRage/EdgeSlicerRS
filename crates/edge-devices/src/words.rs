//! The words a printer's state and refusals are said in: gettext's
//! behaviour over a table of translations, as the C++ application shows
//! them (`tools/make_translations.py` writes the tables from its catalogs).
//! Only English is here, so a program without a window carries no other;
//! the desktop app has the rest and chooses among them (`src/api/i18n.rs`
//! there, which says how a message id is written).
//!
//! The language is that of the work being done ([`with`]); without one it
//! is English, as the C++ shows it.

use std::{
    cell::RefCell,
    collections::HashMap,
    fmt::Display,
    sync::{Arc, OnceLock},
};

use serde_json::Value;

/// The name English is kept under (wxWidgets' `wxLANGUAGE_ENGLISH`).
pub const ENGLISH: &str = "en_GB";

/// Its table, which the tool writes beside the other languages'.
pub const ENGLISH_TABLE: &str = include_str!("../../../apps/desktop/src/api/i18n/en.json");

/// One language's table, read.
#[derive(Debug)]
pub struct Catalog {
    pub code: &'static str,
    messages: HashMap<String, String>,
    plurals: HashMap<String, Vec<String>>,
    /// The plural form for n = 0 to 199; past that, that of
    /// 100 + n % 100 (see the tool).
    forms: Vec<u8>,
}

impl Catalog {
    /// The language `code` from its table, as `tools/make_translations.py`
    /// writes it.
    pub fn read(code: &'static str, table: &str) -> Self {
        let table: Value = serde_json::from_str(table).expect("a table the tool wrote is JSON");
        let texts = |key: &str| -> HashMap<String, String> {
            table[key]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(id, text)| Some((id.clone(), text.as_str()?.to_owned())))
                .collect()
        };
        let plurals = table["plurals"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(id, forms)| {
                let forms = forms.as_array().into_iter().flatten();
                let forms = forms.filter_map(|form| form.as_str().map(str::to_owned));
                (id.clone(), forms.collect())
            })
            .collect();
        let forms = table["plural"]
            .as_str()
            .unwrap_or("")
            .bytes()
            .map(|digit| digit.saturating_sub(b'0'))
            .collect();
        Self {
            code,
            messages: texts("messages"),
            plurals,
            forms,
        }
    }

    /// The translation of `msgid`, or `msgid` itself. A message id with a
    /// plural gives its first form, as gettext does.
    pub fn tr<'a>(&'a self, msgid: &'a str) -> &'a str {
        let first = || self.plurals.get(msgid)?.first();
        (self.messages.get(msgid).or_else(first)).map_or(msgid, String::as_str)
    }

    /// The translation of `msgid` in `context` (gettext's key: the
    /// context, U+0004, the message id), or `msgid`.
    pub fn trc(&self, context: &str, msgid: &str) -> String {
        let key = format!("{context}\u{4}{msgid}");
        self.messages
            .get(&key)
            .cloned()
            .unwrap_or_else(|| msgid.to_owned())
    }

    /// The form of `singular` for `n`, or `singular` (n = 1) or `plural`
    /// as they are when the table has none, as gettext gives them.
    pub fn trn(&self, singular: &str, plural: &str, n: u64) -> String {
        if let Some(forms) = self.plurals.get(singular) {
            let at = if n < 200 { n } else { 100 + n % 100 } as usize;
            let form = self.forms.get(at).copied().unwrap_or(0) as usize;
            if let Some(text) = forms.get(form) {
                return text.clone();
            }
        }
        if n == 1 { singular } else { plural }.to_owned()
    }
}

/// English, as the C++ shows it: the `en` catalog over the message ids.
pub fn english() -> Arc<Catalog> {
    static READ: OnceLock<Arc<Catalog>> = OnceLock::new();
    READ.get_or_init(|| Arc::new(Catalog::read(ENGLISH, ENGLISH_TABLE)))
        .clone()
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<Catalog>>> = const { RefCell::new(None) };
}

/// Runs `work` with `catalog` as the language of what it composes.
pub fn with<R>(catalog: Arc<Catalog>, work: impl FnOnce() -> R) -> R {
    let before = CURRENT.with(|current| current.replace(Some(catalog)));
    struct Restore(Option<Arc<Catalog>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let before = self.0.take();
            CURRENT.with(|current| *current.borrow_mut() = before);
        }
    }
    let _restore = Restore(before);
    work()
}

/// The language of what is composed now: the call's, else English.
pub fn current() -> Arc<Catalog> {
    CURRENT
        .with(|current| current.borrow().clone())
        .unwrap_or_else(english)
}

/// The translation of `msgid` in the current language, or `msgid`.
pub fn tr(msgid: &str) -> String {
    current().tr(msgid).to_owned()
}

/// The same for a message id with a context.
pub fn trc(context: &str, msgid: &str) -> String {
    current().trc(context, msgid)
}

/// The same for a message id with a plural, for `n`.
pub fn trn(singular: &str, plural: &str, n: u64) -> String {
    current().trn(singular, plural, n)
}

/// `text` with `values` put in its placeholders, as the C++ formats it:
/// boost::format's `%1%`, printf's `%1$d` (by position) and `%s`, `%d`,
/// `%.2f` (in order; a precision is kept for a number), `%%` a percent
/// sign. A placeholder with no value is left as it is.
pub fn fill(text: &str, values: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut next = 0;
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        if let Some(stripped) = tail.strip_prefix('%') {
            out.push('%');
            rest = stripped;
            continue;
        }
        match placeholder(tail) {
            Some((length, position, precision)) => {
                let index = position.unwrap_or_else(|| {
                    next += 1;
                    next
                });
                match values.get(index.wrapping_sub(1)) {
                    Some(value) => {
                        let shown = value.to_string();
                        match (precision, shown.parse::<f64>()) {
                            (Some(digits), Ok(number)) => {
                                out.push_str(&format!("{number:.digits$}"));
                            }
                            _ => out.push_str(&shown),
                        }
                    }
                    None => out.push_str(&rest[at..at + 1 + length]),
                }
                rest = &tail[length..];
            }
            None => {
                out.push('%');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A placeholder at the start of `tail` (after its `%`): how long it is,
/// the position it names, and the precision it asks for.
fn placeholder(tail: &str) -> Option<(usize, Option<usize>, Option<usize>)> {
    let bytes = tail.as_bytes();
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    // %1%
    if digits > 0 && bytes.get(digits) == Some(&b'%') {
        return Some((digits + 1, tail[..digits].parse().ok(), None));
    }
    let mut at = 0;
    let mut position = None;
    // %1$d
    if digits > 0 && bytes.get(digits) == Some(&b'$') {
        position = tail[..digits].parse().ok();
        at = digits + 1;
    }
    while at < bytes.len() && b"-+ #0'".contains(&bytes[at]) {
        at += 1;
    }
    while at < bytes.len() && bytes[at].is_ascii_digit() {
        at += 1;
    }
    let mut precision = None;
    if bytes.get(at) == Some(&b'.') {
        let start = at + 1;
        at = start;
        while at < bytes.len() && bytes[at].is_ascii_digit() {
            at += 1;
        }
        precision = tail[start..at].parse().ok();
    }
    while at < bytes.len() && b"hlLqjzt".contains(&bytes[at]) {
        at += 1;
    }
    let conversion = *bytes.get(at)?;
    // A precision is a number's; `%.3s` cuts a text, which no message does.
    let precision = precision.filter(|_| b"eEfFgG".contains(&conversion));
    b"diouxXeEfFgGsc"
        .contains(&conversion)
        .then_some((at + 1, position, precision))
}
