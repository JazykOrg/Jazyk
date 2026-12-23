// The filesystem seam. Every module that the wasm backend shares with the native
// binary reads and writes through here instead of `std::fs`, so the same store,
// reconciler, and project loader run against a real directory on a machine and
// against an in-memory tree in a browser tab. See docs/frontends/wasm.md#filesystem.
//
// The surface is exactly the `std::fs` calls the crate makes, with the same
// signatures and the same `io::Result`, so a call site reads the same on both
// targets. `Path::exists`, `is_dir`, and `is_file` are inherent methods and cannot
// be intercepted, so they travel as `VPathExt::vexists`, `vis_dir`, and `vis_file`.

use std::io;
use std::path::{Path, PathBuf};

// A test build never changes the source checkout it was built from: tests work on
// temporary or in-memory projects, so a full `cargo test` leaves the repository as it
// found it. Only the build's own `target*` directories under the crate are writable.
// A write that would land in the checkout panics before it writes, naming the test
// thread. An in-memory tree is never the checkout.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn guard_checkout(p: &Path, what: &str) -> io::Result<()> {
    if is_scoped() {
        return Ok(());
    }
    match checkout_path(p) {
        Some(inside) => {
            let thread = std::thread::current();
            let msg = format!(
                "test {} tried to {} {} inside the source checkout",
                thread.name().unwrap_or("?"),
                what,
                inside.display()
            );
            panic!("{msg}");
        }
        None => Ok(()),
    }
}

// The path when it lies in the source checkout outside the crate's `target*` build
// directories. Both the path and the checkout compare in absolute and in canonical
// form, so a relative path or a symlinked directory cannot slip past.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn checkout_path(p: &Path) -> Option<PathBuf> {
    let krate = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = krate.parent()?;
    let abs = std::path::absolute(p).ok()?;
    // The canonical form of the longest existing ancestor, with the rest appended.
    let mut canon = abs.clone();
    let mut rest = Vec::new();
    let mut cur = abs.as_path();
    loop {
        if let Ok(c) = std::fs::canonicalize(cur) {
            canon = rest
                .iter()
                .rev()
                .fold(c, |acc: PathBuf, part| acc.join(part));
            break;
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                cur = parent;
            }
            _ => break,
        }
    }
    let roots = [
        (repo.to_path_buf(), krate.to_path_buf()),
        (
            std::fs::canonicalize(repo).ok()?,
            std::fs::canonicalize(krate).ok()?,
        ),
    ];
    for path in [&abs, &canon] {
        for (repo, krate) in &roots {
            if !path.starts_with(repo) {
                continue;
            }
            let build_dir = path
                .strip_prefix(krate)
                .ok()
                .and_then(|r| r.components().next())
                .is_some_and(|c| c.as_os_str().to_string_lossy().starts_with("target"));
            if !build_dir {
                return Some(path.to_path_buf());
            }
        }
    }
    None
}

// Path predicates. Inherent `Path` methods answer against the real filesystem on
// every target, so the crate asks these instead.
pub trait VPathExt {
    fn vexists(&self) -> bool;
    fn vis_dir(&self) -> bool;
    fn vis_file(&self) -> bool;
    fn vcanonicalize(&self) -> io::Result<PathBuf>;
}

impl VPathExt for Path {
    fn vexists(&self) -> bool {
        exists(self)
    }
    fn vis_dir(&self) -> bool {
        is_dir(self)
    }
    fn vis_file(&self) -> bool {
        is_file(self)
    }
    fn vcanonicalize(&self) -> io::Result<PathBuf> {
        canonicalize(self)
    }
}

impl VPathExt for PathBuf {
    fn vexists(&self) -> bool {
        exists(self.as_path())
    }
    fn vis_dir(&self) -> bool {
        is_dir(self.as_path())
    }
    fn vis_file(&self) -> bool {
        is_file(self.as_path())
    }
    fn vcanonicalize(&self) -> io::Result<PathBuf> {
        canonicalize(self.as_path())
    }
}

// One directory entry. Mirrors the `std::fs::DirEntry` methods the crate calls.
pub struct DirEntry {
    path: PathBuf,
    is_dir: bool,
    is_link: bool,
}

