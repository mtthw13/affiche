//! Tidy Folder reads directory entries off the main thread. No file contents are read.
use std::path::{Path, PathBuf};
use std::time::SystemTime;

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
    pub entries: Option<std::io::Result<Vec<Entry>>>,
    pub by_name: bool,
    pub reverse: bool,
    pub hidden: bool,
}

impl Folder {
    pub fn visible(&self) -> Vec<&Entry> {
        let Some(Ok(entries)) = &self.entries else {
            return vec![];
        };
        let mut rows: Vec<_> = entries.iter().filter(|e| self.hidden || !e.hidden).collect();
        rows.sort_by(|a, b| {
            let names = a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path));
            let order = if self.by_name {
                names
            } else {
                b.modified.cmp(&a.modified).then(names)
            };
            if self.reverse { order.reverse() } else { order }
        });
        rows
    }
}

pub fn read(path: &Path) -> std::io::Result<Vec<Entry>> {
    use std::os::darwin::fs::MetadataExt;
    std::fs::read_dir(path)?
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
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sort_and_filter() {
        let mut folder = Folder {
            path: ".".into(),
            entries: Some(read(Path::new("."))),
            by_name: true,
            ..Default::default()
        };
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
