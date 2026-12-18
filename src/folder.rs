//! Tidy Folder reads directory entries off the main thread. No file contents are read.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

pub type Snapshot = Arc<std::io::Result<Vec<Entry>>>;

#[derive(Default)]
pub struct Cache {
    // One in-flight read per folder, even if the pointer leaves and returns.
    pending: std::collections::HashSet<PathBuf>,
    recent: std::collections::VecDeque<(PathBuf, Snapshot)>,
}

impl Cache {
    pub fn begin(&mut self, path: &Path) -> bool {
        // Keep successful rows warm, but never replay an old denial on a new hover.
        self.recent
            .retain(|(p, result)| p != path || result.is_ok());
        self.pending.insert(path.to_owned())
    }

    pub fn get(&self, path: &Path) -> Option<Snapshot> {
        self.recent
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, s)| s.clone())
    }

    pub fn finish(&mut self, path: PathBuf, entries: Snapshot) {
        self.pending.remove(&path);
        self.recent.retain(|(p, _)| p != &path);
        self.recent.push_front((path, entries));
        self.recent.truncate(4);
    }
}

#[derive(PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    pub directory: bool,
    name: String,
    hidden: bool,
}

#[derive(Default)]
pub struct Folder {
    pub path: PathBuf,
    pub entries: Option<Snapshot>,
    pub by_name: bool,
    pub reverse: bool,
    pub hidden: bool,
}

impl Folder {
    pub fn needs_access(&self) -> bool {
        matches!(self.entries.as_deref(), Some(Err(e)) if e.kind() == std::io::ErrorKind::PermissionDenied)
    }

    pub fn visible(&self) -> Vec<&Entry> {
        let Some(Ok(entries)) = self.entries.as_deref() else {
            return vec![];
        };
        let mut rows: Vec<_> = entries
            .iter()
            .filter(|e| self.hidden || !e.hidden)
            .collect();
        if self.by_name {
            rows.sort_unstable_by(|a, b| a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path)));
        }
        if self.reverse {
            rows.reverse();
        }
        rows
    }
}

pub fn read(path: &Path) -> std::io::Result<Vec<Entry>> {
    use std::os::darwin::fs::MetadataExt;
    let mut entries = std::fs::read_dir(path)?
        .map(|item| {
            let item = item?;
            let name = item.file_name().to_string_lossy().to_lowercase();
            let meta = item.metadata().ok();
            Ok(Entry {
                path: item.path(),
                modified: meta.as_ref().and_then(|m| m.modified().ok()),
                directory: meta.as_ref().is_some_and(|m| m.is_dir()),
                hidden: name.starts_with('.') || meta.is_some_and(|m| m.st_flags() & 0x8000 != 0),
                name,
            })
        })
        .collect::<std::io::Result<Vec<_>>>()?;
    // Do the default sort on the worker before publishing a snapshot.
    entries.sort_unstable_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_rows_survive_a_refresh_and_duplicate_reads_are_coalesced() {
        let mut cache = Cache::default();
        let path = Path::new("sample");
        assert!(cache.begin(path));
        assert!(!cache.begin(path));
        assert!(cache.get(path).is_none());
        let rows = Arc::new(Ok(Vec::new()));
        cache.finish(path.into(), rows.clone());
        assert!(cache.begin(path));
        assert!(Arc::ptr_eq(&rows, &cache.get(path).unwrap()));
        cache.finish(
            path.into(),
            Arc::new(Err(std::io::ErrorKind::PermissionDenied.into())),
        );
        let denied = Folder {
            entries: cache.get(path),
            ..Default::default()
        };
        assert!(denied.needs_access());
        assert!(cache.begin(path));
        assert!(cache.get(path).is_none());
        cache.finish(path.into(), rows.clone());
        assert!(cache.get(path).unwrap().is_ok());
        for i in 0..4 {
            cache.finish(i.to_string().into(), rows.clone());
        }
        assert!(cache.get(path).is_none());
    }

    #[test]
    fn missing_folder_does_not_prompt_for_access() {
        let folder = Folder {
            entries: Some(Arc::new(Err(std::io::ErrorKind::NotFound.into()))),
            ..Default::default()
        };
        assert!(!folder.needs_access());
    }

    #[test]
    fn sort_and_filter() {
        let mut folder = Folder {
            path: ".".into(),
            entries: Some(Arc::new(read(Path::new(".")))),
            ..Default::default()
        };
        assert!(
            folder
                .visible()
                .windows(2)
                .all(|w| w[0].modified >= w[1].modified)
        );
        folder.reverse = true;
        assert!(
            folder
                .visible()
                .windows(2)
                .all(|w| w[0].modified <= w[1].modified)
        );
        folder.by_name = true;
        folder.reverse = false;
        let rows = folder.visible();
        assert!(rows.iter().any(|e| e.name == "cargo.toml"));
        assert!(rows.iter().all(|e| !e.hidden));
        assert!(rows.windows(2).all(|w| w[0].name <= w[1].name));
        folder.hidden = true;
        folder.reverse = true;
        let rows = folder.visible();
        assert!(rows.iter().any(|e| e.name == ".gitignore"));
        assert!(rows.windows(2).all(|w| w[0].name >= w[1].name));
    }
}
