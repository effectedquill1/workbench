//! Saves personal notes into an Obsidian vault.
//!
//! A save refuses symlinks, imported Redmine pages and stale contents.
//! Pin the note's folder by descriptor while walking down from `/`. The new text is staged in a private file beside the note and
//! synced. Just before it takes the note's name, the path, the file and its bytes are
//! checked again. On filesystems with atomic exchange, verify the displaced
//! version too and attempt to restore it if it changed during the swap.

use std::{
    ffi::{CStr, CString, OsStr},
    fs::{File, Metadata, Permissions},
    io::{self, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        raw::{c_int, c_uint},
        unix::{
            ffi::OsStrExt,
            fs::{FileExt, MetadataExt, PermissionsExt},
        },
    },
    path::{Component, Path},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// Larger texts are refused, matching what the note pane loads.
const LIMIT: usize = super::LIMIT as usize;

/// A failed final sync or a second writer during rollback can leave the disk
/// contents uncertain. Keep the editor draft on every failure.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The note changed, appeared or disappeared since it was loaded.
    Conflict,
    /// Not something Workbench writes: a path that is not plain and absolute, a link
    /// anywhere in it, a hard link, a folder or special file, a read-only file or one
    /// owned by someone else, an imported Redmine page, a file that is not Markdown,
    /// or text holding NUL.
    Unsafe,
    /// The text, or the expected text, is over 1 MiB.
    TooLarge,
    /// The system refused or failed. After the final folder sync fails, the note
    /// already holds the new text, but it may not survive a crash.
    Io,
}

/// Write `text` to the note at `path`, a plain absolute path to a Markdown file.
///
/// With `Some(expected)`, replace a regular file with matching content and keep
/// its permission bits. With `None`, create a new file exclusively. Only issue
/// notes and their first recovery copies can create missing Notes/Redmine
/// folders. Both strings include any byte order mark.
pub fn save(path: &Path, expected: Option<&str>, text: &str) -> Result<(), Error> {
    let target = Target::parse(path)?;
    let text = text.as_bytes();
    let expected = expected.map(str::as_bytes);
    if text.len() > LIMIT || expected.is_some_and(|e| e.len() > LIMIT) {
        return Err(Error::TooLarge);
    }
    if text.contains(&0) || expected.is_some_and(|e| e.contains(&0)) {
        return Err(Error::Unsafe);
    }
    let mut folder = Folder::open(&target, expected.is_none())?;
    match expected {
        Some(expected) => replace(&folder, expected, text)?,
        None => create(&folder, text)?,
    }
    folder.kept = true;
    Ok(())
}

struct Target {
    folders: Vec<CString>,
    name: CString,
    /// The path ends in `Notes/Redmine/<issue>.md`, so a new note may create those folders.
    issue_note: bool,
}

impl Target {
    fn parse(path: &Path) -> Result<Self, Error> {
        let mut parts = path.components();
        if parts.next() != Some(Component::RootDir) {
            return Err(Error::Unsafe);
        }
        let names = parts
            .map(|part| match part {
                Component::Normal(name) => Ok(name),
                _ => Err(Error::Unsafe),
            })
            .collect::<Result<Vec<_>, _>>()?;
        // Plain means exactly `/a/b/c.md`: no `//`, `/./` or trailing slash for
        // `components` to hide.
        let plain = names.iter().fold(Vec::new(), |mut bytes, name| {
            bytes.push(b'/');
            bytes.extend_from_slice(name.as_bytes());
            bytes
        });
        let Some((name, folders)) = names.split_last() else {
            return Err(Error::Unsafe);
        };
        if plain != path.as_os_str().as_bytes()
            || super::paths::protected(path)
            || !super::is_markdown(path)
        {
            return Err(Error::Unsafe);
        }
        let issue_note =
            folders.ends_with(&[OsStr::new("Notes"), OsStr::new("Redmine")]) && issue(name);
        let c_name = |name: &&OsStr| CString::new(name.as_bytes()).map_err(|_| Error::Unsafe);
        Ok(Self {
            folders: folders.iter().map(c_name).collect::<Result<_, _>>()?,
            name: c_name(name)?,
            issue_note,
        })
    }
}

/// The first save may create either the issue note or its first copy.
fn issue(name: &OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_suffix(".md"))
        .is_some_and(|stem| {
            let stem = stem.strip_suffix(" (copy)").unwrap_or(stem);
            stem.parse::<u64>()
                .is_ok_and(|n| n > 0 && n.to_string() == stem)
        })
}

/// The note's folder, pinned by descriptor, and the folders this save created.
struct Folder<'a> {
    target: &'a Target,
    /// Handles from `/` down to the note's folder. `chain[i]` holds `target.folders[i]`.
    chain: Vec<File>,
    made: Vec<usize>,
    kept: bool,
}