impl DirEntry {
    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }
    pub fn file_name(&self) -> std::ffi::OsString {
        self.path
            .file_name()
            .map(|s| s.to_os_string())
            .unwrap_or_default()
    }
    pub fn is_dir(&self) -> bool {
        self.is_dir
    }
    // Whether the entry can lead somewhere else than where it stands: a symlink, or
    // something the listing could not name the kind of.
    pub fn is_link(&self) -> bool {
        self.is_link
    }
    // Size and mtime, the two facts the crate asks an entry for. The in-memory
    // tree keeps no timestamps, so there `modified` is always the epoch.
    pub fn metadata(&self) -> io::Result<Metadata> {
        imp::entry_metadata(&self.path)
    }
}

// The slice of `std::fs::Metadata` the crate reads.
pub struct Metadata {
    pub(crate) len: u64,
    pub(crate) modified: std::time::SystemTime,
}

impl Metadata {
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn modified(&self) -> io::Result<std::time::SystemTime> {
        Ok(self.modified)
    }
}

// `read_dir` hands back a vector of results rather than a lazy iterator: the
// in-memory tree has nothing to stream, and every call site either iterates,
// flattens, or counts.
pub type ReadDir = std::vec::IntoIter<io::Result<DirEntry>>;

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use super::{DirEntry, ReadDir};
    use std::io;
    use std::path::{Path, PathBuf};

    pub fn read_to_string(p: impl AsRef<Path>) -> io::Result<String> {
        if super::is_scoped() {
            return super::memory::read_to_string(super::checked(p.as_ref())?);
        }
        std::fs::read_to_string(p)
    }
    pub fn read(p: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        if super::is_scoped() {
            return super::memory::read(super::checked(p.as_ref())?);
        }
        std::fs::read(p)
    }
    pub fn write(p: impl AsRef<Path>, c: impl AsRef<[u8]>) -> io::Result<()> {
        #[cfg(test)]
        super::guard_checkout(p.as_ref(), "write")?;
        if super::is_symlink(p.as_ref()) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "remove the symlink before writing",
            ));
        }
        if super::is_scoped() {
            return super::memory::write(super::checked(p.as_ref())?, c);
        }
        std::fs::write(p, c)
    }
    pub fn create_dir(p: impl AsRef<Path>) -> io::Result<()> {
        #[cfg(test)]
        super::guard_checkout(p.as_ref(), "create_dir")?;
        if super::is_scoped() {
            return super::memory::create_dir(super::checked(p.as_ref())?);
        }
        std::fs::create_dir(p)
    }
    pub fn create_dir_all(p: impl AsRef<Path>) -> io::Result<()> {
        #[cfg(test)]
        super::guard_checkout(p.as_ref(), "create_dir_all")?;
        if super::is_scoped() {
            return super::memory::create_dir_all(super::checked(p.as_ref())?);
        }
        std::fs::create_dir_all(p)
    }
    pub fn remove_file(p: impl AsRef<Path>) -> io::Result<()> {
        #[cfg(test)]
        super::guard_checkout(p.as_ref(), "remove_file")?;
        if super::is_scoped() {
            return super::memory::remove_file(super::checked(p.as_ref())?);
        }
        std::fs::remove_file(p)
    }
    pub fn remove_dir(p: impl AsRef<Path>) -> io::Result<()> {
        #[cfg(test)]
        super::guard_checkout(p.as_ref(), "remove_dir")?;
        if super::is_scoped() {
            return super::memory::remove_dir(super::checked(p.as_ref())?);
        }
        std::fs::remove_dir(p)
    }
    pub fn remove_dir_all(p: impl AsRef<Path>) -> io::Result<()> {
        #[cfg(test)]
        super::guard_checkout(p.as_ref(), "remove_dir_all")?;
        if super::is_scoped() {
            return super::memory::remove_dir_all(super::checked(p.as_ref())?);
        }
        std::fs::remove_dir_all(p)
    }
    pub fn rename(a: impl AsRef<Path>, b: impl AsRef<Path>) -> io::Result<()> {
        #[cfg(test)]
        super::guard_checkout(b.as_ref(), "rename")?;
        if super::is_scoped() {
            return super::memory::rename(super::checked(a.as_ref())?, super::checked(b.as_ref())?);
        }
        std::fs::rename(a, b)
    }
    pub fn copy(a: impl AsRef<Path>, b: impl AsRef<Path>) -> io::Result<u64> {
        #[cfg(test)]
        super::guard_checkout(b.as_ref(), "copy")?;
        if super::is_scoped() {
            return super::memory::copy(super::checked(a.as_ref())?, super::checked(b.as_ref())?);
        }
        std::fs::copy(a, b)
    }
    pub fn canonicalize(p: impl AsRef<Path>) -> io::Result<PathBuf> {
        if super::is_scoped() {
            return super::memory::canonicalize(super::checked(p.as_ref())?);
        }
        std::fs::canonicalize(p)
    }
    pub fn exists(p: &Path) -> bool {
        if super::is_scoped() {
            return super::checked(p).is_ok_and(|p| super::memory::exists(&p));
        }
        p.exists()
    }
    pub fn is_dir(p: &Path) -> bool {
        if super::is_scoped() {
            return super::checked(p).is_ok_and(|p| super::memory::is_dir(&p));
        }
        p.is_dir()
    }
    pub fn is_file(p: &Path) -> bool {
        if super::is_scoped() {
            return super::checked(p).is_ok_and(|p| super::memory::is_file(&p));
        }
        p.is_file()
    }
    pub fn read_dir(p: impl AsRef<Path>) -> io::Result<ReadDir> {
        if super::is_scoped() {
            return super::memory::read_dir(super::checked(p.as_ref())?);
        }
        let mut out: Vec<io::Result<DirEntry>> = Vec::new();
        for e in std::fs::read_dir(p)? {
            out.push(e.map(|e| {
                let path = e.path();
                // The listing names the kind of everything but what a link points at.
                let (is_dir, is_link) = match e.file_type() {
                    Ok(kind) if !kind.is_symlink() => (kind.is_dir(), false),
                    _ => (path.is_dir(), true),
                };
                DirEntry {
                    path,
                    is_dir,
                    is_link,
                }
            }));
        }
        Ok(out.into_iter())
    }
    // Create a file only if it does not exist, writing `contents`. This is the
    // exclusive create a lock file is built on: it must fail when the file is there.
    pub fn create_new(p: impl AsRef<Path>, contents: &str) -> io::Result<()> {
        if super::is_scoped() {
            return super::memory::create_new(super::checked(p.as_ref())?, contents);
        }
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(p)?;
        f.write_all(contents.as_bytes())
    }

    // Append bytes to a file, creating it.
    pub fn append(p: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
        if super::is_scoped() {
            return super::memory::append(super::checked(p.as_ref())?, bytes);
        }
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)?;
        f.write_all(bytes)
    }

    // Append one line to a file, creating it. The crate's logs are append-only.
    pub fn append_line(p: impl AsRef<Path>, line: &str) -> io::Result<()> {
        if super::is_scoped() {
            return super::memory::append_line(super::checked(p.as_ref())?, line);
        }
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)?;
        writeln!(f, "{}", line)?;
        f.flush()
    }

    pub fn entry_metadata(p: &Path) -> io::Result<super::Metadata> {
        if super::is_scoped() {
            return super::memory::entry_metadata(&super::checked(p)?);
        }
        let md = std::fs::metadata(p)?;
        Ok(super::Metadata {
            len: md.len(),
            modified: md.modified().unwrap_or(std::time::UNIX_EPOCH),
        })
    }
}

