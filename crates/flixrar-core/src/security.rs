use std::borrow::Cow;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::FlixRarError;

/// Sanitize an untrusted archive entry path and resolve it safely inside `dest_root`.
///
/// Enforces strict Zip-Slip protection:
/// - Rejects NUL bytes, drive prefixes (`C:\`), UNC prefixes (`\\host\share`), root `/`, and `..`.
/// - Normalizes Windows and POSIX separators (`\` -> `/`).
/// - On Windows, a name it does not allow gets one that it does, see [`disk_name`].
/// - Ensures every existing parent directory along the resolved path does not escape
///   `dest_root` via symlinks/junctions.
pub fn sanitize_extract_path(dest_root: &Path, raw_entry_path: &str) -> Result<PathBuf, FlixRarError> {
    let rel = normalize_archive_entry_path(raw_entry_path)?;
    if rel.is_empty() {
        return Err(FlixRarError::UnsafePath {
            entry: raw_entry_path.to_owned(),
            reason: "empty entry path".to_owned(),
        });
    }

    let mut out = dest_root.to_path_buf();
    for segment in rel.split('/') {
        out.push(disk_name(segment).as_ref());
    }

    verify_contained_path(dest_root, &out, raw_entry_path)?;
    Ok(out)
}

/// The name a file gets on this computer. Windows has no `?`, `"` or device names such as `CON`
/// in file names, drops dots and spaces at the end, and takes `a.exe:Zone.Identifier` for a stream
/// of `a.exe`, which would replace the Mark of the Web of that file.
pub(crate) fn disk_name(segment: &str) -> Cow<'_, str> {
    if !cfg!(windows) {
        return Cow::Borrowed(segment);
    }
    let not_allowed = |c: char| c < ' ' || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*');
    let ends = segment.ends_with(['.', ' ']);
    let device = is_windows_reserved_name(segment);
    if !ends && !device && !segment.contains(not_allowed) {
        return Cow::Borrowed(segment);
    }
    let mut name: String = segment.chars().map(|c| if not_allowed(c) { '_' } else { c }).collect();
    if ends {
        name.pop();
        name.push('_');
    }
    if device {
        name.insert(0, '_');
    }
    Cow::Owned(name)
}

/// Whether every part of the path can be a name on this computer.
pub(crate) fn is_disk_path(norm: &str) -> bool {
    norm.split('/').all(|s| matches!(disk_name(s), Cow::Borrowed(_)))
}

/// Normalize an archive entry path into clean forward-slash relative segments.
/// Rejects path traversal (`..`), absolute paths, drive letters, and NUL bytes.
pub fn normalize_archive_entry_path(raw: &str) -> Result<String, FlixRarError> {
    if raw.contains('\0') {
        return Err(FlixRarError::UnsafePath {
            entry: raw.to_owned(),
            reason: "contains NUL byte".to_owned(),
        });
    }

    let slash_norm = raw.replace('\\', "/");
    let trimmed = slash_norm.trim_end_matches('/');

    // Reject explicit Windows drive prefixes like "C:" or UNC "//server/share" even on Linux hosts.
    if slash_norm.starts_with('/')
        || slash_norm.starts_with("//")
        || (slash_norm.as_bytes().get(1) == Some(&b':')
            && slash_norm
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphabetic))
    {
        return Err(FlixRarError::UnsafePath {
            entry: raw.to_owned(),
            reason: "absolute or drive-qualified path is forbidden".to_owned(),
        });
    }

    let mut clean_parts: Vec<&str> = Vec::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_str().ok_or_else(|| FlixRarError::UnsafePath {
                    entry: raw.to_owned(),
                    reason: "non-UTF-8 path segment".to_owned(),
                })?;
                if s == ".." {
                    return Err(FlixRarError::UnsafePath {
                        entry: raw.to_owned(),
                        reason: "parent directory traversal ('..') is forbidden".to_owned(),
                    });
                }
                if !s.is_empty() && s != "." {
                    clean_parts.push(s);
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(FlixRarError::UnsafePath {
                    entry: raw.to_owned(),
                    reason: "parent directory traversal ('..') is forbidden".to_owned(),
                });
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(FlixRarError::UnsafePath {
                    entry: raw.to_owned(),
                    reason: "root or prefix component is forbidden".to_owned(),
                });
            }
        }
    }

    // Double-check split segments directly in case platform Path::components treated backslashes differently.
    for raw_seg in trimmed.split('/') {
        if raw_seg == ".." {
            return Err(FlixRarError::UnsafePath {
                entry: raw.to_owned(),
                reason: "parent directory traversal ('..') is forbidden".to_owned(),
            });
        }
    }

    Ok(clean_parts.join("/"))
}

