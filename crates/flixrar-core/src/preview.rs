use base64::Engine;
use std::path::Path;

use crate::model::PreviewContent;

pub const MAX_TEXT_PREVIEW_BYTES: usize = 512 * 1024;
pub const MAX_IMAGE_PREVIEW_BYTES: usize = 40 * 1024 * 1024;

/// Build a bounded, safe preview payload from raw extracted entry bytes.
pub fn build_preview(entry_path: &str, bytes: &[u8], total_size: u64) -> PreviewContent {
    let ext = Path::new(entry_path)
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    if let Some(mime) = image_mime(&ext) {
        if bytes.len() <= MAX_IMAGE_PREVIEW_BYTES && total_size <= MAX_IMAGE_PREVIEW_BYTES as u64 {
            let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
            return PreviewContent::Image {
                mime: mime.to_owned(),
                base64_data: encoded,
                size: total_size,
            };
        }
    }

    let cap = bytes.len().min(MAX_TEXT_PREVIEW_BYTES);
    if let Some(text) = read_text(&bytes[..cap], total_size as usize > cap || bytes.len() > cap) {
        return PreviewContent::Text {
            text,
            language: language_for_ext(entry_path, &ext).to_owned(),
            truncated: total_size as usize > cap || bytes.len() > cap,
            total_size,
        };
    }

    let hex_len = bytes.len().min(256);
    let hex_head = format_hex_dump(&bytes[..hex_len]);
    PreviewContent::Binary {
        size: total_size,
        hex_head,
        message: if total_size > MAX_IMAGE_PREVIEW_BYTES as u64 && image_mime(&ext).is_some() {
            "Image exceeds 40 MB inline preview cap. Extract file to open externally.".to_owned()
        } else {
            "Binary content preview (first 256 bytes shown).".to_owned()
        },
    }
}

/// The text of a file: UTF-8, UTF-16 with its mark, or a Windows code page: the Arabic one when
/// most of the letters outside ASCII are Arabic in it. `None` for what is no text.
fn read_text(bytes: &[u8], cut: bool) -> Option<String> {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return Some(encoding.decode(bytes).0.into_owned());
    }
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => return Some(text.to_owned()),
        // `cut` in the middle of its last letter.
        Err(e) if cut && e.error_len().is_none() => {
            return Some(String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned());
        }
        Err(_) => {}
    }
    let marks = bytes.iter().filter(|&&b| b < 0x09 || (b > 0x0D && b < 0x20 && b != 0x1B)).count();
    if marks * 20 > bytes.len() {
        return None;
    }
    Some(windows_encoding(bytes).decode(bytes).0.into_owned())
}

/// The Windows code page of text that is not UTF-8: the Arabic one when most of the letters
/// outside ASCII are Arabic in it, else the Western one.
pub(crate) fn windows_encoding(bytes: &[u8]) -> &'static encoding_rs::Encoding {
    let arabic = encoding_rs::WINDOWS_1256.decode(bytes).0;
    let other = arabic.chars().filter(|c| !c.is_ascii()).count();
    let letters = arabic.chars().filter(|c| ('\u{0600}'..='\u{06FF}').contains(c)).count();
    if other > 0 && letters * 10 >= other * 7 {
        encoding_rs::WINDOWS_1256
    } else {
        encoding_rs::WINDOWS_1252
    }
}

pub fn max_preview_bytes_for_entry(entry_path: &str) -> usize {
    let ext = Path::new(entry_path)
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if image_mime(&ext).is_some() {
        MAX_IMAGE_PREVIEW_BYTES
    } else {
        MAX_TEXT_PREVIEW_BYTES
    }
}

fn image_mime(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        "svg" => Some("image/svg+xml"),
        "avif" => Some("image/avif"),
        _ => None,
    }
}

fn language_for_ext(entry_path: &str, ext: &str) -> &'static str {
    let file_name = Path::new(entry_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    match file_name.as_str() {
        "cargo.toml" | "cargo.lock" => return "toml",
        "dockerfile" => return "dockerfile",
        "makefile" => return "makefile",
        _ => {}
    }

    match ext {
        "rs" => "rust",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "json" | "jsonc" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "md" | "markdown" => "markdown",
        "html" | "htm" => "html",
        "css" | "scss" => "css",
        "py" => "python",
        "sh" | "bash" | "zsh" => "shell",
        "ps1" | "psm1" => "powershell",
        "c" | "h" | "cpp" | "hpp" | "cc" => "cpp",
        "go" => "go",
        "java" | "kt" => "java",
        "sql" => "sql",
        "xml" | "svg" => "xml",
        "ini" | "conf" | "cfg" | "env" => "ini",
        "log" | "txt" | "csv" => "plaintext",
        _ => "plaintext",
    }
}

fn format_hex_dump(bytes: &[u8]) -> String {
    let mut lines = Vec::new();
    for (row_idx, chunk) in bytes.chunks(16).enumerate() {
        let offset = row_idx * 16;
        let hex_cols: Vec<String> = chunk.iter().map(|b| format!("{b:02X}")).collect();
        let ascii: String = chunk
            .iter()
            .map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' })
            .collect();
        lines.push(format!("{offset:08X}  {:<47}  |{ascii}|", hex_cols.join(" ")));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::read_text;

    #[test]
    fn arabic_text_is_read_in_every_encoding() {
        let text = "مرحبا بك في البرنامج";
        assert_eq!(read_text(text.as_bytes(), false).as_deref(), Some(text));
        assert_eq!(read_text(&encoding_rs::WINDOWS_1256.encode(text).0, false).as_deref(), Some(text));
        let utf16: Vec<u8> = [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        assert_eq!(read_text(&utf16, false).as_deref(), Some(text));
    }

    #[test]
    fn a_letter_cut_in_two_does_not_spoil_the_rest() {
        let bytes = "سلام".as_bytes();
        assert_eq!(read_text(&bytes[..bytes.len() - 1], true).as_deref(), Some("سلا"));
    }

    #[test]
    fn west_european_text_stays_as_it_is_and_binary_is_no_text() {
        assert_eq!(read_text(b"caf\xe9", false).as_deref(), Some("café"));
        assert_eq!(read_text(&[1, 2, 3, 0, 0, 5], false), None);
    }
}