mod memory {
    use super::{DirEntry, ReadDir};
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::io;
    use std::ops::Bound;
    use std::path::{Component, Path, PathBuf};

    // One tree per tab. The browser runs the backend on a single thread, so a
    // RefCell is the whole of the locking story.
    thread_local! {
        static FILES: RefCell<BTreeMap<PathBuf, Vec<u8>>> = const { RefCell::new(BTreeMap::new()) };
        static LINKS: RefCell<BTreeMap<PathBuf, PathBuf>> = const { RefCell::new(BTreeMap::new()) };
        static DIRS: RefCell<BTreeSet<PathBuf>> = const { RefCell::new(BTreeSet::new()) };
        // Raised by every change to the tree, so a value computed from it stays
        // valid exactly while this holds still.
        static GENERATION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    fn changed() {
        GENERATION.with(|g| g.set(g.get() + 1));
    }

    pub fn generation() -> u64 {
        GENERATION.with(|g| g.get())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) type Tree = (
        BTreeMap<PathBuf, Vec<u8>>,
        BTreeSet<PathBuf>,
        BTreeMap<PathBuf, PathBuf>,
    );
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn replace(tree: Tree) -> Tree {
        changed();
        (
            FILES.with(|f| f.replace(tree.0)),
            DIRS.with(|d| d.replace(tree.1)),
            LINKS.with(|l| l.replace(tree.2)),
        )
    }

    // Paths arrive from a project root the host chose, so they are already
    // absolute; this only folds away `.` and `..` so two spellings of one file
    // are one key.
    pub(super) fn norm(p: &Path) -> PathBuf {
        let mut out = PathBuf::new();
        for c in p.components() {
            match c {
                Component::CurDir => {}
                Component::ParentDir => {
                    out.pop();
                }
                c => out.push(c.as_os_str()),
            }
        }
        #[cfg(windows)]
        let out = PathBuf::from(out.to_string_lossy().replace('\\', "/"));
        out
    }

    fn not_found(p: &Path) -> io::Error {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("{}: no such file or directory", p.display()),
        )
    }