/// Verify that `target` does not escape `dest_root` through an existing symlink/junction.
///
/// The caller already rejects `..`, drive letters and absolute paths, so only a link
/// inside `dest_root` can lead out. A link check on each path part is cheap; a full path
/// resolution is not, so it runs only when a link is really found. This keeps a many-file
/// extraction fast.
pub fn verify_contained_path(
    dest_root: &Path,
    target: &Path,
    raw_entry_path: &str,
) -> Result<(), FlixRarError> {
    fs::create_dir_all(dest_root)?;

    #[cfg(windows)]
    use std::os::windows::fs::MetadataExt;

    // A reparse point (symlink or junction) anywhere on the path can redirect
    // outside dest_root, so treat both like a link. This keeps the fast path for
    // normal files while closing the junction escape on Windows.
    fn is_reparse_point(meta: &fs::Metadata) -> bool {
        #[cfg(windows)]
        {
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            meta.file_type().is_symlink()
                || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        }
        #[cfg(not(windows))]
        {
            meta.file_type().is_symlink()
        }
    }

    let root_is_link = fs::symlink_metadata(dest_root)
        .map(|m| is_reparse_point(&m))
        .unwrap_or(false);
    let mut link_on_path = root_is_link;

    let mut probe = dest_root.to_path_buf();
    if let Ok(rest) = target.strip_prefix(dest_root) {
        for part in rest.components() {
            probe.push(part);
            match fs::symlink_metadata(&probe) {
                Ok(meta) => {
                    if is_reparse_point(&meta) {
                        link_on_path = true;
                        break;
                    }
                }
                // Not created yet, so nothing below it can be a link.
                Err(_) => break,
            }
        }
    }

    // A link is on the path: resolve both sides once and compare them.
    if link_on_path {
        let canon_root = fs::canonicalize(dest_root)?;
        let mut probe = target.to_path_buf();
        while !probe.exists() {
            if !probe.pop() {
                break;
            }
        }
        if probe.exists() {
            let canon_existing = fs::canonicalize(&probe)?;
            if !canon_existing.starts_with(&canon_root) {
                return Err(FlixRarError::UnsafePath {
                    entry: raw_entry_path.to_owned(),
                    reason: format!(
                        "resolved ancestor '{}' escapes target root '{}'",
                        canon_existing.display(),
                        canon_root.display()
                    ),
                });
            }
        }
    }

    // Also forbid overwriting an existing symlink at the exact destination path.
    if let Ok(meta) = fs::symlink_metadata(target) {
        if meta.file_type().is_symlink() {
            return Err(FlixRarError::UnsafePath {
                entry: raw_entry_path.to_owned(),
                reason: "destination path is a symbolic link".to_owned(),
            });
        }
    }

    Ok(())
}

/// Marks that change the direction of the text after them (embeddings, overrides and isolates).
/// They are invisible: `invoice\u{202E}fdp.exe` is shown as `invoiceexe.pdf`. The plain marks
/// U+200E, U+200F and U+061C occur in normal Arabic and Hebrew names and cannot do this.
fn is_direction_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Whether a file name can look like another one because of hidden direction marks.
pub fn has_hidden_direction(name: &str) -> bool {
    name.contains(is_direction_control)
}

/// The name with every hidden direction mark written out, for example `[U+202E]`.
/// Only for display: the entry keeps its real name.
pub fn visible_name(name: &str) -> Cow<'_, str> {
    if !has_hidden_direction(name) {
        return Cow::Borrowed(name);
    }
    let mut out = String::with_capacity(name.len() + 8);
    for c in name.chars() {
        if is_direction_control(c) {
            out.push_str(&format!("[U+{:04X}]", c as u32));
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

fn is_windows_reserved_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment).trim_end();
    // Windows takes the small raised digits for digits.
    let upper = stem.to_ascii_uppercase().replace('¹', "1").replace('²', "2").replace('³', "3");
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_direction_marks_are_written_out() {
        assert!(has_hidden_direction("invoice\u{202E}fdp.exe"));
        assert_eq!(visible_name("invoice\u{202E}fdp.exe"), "invoice[U+202E]fdp.exe");
        assert_eq!(visible_name("a\u{2066}b\u{2069}.txt"), "a[U+2066]b[U+2069].txt");
        for plain in ["報告.pdf", "تقرير\u{200F}.pdf", "\u{200E}שלום.txt", "👩\u{200D}💻.png"] {
            assert!(!has_hidden_direction(plain), "{plain}");
            assert_eq!(visible_name(plain), plain);
        }
    }
    use tempfile::TempDir;

    #[test]
    fn rejects_zip_slip_variants() {
        let dir = TempDir::new().unwrap();
        let bad_cases = [
            "../evil.txt",
            "a/../../evil.txt",
            "..\\..\\Windows\\System32\\cmd.exe",
            "/etc/passwd",
            "C:\\Users\\victim\\bad.txt",
            "D:relative_drive.txt",
            "//server/share/file.txt",
            "foo\0bar.txt",
        ];
        for bad in bad_cases {
            let res = sanitize_extract_path(dir.path(), bad);
            assert!(res.is_err(), "expected Zip-Slip rejection for '{bad}'");
        }
    }

    #[cfg(windows)]
    #[test]
    fn names_windows_does_not_allow_are_changed() {
        let dir = TempDir::new().unwrap();
        for (name, disk) in [
            ("a.exe:Zone.Identifier", "a.exe_Zone.Identifier"),
            ("docs/a.exe::$DATA", "docs/a.exe__$DATA"),
            ("docs:x/a.txt", "docs_x/a.txt"),
            ("dir/CON.txt", "dir/_CON.txt"),
            ("nul", "_nul"),
            ("what?.txt", "what_.txt"),
            ("end. ", "end._"),
        ] {
            assert_eq!(sanitize_extract_path(dir.path(), name).unwrap(), dir.path().join(disk), "{name}");
        }
    }

    #[test]
    fn accepts_safe_nested_paths() {
        let dir = TempDir::new().unwrap();
        let ok = sanitize_extract_path(dir.path(), "./crates/core/src/lib.rs").unwrap();
        assert!(ok.starts_with(dir.path()));
        assert!(ok.ends_with(Path::new("crates").join("core").join("src").join("lib.rs")));

        let win_sep = sanitize_extract_path(dir.path(), "docs\\readme.md").unwrap();
        assert!(win_sep.ends_with(Path::new("docs").join("readme.md")));
    }
}
