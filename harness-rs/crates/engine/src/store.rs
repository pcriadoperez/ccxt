use crate::types::now;
use anyhow::{Result, bail};
use serde::{Serialize, de::DeserializeOwned};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{fs, io};

/// Everything the app remembers is a plain file in one folder, so a person or an agent can read and edit it.
pub struct Store {
    pub dir: PathBuf,
}

fn private(o: &mut fs::OpenOptions) -> &mut fs::OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(o, 0o600);
    o
}

impl Store {
    pub fn new(dir: &Path) -> Result<Self> {
        for sub in ["", "chats", "panels", "strategies", "playbooks"] {
            fs::create_dir_all(dir.join(sub))?;
        }
        Ok(Store { dir: dir.to_path_buf() })
    }

    pub fn file(&self, name: &str) -> Result<PathBuf> {
        if Path::new(name).components().any(|c| !matches!(c, Component::Normal(_))) {
            bail!("path outside the data folder");
        }
        Ok(self.dir.join(name))
    }

    pub fn read_text(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.file(name).ok()?).ok()
    }

    pub fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let text = self.read_text(name)?;
        match serde_json::from_str(&text) {
            Ok(v) => Some(v),
            Err(_) => {
                // Keep the damaged file for the user instead of silently overwriting it.
                let from = self.file(name).ok()?;
                let _ = fs::rename(&from, format!("{}.damaged-{}", from.display(), now()));
                None
            }
        }
    }

    /// Write to a temporary file, then rename, so a crash never leaves half a file.
    pub fn write_text(&self, name: &str, text: &str) -> Result<()> {
        let target = self.file(name)?;
        let temp = PathBuf::from(format!("{}.{}.tmp", target.display(), uid("t")));
        private(fs::OpenOptions::new().write(true).create(true).truncate(true)).open(&temp)?.write_all(text.as_bytes())?;
        Ok(fs::rename(temp, target)?)
    }

    pub fn write<T: Serialize>(&self, name: &str, value: &T) {
        if let Err(e) = serde_json::to_string(value).map_err(anyhow::Error::from).and_then(|t| self.write_text(name, &t)) {
            eprintln!("could not write {name}: {e}");
        }
    }

    /// Fails loudly: an order must not be sent if its journal line could not be written.
    pub fn append<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        let line = serde_json::to_string(value)? + "\n";
        Ok(private(fs::OpenOptions::new().append(true).create(true)).open(self.file(name)?)?.write_all(line.as_bytes())?)
    }

    pub fn read_lines<T: DeserializeOwned>(&self, name: &str, last: usize) -> Vec<T> {
        let text = self.read_text(name).unwrap_or_default();
        let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
        lines[lines.len().saturating_sub(last)..].iter().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    pub fn list(&self, dir: &str) -> Vec<String> {
        let read = || -> io::Result<Vec<String>> { Ok(fs::read_dir(self.dir.join(dir))?.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect()) };
        let mut names = read().unwrap_or_default();
        names.sort();
        names
    }

    pub fn remove(&self, name: &str) {
        if let Ok(f) = self.file(name) {
            let _ = fs::remove_file(f);
        }
    }
}

pub fn uid(prefix: &str) -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{prefix}_{:x}{:03x}{:04x}", now(), N.fetch_add(1, Ordering::Relaxed) & 0xfff, rand::random::<u16>())
}