    pub fn read(p: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        let p = canonicalize(p)?;
        FILES
            .with(|f| f.borrow().get(&p).cloned())
            .ok_or_else(|| not_found(&p))
    }

    pub fn read_to_string(p: impl AsRef<Path>) -> io::Result<String> {
        let bytes = read(p)?;
        String::from_utf8(bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }

    pub fn write(p: impl AsRef<Path>, c: impl AsRef<[u8]>) -> io::Result<()> {
        changed();
        let p = norm(p.as_ref());
        if is_symlink(&p) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "remove the symlink before writing",
            ));
        }
        if let Some(parent) = p.parent() {
            create_dir_all(parent)?;
        }
        FILES.with(|f| f.borrow_mut().insert(p.clone(), c.as_ref().to_vec()));
        #[cfg(target_arch = "wasm32")]
        crate::wasm::fs_bridge::wrote(&p, c.as_ref());
        Ok(())
    }

    pub fn create_dir(p: impl AsRef<Path>) -> io::Result<()> {
        changed();
        DIRS.with(|d| d.borrow_mut().insert(norm(p.as_ref())));
        Ok(())
    }

    pub fn create_dir_all(p: impl AsRef<Path>) -> io::Result<()> {
        changed();
        let p = norm(p.as_ref());
        DIRS.with(|d| {
            let mut d = d.borrow_mut();
            let mut cur = PathBuf::new();
            for c in p.components() {
                cur.push(c.as_os_str());
                d.insert(cur.clone());
            }
        });
        Ok(())
    }

    pub fn remove_file(p: impl AsRef<Path>) -> io::Result<()> {
        changed();
        let p = norm(p.as_ref());
        let link = LINKS.with(|links| links.borrow_mut().remove(&p)).is_some();
        let file = FILES.with(|f| f.borrow_mut().remove(&p)).is_some();
        if !link && !file {
            return Err(not_found(&p));
        }
        #[cfg(target_arch = "wasm32")]
        crate::wasm::fs_bridge::removed(&p, false);
        Ok(())
    }

    pub fn remove_dir(p: impl AsRef<Path>) -> io::Result<()> {
        changed();
        let p = norm(p.as_ref());
        DIRS.with(|d| d.borrow_mut().remove(&p));
        #[cfg(target_arch = "wasm32")]
        crate::wasm::fs_bridge::removed(&p, true);
        Ok(())
    }

    pub fn remove_dir_all(p: impl AsRef<Path>) -> io::Result<()> {
        changed();
        let p = norm(p.as_ref());
        FILES.with(|f| f.borrow_mut().retain(|k, _| !k.starts_with(&p)));
        LINKS.with(|l| l.borrow_mut().retain(|k, _| !k.starts_with(&p)));
        DIRS.with(|d| {
            let keep: Vec<PathBuf> = d
                .borrow()
                .iter()
                .filter(|k| !k.starts_with(&p))
                .cloned()
                .collect();
            *d.borrow_mut() = keep.into_iter().collect();
        });
        #[cfg(target_arch = "wasm32")]
        crate::wasm::fs_bridge::removed(&p, true);
        Ok(())
    }

    pub fn rename(a: impl AsRef<Path>, b: impl AsRef<Path>) -> io::Result<()> {
        changed();
        let (a, b) = (norm(a.as_ref()), norm(b.as_ref()));
        // A file move, or a directory move carrying everything under it.
        let moved: Vec<(PathBuf, Vec<u8>)> = FILES.with(|f| {
            f.borrow()
                .iter()
                .filter(|(k, _)| *k == &a || k.starts_with(&a))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        });
        let links: Vec<_> = LINKS.with(|links| {
            links
                .borrow()
                .iter()
                .filter(|(p, _)| *p == &a || p.starts_with(&a))
                .map(|(p, t)| (p.clone(), t.clone()))
                .collect()
        });
        if moved.is_empty() && links.is_empty() {
            return Err(not_found(&a));
        }
        for (path, target) in links {
            let rest = path.strip_prefix(&a).expect("selected prefix");
            let dest = if rest.as_os_str().is_empty() {
                b.clone()
            } else {
                b.join(rest)
            };
            LINKS.with(|links| links.borrow_mut().remove(&path));
            FILES.with(|files| files.borrow_mut().remove(&dest));
            LINKS.with(|links| links.borrow_mut().insert(dest.clone(), target.clone()));
            #[cfg(target_arch = "wasm32")]
            {
                crate::wasm::fs_bridge::removed(&path, false);
                crate::wasm::fs_bridge::linked(&dest, &target);
            }
        }
        // The host mirrors this tree (a folder on disk, browser storage), so each
        // source leaves the way a removed file does, or the mirror keeps both.
        for (k, v) in moved {
            let rest = k.strip_prefix(&a).ok();
            let dest = match rest {
                Some(r) if !r.as_os_str().is_empty() => b.join(r),
                _ => b.clone(),
            };
            write(&dest, &v)?;
            FILES.with(|f| f.borrow_mut().remove(&k));
            #[cfg(target_arch = "wasm32")]
            crate::wasm::fs_bridge::removed(&k, false);
        }
        let dirs: Vec<PathBuf> = DIRS.with(|d| {
            d.borrow()
                .iter()
                .filter(|k| k.starts_with(&a))
                .cloned()
                .collect()
        });
        if !dirs.is_empty() {
            DIRS.with(|d| {
                let mut d = d.borrow_mut();
                for k in &dirs {
                    d.remove(k);
                    if let Ok(rest) = k.strip_prefix(&a) {
                        d.insert(b.join(rest));
                    }
                }
            });
            #[cfg(target_arch = "wasm32")]
            crate::wasm::fs_bridge::removed(&a, true);
        }
        Ok(())
    }

    pub fn copy(a: impl AsRef<Path>, b: impl AsRef<Path>) -> io::Result<u64> {
        changed();
        let v = read(a)?;
        let n = v.len() as u64;
        write(b, &v)?;
        Ok(n)
    }

    pub fn canonicalize(p: impl AsRef<Path>) -> io::Result<PathBuf> {
        let mut path = norm(p.as_ref());
        let mut seen = BTreeSet::new();
        loop {
            if !seen.insert(path.clone()) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "symlink cycle"));
            }
            let Some(target) = LINKS.with(|l| l.borrow().get(&path).cloned()) else {
                return Ok(path);
            };
            path = norm(&path.parent().unwrap_or(Path::new("/")).join(target));
        }
    }
    pub fn is_symlink(p: &Path) -> bool {
        LINKS.with(|l| l.borrow().contains_key(&norm(p)))
    }
    pub fn read_link(p: &Path) -> io::Result<PathBuf> {
        LINKS
            .with(|l| l.borrow().get(&norm(p)).cloned())
            .ok_or_else(|| not_found(p))
    }
    pub fn symlink_file(target: &Path, path: &Path) -> io::Result<()> {
        let path = norm(path);
        if exists(&path) || is_symlink(&path) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "destination exists",
            ));
        }
        create_dir_all(path.parent().ok_or_else(|| not_found(&path))?)?;
        LINKS.with(|l| l.borrow_mut().insert(path.clone(), target.to_path_buf()));
        changed();
        #[cfg(target_arch = "wasm32")]
        crate::wasm::fs_bridge::linked(&path, target);
        Ok(())
    }
    pub fn seed_link(path: &Path, target: &Path) {
        changed();
        if let Some(parent) = path.parent() {
            let _ = create_dir_all(parent);
        }
        FILES.with(|f| f.borrow_mut().remove(&norm(path)));
        LINKS.with(|l| l.borrow_mut().insert(norm(path), target.to_path_buf()));
    }

    pub fn exists(p: &Path) -> bool {
        is_file(p) || is_dir(p)
    }

    pub fn is_file(p: &Path) -> bool {
        let Ok(p) = canonicalize(p) else { return false };
        FILES.with(|f| f.borrow().contains_key(&p))
    }

    pub fn is_dir(p: &Path) -> bool {
        let p = norm(p);
        if DIRS.with(|d| d.borrow().contains(&p)) {
            return true;
        }
        // A directory is also implied by any file under it, so a tree seeded as a
        // flat file list needs no directory records. Paths order by component, so
        // the files under a directory are one contiguous range after it.
        FILES.with(|f| {
            f.borrow()
                .range::<Path, _>((Bound::Excluded(p.as_path()), Bound::Unbounded))
                .next()
                .is_some_and(|(k, _)| k.starts_with(&p))
        })
    }

    pub fn read_dir(p: impl AsRef<Path>) -> io::Result<ReadDir> {
        let dir = norm(p.as_ref());
        if !is_dir(&dir) {
            return Err(not_found(&dir));
        }
        // One entry per immediate child, files and directories alike.
        let mut seen: BTreeMap<PathBuf, bool> = BTreeMap::new();
        let mut note = |key: &PathBuf, is_dir_key: bool| {
            let Ok(rest) = key.strip_prefix(&dir) else {
                return;
            };
            let mut it = rest.components();
            let Some(first) = it.next() else { return };
            let child = dir.join(first.as_os_str());
            let child_is_dir = it.next().is_some() || is_dir_key;
            let e = seen.entry(child).or_insert(child_is_dir);
            *e = *e || child_is_dir;
        };
        let under = (Bound::Excluded(dir.as_path()), Bound::Unbounded);
        FILES.with(|f| {
            for (k, _) in f
                .borrow()
                .range::<Path, _>(under)
                .take_while(|(k, _)| k.starts_with(&dir))
            {
                note(k, false);
            }
        });
        LINKS.with(|l| {
            for k in l.borrow().keys().filter(|k| k.starts_with(&dir)) {
                note(k, false);
            }
        });
        DIRS.with(|d| {
            for k in d
                .borrow()
                .range::<Path, _>(under)
                .take_while(|k| k.starts_with(&dir))
            {
                note(k, true);
            }
        });
        let out: Vec<io::Result<DirEntry>> = seen
            .into_iter()
            .map(|(path, is_dir)| {
                let is_link = is_symlink(&path);
                Ok(DirEntry {
                    path,
                    is_dir,
                    is_link,
                })
            })
            .collect();
        Ok(out.into_iter())
    }

    pub fn create_new(p: impl AsRef<Path>, contents: &str) -> io::Result<()> {
        let p = p.as_ref();
        if is_file(p) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} exists", p.display()),
            ));
        }
        write(p, contents)
    }

    pub fn append(p: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
        let p = p.as_ref();
        let mut buf = read(p).unwrap_or_default();
        buf.extend_from_slice(bytes);
        write(p, buf)
    }

    pub fn append_line(p: impl AsRef<Path>, line: &str) -> io::Result<()> {
        let p = p.as_ref();
        let mut buf = read(p).unwrap_or_default();
        buf.extend_from_slice(line.as_bytes());
        buf.push(b'\n');
        write(p, buf)
    }

    pub fn entry_metadata(p: &Path) -> io::Result<super::Metadata> {
        Ok(super::Metadata {
            len: read(p)?.len() as u64,
            modified: std::time::UNIX_EPOCH,
        })
    }

    // Seeding and draining the tree. The wasm backend fills it from the bundled
    // demo project on boot and hands edited documents back to the page.
    pub fn seed(path: &Path, bytes: Vec<u8>) {
        changed();
        let p = norm(path);
        if let Some(parent) = p.parent() {
            let _ = create_dir_all(parent);
        }
        LINKS.with(|links| links.borrow_mut().remove(&p));
        FILES.with(|f| f.borrow_mut().insert(p, bytes));
    }

    pub fn list_all() -> Vec<PathBuf> {
        let mut paths: BTreeSet<_> = FILES.with(|f| f.borrow().keys().cloned().collect());
        LINKS.with(|l| paths.extend(l.borrow().keys().cloned()));
        paths.into_iter().collect()
    }

    // Empty the tree, so a project seeded after another starts from nothing rather
    // than over the first one's files. The browser engine's reset calls it.
    #[cfg(target_arch = "wasm32")]
    pub fn reset() {
        changed();
        FILES.with(|f| f.borrow_mut().clear());
        DIRS.with(|d| d.borrow_mut().clear());
        LINKS.with(|l| l.borrow_mut().clear());
    }
}