impl<'a> Folder<'a> {
    fn open(target: &'a Target, create: bool) -> Result<Self, Error> {
        let first_made = target.folders.len().saturating_sub(2);
        let mut folder = Folder {
            target,
            chain: vec![root()?],
            made: Vec::new(),
            kept: false,
        };
        for (i, name) in target.folders.iter().enumerate() {
            let parent = folder.chain.last().expect("the walk starts at /");
            let entered = match enter(parent, name) {
                Err(e)
                    if e.kind() == io::ErrorKind::NotFound
                        && create
                        && target.issue_note
                        && i >= first_made =>
                {
                    match mkdir(parent, name) {
                        Ok(()) => folder.made.push(i),
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(_) => return Err(Error::Io),
                    }
                    sync_dir(parent).map_err(|_| Error::Io)?;
                    enter(parent, name)
                }
                entered => entered,
            };
            // A loaded note cannot lose its folder without a conflict.
            let missing = if create { Error::Io } else { Error::Conflict };
            folder
                .chain
                .push(entered.map_err(|e| walk_error(&e, missing))?);
        }
        Ok(folder)
    }

    fn dir(&self) -> &File {
        self.chain.last().expect("the walk starts at /")
    }

    /// The path must still lead to the pinned folder: no link swapped in, nothing moved.
    fn still_there(&self) -> Result<(), Error> {
        let mut here = root()?;
        for name in &self.target.folders {
            here = enter(&here, name).map_err(|e| walk_error(&e, Error::Conflict))?;
        }
        let (now, pinned) = (here.metadata(), self.dir().metadata());
        match (now, pinned) {
            (Ok(now), Ok(pinned)) if same(&now, &pinned) => Ok(()),
            (Ok(_), Ok(_)) => Err(Error::Conflict),
            _ => Err(Error::Io),
        }
    }
}

impl Drop for Folder<'_> {
    /// Remove the folders this save made unless it succeeded. Only empty folders that
    /// are still the ones made are removed.
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        for &i in self.made.iter().rev() {
            let (parent, name) = (&self.chain[i], &self.target.folders[i]);
            let ours = self.chain.get(i + 1).and_then(|f| f.metadata().ok());
            if look(parent, name)
                .ok()
                .zip(ours)
                .is_some_and(|(there, ours)| same(&there, &ours))
            {
                unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) };
            }
        }
    }
}

fn replace(folder: &Folder, expected: &[u8], text: &[u8]) -> Result<(), Error> {
    let (dir, name) = (folder.dir(), &folder.target.name);
    let seen = look(dir, name).map_err(|e| walk_error(&e, Error::Conflict))?;
    plain_file(&seen)?;
    let flags = libc::O_RDWR | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY;
    let file = open_at(dir, name, flags, 0).map_err(|e| walk_error(&e, Error::Conflict))?;
    // Serialize concurrent Workbench editors that opened this inode.
    file.try_lock().map_err(|_| Error::Io)?;
    let opened = file.metadata().map_err(|_| Error::Io)?;
    if !same(&seen, &opened) || !holds(&file, expected)? {
        return Err(Error::Conflict);
    }
    if expected == text {
        return Ok(());
    }
    let staged = Staged::write(dir, text, opened.mode() & 0o777, Some(opened.gid()))?;
    pause(Step::Staged);
    folder.still_there()?;
    let now = look(dir, name).map_err(|e| walk_error(&e, Error::Conflict))?;
    plain_file(&now)?;
    if !same(&now, &opened)
        || now.mode() != opened.mode()
        || now.gid() != opened.gid()
        || !holds(&file, expected)?
    {
        return Err(Error::Conflict);
    }
    pause(Step::Checked);
    staged.swap_in(name, &file, &opened, expected)?;
    sync_dir(dir).map_err(|_| Error::Io)
}

fn create(folder: &Folder, text: &[u8]) -> Result<(), Error> {
    let (dir, name) = (folder.dir(), &folder.target.name);
    absent(dir, name)?;
    let staged = Staged::write(dir, text, 0o600, None)?;
    pause(Step::Staged);
    folder.still_there()?;
    absent(dir, name)?;
    pause(Step::Checked);
    staged.claim(name)?;
    sync_dir(dir).map_err(|_| Error::Io)
}

/// New text in a private file beside the note, removed on drop unless it took the
/// note's name.
struct Staged<'a> {
    dir: &'a File,
    name: CString,
    file: File,
    live: bool,
}

