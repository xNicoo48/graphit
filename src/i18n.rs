//! Language choice: English (default) or German, from the setting or the system.
//! Texts live in `locales/*.yml`; `t!("key")` looks them up in the current language.

use serde::{Deserialize, Serialize};

/// The language setting in `settings.toml`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// Follow the system language.
    #[default]
    Auto,
    En,
    De,
}

/// The language code to use: an explicit choice wins, otherwise German for a
/// German system locale (`de_DE.UTF-8`, `de-CH`, …) and English for everything else.
pub fn resolve(setting: Language, system_locale: &str) -> &'static str {
    match setting {
        Language::En => "en",
        Language::De => "de",
        Language::Auto => {
            let lang = system_locale
                .split(['_', '-', '.', '@'])
                .next()
                .unwrap_or("");
            if lang.eq_ignore_ascii_case("de") {
                "de"
            } else {
                "en"
            }
        }
    }
}

/// Make `code` the language of every following `t!`.
pub fn apply(code: &str) {
    rust_i18n::set_locale(code);
}

/// The current language code (`en` or `de`).
pub fn current() -> String {
    rust_i18n::locale().to_string()
}

/// The system's language, e.g. `de-DE`; empty when unknown.
pub fn system_locale() -> String {
    sys_locale::get_locale().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn resolves_language() {
        for (sys, want) in [
            ("de_DE.UTF-8", "de"),
            ("de-CH", "de"),
            ("de", "de"),
            ("DE-at", "de"),
            ("en-US", "en"),
            ("fr_FR", "en"),
            ("C", "en"),
            ("", "en"),
            ("dexx", "en"),
        ] {
            assert_eq!(resolve(Language::Auto, sys), want, "{sys:?}");
        }
        assert_eq!(resolve(Language::En, "de_DE"), "en");
        assert_eq!(resolve(Language::De, "en_US"), "de");
    }

    /// `key path → placeholders` for one of our locale files (two-space indent,
    /// `key: "text"` leaves, `key:` sections).
    fn keys(file: &str) -> BTreeMap<String, Vec<String>> {
        let text =
            std::fs::read_to_string(format!("{}/locales/{file}", env!("CARGO_MANIFEST_DIR")))
                .unwrap();
        let mut path: Vec<String> = Vec::new();
        let mut out = BTreeMap::new();
        for line in text.lines() {
            let t = line.trim_start();
            if t.is_empty() || t.starts_with('#') || t.starts_with("_version") {
                continue;
            }
            let depth = (line.len() - t.len()) / 2;
            let (k, v) = t.split_once(':').expect("key: value");
            path.truncate(depth);
            path.push(k.trim().to_owned());
            let v = v.trim();
            if !v.is_empty() {
                let mut ph: Vec<String> = v
                    .split("%{")
                    .skip(1)
                    .filter_map(|s| s.split_once('}').map(|(p, _)| p.to_owned()))
                    .collect();
                ph.sort();
                out.insert(path.join("."), ph);
            }
        }
        out
    }

    #[test]
    fn both_languages_have_the_same_texts_and_placeholders() {
        let en = keys("en.yml");
        let de = keys("de.yml");
        let only_en: Vec<_> = en.keys().filter(|k| !de.contains_key(*k)).collect();
        let only_de: Vec<_> = de.keys().filter(|k| !en.contains_key(*k)).collect();
        assert!(only_en.is_empty(), "missing in de.yml: {only_en:?}");
        assert!(only_de.is_empty(), "missing in en.yml: {only_de:?}");
        for (k, ph) in &en {
            assert_eq!(ph, &de[k], "placeholders differ for {k}");
        }
    }
}
