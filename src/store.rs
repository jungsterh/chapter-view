//! JSON file storage.
//! - One file holds all data (default: `~/.chapter-view/data.json`).
//! - Writes are atomic (write to a temp file, then rename).
//! - Before each access the store checks the file mtime and reloads if another
//!   process (for example a second host on the same machine) changed it.
//! - A change runs on a copy of the data and is only kept (and saved) if it succeeds.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use anyhow::{Context, Result};

use crate::model::Database;

pub fn default_data_file() -> PathBuf {
    if let Ok(p) = std::env::var("CHAPTER_VIEW_DATA") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".chapter-view").join("data.json")
}

struct Inner {
    db: Database,
    mtime: Option<SystemTime>,
    /// Size of the file as last read or written.
    bytes: usize,
}

pub struct Store {
    file: Option<PathBuf>,
    inner: Mutex<Inner>,
    /// Largest allowed file size. A change that makes a file over this size
    /// bigger is refused; a change that makes it smaller is always allowed.
    max_bytes: Option<usize>,
}

impl Store {
    /// In-memory store (tests).
    pub fn memory() -> Self {
        Self { file: None, inner: Mutex::new(Inner { db: Database::default(), mtime: None, bytes: 0 }), max_bytes: None }
    }

    pub fn open(file: impl AsRef<Path>) -> Result<Self> {
        Self::open_limited(file, None)
    }

    /// Open a data file with a size limit (for accounts made by sign-up).
    pub fn open_limited(file: impl AsRef<Path>, max_bytes: Option<usize>) -> Result<Self> {
        let file = file.as_ref().to_path_buf();
        if let Some(dir) = file.parent() {
            if !dir.as_os_str().is_empty() {
                fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
            }
        }
        let store = Self { file: Some(file), inner: Mutex::new(Inner { db: Database::default(), mtime: None, bytes: 0 }), max_bytes };
        {
            let mut inner = store.inner.lock().unwrap();
            store.reload_if_changed(&mut inner);
        }
        Ok(store)
    }

    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    fn reload_if_changed(&self, inner: &mut Inner) {
        let Some(file) = &self.file else { return };
        let Ok(meta) = fs::metadata(file) else { return }; // No file yet.
        let mtime = meta.modified().ok();
        if mtime.is_some() && mtime == inner.mtime {
            return;
        }
        inner.bytes = usize::try_from(meta.len()).unwrap_or(usize::MAX);
        match fs::read_to_string(file).map_err(anyhow::Error::from).and_then(|t| Ok(serde_json::from_str::<Database>(&t)?)) {
            Ok(db) => inner.db = db,
            Err(e) => {
                // Keep a copy of the bad file so no data is lost, then start empty.
                let ts = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
                let backup = file.with_extension(format!("json.corrupt-{ts}"));
                let _ = fs::copy(file, &backup);
                eprintln!("[chapter-view] Data file could not be read ({e}). Copy saved at {}", backup.display());
                inner.db = Database::default();
            }
        }
        inner.mtime = mtime;
    }

    /// Read-only access to fresh data.
    pub fn read<R>(&self, f: impl FnOnce(&Database) -> R) -> R {
        let mut inner = self.inner.lock().unwrap();
        self.reload_if_changed(&mut inner);
        f(&inner.db)
    }

    /// Change data and save it. If `f` returns an error, nothing changes.
    pub fn mutate<R, E: From<anyhow::Error>>(&self, f: impl FnOnce(&mut Database) -> Result<R, E>) -> Result<R, E> {
        let mut inner = self.inner.lock().unwrap();
        self.reload_if_changed(&mut inner);
        let mut draft = inner.db.clone();
        let out = f(&mut draft)?;
        if let Some(file) = &self.file {
            let tmp = file.with_extension(format!("json.{}.tmp", std::process::id()));
            let json = serde_json::to_vec_pretty(&draft).map_err(anyhow::Error::from)?;
            if let Some(max) = self.max_bytes {
                if json.len() > max && json.len() > inner.bytes {
                    return Err(anyhow::anyhow!(
                        "Your data is at the size limit of {} MB. Delete old micro app versions or plans, then try again.",
                        max / 1_000_000
                    )
                    .into());
                }
            }
            fs::write(&tmp, &json).with_context(|| format!("cannot write {}", tmp.display()))?;
            fs::rename(&tmp, file).with_context(|| format!("cannot replace {}", file.display()))?;
            inner.mtime = fs::metadata(file).and_then(|m| m.modified()).ok();
            inner.bytes = json.len();
        }
        inner.db = draft;
        Ok(out)
    }
}