impl<'a> Staged<'a> {
    fn write(dir: &'a File, text: &[u8], mode: u32, group: Option<u32>) -> Result<Self, Error> {
        let mut staged = Self::create(dir)?;
        staged.file.write_all(text).map_err(|_| Error::Io)?;
        let made = staged.file.metadata().map_err(|_| Error::Io)?;
        if let Some(group) = group
            && group != made.gid()
        {
            // Keep who may read the note. If its group cannot be kept, do not replace it.
            std::os::unix::fs::fchown(&staged.file, None, Some(group))
                .map_err(|_| Error::Unsafe)?;
        }
        staged
            .file
            .set_permissions(Permissions::from_mode(mode))
            .map_err(|_| Error::Io)?;
        staged.file.sync_all().map_err(|_| Error::Io)?;
        Ok(staged)
    }

    /// Only this user can open the file while it is written. The name is hidden and
    /// does not end in `.md`, so Obsidian ignores it.
    fn create(dir: &'a File) -> Result<Self, Error> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW;
        for _ in 0..16 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos());
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!(".wb-save-{}-{count}-{nanos:x}.tmp", std::process::id());
            let name = CString::new(name).expect("the name has no NUL");
            match open_at(dir, &name, flags, 0o600) {
                Ok(file) => {
                    return Ok(Self {
                        dir,
                        name,
                        file,
                        live: true,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(_) => return Err(Error::Io),
            }
        }
        Err(Error::Io)
    }

    fn verify_name(&self) -> Result<(), Error> {
        let there = look(self.dir, &self.name).map_err(|_| Error::Conflict)?;
        let ours = self.file.metadata().map_err(|_| Error::Io)?;
        if there.nlink() != 1 || !same(&there, &ours) {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    /// Swap the staged text in for the checked note. The file that comes out must be
    /// the one checked, still holding `expected`; anything else is swapped straight back.
    fn swap_in(
        mut self,
        name: &CStr,
        old: &File,
        checked: &Metadata,
        expected: &[u8],
    ) -> Result<(), Error> {
        self.verify_name()?;
        match rename2(self.dir, &self.name, name, libc::RENAME_EXCHANGE) {
            Ok(()) => {}
            // Without an atomic swap the check just made was the last one.
            Err(e) if unsupported(&e) => {
                rename(self.dir, &self.name, name).map_err(|_| Error::Io)?;
                self.live = false;
                return Ok(());
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Error::Conflict),
            Err(_) => return Err(Error::Io),
        }
        let out = look(self.dir, &self.name);
        // A read that fails proves nothing, so it swaps back too.
        let verdict = match out {
            Ok(out) if same(&out, checked) => holds(old, expected),
            _ => Ok(false),
        };
        if verdict == Ok(true) {
            // The old note now has the staging name.
            self.live = false;
            unsafe { libc::unlinkat(self.dir.as_raw_fd(), self.name.as_ptr(), 0) };
            return Ok(());
        }
        // Never swap a later writer's file back into our hidden staging path.
        if !look(self.dir, name)
            .ok()
            .zip(self.file.metadata().ok())
            .is_some_and(|(there, ours)| same(&there, &ours))
            || rename2(self.dir, &self.name, name, libc::RENAME_EXCHANGE).is_err()
        {
            // The other text stays under the staging name rather than being removed.
            self.live = false;
        }
        Err(verdict.err().unwrap_or(Error::Conflict))
    }

    /// Give the staged file the note's name only if nothing has that name.
    fn claim(mut self, name: &CStr) -> Result<(), Error> {
        let taken = |e: io::Error| match e.kind() {
            io::ErrorKind::AlreadyExists => Error::Conflict,
            _ => Error::Io,
        };
        self.verify_name()?;
        match rename2(self.dir, &self.name, name, libc::RENAME_NOREPLACE) {
            Ok(()) => {
                self.live = false;
                Ok(())
            }
            // A hard link refuses to replace too. Dropping removes the staging name,
            // leaving the note with one link.
            Err(e) if unsupported(&e) => link(self.dir, &self.name, name).map_err(taken),
            Err(e) => Err(taken(e)),
        }
    }
}

impl Drop for Staged<'_> {
    /// Remove the staging name, but only while it still names the staged file.
    fn drop(&mut self) {
        if self.live
            && let (Ok(there), Ok(ours)) = (look(self.dir, &self.name), self.file.metadata())
            && same(&there, &ours)
        {
            unsafe { libc::unlinkat(self.dir.as_raw_fd(), self.name.as_ptr(), 0) };
        }
    }
}

/// Only a regular file with one name, owned by this user and writable by them, with
/// no setuid, setgid or sticky bit, is replaced. A rename would otherwise split a hard
/// link, change the owner, ignore a read-only mark or carry a special bit over new text.
fn plain_file(meta: &Metadata) -> Result<(), Error> {
    let owner = unsafe { libc::geteuid() };
    let mode = meta.mode();
    if meta.is_file()
        && meta.nlink() == 1
        && meta.uid() == owner
        && mode & 0o200 != 0
        && mode & 0o7000 == 0
    {
        Ok(())
    } else {
        Err(Error::Unsafe)
    }
}

fn absent(dir: &File, name: &CStr) -> Result<(), Error> {
    match look(dir, name) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(Error::Io),
        Ok(meta) if meta.is_file() => Err(Error::Conflict),
        Ok(_) => Err(Error::Unsafe),
    }
}

/// Whether the open file holds exactly `expected`, read from the start.
fn holds(file: &File, expected: &[u8]) -> Result<bool, Error> {
    let mut bytes = vec![0; expected.len() + 1];
    let mut got = 0;
    while got < bytes.len() {
        match file.read_at(&mut bytes[got..], got as u64) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(Error::Io),
        }
    }
    Ok(bytes[..got] == *expected)
}

