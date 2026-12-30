//! The words the app shows, in the language chosen: gettext's behaviour
//! over the tables `tools/make_translations.py` writes from the
//! reference's catalogs (`src/api/i18n/<language>.json`).
//!
//! The C++ application shows every message id through gettext, English
//! included: English loads the `en` catalog, which words some 470 of them
//! otherwise than the source does ("Lay on face" reads "Lay on Face"). So here:
//! a message id is written as the C++ source writes it, and [`tr`] gives
//! the current language's translation of it, or the message id itself
//! when the table has none. [`trc`] is the same for a message id with a
//! context (`L_CONTEXT`), [`trn`] for one with a plural (`_L_PLURAL`).
//! Placeholders (`%1%`, `%s`, `%d`, `{...}`) are left as they are; [`fill`]
//! puts the values in after.
//!
//! The current language is the session's. A call of the page runs with it
//! ([`with`], from `Session::call`), so what a call composes is in that
//! language; anything else (a test, a thread of its own) is in English, as
//! the C++ shows it.
//!
//! Which languages there are and how one is chosen follows
//! `GUI_App::load_language` and `PreferencesDialog::create_general_page`
//! (Preferences.cpp l.1925–1966): English and the 19 the reference ships a
//! catalog for, listed by their English names (wxWidgets' descriptions)
//! and shown by the names Preferences gives them.

use std::sync::{Arc, OnceLock};

/// The table's own part, which the printers' code shares.
pub use edge_devices::words::{Catalog, ENGLISH, current, english, fill, tr, trc, trn, with};
use serde_json::Value;

/// A language the app offers: the name it is kept under (wxWidgets'
/// canonical name, as the reference keeps `language` in its
/// `app_config`), the folder of its catalog, and the name the list shows.
pub struct Language {
    pub code: &'static str,
    pub catalog: &'static str,
    pub name: &'static str,
    table: &'static str,
}

macro_rules! language {
    ($code:literal, $catalog:literal, $name:literal) => {
        Language {
            code: $code,
            catalog: $catalog,
            name: $name,
            table: include_str!(concat!("i18n/", $catalog, ".json")),
        }
    };
}

/// In the reference's order: sorted by wxWidgets' English description
/// ("Catalan", "Chinese", "Chinese (Simplified)", "Czech", ...), shown by
/// the names `create_item_language_combobox` gives them (the ones it does
/// not rename keep their description). English's canonical name is
/// wxWidgets' `wxLANGUAGE_ENGLISH`, "en_GB"; its catalog is `en`, which
/// wxWidgets loads for any English but the message ids' own (US).
pub static LANGUAGES: [Language; 20] = [
    language!("ca_ES", "ca", "Catalan"),
    language!("zh_TW", "zh_TW", "中文(繁体)"),
    language!("zh_CN", "zh_CN", "中文(简体)"),
    language!("cs_CZ", "cs", "Czech"),
    language!("nl_NL", "nl", "Nederlands"),
    language!("en_GB", "en", "English"),
    language!("fr_FR", "fr", "Français"),
    language!("de_DE", "de", "Deutsch"),
    language!("hu_HU", "hu", "Magyar"),
    language!("it_IT", "it", "italiano"),
    language!("ja_JP", "ja", "日本語"),
    language!("ko_KR", "ko", "한국어"),
    language!("lt_LT", "lt", "Lietuvių"),
    language!("pl_PL", "pl", "Polski"),
    language!("pt_BR", "pt_BR", "Português (Brasil)"),
    language!("ru_RU", "ru", "Русский"),
    language!("es_ES", "es", "Español"),
    language!("sv_SE", "sv", "Svenska"),
    language!("tr_TR", "tr", "Turkish"),
    language!("uk_UA", "uk", "Ukrainian"),
];

/// English, the language when none can be found.
/// The language kept under `code`, or under its language alone
/// ("de_AT" finds German, as wxWidgets looks for `de_AT` and then `de`).
pub fn find(code: &str) -> Option<&'static Language> {
    let code = code.replace('-', "_");
    LANGUAGES
        .iter()
        .find(|language| language.code.eq_ignore_ascii_case(&code))
        .or_else(|| {
            LANGUAGES
                .iter()
                .find(|language| language.catalog.eq_ignore_ascii_case(&code))
        })
        .or_else(|| {
            let base = code.split('_').next()?;
            // The two Chinese are told apart by their region or script,
            // never by the language alone.
            (base != "zh")
                .then(|| {
                    LANGUAGES
                        .iter()
                        .find(|language| language.catalog.eq_ignore_ascii_case(base))
                })
                .flatten()
        })
}

/// The language of the system's language `tag` (a BCP 47 tag such as
/// "de-AT", "zh-Hans-CN", "pt-BR", or a locale such as "de_DE.UTF-8"),
/// when the reference has a catalog for it. Chinese is told by its
/// script, else its region (Taiwan, Hong Kong and Macao read Traditional);
/// Portuguese other than Brazil's has none, as in the reference, which
/// looks for `pt_PT` and then `pt`.
pub fn of_system(tag: &str) -> Option<&'static Language> {
    let tag = tag.split(['.', '@']).next()?.replace('-', "_");
    let parts: Vec<String> = tag.split('_').map(str::to_ascii_lowercase).collect();
    let base = parts.first()?.as_str();
    match base {
        "zh" => {
            let traditional = parts
                .iter()
                .skip(1)
                .any(|part| matches!(part.as_str(), "hant" | "tw" | "hk" | "mo"));
            find(if traditional { "zh_TW" } else { "zh_CN" })
        }
        "pt" => parts
            .get(1)
            .filter(|region| region.as_str() == "br")
            .and_then(|_| find("pt_BR")),
        _ => find(base),
    }
}

/// The table of `language`, read the first time it is asked for.
pub fn catalog(language: &'static Language) -> Arc<Catalog> {
    static READ: OnceLock<Vec<OnceLock<Arc<Catalog>>>> = OnceLock::new();
    let read = READ.get_or_init(|| LANGUAGES.iter().map(|_| OnceLock::new()).collect());
    let at = LANGUAGES
        .iter()
        .position(|other| std::ptr::eq(other, language))
        .expect("a language of the list");
    read[at]
        .get_or_init(|| Arc::new(Catalog::read(language.code, language.table)))
        .clone()
}

/// The table as the page is handed it: the tool's JSON, untouched.
pub fn table_json(language: &Language) -> Value {
    serde_json::from_str(language.table).expect("a table the tool wrote is JSON")
}

/// The words of the settings pages' search fields (their placeholder and
/// accessible name), the owner's choice: in English this app's own
/// "Search for setting"; in another language the catalog's words for the
/// reference's "Search in preset" (Tab.cpp), or this app's own where the
/// catalog has none, rather than the English message id.
pub const SEARCH_FOR_SETTING: &str = "Search for setting";

pub fn search_words(catalog: Arc<Catalog>) -> String {
    let english = catalog.code == ENGLISH;
    let shown = with(catalog, || tr("Search in preset"));
    if english || shown == "Search in preset" {
        SEARCH_FOR_SETTING.to_owned()
    } else {
        shown
    }
}

#[cfg(test)]
pub(crate) mod tests;
