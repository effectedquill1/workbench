//! Checked, per-file atomic publication. Nothing below traverses the vault.
use super::Result;
use gtk::glib;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const IO: &str = "Could not read or publish a file. Check permissions and free space.";
pub const CONFLICT: &str =
    "A generated file or setting changed. Nothing was overwritten. Review it and preview again.";
const LINK: &str = "Use an absolute, local path without symlinks or parent traversal.";

pub fn digest(bytes: &[u8]) -> String {
    glib::compute_checksum_for_data(glib::ChecksumType::Sha256, bytes)
        .unwrap()
        .into()
}

pub fn directories(dir: &Path, create: bool) -> Result<()> {
    if !dir.is_absolute() {
        return Err(LINK);
    }
    let mut path = PathBuf::new();
    for c in dir.components() {
        if !matches!(c, Component::Normal(_) | Component::RootDir) {
            return Err(LINK);
        }
        path.push(c);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if create {
                    fs::DirBuilder::new()
                        .mode(0o700)
                        .create(&path)
                        .map_err(|_| IO)?;
                }
            }
            _ => return Err(LINK),
        }
    }
    Ok(())
}

pub fn read(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    directories(path.parent().ok_or(LINK)?, false)?;
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Ok(m) if m.is_file() && m.len() <= limit => (),
        _ => {
            return Err(
                "Unexpected link, file type or file size. Check the generated folder and settings.",
            );
        }
    }
    let mut bytes = Vec::new();
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| IO)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| IO)?;
    if bytes.len() as u64 > limit {
        return Err(IO);
    }
    Ok(Some(bytes))
}

pub fn fingerprint(path: &Path) -> Result<Option<String>> {
    Ok(read(path, 64 * 1024 * 1024)?.map(|v| digest(&v)))
}

pub struct Change {
    pub path: PathBuf,
    pub before: Option<String>,
    pub bytes: Vec<u8>,
}

impl Change {
    pub fn check(&self) -> Result<()> {
        if fingerprint(&self.path)? != self.before {
            return Err(CONFLICT);
        }
        Ok(())
    }
}

struct Staged<'a> {
    change: &'a Change,
    temp: PathBuf,
    backup: Option<PathBuf>,
}

fn adjacent(path: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    path.with_file_name(format!(
        ".workbench-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

impl<'a> Staged<'a> {
    fn prepare(change: &'a Change) -> Result<Self> {
        directories(change.path.parent().ok_or(IO)?, true)?;
        let temp = adjacent(&change.path);
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)
            .map_err(|_| IO)?;
        let staged = Self {
            change,
            temp,
            backup: None,
        };
        output
            .write_all(&change.bytes)
            .and_then(|_| output.sync_all())
            .map_err(|_| IO)?;
        Ok(staged)
    }

    fn install(&mut self) -> Result<()> {
        self.change.check()?;
        let path = &self.change.path;
        if self.change.before.is_some() {
            let backup = adjacent(path);
            fs::hard_link(path, &backup).map_err(|_| IO)?;
            self.backup = Some(backup);
            self.change.check()?;
            fs::rename(&self.temp, path).map_err(|_| IO)
        } else {
            // No-clobber even if another program just created the file.
            fs::hard_link(&self.temp, path).map_err(|_| CONFLICT)
        }
    }

    fn rollback(&mut self) -> bool {
        let path = &self.change.path;
        let backup = self.backup.take();
        if fingerprint(path) != Ok(Some(digest(&self.change.bytes))) {
            return false;
        }
        match backup {
            Some(old) => fs::rename(old, path).is_ok(),
            None => fs::remove_file(path).is_ok(),
        }
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.temp);
        if let Some(old) = self.backup.take() {
            let _ = fs::remove_file(old);
        }
    }
}

struct VaultLock(File);

impl VaultLock {
    fn acquire(vault: &Path) -> Result<Self> {
        directories(vault, false)?;
        let file = File::open(vault).map_err(|_| IO)?;
        file.try_lock()
            .map_err(|_| "This vault is busy. Retry later.")?;
        Ok(Self(file))
    }
}

impl Drop for VaultLock {
    fn drop(&mut self) {
        // A child between fork and exec can still hold a duplicate of this
        // descriptor. Closing our copy alone would leave the vault locked.
        let _ = self.0.unlock();
    }
}

pub fn publish(vault: &Path, changes: &[Change]) -> Result<()> {
    let _lock = VaultLock::acquire(vault)?;
    for change in changes {
        change.check()?;
    }
    let mut staged = changes
        .iter()
        .filter(|c| c.before.as_ref() != Some(&digest(&c.bytes)))
        .map(Staged::prepare)
        .collect::<Result<Vec<_>>>()?;
    for i in 0..staged.len() {
        if let Err(error) = staged[i].install() {
            let mut restored = true;
            for done in staged[..i].iter_mut().rev() {
                restored &= done.rollback();
            }
            return Err(if restored {
                error
            } else {
                "Publication was interrupted. Check the generated folder and any hidden backup files."
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releasing_the_vault_lock_does_not_wait_for_duplicate_descriptors() {
        let dir = std::env::temp_dir().join(format!("wb-vault-lock-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let guard = VaultLock::acquire(&dir).unwrap();
        let duplicate = guard.0.try_clone().unwrap();
        assert_eq!(publish(&dir, &[]), Err("This vault is busy. Retry later."));
        drop(guard);

        let stale = Change {
            path: dir.join("missing.md"),
            before: Some(digest(b"original")),
            bytes: b"new".to_vec(),
        };
        let result = publish(&dir, &[stale]);
        drop(duplicate);
        fs::remove_dir(&dir).unwrap();
        assert_eq!(result, Err(CONFLICT));
    }
}