fn same(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

fn walk_error(e: &io::Error, missing: Error) -> Error {
    match e.raw_os_error() {
        Some(libc::ENOENT) => missing,
        Some(libc::ELOOP | libc::ENOTDIR) => Error::Unsafe,
        _ => Error::Io,
    }
}

fn retry(mut call: impl FnMut() -> c_int) -> io::Result<c_int> {
    loop {
        let result = call();
        if result != -1 {
            return Ok(result);
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

fn open_raw(dir: c_int, name: &CStr, flags: c_int, mode: c_uint) -> io::Result<File> {
    let fd = retry(|| unsafe { libc::openat(dir, name.as_ptr(), flags | libc::O_CLOEXEC, mode) })?;
    Ok(File::from(unsafe { OwnedFd::from_raw_fd(fd) }))
}

fn open_at(dir: &File, name: &CStr, flags: c_int, mode: c_uint) -> io::Result<File> {
    open_raw(dir.as_raw_fd(), name, flags, mode)
}

fn root() -> Result<File, Error> {
    open_raw(libc::AT_FDCWD, c"/", libc::O_PATH | libc::O_DIRECTORY, 0).map_err(|_| Error::Io)
}

/// One folder down, never through a link. Searching needs no read permission.
fn enter(parent: &File, name: &CStr) -> io::Result<File> {
    let flags = libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW;
    let folder = open_at(parent, name, flags, 0)?;
    if folder.metadata()?.is_dir() {
        Ok(folder)
    } else {
        Err(io::Error::from_raw_os_error(libc::ENOTDIR))
    }
}

/// What `name` itself is, never what a link points to. An `O_PATH` handle opens no
/// FIFO or device.
fn look(dir: &File, name: &CStr) -> io::Result<Metadata> {
    open_at(dir, name, libc::O_PATH | libc::O_NOFOLLOW, 0)?.metadata()
}

fn mkdir(dir: &File, name: &CStr) -> io::Result<()> {
    retry(|| unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o700) }).map(drop)
}

/// Make the folder's entries durable. The handle may be `O_PATH`, so reopen it.
fn sync_dir(dir: &File) -> io::Result<()> {
    open_at(dir, c".", libc::O_RDONLY | libc::O_DIRECTORY, 0)?.sync_all()
}

fn rename(dir: &File, from: &CStr, to: &CStr) -> io::Result<()> {
    let fd = dir.as_raw_fd();
    retry(|| unsafe { libc::renameat(fd, from.as_ptr(), fd, to.as_ptr()) }).map(drop)
}

fn rename2(dir: &File, from: &CStr, to: &CStr, flags: c_uint) -> io::Result<()> {
    #[cfg(test)]
    if tests::PLAIN_FS.get() {
        return Err(io::Error::from_raw_os_error(libc::EINVAL));
    }
    let fd = dir.as_raw_fd();
    retry(|| unsafe { libc::renameat2(fd, from.as_ptr(), fd, to.as_ptr(), flags) }).map(drop)
}

fn link(dir: &File, from: &CStr, to: &CStr) -> io::Result<()> {
    let fd = dir.as_raw_fd();
    retry(|| unsafe { libc::linkat(fd, from.as_ptr(), fd, to.as_ptr(), 0) }).map(drop)
}

/// The filesystem or kernel lacks `renameat2` flags (NFS, many FUSE mounts).
fn unsupported(e: &io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)
    )
}

/// Points where tests change the disk under a save in progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Staged,
    Checked,
}