pub use imp::*;

// Whether a path is itself a symbolic link, never followed. A tree walk skips linked
// directories, so a link to an ancestor cannot recurse. The in-memory tree has none.
pub fn is_symlink(p: &Path) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    if !is_scoped() {
        return std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    }
    memory::is_symlink(p)
}

// The in-memory tree's change count (the browser engine's files): a value computed
// from the tree stays valid while this holds still.
pub fn memory_generation() -> u64 {
    memory::generation()
}
#[cfg(target_arch = "wasm32")]
use memory as imp;

thread_local! {
    static SCOPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this thread is serving an isolated hosted workspace.
pub fn is_scoped() -> bool {
    SCOPED.with(|s| s.get())
}

/// Whether log files (transcripts, feedback, snapshots, pruning) go to the host's log
/// directory: only on a native, unscoped filesystem. A hosted workspace keeps its
/// records with the host; the browser's in-memory workspace has no host directory at
/// all, and resolving one would reach `std::env::temp_dir`, which panics there.
/// Mirrors docs/compiler/jazyk-folder.md#logs.
pub fn host_logs() -> bool {
    !cfg!(target_arch = "wasm32") && !is_scoped()
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn scoped_snapshot() -> Result<crate::file_tree::Snapshot, String> {
    if !is_scoped() {
        return Err("No hosted workspace is installed on this thread.".into());
    }
    memory_snapshot()
}

#[cfg(not(target_arch = "wasm32"))]
fn memory_snapshot() -> Result<crate::file_tree::Snapshot, String> {
    let mut snapshot = crate::file_tree::Snapshot::new();
    for path in memory::list_all() {
        let name = path
            .strip_prefix("/project")
            .map_err(|_| "Path outside hosted workspace")?
            .to_str()
            .ok_or("Invalid workspace path")?
            .replace('\\', "/");
        if memory::is_symlink(&path) {
            let target = memory::read_link(&path).map_err(|e| e.to_string())?;
            snapshot.insert_symlink(
                name,
                target.to_str().ok_or("Invalid symlink target")?.into(),
            );
        } else {
            snapshot.insert(name, memory::read(&path).map_err(|e| e.to_string())?);
        }
    }
    Ok(snapshot)
}

#[cfg(not(target_arch = "wasm32"))]
fn checked(path: &Path) -> io::Result<PathBuf> {
    let normalized = memory::norm(path);
    if !normalized.has_root() || !normalized.starts_with("/project") {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path is outside the hosted workspace",
        ));
    }
    Ok(normalized)
}

