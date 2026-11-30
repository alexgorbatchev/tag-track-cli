use audio_metadata::cache::Cache;
use std::{
    io,
    path::{Path, PathBuf},
};

/// The cache one run uses. A refreshing run reads only what it stored itself and
/// replaces the shared entries when it ends.
pub struct RunCache {
    root: PathBuf,
    enabled: bool,
    staging: Option<tempfile::TempDir>,
}
impl RunCache {
    pub fn open(root: PathBuf, refresh: bool, disabled: bool) -> Self {
        let mut enabled = !disabled && std::fs::create_dir_all(&root).is_ok();
        let staging = (enabled && refresh)
            .then(|| {
                tempfile::Builder::new()
                    .prefix(".refresh-")
                    .tempdir_in(&root)
                    .ok()
            })
            .flatten();
        // Without staging, a refresh may still not read existing entries.
        enabled &= !refresh || staging.is_some();
        Self {
            root,
            enabled,
            staging,
        }
    }
    pub fn cache(&self) -> Cache {
        let root = self.staging.as_ref().map_or(&*self.root, |v| v.path());
        Cache::new(root.to_owned(), self.enabled)
    }
    pub fn publish(self) -> io::Result<()> {
        match &self.staging {
            Some(staging) => replace(staging.path(), &self.root),
            None => Ok(()),
        }
    }
}

/// Moves every file below `from` to the same place below `to`.
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&target)?;
            replace(&entry.path(), &target)?;
        } else {
            std::fs::rename(entry.path(), target)?;
        }
    }
    Ok(())
}
