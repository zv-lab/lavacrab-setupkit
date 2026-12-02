use std::collections::{BTreeMap, HashMap};

/// Translations keyed by their English text, per locale. English needs no catalog.
#[derive(Debug, Clone, Default)]
pub(crate) struct Translations {
    catalogs: HashMap<String, HashMap<String, String>>,
}

impl Translations {
    /// The installer's own catalogs.
    pub(crate) fn bundled() -> Self {
        let mut translations = Self::default();
        translations.merge("id", include_str!("../lang/id.json"));
        translations
    }

    /// Adds a JSON catalog of `{"English": "Translation"}` pairs; later entries win.
    ///
    /// # Panics
    ///
    /// Panics when `json` isn't such an object, a mistake in the application's own files.
    pub(crate) fn merge(&mut self, locale: &str, json: &str) {
        let catalog: HashMap<String, String> = serde_json::from_str(json)
            .unwrap_or_else(|error| panic!("the `{locale}` installer translations aren't valid JSON: {error}"));

        self.catalogs.entry(locale.to_owned()).or_default().extend(catalog);
    }

    /// Translates `text`, filling `:placeholders` by whole name, and falls back to `text` itself.
    pub(crate) fn translate(&self, locale: &str, text: &str, params: &BTreeMap<String, String>) -> String {
        let message = self
            .catalogs
            .get(locale)
            .and_then(|catalog| catalog.get(text))
            .map_or(text, String::as_str);

        fill(message, params)
    }
}

fn fill(message: &str, params: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;

    while let Some(start) = rest.find(':') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let name = &after[..end];
        match params.get(name) {
            Some(value) if !name.is_empty() => out.push_str(value),
            _ => {
                out.push(':');
                out.push_str(name);
            }
        }
        rest = &after[end..];
    }
    out.push_str(rest);

    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::Translations;

    #[test]
    fn placeholders_fill_by_whole_name_and_unknown_text_falls_back() {
        let mut translations = Translations::default();
        translations.merge("id", r#"{"Step :step of :steps": "Langkah :step dari :steps"}"#);
        let params = BTreeMap::from([
            ("step".to_owned(), "2".to_owned()),
            ("steps".to_owned(), "5".to_owned()),
        ]);

        assert_eq!(
            translations.translate("id", "Step :step of :steps", &params),
            "Langkah 2 dari 5"
        );
        assert_eq!(
            translations.translate("en", "Step :step of :steps", &params),
            "Step 2 of 5"
        );
        assert_eq!(translations.translate("id", "Untranslated", &params), "Untranslated");
    }

    #[test]
    fn the_bundled_catalog_parses() {
        let translations = Translations::bundled();

        assert_eq!(translations.translate("id", "Database", &BTreeMap::new()), "Database");
        assert_ne!(translations.translate("id", "Continue", &BTreeMap::new()), "Continue");
    }
}