/// Restores the previous virtual tree even while unwinding. It cannot move threads.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Scope {
    previous: memory::Tree,
    scoped: bool,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Scope {
    pub(crate) fn enter(files: &impl crate::file_tree::FileTree) -> Self {
        let previous = memory::replace(Default::default());
        let scoped = SCOPED.with(|s| s.replace(true));
        for (name, bytes) in files.files() {
            let path = Path::new("/project").join(name);
            if files.is_symlink(name) {
                memory::seed_link(
                    &path,
                    Path::new(std::str::from_utf8(bytes).expect("validated link target")),
                );
            } else {
                memory::seed(&path, bytes.clone());
            }
        }
        memory::create_dir_all("/project").expect("virtual root");
        Self {
            previous,
            scoped,
            _thread: std::marker::PhantomData,
        }
    }
    pub(crate) fn snapshot(&self) -> crate::file_tree::Snapshot {
        memory_snapshot().expect("validated workspace entries")
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Scope {
    fn drop(&mut self) {
        memory::replace(std::mem::take(&mut self.previous));
        SCOPED.with(|s| s.set(self.scoped));
    }
}

/// Inspect and create file symlinks in native and virtual filesystems.
pub fn read_link(path: &Path) -> io::Result<PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    if !is_scoped() {
        return std::fs::read_link(path);
    }
    memory::read_link(path)
}

pub fn symlink_file(target: &Path, path: &Path) -> io::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    if !is_scoped() {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(target, path);
        #[cfg(windows)]
        return std::os::windows::fs::symlink_file(target, path);
    }
    memory::symlink_file(target, path)
}

