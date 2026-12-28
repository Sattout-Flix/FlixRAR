//! egui draws one glyph after another from left to right and does not join Arabic letters.
//! `visual` joins the letters and puts them in the order they are drawn in.
//!
//! Use it only for text that egui draws. Windows menus and file dialogs shape Arabic
//! themselves and need the text as it is written.

use std::borrow::Cow;

use unicode_bidi::{BidiInfo, Level};

fn is_rtl_char(c: char) -> bool {
    matches!(c, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}')
}

/// True when the text holds Arabic or Hebrew letters.
pub fn has_rtl(text: &str) -> bool {
    text.chars().any(is_rtl_char)
}

/// Brackets face the other way in right-to-left text.
fn mirrored(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        other => other,
    }
}

/// True when the text ends in an extension such as ".png".
fn is_file_name(text: &str) -> bool {
    text.rsplit_once('.').is_some_and(|(_, ext)| {
        // A version such as "1.1.0" at the end of a sentence is not an extension.
        (1..=8).contains(&ext.len())
            && ext.bytes().all(|b| b.is_ascii_alphanumeric())
            && ext.bytes().any(|b| b.is_ascii_alphabetic())
    })
}

/// Text ready to be drawn by egui. Text without right-to-left letters is returned as it is,
/// and so is text that was already prepared.
pub fn visual(text: &str) -> Cow<'_, str> {
    if !has_rtl(text) || text.chars().any(|c| matches!(c, '\u{FE70}'..='\u{FEFC}')) {
        return Cow::Borrowed(text);
    }
    let shaped = ar_reshaper::reshape_line(text);
    let mut out = String::with_capacity(shaped.len());
    for (i, line) in shaped.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        // A sentence that starts with a Latin name still reads right to left. A file name
        // is read from the left, so that its extension stays at the end.
        let base = if is_file_name(line) { Level::ltr() } else { Level::rtl() };
        let info = BidiInfo::new(line, Some(base));
        for para in &info.paragraphs {
            let (levels, runs) = info.visual_runs(para, para.range.clone());
            for run in runs {
                if levels[run.start].is_rtl() {
                    out.extend(line[run].chars().rev().map(mirrored));
                } else {
                    out.push_str(&line[run]);
                }
            }
        }
    }
    // The direction marks have done their work and have no glyph.
    out.retain(|c| c != '\u{200E}');
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin_text_is_untouched() {
        assert!(matches!(visual("photo (1).zip"), Cow::Borrowed(_)));
    }

    #[test]
    fn arabic_is_joined_and_reversed() {
        // "من": meem (initial form) then noon (final form), drawn right to left.
        assert_eq!(visual("من"), "\u{FEE6}\u{FEE3}");
    }

    #[test]
    fn file_extension_stays_at_the_end() {
        assert!(visual("صورة.png").ends_with(".png"));
    }

    #[test]
    fn brackets_are_mirrored() {
        assert!(visual("ملف (2)").starts_with("(2)"));
    }

    #[test]
    fn size_keeps_its_unit_after_the_number() {
        let text = visual("المساحة \u{200E}302.8 KB");
        assert!(text.starts_with("302.8 KB"), "{text}");
    }

    #[test]
    fn a_version_number_does_not_make_a_file_name() {
        assert!(visual("تحديث: \u{200E}1.1.0").starts_with("1.1.0"));
    }

    #[test]
    fn latin_words_keep_their_order() {
        assert!(visual("ملف FlixRAR").starts_with("FlixRAR"));
    }
}
