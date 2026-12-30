//! Whether what is shown was changed or removed by another program, or by another window of this
//! one. It is looked at a few times a second and not held open: a folder that is held cannot be
//! renamed or removed.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// When it was last written and how long it is; nothing when it is not there.
pub type Stamp = Option<(SystemTime, u64)>;

pub fn stamp(path: &Path) -> Stamp {
    let meta = path.metadata().ok()?;
    Some((meta.modified().ok()?, if meta.is_dir() { 0 } else { meta.len() }))
}

#[derive(Default)]
struct Watched {
    path: Option<PathBuf>,
    told: Option<Stamp>,
}

#[derive(Clone, Default)]
pub struct Watch(Arc<Mutex<Watched>>);

impl Watch {
    /// Tells what the path is like once it is set, and each time that is something else and has
    /// stayed so for a moment.
    pub fn start(&self, tell: impl Fn(PathBuf, Stamp) + Send + 'static) {
        let all = self.0.clone();
        std::thread::spawn(move || {
            let mut before = None;
            loop {
                std::thread::sleep(Duration::from_millis(350));
                if flixui::host::small() {
                    continue;
                }
                let Some(path) = all.lock().unwrap_or_else(|e| e.into_inner()).path.clone() else { continue };
                let now = Some((path.clone(), stamp(&path)));
                let settled = before == now;
                before = now.clone();
                let Some((path, stamp)) = now.filter(|_| settled) else { continue };
                {
                    let mut w = all.lock().unwrap_or_else(|e| e.into_inner());
                    if w.path.as_ref() != Some(&path) || w.told == Some(stamp) {
                        continue;
                    }
                    w.told = Some(stamp);
                }
                tell(path, stamp);
            }
        });
    }

    pub fn set(&self, path: Option<&Path>) {
        let mut w = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if w.path.as_deref() != path {
            *w = Watched { path: path.map(Path::to_path_buf), told: None };
        }
    }

    /// It could not be seen to now: it is told again.
    pub fn again(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).told = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_and_the_end_are_told() {
        let file = std::env::temp_dir().join(format!("flixrar-watch-{}", std::process::id()));
        std::fs::write(&file, "one").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let watch = Watch::default();
        watch.start(move |_, s| {
            let _ = tx.send(s.map(|s| s.1));
        });
        watch.set(Some(&file));
        let next = || rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(next(), Some(3));
        std::fs::write(&file, "longer").unwrap();
        assert_eq!(next(), Some(6));
        watch.again();
        assert_eq!(next(), Some(6));
        std::fs::remove_file(&file).unwrap();
        assert_eq!(next(), None);
    }
}