#[cfg(target_arch = "wasm32")]
pub fn seed_link(path: &Path, target: &Path) {
    memory::seed_link(path, target);
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn scoped_native_joins_round_trip_portable_snapshot_names_and_stay_confined() {
        let _scope = super::Scope::enter(&crate::file_tree::Snapshot::new());
        let file = std::path::Path::new("/project")
            .join("docs")
            .join("main.md");
        super::create_dir_all(file.parent().unwrap()).unwrap();
        super::write(&file, b"source").unwrap();
        assert_eq!(super::scoped_snapshot().unwrap()["docs/main.md"], b"source");
        for outside in [
            "/project2/escape",
            "/project/../escape",
            "C:/project/escape",
        ] {
            assert!(super::write(outside, b"escape").is_err(), "{outside}");
        }
    }

    // A directory implied only by the files under it answers from the files right
    // after it in path order: a sibling sharing its name as a prefix is not under it.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn an_implied_memory_directory_holds_only_its_own_files() {
        use std::path::{Path, PathBuf};
        let _scope = super::Scope::enter(&crate::file_tree::Snapshot::new());
        let files: std::collections::BTreeMap<PathBuf, Vec<u8>> = [
            "/project/a/b c/x.md",
            "/project/a/bx",
            "/project/a/b.md",
            "/project/z/deep/er/f.md",
        ]
        .into_iter()
        .map(|p| (PathBuf::from(p), b"x".to_vec()))
        .collect();
        super::memory::replace((files, Default::default(), Default::default()));
        assert!(super::memory::is_dir(Path::new("/project/a")));
        assert!(super::memory::is_dir(Path::new("/project/a/b c")));
        assert!(super::memory::is_dir(Path::new("/project/z/deep")));
        assert!(!super::memory::is_dir(Path::new("/project/a/b")));
        assert!(!super::memory::is_dir(Path::new("/project/a/bx")));
        assert!(!super::memory::is_dir(Path::new("/project/y")));
        let listed: Vec<(String, bool)> = super::memory::read_dir("/project/a")
            .unwrap()
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().to_string(), e.is_dir()))
            .collect();
        assert_eq!(
            listed,
            vec![
                ("b c".to_string(), true),
                ("b.md".to_string(), false),
                ("bx".to_string(), false)
            ]
        );
        let top: Vec<String> = super::memory::read_dir("/project")
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(top, vec!["a", "z"]);
    }

    // Every change to the in-memory tree raises its change count, so a load or a
    // board reused while it holds still never misses a write
    // (docs/frontends/wasm.md#filesystem).
    #[test]
    fn every_change_to_the_memory_tree_raises_its_count() {
        use std::path::Path;
        let dir = Path::new("/vfs-generation-test");
        let mut last = super::memory_generation();
        let mut raised = |what: &str| {
            let now = super::memory_generation();
            assert!(now > last, "{what} kept the count at {now}");
            last = now;
        };
        super::memory::seed(&dir.join("a.md"), b"a".to_vec());
        raised("seed");
        super::memory::write(dir.join("b.md"), b"b").unwrap();
        raised("write");
        super::memory::rename(dir.join("b.md"), dir.join("c.md")).unwrap();
        raised("rename");
        super::memory::copy(dir.join("c.md"), dir.join("d.md")).unwrap();
        raised("copy");
        super::memory::remove_file(dir.join("d.md")).unwrap();
        raised("remove_file");
        super::memory::create_dir_all(dir.join("sub")).unwrap();
        raised("create_dir_all");
        super::memory::remove_dir_all(dir).unwrap();
        raised("remove_dir_all");
        let reads = super::memory_generation();
        let _ = super::memory::read(dir.join("a.md"));
        assert_eq!(
            super::memory_generation(),
            reads,
            "a read changed the count"
        );
    }
}

