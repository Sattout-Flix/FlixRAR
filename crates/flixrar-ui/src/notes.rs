//! "What's new": the text of CHANGELOG.md and of a GitHub release, in the user's language.

use crate::i18n::Language;

const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

/// The part of one release text for this language. A text without language headings is
/// returned whole.
pub fn pick(body: &str, lang: Language) -> String {
    let heading = if lang == Language::Ar { "### العربية" } else { "### English" };
    let body = body.replace('\r', "");
    let part = match body.split_once(heading) {
        Some((_, rest)) => rest.split("\n### ").next().unwrap_or(rest),
        None => &body,
    };
    part.trim().to_owned()
}

/// What changed in `version`, from the changelog that is built into the program.
pub fn of_version(version: &str, lang: Language) -> Option<String> {
    let text = CHANGELOG.replace('\r', "");
    let (_, rest) = text.split_once(&format!("\n## {version}\n"))?;
    Some(pick(rest.split("\n## ").next().unwrap_or(rest), lang))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_version_has_notes_in_both_languages() {
        let version = env!("CARGO_PKG_VERSION");
        let ar = of_version(version, Language::Ar).expect("add this version to CHANGELOG.md");
        let en = of_version(version, Language::En).unwrap();
        assert!(ar.starts_with("- ") && en.starts_with("- "));
        assert!(!en.contains("###"));
        assert_ne!(ar, en);
    }
}