fn pause(step: Step) {
    #[cfg(test)]
    tests::reached(step);
    #[cfg(not(test))]
    let _ = step;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        fs,
        os::unix::fs::{DirBuilderExt, symlink},
        path::PathBuf,
    };

    type Hook = (Step, Box<dyn FnOnce()>);

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
        /// Act as a filesystem without `RENAME_EXCHANGE` or `RENAME_NOREPLACE`.
        pub(super) static PLAIN_FS: Cell<bool> = const { Cell::new(false) };
    }

    pub(super) fn reached(step: Step) {
        if let Some((_, hook)) = HOOK.with_borrow_mut(|h| h.take_if(|(at, _)| *at == step)) {
            hook();
        }
    }

    fn at(step: Step, hook: impl FnOnce() + 'static) {
        HOOK.with_borrow_mut(|h| *h = Some((step, Box::new(hook))));
    }

    fn fired() -> bool {
        HOOK.with_borrow(Option::is_none)
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let base = fs::canonicalize("/tmp").unwrap();
            let dir = base.join(format!("wb-store-{}-{tag}-{n}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
            Self(dir)
        }

        fn path(&self, rel: &str) -> PathBuf {
            self.0.join(rel)
        }

        fn file(&self, rel: &str, text: &str) -> PathBuf {
            let path = self.path(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
            path
        }

        fn dir(&self, rel: &str) -> PathBuf {
            let path = self.path(rel);
            fs::create_dir_all(&path).unwrap();
            path
        }

        /// Staging files left anywhere below the scratch folder.
        fn leftovers(&self) -> Vec<PathBuf> {
            fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
                for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
                    if entry.file_name().as_bytes().starts_with(b".wb-save-") {
                        found.push(entry.path());
                    }
                    if entry.file_type().unwrap().is_dir() {
                        walk(&entry.path(), found);
                    }
                }
            }
            let mut found = Vec::new();
            walk(&self.0, &mut found);
            found
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn bytes(path: &Path) -> Option<Vec<u8>> {
        fs::read(path).ok()
    }

    fn meta(path: &Path) -> fs::Metadata {
        fs::symlink_metadata(path).unwrap()
    }

    fn chmod(path: &Path, mode: u32) {
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    fn entries(path: &Path) -> usize {
        fs::read_dir(path).unwrap().count()
    }

    #[test]
    fn replaces_only_the_bytes_it_was_shown_and_keeps_the_mode() {
        let t = Scratch::new("replace");
        let note = t.file("note.md", "old");
        chmod(&note, 0o640);
        let before = meta(&note).ino();
        assert_eq!(save(&note, Some("old"), "new\n"), Ok(()));
        assert_eq!(bytes(&note).unwrap(), b"new\n");
        assert_eq!(meta(&note).mode() & 0o7777, 0o640);
        assert_ne!(
            meta(&note).ino(),
            before,
            "replaced whole, never rewritten in place"
        );
        assert_eq!(save(&note, Some("old"), "newer"), Err(Error::Conflict));
        assert_eq!(bytes(&note).unwrap(), b"new\n");
        let unchanged = meta(&note).ino();
        assert_eq!(save(&note, Some("new\n"), "new\n"), Ok(()));
        assert_eq!(meta(&note).ino(), unchanged, "the same text writes nothing");
        assert!(t.leftovers().is_empty());
    }

    #[test]
    fn compares_and_writes_raw_bytes_including_a_byte_order_mark() {
        let t = Scratch::new("bom");
        let note = t.file("note.md", "\u{feff}# Plan");
        assert_eq!(save(&note, Some("# Plan"), "# Done"), Err(Error::Conflict));
        assert_eq!(save(&note, Some("\u{feff}# Plan"), "\u{feff}# İş"), Ok(()));
        assert_eq!(bytes(&note).unwrap(), "\u{feff}# İş".as_bytes());
        assert_eq!(bytes(&note).unwrap()[..3], [0xef, 0xbb, 0xbf]);
    }

    #[test]
    fn a_missing_note_is_a_conflict_and_is_never_recreated() {
        let t = Scratch::new("missing");
        let gone = t.path("gone.md");
        assert_eq!(save(&gone, Some("old"), "new"), Err(Error::Conflict));
        assert!(!gone.exists());
        let vault = t.dir("vault");
        let issue = vault.join("Notes/Redmine/12.md");
        assert_eq!(save(&issue, Some("old"), "new"), Err(Error::Conflict));
        assert_eq!(entries(&vault), 0, "loaded notes never create folders");
    }

    #[test]
    fn creates_a_note_only_where_nothing_has_its_name() {
        let t = Scratch::new("create");
        let note = t.path("new.md");
        assert_eq!(save(&note, None, "first"), Ok(()));
        assert_eq!(bytes(&note).unwrap(), b"first");
        assert_eq!(meta(&note).mode() & 0o7777, 0o600);
        assert_eq!(save(&note, None, "second"), Err(Error::Conflict));
        assert_eq!(bytes(&note).unwrap(), b"first");
        assert_eq!(save(&t.path("empty.md"), None, ""), Ok(()));
        assert_eq!(save(&t.path("absent/new.md"), None, "x"), Err(Error::Io));
        assert!(!t.path("absent").exists());
        assert!(t.leftovers().is_empty());
    }

    #[test]
    fn creates_only_the_issue_note_folders_under_an_existing_folder() {
        let t = Scratch::new("folders");
        let vault = t.dir("vault");
        assert_eq!(save(&vault.join("Notes/Redmine/12.md"), None, "a"), Ok(()));
        assert_eq!(bytes(&vault.join("Notes/Redmine/12.md")).unwrap(), b"a");
        let half = t.dir("half/Notes");
        assert_eq!(save(&half.join("Redmine/7.md"), None, "b"), Ok(()));
        let refused = [
            "Notes/Other/12.md",
            "Notes/Redmine/notes.md",
            "Notes/Redmine/012.md",
            "Notes/Redmine/0.md",
            "Notes/Redmine/+12.md",
            "Notes/Redmine/12.MD",
            "Notes/Redmine/12.markdown",
            "Notes/Redmine/Deep/12.md",
            "Redmine/12.md",
        ];
        for (i, rel) in refused.iter().enumerate() {
            let empty = t.dir(&format!("empty{i}"));
            assert_eq!(save(&empty.join(rel), None, "c"), Err(Error::Io), "{rel}");
            assert_eq!(entries(&empty), 0, "{rel} made a folder");
        }
        let nowhere = t.path("nowhere/Notes/Redmine/12.md");
        assert_eq!(save(&nowhere, None, "d"), Err(Error::Io));
        assert!(!t.path("nowhere").exists());
        assert!(t.leftovers().is_empty());
    }

    #[test]
    fn removes_the_folders_it_made_when_the_save_fails() {
        let t = Scratch::new("undo");
        let vault = t.dir("vault");
        let (from, to) = (vault.clone(), t.path("moved"));
        at(Step::Staged, move || {
            fs::rename(&from, &to).unwrap();
            fs::create_dir(&from).unwrap();
        });
        let note = vault.join("Notes/Redmine/12.md");
        assert_eq!(save(&note, None, "a"), Err(Error::Conflict));
        assert!(fired());
        assert_eq!(
            entries(&t.path("moved")),
            0,
            "made folders and staging removed"
        );
        assert_eq!(entries(&vault), 0);
    }

    #[test]
    fn never_writes_imported_redmine_pages() {
        let t = Scratch::new("generated");
        let page = t.file("vault/Generated/Redmine/12.md", "imported");
        assert_eq!(save(&page, Some("imported"), "mine"), Err(Error::Unsafe));
        let new = t.path("vault/Generated/Redmine/13.md");
        assert_eq!(save(&new, None, "mine"), Err(Error::Unsafe));
        let lower = t.file("vault/generated/redmine/12.md", "imported");
        assert_eq!(save(&lower, Some("imported"), "mine"), Err(Error::Unsafe));
        let nested = t.file("vault/Generated/Redmine/7/Notes/Redmine/12.md", "imported");
        assert_eq!(save(&nested, Some("imported"), "mine"), Err(Error::Unsafe));
        assert_eq!(bytes(&page).unwrap(), b"imported");
        assert_eq!(bytes(&lower).unwrap(), b"imported");
        assert!(!new.exists());
    }

    #[test]
    fn refuses_links_hard_links_special_and_read_only_files() {
        let t = Scratch::new("unsafe");
        let real = t.file("real.md", "same");
        let link = t.path("link.md");
        symlink(&real, &link).unwrap();
        assert_eq!(save(&link, Some("same"), "new"), Err(Error::Unsafe));
        assert_eq!(save(&link, None, "new"), Err(Error::Unsafe));
        let dangling = t.path("dangling.md");
        symlink(t.path("target.md"), &dangling).unwrap();
        assert_eq!(save(&dangling, None, "new"), Err(Error::Unsafe));
        assert!(!t.path("target.md").exists());

        let inner = t.file("dir/inner.md", "same");
        symlink(t.path("dir"), t.path("alias")).unwrap();
        assert_eq!(
            save(&t.path("alias/inner.md"), Some("same"), "new"),
            Err(Error::Unsafe)
        );
        assert_eq!(
            save(&t.path("alias/fresh.md"), None, "new"),
            Err(Error::Unsafe)
        );
        assert!(!t.path("dir/fresh.md").exists());

        fs::hard_link(&real, t.path("twin.md")).unwrap();
        assert_eq!(save(&real, Some("same"), "new"), Err(Error::Unsafe));

        let fifo = t.path("pipe.md");
        let c_fifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(save(&fifo, Some(""), "new"), Err(Error::Unsafe));
        assert_eq!(save(&fifo, None, "new"), Err(Error::Unsafe));
        let folder = t.dir("folder.md");
        assert_eq!(save(&folder, Some(""), "new"), Err(Error::Unsafe));
        assert_eq!(save(&folder, None, "new"), Err(Error::Unsafe));

        let locked = t.file("locked.md", "same");
        chmod(&locked, 0o444);
        assert_eq!(save(&locked, Some("same"), "new"), Err(Error::Unsafe));
        let special = t.file("special.md", "same");
        chmod(&special, 0o4644);
        assert_eq!(save(&special, Some("same"), "new"), Err(Error::Unsafe));
        assert_eq!(meta(&special).mode() & 0o7777, 0o4644);

        for path in [&real, &inner, &locked, &special] {
            assert_eq!(bytes(path).unwrap(), b"same");
        }
        assert!(t.leftovers().is_empty());
    }

    #[test]
    fn refuses_paths_and_text_that_are_not_plain() {
        let t = Scratch::new("input");
        let note = t.file("note.md", "same");
        let base = t.0.to_str().unwrap();
        let paths = [
            "note.md".to_owned(),
            "./note.md".to_owned(),
            "/".to_owned(),
            format!(
                "{base}/../{}/note.md",
                t.0.file_name().unwrap().to_str().unwrap()
            ),
            format!("{base}//note.md"),
            format!("{base}/./note.md"),
            format!("{base}/note.md/"),
            format!("{base}/note.md/."),
            format!("{base}/note.txt"),
            format!("{base}/note"),
        ];
        for path in &paths {
            assert_eq!(
                save(Path::new(path), Some("same"), "new"),
                Err(Error::Unsafe),
                "{path}"
            );
        }
        assert_eq!(save(&note, Some("same"), "a\0b"), Err(Error::Unsafe));
        assert_eq!(save(&note, Some("sa\0me"), "new"), Err(Error::Unsafe));
        assert_eq!(bytes(&note).unwrap(), b"same");
        assert!(t.leftovers().is_empty());
    }

    #[test]
    fn texts_up_to_one_mebibyte_are_saved() {
        let t = Scratch::new("size");
        let note = t.file("note.md", "same");
        let over = "a".repeat(1_048_577);
        assert_eq!(save(&note, Some("same"), &over), Err(Error::TooLarge));
        assert_eq!(save(&note, Some(&over), "new"), Err(Error::TooLarge));
        assert_eq!(save(&t.path("new.md"), None, &over), Err(Error::TooLarge));
        assert!(!t.path("new.md").exists());
        let full = "ş".repeat(1_048_576 / 2);
        assert_eq!(save(&note, Some("same"), &full), Ok(()));
        assert_eq!(bytes(&note).unwrap().len(), 1_048_576);
        let large = t.file("large.md", &"a".repeat(1_048_600));
        assert_eq!(save(&large, Some("a"), "new"), Err(Error::Conflict));
    }

    type Change = fn(&Path);

    fn edit(p: &Path) {
        fs::write(p, "theirs").unwrap();
    }

    fn rewrite(p: &Path, text: &str) {
        let fresh = p.with_extension("fresh");
        fs::write(&fresh, text).unwrap();
        fs::rename(&fresh, p).unwrap();
    }

    #[test]
    fn checks_the_note_again_just_before_replacing_it() {
        let t = Scratch::new("recheck");
        let changes: [(&str, Change, Error); 7] = [
            ("edited in place", edit, Error::Conflict),
            (
                "replaced with the same bytes",
                |p| rewrite(p, "same"),
                Error::Conflict,
            ),
            ("deleted", |p| fs::remove_file(p).unwrap(), Error::Conflict),
            ("mode changed", |p| chmod(p, 0o600), Error::Conflict),
            ("made read-only", |p| chmod(p, 0o444), Error::Unsafe),
            (
                "hard linked",
                |p| fs::hard_link(p, p.with_extension("twin")).unwrap(),
                Error::Unsafe,
            ),
            (
                "made a link",
                |p| {
                    fs::remove_file(p).unwrap();
                    symlink("elsewhere.md", p).unwrap();
                },
                Error::Unsafe,
            ),
        ];
        for (i, (what, change, error)) in changes.into_iter().enumerate() {
            let note = t.file(&format!("n{i}.md"), "same");
            let changed = note.clone();
            at(Step::Staged, move || change(&changed));
            assert_eq!(save(&note, Some("same"), "mine"), Err(error), "{what}");
            assert!(fired(), "{what}");
            assert_ne!(bytes(&note).as_deref(), Some(&b"mine"[..]), "{what}");
        }
        assert!(!t.path("n2.md").exists(), "a deleted note stays deleted");
        assert_eq!(bytes(&t.path("n0.md")).unwrap(), b"theirs");
        assert!(t.leftovers().is_empty());
    }

    #[test]
    fn swaps_back_a_change_that_lands_after_the_last_check() {
        let t = Scratch::new("swap");
        let changes: [(&str, Change, Option<&[u8]>); 3] = [
            ("edited in place", edit, Some(b"theirs")),
            ("replaced", |p| rewrite(p, "theirs"), Some(b"theirs")),
            ("deleted", |p| fs::remove_file(p).unwrap(), None),
        ];
        for (i, (what, change, after)) in changes.into_iter().enumerate() {
            let note = t.file(&format!("n{i}.md"), "same");
            let changed = note.clone();
            at(Step::Checked, move || change(&changed));
            assert_eq!(
                save(&note, Some("same"), "mine"),
                Err(Error::Conflict),
                "{what}"
            );
            assert!(fired(), "{what}");
            assert_eq!(bytes(&note).as_deref(), after, "{what}");
        }
        assert!(t.leftovers().is_empty());
    }

    #[test]
    fn never_replaces_a_note_created_during_the_save() {
        let t = Scratch::new("race");
        for (i, step) in [Step::Staged, Step::Checked].into_iter().enumerate() {
            let note = t.path(&format!("n{i}.md"));
            let theirs = note.clone();
            at(step, move || fs::write(&theirs, "theirs").unwrap());
            assert_eq!(save(&note, None, "mine"), Err(Error::Conflict), "{step:?}");
            assert!(fired());
            assert_eq!(bytes(&note).unwrap(), b"theirs", "{step:?}");
        }
        let note = t.path("linked.md");
        let (link, target) = (note.clone(), t.path("target.md"));
        at(Step::Staged, move || symlink(target, link).unwrap());
        assert_eq!(save(&note, None, "mine"), Err(Error::Unsafe));
        assert!(fired());
        assert!(
            !t.path("target.md").exists(),
            "a link that appears is never followed"
        );
        assert!(t.leftovers().is_empty());
    }

    #[test]
    fn without_atomic_renames_it_still_checks_and_never_replaces_on_create() {
        let t = Scratch::new("plain");
        PLAIN_FS.set(true);
        let note = t.file("note.md", "same");
        let changed = note.clone();
        at(Step::Staged, move || edit(&changed));
        assert_eq!(save(&note, Some("same"), "mine"), Err(Error::Conflict));
        assert!(fired());
        assert_eq!(save(&note, Some("theirs"), "mine"), Ok(()));
        assert_eq!(bytes(&note).unwrap(), b"mine");

        let new = t.path("new.md");
        let theirs = new.clone();
        at(Step::Checked, move || fs::write(&theirs, "theirs").unwrap());
        assert_eq!(save(&new, None, "mine"), Err(Error::Conflict));
        assert!(fired());
        assert_eq!(bytes(&new).unwrap(), b"theirs");
        let fresh = t.path("fresh.md");
        assert_eq!(save(&fresh, None, "mine"), Ok(()));
        assert_eq!(
            (bytes(&fresh).unwrap(), meta(&fresh).nlink()),
            (b"mine".to_vec(), 1)
        );
        PLAIN_FS.set(false);
        assert!(t.leftovers().is_empty());
    }

    #[test]
    fn a_folder_swapped_for_a_link_mid_save_is_refused() {
        let t = Scratch::new("pinned");
        let note = t.file("notes/n.md", "same");
        let elsewhere = t.file("elsewhere/n.md", "same");
        let (notes, moved, other) = (t.path("notes"), t.path("moved"), t.path("elsewhere"));
        at(Step::Staged, move || {
            fs::rename(&notes, &moved).unwrap();
            symlink(&other, &notes).unwrap();
        });
        assert_eq!(save(&note, Some("same"), "mine"), Err(Error::Unsafe));
        assert!(fired());
        assert_eq!(bytes(&t.path("moved/n.md")).unwrap(), b"same");
        assert_eq!(bytes(&elsewhere).unwrap(), b"same");
        assert!(t.leftovers().is_empty());
    }

    #[test]
    fn a_changed_staging_name_cannot_publish_or_delete_an_unrelated_file() {
        let t = Scratch::new("renamed-stage");
        let note = t.file("note.md", "base");
        let dir = File::open(&t.0).unwrap();
        let stage = Staged::write(&dir, b"draft", 0o600, None).unwrap();
        let tmp = t.path(stage.name.to_str().unwrap());
        fs::rename(&tmp, t.path("moved")).unwrap();
        fs::write(&tmp, "unrelated").unwrap();
        let old = File::open(&note).unwrap();
        assert_eq!(
            stage.swap_in(c"note.md", &old, &meta(&note), b"base"),
            Err(Error::Conflict)
        );
        assert_eq!(bytes(&note).unwrap(), b"base");
        assert_eq!(bytes(&tmp).unwrap(), b"unrelated");
    }

    #[test]
    fn stages_privately_beside_the_note_under_a_hidden_name() {
        let t = Scratch::new("stage");
        let dir = File::open(&t.0).unwrap();
        let staged = Staged::create(&dir).unwrap();
        let name = staged.name.to_str().unwrap().to_owned();
        assert!(
            name.starts_with(".wb-save-") && !name.ends_with(".md"),
            "{name}"
        );
        assert_eq!(meta(&t.path(&name)).mode() & 0o077, 0);
        drop(staged);
        assert!(t.leftovers().is_empty());
    }
}