// A test build refuses to change the source checkout: its managed files (AGENTS.md,
// CLAUDE.md, `.mcp.json`, the dogfood `.jazyk/`) and every other file, while the
// crate's build directories and temporary directories stay writable.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod checkout_guard_tests {
    use super::*;

    #[test]
    fn the_source_checkout_is_never_written_by_a_test() {
        let krate = Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo = krate.parent().unwrap();
        for managed in [
            "AGENTS.md",
            "CLAUDE.md",
            ".mcp.json",
            ".jazyk/ds_main/store.yaml",
        ] {
            assert!(checkout_path(&repo.join(managed)).is_some(), "{managed}");
        }
        assert!(checkout_path(&krate.join("src/lib.rs")).is_some());
        assert!(checkout_path(Path::new("../AGENTS.md")).is_some());
        assert!(checkout_path(&krate.join("target/debug/x")).is_none());
        assert!(checkout_path(&std::env::temp_dir().join("jazyk-x/AGENTS.md")).is_none());
        let probe = repo.join(".jazyk-checkout-guard-probe");
        assert!(std::panic::catch_unwind(|| write(&probe, "x")).is_err());
        assert!(!probe.exists());
        // An in-memory tree is never the checkout.
        let _fs = Scope::enter(&std::collections::BTreeMap::from([(
            "AGENTS.md".to_string(),
            b"x".to_vec(),
        )]));
        assert!(guard_checkout(&repo.join("AGENTS.md"), "write").is_ok());
    }
}
