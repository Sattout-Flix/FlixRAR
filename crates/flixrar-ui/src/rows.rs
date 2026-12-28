//! The lines of the list: what a folder of the computer or of the open archive holds.
use crate::browse::{self, Kind};
use crate::state::{Sort, State};
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone)]
pub struct Row {
    /// In the archive, or on the disk.
    pub path: String,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub packed: Option<u64>,
    pub free: u64,
    pub date: String,
}

impl Row {
    pub fn dir(&self) -> bool {
        matches!(self.kind, Kind::Folder | Kind::Drive)
    }
}

/// What the lines were made for; they are kept until it changes.
#[derive(Clone, PartialEq)]
pub struct Made {
    /// Counts what was opened or read again.
    pub turn: u32,
    pub dir: String,
    pub needle: String,
    pub sort: (Sort, bool),
}

pub fn rows(s: &State) -> Rc<Vec<Row>> {
    let made = Made { turn: s.turn, dir: s.dir.clone(), needle: s.search.trim().to_lowercase(), sort: s.sort };
    if let Some((m, rows)) = &*s.made.borrow() {
        if *m == made {
            return rows.clone();
        }
    }
    let mut list = if s.listing.is_some() { of_archive(s, &made.needle) } else { of_folder(s, &made.needle) };
    // The computer itself keeps its order: the user's folders, then the drives.
    if s.listing.is_some() || s.folder.is_some() {
        let (by, ascending) = s.sort;
        list.sort_by_cached_key(|r| natural(&r.name));
        match by {
            Sort::Name => {}
            Sort::Size => list.sort_by_key(|r| r.size),
            Sort::Date => list.sort_by(|a, b| a.date.cmp(&b.date)),
        }
        if !ascending {
            list.reverse();
        }
        list.sort_by_key(|r| !r.dir());
    }
    let list = Rc::new(list);
    *s.made.borrow_mut() = Some((made, list.clone()));
    list
}

/// A name as Explorer orders it: numbers in it by their size, so 2 is before 10.
fn natural(name: &str) -> Vec<(u128, String)> {
    let mut parts: Vec<(u128, String)> = Vec::new();
    let name = name.to_lowercase();
    let mut rest = name.as_str();
    while !rest.is_empty() {
        let digit = rest.starts_with(|c: char| c.is_ascii_digit());
        let end = rest.find(|c: char| c.is_ascii_digit() != digit).unwrap_or(rest.len());
        let (part, after) = rest.split_at(end);
        // Numbers come before letters.
        parts.push(match part.parse::<u128>() {
            Ok(n) if digit && n < u128::MAX => (n, String::new()),
            _ => (u128::MAX, part.to_owned()),
        });
        rest = after;
    }
    parts
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_in_names_go_by_their_size() {
        let mut all = ["f10.txt", "F2.txt", "f1.txt", "f.txt", "3", "صورة 12", "صورة 3"];
        all.sort_by_key(|n| super::natural(n));
        assert_eq!(all, ["3", "f1.txt", "F2.txt", "f10.txt", "f.txt", "صورة 3", "صورة 12"]);
    }
}

fn of_folder(s: &State, needle: &str) -> Vec<Row> {
    s.items
        .iter()
        .filter(|i| needle.is_empty() || i.name.to_lowercase().contains(needle))
        .map(|i| Row {
            path: i.path.to_string_lossy().into_owned(),
            // The name of a drive is made here, with marks of its own.
            name: if i.kind == Kind::Drive { i.name.clone() } else { flixrar_core::visible_name(&i.name).into_owned() },
            kind: i.kind,
            size: i.size,
            packed: None,
            free: i.free,
            date: i.date.clone(),
        })
        .collect()
}

/// What the folder shown holds, or every match of the search.
fn of_archive(s: &State, needle: &str) -> Vec<Row> {
    let Some(listing) = &s.listing else { return Vec::new() };
    let mut all: BTreeMap<String, Row> = BTreeMap::new();
    for e in &listing.entries {
        let path = e.path.trim_end_matches('/');
        let date = || e.modified.as_deref().map(|d| d.chars().take(16).collect::<String>().replace('T', " ")).unwrap_or_default();
        let (path, name, dir, own) = if !needle.is_empty() {
            if !e.name.to_lowercase().contains(needle) {
                continue;
            }
            (path.to_owned(), e.name.as_str(), e.is_dir, true)
        } else {
            let rest = match s.dir.as_str() {
                "" => path,
                dir => match path.strip_prefix(dir).and_then(|r| r.strip_prefix('/')) {
                    Some(rest) => rest,
                    None => continue,
                },
            };
            if rest.is_empty() {
                continue;
            }
            // A folder is shown also when the archive names only what is in it.
            let (name, deeper) = match rest.split_once('/') {
                Some((first, _)) => (first, true),
                None => (rest, false),
            };
            let full = if s.dir.is_empty() { name.to_owned() } else { format!("{}/{name}", s.dir) };
            (full, name, deeper || e.is_dir, !deeper)
        };
        let row = all.entry(path).or_insert_with_key(|path| Row {
            path: path.clone(),
            // Marks that turn letters round could make "gpj.exe" look like a picture.
            name: flixrar_core::visible_name(name).into_owned(),
            kind: if browse::is_archive(std::path::Path::new(name)) { Kind::Archive } else { Kind::File },
            size: 0,
            packed: None,
            free: 0,
            date: String::new(),
        });
        if dir {
            row.kind = Kind::Folder;
        }
        if own {
            row.date = date();
            if !row.dir() {
                row.size = e.size;
                row.packed = e.compressed_size;
            }
        }
    }
    all.into_values().collect()
}
