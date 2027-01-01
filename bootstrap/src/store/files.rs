// The node files: file ids, reading and loading the store, writing whole files,
// and saving the graph. Mirrors docs/compiler/graph.md#node-files.
use super::*;

pub(super) fn yaml_to<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    yaml_read(path).ok().flatten()
}

// A missing file reads as `None`; a file that exists but does not parse is an error
// naming it, never an empty value.
// Mirrors docs/compiler/graph.md#writes-and-unreadable-files.
pub(super) fn yaml_read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let text = match crate::vfs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {}", path.display(), e)),
    };
    if text.trim().is_empty() {
        return Err(format!("{}: empty file", path.display()));
    }
    serde_norway::from_str(&text)
        .map(Some)
        .map_err(|e| format!("{}: {}", path.display(), e))
}

// Fewer items than this are worked through one after another.
#[cfg(not(target_arch = "wasm32"))]
const SIDE_BY_SIDE_MIN: usize = 200;

// `work` over every item, the results in the items' order. A store keeps one small file
// per fact, and opening them one after another is most of a large store's load, so a
// native process shares long lists among threads. An in-memory tree belongs to its
// thread: the browser and a hosted workspace work in place.
pub(super) fn side_by_side<I: Sync, T: Send>(items: &[I], work: impl Fn(&I) -> T + Sync) -> Vec<T> {
    #[cfg(not(target_arch = "wasm32"))]
    if items.len() >= SIDE_BY_SIDE_MIN && !crate::vfs::is_scoped() {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let work = &work;
        return std::thread::scope(|scope| {
            let parts: Vec<_> = items
                .chunks(items.len().div_ceil(threads))
                .map(|part| scope.spawn(move || part.iter().map(work).collect::<Vec<T>>()))
                .collect();
            parts
                .into_iter()
                .flat_map(|part| {
                    part.join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                })
                .collect()
        });
    }
    items.iter().map(work).collect()
}

// A shard read at load: missing reads as empty, unparseable is recorded and reads as
// empty for this load only (the store refuses to write while `errors` is non-empty).
pub(super) fn shard<T: serde::de::DeserializeOwned + Default>(
    path: &Path,
    errors: &mut Vec<String>,
) -> T {
    match yaml_read::<T>(path) {
        Ok(Some(v)) => v,
        Ok(None) => T::default(),
        Err(e) => {
            errors.push(e);
            T::default()
        }
    }
}

// ---- node files ----
// One file per node under graph/<kind>/, named by its file id.
// Mirrors docs/compiler/graph.md#node-files.

// The node kinds a repository commits, as directory names under graph/.
pub const COMMITTED_KINDS: [&str; 6] = [
    "entities",
    "requirements",
    "criteria",
    "views",
    "diagnostics",
    "redirects",
];

// The derived kinds: local, recomputed at load when missing and on every commit.
pub const DERIVED_KINDS: [&str; 2] = ["relationships", "state-machines"];

// The file id of a node id: `:` as `~`, `/` as `+`, lowercase ASCII letters, digits,
// `-`, `_`, `.` kept, every other byte (and a leading `.`) as `%XX` in uppercase hex.
// Reversible, and no two ids fold into one name on a case-insensitive file system.
pub fn file_id(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for (i, b) in id.bytes().enumerate() {
        match b {
            b':' => out.push('~'),
            b'/' => out.push('+'),
            b'.' if i == 0 => out.push_str("%2E"),
            b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

// The node id a file id spells; None for a name `file_id` never writes.
pub fn id_from_file(stem: &str) -> Option<String> {
    let bytes = stem.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'~' => out.push(b':'),
            b'+' => out.push(b'/'),
            b'%' => {
                let hex = stem.get(i + 1..i + 3)?;
                if !hex
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'A'..=b'F').contains(&c))
                {
                    return None;
                }
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 2;
            }
            b @ (b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.') => out.push(b),
            _ => return None,
        }
        i += 1;
    }
    let id = String::from_utf8(out).ok()?;
    (!id.is_empty() && file_id(&id) == stem).then_some(id)
}

// The longest file id written whole; a longer one is shortened to a prefix, `%~`, and
// a hash, and its file carries the full id under `id`.
pub const FILE_ID_MAX: usize = 180;
const FILE_ID_PREFIX: usize = 160;

// 64-bit FNV-1a: fixed by the docs, so a name never changes between builds.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

// The file stem of a node: its file id, or the shortened form past FILE_ID_MAX.
// The second value says whether the file must carry its id.
// Mirrors docs/compiler/graph.md#node-files.
pub fn node_stem(id: &str) -> (String, bool) {
    let full = file_id(id);
    if full.len() <= FILE_ID_MAX {
        return (full, false);
    }
    let b = full.as_bytes();
    let mut cut = FILE_ID_PREFIX;
    if b[cut - 1] == b'%' {
        cut -= 1;
    } else if b[cut - 2] == b'%' {
        cut -= 2;
    }
    (
        format!("{}%~{:016x}", &full[..cut], fnv1a64(id.as_bytes())),
        true,
    )
}

// The content of one redirect file.
#[derive(Clone, Serialize, Deserialize)]
struct RedirectFile {
    to: String,
}

fn load_redirects(out: &Path, errors: &mut Vec<String>) -> BTreeMap<String, String> {
    load_nodes::<RedirectFile>(&out.join("graph/redirects"), errors)
        .into_iter()
        .map(|(id, redirect)| (id, redirect.to))
        .collect()
}

// The id a shortened file carries, read from its content.
fn carried_id(path: &Path) -> Result<String, String> {
    let v: serde_norway::Value =
        yaml_read(path)?.ok_or_else(|| format!("{}: missing", path.display()))?;
    v.get("id")
        .and_then(|i| i.as_str())
        .map(String::from)
        .ok_or_else(|| format!("{}: a shortened file name carries no id", path.display()))
}

// The node files of one kind directory, `(id, path)` in id order. A plain name decodes
// to its id; a shortened one (`%~`) carries it inside and must match its own name. Any
// other name is an error naming the file. Temporary and hidden files are skipped.
fn node_files(dir: &Path, errors: &mut Vec<String>) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let Ok(rd) = crate::vfs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Some(stem) = name.strip_suffix(".yaml") else {
            continue;
        };
        if let Some(id) = id_from_file(stem) {
            out.push((id, e.path()));
            continue;
        }
        if stem.contains("%~") {
            match carried_id(&e.path()) {
                Ok(id) if node_stem(&id).0 == stem => out.push((id, e.path())),
                Ok(id) => errors.push(format!(
                    "{}: carries id {} whose file name differs",
                    e.path().display(),
                    id
                )),
                Err(err) => errors.push(err),
            }
            continue;
        }
        errors.push(format!(
            "{}: the file name spells no node id",
            e.path().display()
        ));
    }
    out.sort();
    out
}

// Every node of one kind directory. Missing reads as empty; a file that does not parse
// is recorded in `errors` (the store then refuses to write). A file starts with the id
// it is named by; one whose `id` names another node is an error too.
// Mirrors docs/compiler/graph.md#node-files.
fn load_nodes<T: serde::de::DeserializeOwned + Send>(
    dir: &Path,
    errors: &mut Vec<String>,
) -> BTreeMap<String, T> {
    let mut nodes = BTreeMap::new();
    let files = node_files(dir, errors);
    let read = side_by_side(&files, |(id, path)| {
        yaml_read::<serde_norway::Value>(path).and_then(|v| {
            let Some(mut v) = v else {
                return Ok(None);
            };
            if let serde_norway::Value::Mapping(m) = &mut v {
                if let Some(carried) = m.remove("id") {
                    if carried.as_str() != Some(id.as_str()) {
                        return Err(format!(
                            "{}: carries id {} but its file name spells {}",
                            path.display(),
                            carried.as_str().unwrap_or("?"),
                            id
                        ));
                    }
                }
            }
            serde_norway::from_value::<T>(v)
                .map(Some)
                .map_err(|e| format!("{}: {}", path.display(), e))
        })
    });
    for ((id, _), read) in files.into_iter().zip(read) {
        match read {
            Ok(Some(v)) => {
                nodes.insert(id, v);
            }
            Ok(None) => {}
            Err(e) => errors.push(e),
        }
    }
    nodes
}

// The nodes of one kind directory as JSON values, for readers outside the store
// (replays seed from a snapshot's graph).
pub fn read_node_values(dir: &Path) -> serde_json::Map<String, serde_json::Value> {
    let mut errors = Vec::new();
    load_nodes::<serde_json::Value>(dir, &mut errors)
        .into_iter()
        .collect()
}

// ---- files beside the graph ----
// The trace links, the component mappings, and the dismissed follow-ups: one file per
// item in folders the store's version does not name, written one at a time and never as
// part of a commit. Mirrors docs/compiler/graph.md#storage-layout.

// Every item of one folder, and the files that do not read.
pub(crate) fn read_side<T: serde::de::DeserializeOwned + Send>(
    dir: &Path,
) -> (BTreeMap<String, T>, Vec<String>) {
    let mut errors = Vec::new();
    let items = load_nodes(dir, &mut errors);
    (items, errors)
}

pub(crate) fn side_file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{}.yaml", node_stem(id).0))
}

pub(crate) fn write_side<T: Serialize>(dir: &Path, id: &str, item: &T) -> Result<(), String> {
    let path = side_file(dir, id);
    write_yaml(&path, &node_value(id, item))
        .map_err(|e| format!("cannot write {}: {}", path.display(), e))
}

// Whether the item was there.
pub(crate) fn remove_side(dir: &Path, id: &str) -> Result<bool, String> {
    let path = side_file(dir, id);
    match crate::vfs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot delete {}: {}", path.display(), e)),
    }
}

// Change files beside the graph under the commit lock, against the store as it stands.
// A store this release must not write refuses, like every other write.
pub fn with_store_lock<T>(
    out: &Path,
    change: impl FnOnce(&Store) -> Result<T, String>,
) -> Result<T, String> {
    let _lock = FileLock::acquire(out);
    let store = Store::load(out);
    if let Some(why) = store.refusal() {
        return Err(why);
    }
    stamp(out)?;
    change(&store)
}

// A set nobody compiled names no version, and a build archives a folder that holds a
// graph and names none. Mirrors docs/compiler/graph.md#store-version.
fn stamp(out: &Path) -> Result<(), String> {
    if disk_version(out)?.is_some() {
        return Ok(());
    }
    if crate::layout::graph_dir(out).vis_dir() {
        return Err(format!(
            "store-version: {} holds a graph and names no store version; a build archives it",
            out.display()
        ));
    }
    let path = crate::layout::store_file(out);
    write_yaml(
        &path,
        &super::status::StoreFile {
            version: STORE_VERSION,
        },
    )
    .map_err(|e| format!("cannot write {}: {}", path.display(), e))
}

// A node as its file holds it: `id` first, then its own fields.
// Mirrors docs/compiler/graph.md#node-files.
fn node_value<T: Serialize>(id: &str, node: &T) -> serde_norway::Value {
    let mut m = serde_norway::Mapping::new();
    m.insert("id".into(), id.into());
    if let Ok(serde_norway::Value::Mapping(fields)) = serde_norway::to_value(node) {
        m.extend(fields);
    }
    serde_norway::Value::Mapping(m)
}

// A node without its generation markers: what its file holds, so what its write
// fingerprints. The markers stay in memory. Mirrors docs/compiler/graph.md#node-files.
trait Marked: Clone {
    fn unmarked(&self) -> Cow<'_, Self> {
        Cow::Borrowed(self)
    }
}

macro_rules! marked {
    ($($t:ty),*) => {$(
        impl Marked for $t {
            fn unmarked(&self) -> Cow<'_, Self> {
                if self.created.is_none() && self.updated.is_none() {
                    return Cow::Borrowed(self);
                }
                let mut n = self.clone();
                n.created = None;
                n.updated = None;
                Cow::Owned(n)
            }
        }
    )*};
}
marked!(Entity, Requirement, Criterion, View, Diagnostic);
impl Marked for Relationship {}
impl Marked for StateMachine {}
impl Marked for RedirectFile {}
impl Marked for Tombstone {}

// Write every node of one kind whose bytes changed; return the files of nodes that
// left the graph, for the caller to delete after every write landed. The markers are
// taken out as `node_value` takes them.
fn save_kind<'a, T: Serialize + Marked + 'a>(
    dir: &Path,
    nodes: impl Iterator<Item = (&'a String, std::borrow::Cow<'a, T>)>,
) -> Vec<PathBuf> {
    let mut ids: BTreeSet<&String> = BTreeSet::new();
    for (id, node) in nodes {
        let node = node.as_ref().unmarked();
        let path = dir.join(format!("{}.yaml", node_stem(id).0));
        write_tracked(&path, id, node.as_ref(), || node_value(id, node.as_ref()));
        ids.insert(id);
    }
    node_files(dir, &mut Vec::new())
        .into_iter()
        .filter(|(id, _)| !ids.contains(id))
        .map(|(_, path)| path)
        .collect()
}

fn borrowed<'a, T: Clone>((id, n): (&'a String, &'a T)) -> (&'a String, Cow<'a, T>) {
    (id, Cow::Borrowed(n))
}

// Write a node file or doc record through `write_yaml`, unless the file still holds
// what this process last wrote or verified there from a value with the same
// fingerprint: then its bytes already equal the serialized value, and the save skips
// serializing it. Mirrors docs/compiler/graph.md#writes-and-unreadable-files.
pub(super) fn write_tracked<T: Serialize, V: Serialize>(
    path: &Path,
    key: &str,
    source: &T,
    value: impl FnOnce() -> V,
) {
    let fp = written::fingerprint(key, source);
    if fp.is_some_and(|fp| written::holds(path, fp)) {
        return;
    }
    #[cfg(test)]
    SERIALIZED.with(|n| n.set(n.get() + 1));
    let r = write_yaml(path, &value());
    match (&r, fp) {
        (Ok(()), Some(fp)) => written::remember(path, fp),
        _ => written::forget(path),
    }
    report_write(path, r);
}

// The node files and doc records this thread serialized, for the tests to count.
#[cfg(test)]
thread_local! {
    pub(super) static SERIALIZED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// What this process last wrote to or found in each node file and doc record: the
// fingerprint of the value the bytes serialize, and the file's identity (length,
// modification time, inode) then. Any other write to the file replaces its inode or
// moves its time, so a file whose identity still matches holds those bytes. An
// in-memory tree keeps none: its reads cost no disk.
pub(super) mod written {
    use serde::Serialize;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{LazyLock, Mutex};

    #[derive(Clone, Copy, PartialEq)]
    pub(in crate::store) struct Identity {
        len: u64,
        modified: std::time::SystemTime,
        inode: u64,
    }

    static SEEN: LazyLock<Mutex<HashMap<PathBuf, (u128, Identity)>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    // The highest generation each run file names, with the file it was read from.
    static FLOORS: LazyLock<Mutex<HashMap<PathBuf, (u64, Identity)>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    pub(in crate::store) fn tracked() -> bool {
        cfg!(not(target_arch = "wasm32")) && !crate::vfs::is_scoped()
    }

    pub(in crate::store) fn identity(path: &Path) -> Option<Identity> {
        if !tracked() {
            return None;
        }
        let m = std::fs::metadata(path).ok()?;
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(&m);
        #[cfg(not(unix))]
        let inode = 0;
        Some(Identity {
            len: m.len(),
            modified: m.modified().ok()?,
            inode,
        })
    }

    struct HashWriter(siphasher::sip128::SipHasher13);
    impl std::io::Write for HashWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            std::hash::Hasher::write(&mut self.0, buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    // A 128-bit hash of the key and the value's JSON form: equal fingerprints mean
    // equal values, so equal serialized bytes.
    pub(in crate::store) fn fingerprint<T: Serialize>(key: &str, value: &T) -> Option<u128> {
        use siphasher::sip128::Hasher128;
        if !tracked() {
            return None;
        }
        let mut w = HashWriter(siphasher::sip128::SipHasher13::new());
        std::hash::Hasher::write(&mut w.0, key.as_bytes());
        std::hash::Hasher::write_u8(&mut w.0, 0);
        serde_json::to_writer(&mut w, value).ok()?;
        Some(w.0.finish128().as_u128())
    }

    pub(in crate::store) fn holds(path: &Path, fp: u128) -> bool {
        let Some(seen) = SEEN.lock().unwrap().get(path).copied() else {
            return false;
        };
        seen.0 == fp && identity(path) == Some(seen.1)
    }

    pub(super) fn remember(path: &Path, fp: u128) {
        match identity(path) {
            Some(id) => {
                SEEN.lock().unwrap().insert(path.to_path_buf(), (fp, id));
            }
            None => forget(path),
        }
    }

    pub(super) fn forget(path: &Path) {
        if tracked() {
            SEEN.lock().unwrap().remove(path);
        }
    }

    pub(in crate::store) fn floor(path: &Path) -> Option<u64> {
        let (floor, file) = FLOORS.lock().unwrap().get(path).copied()?;
        (identity(path) == Some(file)).then_some(floor)
    }

    // `file` is what stood there before the read that found `floor`.
    pub(in crate::store) fn set_floor(path: &Path, file: Option<Identity>, floor: u64) {
        if let Some(file) = file {
            (FLOORS.lock().unwrap()).insert(path.to_path_buf(), (floor, file));
        }
    }
}

// Copy a directory tree, for snapshots.
fn copy_tree(from: &Path, to: &Path) {
    let Ok(rd) = crate::vfs::read_dir(from) else {
        return;
    };
    if crate::vfs::create_dir_all(to).is_err() {
        return;
    }
    for e in rd.flatten() {
        let p = e.path();
        let target = to.join(e.file_name());
        if p.vis_dir() {
            copy_tree(&p, &target);
        } else if p.extension().and_then(|x| x.to_str()) == Some("yaml") {
            crate::vfs::copy(&p, &target).ok();
        }
    }
}

// A file whose bytes already match is left in place, so a save rewrites only what
// changed. The bytes end in one newline. Mirrors docs/compiler/graph.md#writes-and-unreadable-files.
pub(super) fn write_yaml<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let body = serde_norway::to_string(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    // Every file says what it is: two fixed comment lines chosen by its path.
    // Mirrors docs/compiler/jazyk-folder.md#every-file-begins-with-what-it-is.
    let mut text = super::v5::header_for(path).unwrap_or_default() + &body;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    if crate::vfs::read(path).is_ok_and(|on_disk| on_disk == text.as_bytes()) {
        return Ok(());
    }
    write_atomic(path, text.as_bytes())
}

// The same write for a local file kept outside the store's own shards.
pub(crate) fn write_local_yaml<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    write_yaml(path, value)
}

// Write through a sibling temporary file renamed into place, so a reader or a crash
// never sees a half-written file. Mirrors docs/compiler/graph.md#writes-and-unreadable-files.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        crate::vfs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{}.{}.tmp", name, crate::sys::process_id()));
    write_durable(&tmp, bytes)?;
    // Native executable and private files retain their mode across replacement.
    #[cfg(not(target_arch = "wasm32"))]
    if !crate::vfs::is_scoped() {
        if let Ok(metadata) = std::fs::metadata(path) {
            if let Err(e) = std::fs::set_permissions(&tmp, metadata.permissions()) {
                crate::vfs::remove_file(&tmp).ok();
                return Err(e);
            }
        }
    }
    #[cfg(windows)]
    let renamed = if crate::vfs::is_scoped() {
        crate::vfs::rename(&tmp, path)
    } else {
        rename_write_through(&tmp, path)
    };
    #[cfg(not(windows))]
    let renamed = crate::vfs::rename(&tmp, path);
    if let Err(e) = renamed {
        crate::vfs::remove_file(&tmp).ok();
        return Err(e);
    }
    if let Some(parent) = path.parent() {
        TOUCHED_DIRS.with(|t| t.borrow_mut().insert(parent.to_path_buf()));
    }
    Ok(())
}

#[cfg(windows)]
fn rename_write_through(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    #[cfg(test)]
    crate::vfs::guard_checkout(to, "rename")?;
    // Both filenames are siblings. Canonicalizing their parent yields an
    // absolute extended Windows path and preserves the final filenames.
    let parent = to
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let wide = |path: &Path| {
        parent
            .join(path.file_name().unwrap())
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let from = wide(from);
    let to = wide(to);
    // The two buffers are NUL-terminated and live throughout the Win32 call.
    if unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

// The directories renames landed in since the last flush.
thread_local! {
    pub(super) static TOUCHED_DIRS: std::cell::RefCell<BTreeSet<PathBuf>> =
        const { std::cell::RefCell::new(BTreeSet::new()) };
}

// A temporary file's bytes reach the disk before the rename publishes them, so a crash
// never leaves a renamed file empty. An in-memory tree has no disk.
// Mirrors docs/compiler/graph.md#writes-and-unreadable-files.
pub(super) fn write_durable(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    if !crate::vfs::is_scoped() {
        use std::io::Write;
        #[cfg(test)]
        crate::vfs::guard_checkout(path, "write")?;
        let mut f = std::fs::File::create(path)?;
        let written = f.write_all(bytes).and_then(|()| sync_file(&f));
        if let Err(e) = written {
            drop(f);
            std::fs::remove_file(path).ok();
            return Err(e);
        }
        return Ok(());
    }
    crate::vfs::write(path, bytes)
}

// fsync. On Apple platforms `sync_all` issues F_FULLFSYNC, a drive cache flush per
// file; plain fsync gives the same ordering against a crash of the system.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn sync_file(f: &std::fs::File) -> std::io::Result<()> {
    #[cfg(target_vendor = "apple")]
    {
        use std::os::fd::AsRawFd;
        if unsafe { libc::fsync(f.as_raw_fd()) } == 0 {
            return Ok(());
        }
        Err(std::io::Error::last_os_error())
    }
    #[cfg(not(target_vendor = "apple"))]
    f.sync_all()
}

// Flush the directories renames landed in, so the renames themselves survive a crash.
// Windows has no directory handle to flush; an in-memory tree has no disk.
pub(super) fn sync_touched_dirs() {
    let dirs = TOUCHED_DIRS.with(|t| std::mem::take(&mut *t.borrow_mut()));
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    if !crate::vfs::is_scoped() {
        for d in dirs {
            if let Ok(f) = std::fs::File::open(&d) {
                if let Err(e) = sync_file(&f) {
                    eprintln!("[jazyk] error: cannot flush {}: {}", d.display(), e);
                }
            }
        }
    }
    #[cfg(not(all(unix, not(target_arch = "wasm32"))))]
    drop(dirs);
}

// The stored record of one document, as the last build left it; None when the
// document never reconciled or its record does not read.
pub fn stored_doc(out: &Path, rel: &str) -> Option<DocRecord> {
    let mut rec: DocRecord = yaml_to(&crate::layout::source_file(out, rel))
        .or_else(|| yaml_to(&out.join("docs").join(format!("{}.yaml", rel))))?;
    if let Ok(Some(build)) = yaml_read::<BuildFile>(&crate::layout::build_file(out)) {
        if let Some(h) = build.docs.get(rel) {
            rec.content_hash = h.clone();
        }
    }
    fill_section_lines(&mut rec);
    Some(rec)
}

// The sources of the requirements naming each entity: the mentions a commit adds by
// reference. Mirrors docs/compiler/graph.md#derived-data.
pub(super) fn reference_sources(graph: &Graph) -> BTreeMap<String, Vec<SourceRef>> {
    let mut out: BTreeMap<String, Vec<SourceRef>> = BTreeMap::new();
    for r in graph.requirements.values() {
        for src in &r.sources {
            for e in &r.entities {
                let list = out.entry(e.clone()).or_default();
                if !list.contains(src) {
                    list.push(src.clone());
                }
            }
        }
    }
    out
}

// The mentions of the entities that list one a requirement gives too.
fn listed_twice(graph: &Graph) -> BTreeMap<String, Vec<SourceRef>> {
    let given = reference_sources(graph);
    let twice = |(id, e): &(&String, &Entity)| {
        let given = given.get(*id);
        given.is_some_and(|given| e.mentions.iter().any(|m| given.contains(m)))
    };
    let entities = graph.entities.iter().filter(twice);
    entities
        .map(|(id, e)| (id.clone(), e.mentions.clone()))
        .collect()
}

impl Store {
    // The mentions each entity states itself, which are the ones its file lists.
    // Mirrors docs/compiler/graph.md#node-files.
    pub(crate) fn own_mentions(&self) -> BTreeMap<&String, Vec<&SourceRef>> {
        let given = reference_sources(&self.graph);
        let entities = self.graph.entities.iter();
        entities
            .map(|(id, e)| {
                let given = given.get(id).map(Vec::as_slice).unwrap_or(&[]);
                let own = e.mentions.iter().filter(|m| !given.contains(m));
                (id, own.collect())
            })
            .collect()
    }
}

// Whether a text names an entity: its name or an alias, word for word.
pub(crate) fn names_entity(text: &str, entity: &Entity) -> bool {
    let words = |s: &str| -> String {
        let words = s
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty());
        words.map(|w| format!("{} ", w.to_lowercase())).collect()
    };
    let text = format!(" {}", words(text));
    let holds = |name: &str| {
        let name = words(name);
        let name = name.trim_end();
        !name.is_empty()
            && [" ", "s ", "es "]
                .iter()
                .any(|end| text.contains(&format!(" {name}{end}")))
    };
    std::iter::once(&entity.name)
        .chain(&entity.aliases)
        .any(|name| holds(name))
}

impl Store {
    // The entities a requirement lists that its old sentence names and the new one does
    // not, each with its name. Mirrors docs/compiler/follow-ups.md#edit-replies.
    pub fn unnamed(
        &self,
        requirement: &Requirement,
        was: &str,
        now: &str,
    ) -> Vec<(String, String)> {
        let listed = requirement.entities.iter().filter_map(|id| {
            let entity = self.graph.entities.get(self.resolve_id(id))?;
            let gone = names_entity(was, entity) && !names_entity(now, entity);
            gone.then(|| (id.clone(), entity.name.clone()))
        });
        listed.collect()
    }

    // The mentions entities had only through a requirement, `borrowed` before a commit,
    // that no requirement gives them after it. One whose sentence is gone goes, unless it
    // is all that holds the entity. One whose sentence stands goes when a requirement
    // dropped the entity, and the sentence does not name it, or when a requirement gives
    // the entity a quote that holds it.
    // Mirrors docs/compiler/graph.md#derived-data.
    pub(super) fn release_mentions(&mut self, borrowed: &BTreeMap<String, Vec<SourceRef>>) {
        let live = reference_sources(&self.graph);
        let mut released: Vec<(String, Vec<SourceRef>)> = Vec::new();
        for (id, had) in borrowed {
            // An absorbed entity's mentions went to the one that stands for it now.
            let id = self.resolve_id(id);
            let has = live.get(id).map(Vec::as_slice).unwrap_or(&[]);
            let Some(entity) = self.graph.entities.get(id).filter(|_| had != has) else {
                continue;
            };
            let stands = |m: &&SourceRef| self.quote_locates(&m.doc, &m.section, &m.quote);
            let lent = had
                .iter()
                .filter(|m| !has.contains(m) && entity.mentions.contains(m));
            let (standing, mut gone): (Vec<&SourceRef>, Vec<&SourceRef>) = lent.partition(stands);
            let held = || {
                entity.provenance.is_some()
                    || !entity.attributes.is_empty()
                    || (entity.mentions.iter()).any(|m| !gone.contains(&m) && stands(&m))
                    || !self.requirements_referencing(id).is_empty()
                    || (self.graph.entities.values()).any(|e| e.parent.as_deref() == Some(id))
            };
            if !gone.is_empty() && !held() {
                gone.clear();
            }
            let grown = |m: &SourceRef| {
                has.iter().any(|s| {
                    (&s.doc, &s.section) == (&m.doc, &m.section)
                        && text_contains(&s.quote, &m.quote)
                })
            };
            gone.extend(standing.into_iter().filter(|m| {
                grown(m)
                    || !names_entity(&m.quote, entity)
                        && (self.graph.requirements.values()).any(|r| r.sources.contains(m))
            }));
            if !gone.is_empty() {
                released.push((id.to_string(), gone.into_iter().cloned().collect()));
            }
        }
        for (id, lost) in released {
            if let Some(entity) = self.graph.entities.get_mut(&id) {
                entity.mentions.retain(|m| !lost.contains(m));
            }
        }
    }

    // The mention documents reconstructed from the saved entity and requirement files.
    // Lookalike scoring uses these even while a changeset changes the references.
    pub(crate) fn persisted_mention_docs(&self) -> BTreeMap<String, BTreeSet<String>> {
        let by_reference = reference_sources(&self.graph);
        let quotes = QuoteChecks::new(&self.docs);
        self.graph
            .entities
            .iter()
            .map(|(id, entity)| {
                let refs = by_reference.get(id).map(Vec::as_slice).unwrap_or(&[]);
                let mut docs: BTreeSet<_> = entity
                    .mentions
                    .iter()
                    .filter(|source| !refs.contains(source))
                    .map(|source| source.doc.clone())
                    .collect();
                for source in refs {
                    if !docs.contains(&source.doc) && !quotes.stale(source) {
                        docs.insert(source.doc.clone());
                    }
                }
                (id.clone(), docs)
            })
            .collect()
    }
}

// The canonical order of an entity's mentions: the ones it states itself first, in
// their stated order, then the ones requirements add by reference, in document order
// (link level from the stamped roots, then path, then position).
// The same order holds in memory and after a load. With `add`, the by-reference
// mentions an entity file leaves out come back; a source whose section is known and no
// longer holds its quote is stale and stays out, as the sweep would prune it.
// Mirrors docs/compiler/graph.md#node-files.
pub(super) fn normalize_mentions(
    graph: &mut Graph,
    docs: &BTreeMap<String, DocRecord>,
    roots: &[String],
    add: bool,
) {
    // Link levels cost a pass over every section's links: computed once, and only when
    // some entity holds by-reference mentions from more than one document.
    let levels: std::cell::OnceCell<BTreeMap<String, usize>> = std::cell::OnceCell::new();
    let level = |doc: &str| -> usize {
        levels
            .get_or_init(|| crate::derive::doc_levels_in(docs, roots))
            .get(doc)
            .copied()
            .unwrap_or(usize::MAX)
    };
    let quotes = QuoteChecks::new(docs);
    let place = |m: &SourceRef, several_docs: bool| -> (usize, String, usize, usize, String) {
        let sec = docs.get(&m.doc).and_then(|d| d.sections.get(&m.section));
        let line = sec.map(|s| s.lines[0]).unwrap_or(usize::MAX);
        let at = quotes.position(m).flatten().unwrap_or(usize::MAX);
        let lv = if several_docs { level(&m.doc) } else { 0 };
        (lv, m.doc.clone(), line, at, m.quote.clone())
    };
    let by_reference = reference_sources(graph);
    for (id, e) in graph.entities.iter_mut() {
        let derived = by_reference.get(id).map(Vec::as_slice).unwrap_or(&[]);
        let (own, mut by_ref): (Vec<SourceRef>, Vec<SourceRef>) = std::mem::take(&mut e.mentions)
            .into_iter()
            .partition(|m| !derived.contains(m));
        if add {
            for src in derived {
                if !by_ref.contains(src) && !quotes.stale(src) {
                    by_ref.push(src.clone());
                }
            }
        }
        let several_docs = by_ref.iter().any(|m| m.doc != by_ref[0].doc);
        by_ref.sort_by_cached_key(|m| place(m, several_docs));
        e.mentions = own;
        e.mentions.extend(by_ref);
    }
}

// Set the local generation markers on every node that has an entry.
fn apply_markers(graph: &mut Graph, markers: &Markers) {
    macro_rules! mark {
        ($map:expr) => {
            for (id, n) in $map.iter_mut() {
                if let Some((c, u)) = markers.get(id) {
                    n.created = c.clone();
                    n.updated = u.clone();
                }
            }
        };
    }
    mark!(graph.entities);
    mark!(graph.requirements);
    mark!(graph.criteria);
    mark!(graph.views);
    mark!(graph.diagnostics);
}

// A store write that failed is reported with its path, never dropped.
pub(super) fn report_write(path: &Path, r: std::io::Result<()>) {
    if let Err(e) = r {
        eprintln!("[jazyk] error: cannot write {}: {}", path.display(), e);
    }
}

// The graph as a batch saw it: the shards and status.yaml copied under the set's log
// directory, snapshots/<label>/, once per batch, for replays to seed from. Written only
// when `jazyk compile --record` asked for it. Mirrors docs/compiler/sessions.md#snapshots.
// A hosted workspace keeps none (docs/compiler/hosted-runtime.md#workspace-snapshots).
pub fn snapshot_graph(out: &Path, label: &str) {
    if !crate::vfs::host_logs() || !crate::logs::recording() {
        return;
    }
    let dir = crate::layout::snapshots_dir(out).join(label.replace(['/', ':'], "_"));
    if dir.vexists() {
        return;
    }
    let g = out.join("graph");
    if !g.vis_dir() {
        return;
    }
    copy_tree(&g, &dir.join("graph"));
    crate::vfs::copy(out.join("status.yaml"), dir.join("status.yaml")).ok();
    for d in STATUS_DIRS {
        if out.join(d).vis_dir() {
            copy_tree(&out.join(d), &dir.join(d));
        }
    }
    crate::vfs::copy(out.join(BUILD_FILE), dir.join(BUILD_FILE)).ok();
}

impl Store {
    fn stable_metadata<T>(out: &Path, read: impl FnOnce() -> Option<T>) -> Option<T> {
        let redo = super::recovery::redo_path(out);
        if commit_in_progress(out) || crate::vfs::exists(&redo) {
            return None;
        }
        let generation = read_generation(out);
        let version = disk_version(out).ok()?;
        if !version.is_none_or(readable_version) {
            return None;
        }
        let metadata = read()?;
        (!crate::vfs::exists(&redo)
            && !commit_in_progress(out)
            && read_generation(out) == generation)
            .then_some(metadata)
    }

    // A definite structural refusal can read only the requested canonical
    // shards. Aliases, missing or unreadable shards, and a moving store go
    // through ordinary admission, which also checks release and readiness.
    pub(crate) fn committed_binding_mismatches(
        out: &Path,
        entity: &str,
        requirements: &[&str],
    ) -> Option<Vec<usize>> {
        Self::stable_metadata(out, || {
            if disk_version(out).ok()? != Some(STORE_VERSION) || !entity.starts_with("ent:") {
                return None;
            }
            let canonical = |id: &str, kind: &str| {
                let name = format!("{}.yaml", node_stem(id).0);
                let graph = out.join("graph");
                if yaml_read::<RedirectFile>(&graph.join("redirects").join(&name))
                    .ok()?
                    .is_some()
                {
                    return None;
                }
                let node =
                    yaml_read::<serde_norway::Value>(&graph.join(kind).join(&name)).ok()??;
                (node.get("id")?.as_str()? == id).then_some(node)
            };

            let owner = canonical(entity, "entities")?;
            serde_norway::from_value::<Entity>(owner).ok()?;
            let mut mismatches = Vec::new();
            for (index, id) in requirements.iter().enumerate() {
                if !id.starts_with("req:") {
                    return None;
                }
                let node = canonical(id, "requirements")?;
                let requirement = serde_norway::from_value::<Requirement>(node).ok()?;
                let lead = requirement.entities.first()?;
                if lead != entity {
                    let lead_node = canonical(lead, "entities")?;
                    serde_norway::from_value::<Entity>(lead_node).ok()?;
                    mismatches.push(index);
                }
            }
            Some(mismatches)
        })
    }

    pub(crate) fn committed_redirects(out: &Path) -> BTreeMap<String, String> {
        Self::stable_metadata(out, || {
            let mut errors = Vec::new();
            let redirects = load_redirects(out, &mut errors);
            errors.is_empty().then_some(redirects)
        })
        .unwrap_or_else(|| Self::load(out).graph.redirects)
    }

    pub fn load(out: &Path) -> Store {
        // The browser engine's tree changes only through its own writes: a load of an
        // unchanged tree is the last one's copy (docs/frontends/wasm.md#filesystem).
        #[cfg(target_arch = "wasm32")]
        {
            thread_local! {
                static LAST: std::cell::RefCell<std::collections::BTreeMap<PathBuf, (u64, Store)>> =
                    const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
            }
            let now = crate::vfs::memory_generation();
            if let Some(store) = LAST.with(|l| {
                l.borrow()
                    .get(out)
                    .filter(|(g, _)| *g == now)
                    .map(|(_, s)| s.clone())
            }) {
                return store;
            }
            let store = Self::load_uncached(out, true);
            let now = crate::vfs::memory_generation();
            LAST.with(|l| {
                let mut l = l.borrow_mut();
                l.retain(|_, (g, _)| *g == now);
                l.insert(out.to_path_buf(), (now, store.clone()));
            });
            store
        }
        #[cfg(not(target_arch = "wasm32"))]
        Self::load_uncached(out, true)
    }

    pub(crate) fn load_read_only(out: &Path) -> Store {
        Self::load_uncached(out, false)
    }

    pub(crate) fn matches_committed_generation(out: &Path, generation: u64) -> bool {
        !commit_in_progress(out)
            && !crate::vfs::exists(&super::recovery::redo_path(out))
            && read_generation(out) == generation
            && !commit_in_progress(out)
    }

    fn load_uncached(out: &Path, recover: bool) -> Store {
        // A newer store reads as empty and read-only, never as a mix of its files.
        // Mirrors docs/compiler/graph.md#store-version.
        if let Some(why) = newer_store(out) {
            return Store {
                out: out.to_path_buf(),
                load_errors: vec![why],
                ..Default::default()
            };
        }
        let redo = super::recovery::redo_path(out);
        if recover && crate::vfs::exists(&redo) && !commit_in_progress(out) {
            if let Err(error) = Self::recover_redo(out) {
                return Store {
                    out: out.into(),
                    load_errors: vec![error],
                    ..Default::default()
                };
            }
        }
        // Readers never take the lock. A read counts when no commit was in progress at
        // its start or its end and the generation held still across it; otherwise it
        // waits and retries. A store that never holds still within the wait loads
        // read-only with a `store-busy` error, never as a mix of two commits.
        // A store of another version reads as empty; only a build archives it.
        // Mirrors docs/compiler/graph.md#concurrency and #store-version.
        let started = crate::sys::Instant::now();
        let mut attempts = 0u32;
        let store = loop {
            if !commit_in_progress(out) {
                let before = read_generation(out);
                let store = Self::load_once(out, true);
                if !commit_in_progress(out) && read_generation(out) == before {
                    if !recover && crate::vfs::exists(&redo) {
                        return Store {
                            out: out.into(),
                            load_errors: vec!["store-busy: pending commit recovery".into()],
                            ..Default::default()
                        };
                    }
                    break store;
                }
            }
            attempts += 1;
            let wait = read_wait();
            if started.elapsed() >= wait || (cfg!(target_arch = "wasm32") && attempts >= 4) {
                let mut store = Self::load_once(out, true);
                store.load_errors.insert(
                    0,
                    format!(
                        "store-busy: {} kept changing for {} ms of reads ({} attempts); retry once its commit finishes",
                        out.display(),
                        wait.as_millis(),
                        attempts
                    ),
                );
                break store;
            }
            crate::sys::sleep(std::time::Duration::from_millis(
                u64::from(attempts.min(10)) * 10,
            ));
        };
        for e in &store.load_errors {
            eprintln!("[jazyk] error: {} did not load: {}", out.display(), e);
        }
        if !readable_version(store.status.version) {
            return Store {
                out: out.to_path_buf(),
                ..Default::default()
            };
        }
        store
    }

    // The build's opening: an out directory whose status.yaml lacks the version or
    // carries another one is archived whole to `<out>.bak` (an earlier archive is
    // replaced) and the store starts empty. Mirrors docs/compiler/graph.md#store-version.
    pub fn open_for_build(out: &Path) -> Store {
        // A store file that does not parse is a broken file, not another version: the
        // store is read-only and nothing is archived. A newer store is never archived
        // either: this binary cannot read it and must not lose it.
        // Mirrors docs/compiler/graph.md#store-version.
        let version = match disk_version(out) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[jazyk] error: {}; the store stays read-only", e);
                return Store {
                    out: out.to_path_buf(),
                    load_errors: vec![e],
                    ..Default::default()
                };
            }
        };
        if version.is_some_and(|v| v > STORE_VERSION) {
            let why = newer_refusal(out, version.unwrap_or(0));
            eprintln!("[jazyk] error: {}", why);
            return Store {
                out: out.to_path_buf(),
                load_errors: vec![why],
                ..Default::default()
            };
        }
        let legacy_files =
            version.is_none() && (out.join("graph").vis_dir() || out.join("status.yaml").vexists());
        if version.is_some_and(|v| !readable_version(v)) || legacy_files {
            let v = version.unwrap_or(0);
            let archive = crate::layout::archive_dir(out, v);
            crate::vfs::remove_dir_all(&archive).ok();
            if let Some(parent) = archive.parent() {
                crate::vfs::create_dir_all(parent).ok();
            }
            match crate::vfs::rename(out, &archive) {
                Ok(()) => eprintln!(
                    "[jazyk] store version {} is not {}; archived {} to {} and starting empty",
                    v,
                    STORE_VERSION,
                    out.display(),
                    archive.display()
                ),
                Err(e) => {
                    let why = format!(
                        "could not archive {} to {}: {}",
                        out.display(),
                        archive.display(),
                        e
                    );
                    eprintln!("[jazyk] error: {}; the store stays read-only", why);
                    return Store {
                        out: out.to_path_buf(),
                        load_errors: vec![why],
                        ..Default::default()
                    };
                }
            }
            return Store {
                out: out.to_path_buf(),
                ..Default::default()
            };
        }
        let mut store = Self::load(out);
        // A version 6 store preserves authored views and discards automatic projections.
        // Mirrors
        // docs/compiler/graph.md#store-version.
        if store.status.version == UPGRADABLE_VERSION && store.load_errors.is_empty() {
            let flock = FileLock::acquire(out);
            if flock.busy() {
                return store;
            }
            let scopes: std::collections::BTreeMap<String, String> = store
                .graph
                .entities
                .iter()
                .map(|(id, e)| (id.clone(), e.scope.clone()))
                .collect();
            for v in store.graph.views.values_mut() {
                v.authored
                    .entry("purpose".into())
                    .or_insert_with(|| serde_json::json!(v.title));
                let target = if ["state", "timing"].contains(&v.kind.as_str()) {
                    v.members.first().cloned()
                } else {
                    v.query.as_ref().and_then(|q| q.parent.clone())
                }
                .unwrap_or_else(|| {
                    v.members
                        .iter()
                        .find_map(|id| scopes.get(id))
                        .map(|scope| crate::store::scope_root_target(scope))
                        .unwrap_or_else(|| "scope:public".into())
                });
                v.authored
                    .entry("area".into())
                    .or_insert_with(|| serde_json::json!({"target":target,"extent":"selection"}));
                if v.provenance.is_none() {
                    v.provenance = Some(Provenance::Derived {
                        from: v.members.clone(),
                        reasoning: "Preserved an authored diagram during version-6 upgrade".into(),
                    });
                }
            }
            store.status.version = STORE_VERSION;
            store.persist();
            for (id, error) in crate::render::render_all(&store, out).failed {
                eprintln!("[jazyk] diagram {}: {}", id, error);
            }
            let _ledger_lock = crate::gen::Ledger::lock(out);
            let ledger = crate::gen::Ledger::load(out);
            if ledger.unreadable.is_none() {
                let _ = ledger.save(out);
            }

            eprintln!(
                "[jazyk] upgraded {} from store version {} to {}",
                out.display(),
                UPGRADABLE_VERSION,
                STORE_VERSION
            );
        }
        store
    }

    fn load_once(out: &Path, derive_findings: bool) -> Store {
        let g = out.join("graph");
        let mut errors: Vec<String> = Vec::new();
        // A version 4 store keeps its status in status.yaml and its files at the top of
        // the set; it loads as it is and the next build's opening rewrites it.
        let legacy = !crate::layout::store_file(out).vexists()
            && crate::layout::legacy_status_file(out).vexists();
        let derived = |kind: &str| {
            if legacy {
                g.join(kind)
            } else {
                crate::layout::derived_node_dir(out, kind)
            }
        };
        let mut views: BTreeMap<String, View> = load_nodes(&g.join("views"), &mut errors);
        views.retain(|_, v| !v.default);
        let status = if legacy {
            read_status(out, &mut errors)
        } else {
            let version =
                match yaml_read::<super::status::StoreFile>(&crate::layout::store_file(out)) {
                    Ok(v) => v.map(|f| f.version).unwrap_or(STORE_VERSION),
                    Err(e) => {
                        errors.push(e);
                        0
                    }
                };
            Status {
                version,
                ..Default::default()
            }
        };
        let mut store = Store {
            out: out.to_path_buf(),
            graph: Graph {
                entities: load_nodes(&g.join("entities"), &mut errors),
                requirements: load_nodes(&g.join("requirements"), &mut errors),
                criteria: load_nodes(&g.join("criteria"), &mut errors),
                views,
                relationships: load_nodes(&derived("relationships"), &mut errors),
                state_machines: load_nodes(&derived("state-machines"), &mut errors),
                diagnostics: load_nodes(&g.join("diagnostics"), &mut errors),
                redirects: load_redirects(out, &mut errors),
            },
            docs: BTreeMap::new(),
            status,
            decisions: Decisions::default(),
            tombstones: load_nodes(&g.join("tombstones"), &mut errors),
            align: Default::default(),
            load_errors: Vec::new(),
            listed: BTreeMap::new(),
        };
        if !legacy {
            let (decisions, lookalikes) = super::v5::load_decisions(out, &mut errors);
            store.decisions = decisions;
            store.status.lookalikes = lookalikes;
            let run = super::v5::load_run(out, &mut errors);
            store.status.changes = run.changes;
            store.status.parked = run.parked;
            store.status.alignment =
                match yaml_read::<Vec<DocAlignment>>(&crate::layout::alignment_file(out)) {
                    Ok(alignment) => alignment.unwrap_or(run.alignment),
                    Err(error) => {
                        errors.push(error);
                        run.alignment
                    }
                };
            store.settle_placements();
            store.status.reevaluate = run.reevaluate;
            store.status.reevaluate_sources = run.reevaluate_sources;
            store.status.roots = run.roots;
        }
        // The local half of the status. Mirrors docs/compiler/graph.md#the-generation.
        let build: BuildFile = if legacy {
            shard(&out.join(BUILD_FILE), &mut errors)
        } else {
            shard(&crate::layout::build_file(out), &mut errors)
        };
        let docs_dir = if legacy {
            out.join("docs")
        } else {
            crate::layout::sources_dir(out)
        };
        let mut files = Vec::new();
        collect_yaml(&docs_dir, &mut files);
        for f in files {
            if let Ok(rel) = f.strip_prefix(&docs_dir) {
                let doc = rel.to_string_lossy().replace('\\', "/");
                let doc = doc.strip_suffix(".yaml").unwrap_or(&doc).to_string();
                match yaml_read::<DocRecord>(&f) {
                    Ok(Some(mut rec)) => {
                        if let Some(h) = build.docs.get(&doc) {
                            rec.content_hash = h.clone();
                        }
                        fill_section_lines(&mut rec);
                        store.docs.insert(doc, rec);
                    }
                    Ok(None) => {}
                    Err(e) => errors.push(e),
                }
            }
        }
        // Sections a git merge could not settle: the driver listed them in
        // `local/merged.yaml`, and they read as changed until a save writes `sources/`.
        // Mirrors docs/compiler/jazyk-folder.md#merging-through-git.
        if !legacy {
            let merged: Vec<String> = shard(&crate::layout::merged_file(out), &mut errors);
            for key in merged {
                let Some((doc, section)) = key.split_once("#/") else {
                    continue;
                };
                let section = format!("/{}", section);
                if let Some(rec) = store.docs.get_mut(doc) {
                    if let Some(sec) = rec.sections.get_mut(&section) {
                        sec.hash.clear();
                    }
                    rec.coverage.remove(&section);
                    rec.content_hash.clear();
                }
            }
        }
        // The counter never falls below a generation this machine's own records name.
        store.status.generation = build.generation.max(generation_floor(&store.status));
        store.status.verdict = build.verdict;
        store.status.costs = build.costs;
        store.status.run_costs = build.run_costs;
        store.status.spent = build.spent;
        store.status.diagnostics = build.diagnostics;
        if legacy {
            // A version 4 store kept its generation markers in markers.yaml.
            let markers: Markers = shard(&out.join(MARKERS_FILE), &mut errors);
            apply_markers(&mut store.graph, &markers);
        }
        let roots = store.status.roots.clone();
        store.listed = listed_twice(&store.graph);
        normalize_mentions(&mut store.graph, &store.docs, &roots, true);
        // The derived kinds are local: a checkout carries none, so a load that finds
        // any of their directories missing recomputes them in memory and the next
        // commit writes them. Mirrors docs/compiler/graph.md#a-fresh-checkout.
        if DERIVED_KINDS.iter().any(|k| !derived(k).vis_dir()) {
            crate::derive::recompute_relationships(&mut store);
            crate::derive::recompute_state_machines(&mut store);
            let build = format!("g{}", store.status.generation);
            let mut batch = RecordBatch::new(store.status.generation);
            crate::derive::recompute_query_views(&mut store, &build, &mut batch);
        }
        // The work the committed state shows, beside what this machine already holds.
        // Mirrors docs/compiler/graph.md#what-needs-building.
        if !legacy && derive_findings {
            store.add_findings();
        }
        store.load_errors = errors;
        store
    }

    // Why this store must not write: a file that did not parse at load.
    // Mirrors docs/compiler/graph.md#writes-and-unreadable-files.
    pub(super) fn unreadable(&self) -> Option<String> {
        self.load_errors.first().map(|e| {
            if e.starts_with("store-busy:") || e.starts_with("store-newer:") {
                return e.clone();
            }
            format!(
                "store-unreadable: {} (repair or remove the file, then retry)",
                e
            )
        })
    }

    // Why this store must not commit: it did not load cleanly, the directory holds a
    // store of another version, or another writer landed a generation since it loaded.
    // Called under the lock. Mirrors docs/compiler/graph.md#concurrency.
    fn refusal(&self) -> Option<String> {
        if let Some(why) = busy_refusal(&self.out) {
            return Some(why);
        }
        if let Some(why) = self.unreadable() {
            return Some(why);
        }
        match disk_version(&self.out) {
            Ok(Some(v)) if v > STORE_VERSION => Some(newer_refusal(&self.out, v)),
            Ok(Some(v)) if !readable_version(v) => Some(format!(
                "store-version: {} holds a version {} store and this is version {}; a build archives it",
                self.out.display(),
                v,
                STORE_VERSION
            )),
            Err(e) => Some(format!(
                "store-unreadable: {} (repair or remove the file, then retry)",
                e
            )),
            _ => match disk_generation(&self.out) {
                Ok(Some(g)) if g != self.status.generation => Some(format!(
                    "store-moved: {} is at g{} on disk and g{} in memory; reload and restage",
                    self.out.display(),
                    g,
                    self.status.generation
                )),
                Ok(_) => None,
                Err(e) => Some(format!(
                    "store-unreadable: {} (repair or remove the file, then retry)",
                    e
                )),
            },
        }
    }

    // The refusal, reported. Every writer calls this under the lock before it mutates.
    pub(super) fn refuse(&self, what: &str) -> Option<String> {
        let why = self.refusal()?;
        eprintln!("[jazyk] error: {} refused: {}", what, why);
        Some(why)
    }

    // Node files and doc records first, then the files of removed nodes, the status
    // last: the generation in `build.yaml` is the commit point a reader checks. The
    // commit marker spans every write. Callers hold the lock and checked the refusal;
    // outside this module `write_status` is the only way to write.
    // Mirrors docs/compiler/graph.md#writes-and-unreadable-files and #node-files.
    pub(super) fn save(&self) {
        if let Err(error) = self.save_retiring_sources(&[]) {
            eprintln!("[jazyk] error: {error}");
        }
    }

    fn save_retiring_sources(&self, retired_sources: &[String]) -> Result<(), String> {
        if let Some(why) = self.unreadable() {
            return Err(format!("refusing to write {}: {why}", self.out.display()));
        }
        for doc in retired_sources {
            if doc.is_empty()
                || doc.contains('\\')
                || Path::new(doc)
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
                || self.docs.contains_key(doc)
            {
                return Err(format!("invalid retired source path: {doc}"));
            }
        }
        let _marker = CommitMarker::begin(&self.out);
        let alignment = crate::layout::alignment_file(&self.out);
        // Write the protection before advancing the canonical source trees. An
        // empty file supersedes local proposals left by a different checkout.
        if !self.status.alignment.is_empty() || alignment.vexists() {
            write_yaml(&alignment, &self.status.alignment).map_err(|error| {
                format!("cannot write alignment {}: {error}", alignment.display())
            })?;
        }
        for doc in retired_sources {
            let path = crate::layout::source_file(&self.out, doc);
            if let Err(e) = crate::vfs::remove_file(&path) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Err(format!("cannot retire source {}: {e}", path.display()));
                }
            }
            if let Some(parent) = path.parent() {
                TOUCHED_DIRS.with(|dirs| dirs.borrow_mut().insert(parent.to_path_buf()));
            }
        }
        self.save_nodes();
        self.save_status_files();
        Ok(())
    }

    // A test's seed of a store on disk, written as a commit writes it.
    #[cfg(test)]
    pub(crate) fn save_for_test(&self) {
        // A fixture treats ranked pairs outside its declared work as already reviewed.
        let mut s = self.clone();
        if s.unreadable().is_none() {
            s.project_decisions();
            let scoring = s.pair_scoring();
            let pending: BTreeSet<String> = s
                .status
                .changes
                .iter()
                .filter(|record| {
                    matches!(
                        record.kind.as_str(),
                        CHANGE_REQ_CREATED | CHANGE_REQ_REVISED
                    )
                })
                .flat_map(|record| {
                    s.pair_review_candidates_with(record, &scoring)
                        .into_iter()
                        .map(|(id, _)| super::v5::pair_key(&record.subject, &id))
                })
                .collect();
            for (id, requirement) in &s.graph.requirements {
                for other in s.pair_review_neighbors_with(id, &scoring) {
                    let Some(peer) = s.graph.requirements.get(&other) else {
                        continue;
                    };
                    let key = super::v5::pair_key(id, &other);
                    if pending.contains(&key) {
                        continue;
                    }
                    s.decisions
                        .pairs
                        .entry(key)
                        .or_insert_with(|| PairDecision {
                            verdict: "consistent".into(),
                            statements: BTreeMap::from([
                                (
                                    id.clone(),
                                    super::v5::statement_hash(&requirement.statement),
                                ),
                                (other, super::v5::statement_hash(&peer.statement)),
                            ]),
                        });
                }
            }
        }
        s.save();
    }

    pub(super) fn save_nodes(&self) {
        let g = self.out.join("graph");
        let redirects: BTreeMap<String, RedirectFile> = self
            .graph
            .redirects
            .iter()
            .map(|(from, to)| (from.clone(), RedirectFile { to: to.clone() }))
            .collect();
        // An entity file holds only the mentions its own facts state: a mention that
        // is the source of a requirement naming the entity is derived and comes back at
        // load. Mirrors docs/compiler/graph.md#node-files.
        let by_reference = reference_sources(&self.graph);
        let entities = self
            .graph
            .entities
            .iter()
            .map(|(id, e)| match by_reference.get(id) {
                Some(d) if e.mentions.iter().any(|m| d.contains(m)) => {
                    let mut own = e.clone();
                    own.mentions.retain(|m| !d.contains(m));
                    let states = |m: &&SourceRef| !d.contains(*m);
                    let listed = self.listed.get(id);
                    let listed = listed.filter(|l| l.iter().filter(states).eq(&own.mentions));
                    if let Some(listed) = listed {
                        own.mentions.clone_from(listed);
                    }
                    (id, Cow::Owned(own))
                }
                _ => (id, Cow::Borrowed(e)),
            });
        let mut gone = Vec::new();
        gone.extend(save_kind(&g.join("entities"), entities));
        gone.extend(save_kind(
            &g.join("requirements"),
            self.graph.requirements.iter().map(borrowed),
        ));
        gone.extend(save_kind(
            &g.join("criteria"),
            self.graph.criteria.iter().map(borrowed),
        ));
        gone.extend(save_kind(
            &g.join("views"),
            self.graph
                .views
                .iter()
                .filter(|(_, v)| !v.default)
                .map(borrowed),
        ));
        gone.extend(save_kind(
            &crate::layout::derived_node_dir(&self.out, "default-views"),
            self.graph.views.iter().filter(|_| false).map(borrowed),
        ));
        gone.extend(save_kind(
            &g.join("diagnostics"),
            self.graph.diagnostics.iter().map(borrowed),
        ));
        gone.extend(save_kind(
            &g.join("redirects"),
            redirects.iter().map(borrowed),
        ));
        gone.extend(save_kind(
            &g.join("tombstones"),
            self.tombstones.iter().map(borrowed),
        ));
        gone.extend(save_kind(
            &crate::layout::derived_node_dir(&self.out, "relationships"),
            self.graph.relationships.iter().map(borrowed),
        ));
        gone.extend(save_kind(
            &crate::layout::derived_node_dir(&self.out, "state-machines"),
            self.graph.state_machines.iter().map(borrowed),
        ));
        // A derived directory exists once saved, even empty, so a load recomputes the
        // derived kinds only on a checkout that lacks them.
        for kind in DERIVED_KINDS {
            crate::vfs::create_dir_all(crate::layout::derived_node_dir(&self.out, kind)).ok();
        }
        for (doc, rec) in &self.docs {
            let p = crate::layout::source_file(&self.out, doc);
            write_tracked(&p, doc, rec, || doc_record_value(rec));
        }
        // The sources now carry the merge's leftovers themselves.
        let merged = crate::layout::merged_file(&self.out);
        if merged.vexists() {
            crate::vfs::remove_file(&merged).ok();
        }
        for p in gone {
            if let Err(e) = crate::vfs::remove_file(&p) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("[jazyk] error: cannot remove {}: {}", p.display(), e);
                }
            }
        }
        // A `.jazyk` folder never exists without its ignore file.
        // Mirrors docs/compiler/document-sets.md#persistence-and-identity.
        if let Some(jazyk) = self
            .out
            .parent()
            .filter(|p| p.file_name().is_some_and(|n| n == ".jazyk"))
        {
            if let Some(root) = jazyk.parent() {
                if let Err(e) = crate::document_sets::ensure_ignore(root) {
                    eprintln!(
                        "[jazyk] error: cannot write {}/.gitignore: {}",
                        jazyk.display(),
                        e
                    );
                }
            }
        }
    }

    // A commit reads back what it wrote. The result is the store as the files hold it,
    // without the findings that a load adds.
    pub(super) fn verify_publication(&self) -> Result<Store, String> {
        let loaded = Self::load_once(&self.out, false);
        if !loaded.load_errors.is_empty() {
            return Err(loaded.load_errors.join("; "));
        }
        if loaded.status.generation != self.status.generation
            || super::rebase::facts(&loaded) != super::rebase::facts(self)
            || loaded.graph.redirects != self.graph.redirects
        {
            return Err("saved graph differs from the pending commit image".into());
        }
        if loaded.status.alignment != self.status.alignment {
            return Err("saved alignment differs from the pending commit image".into());
        }
        let referenced = reference_sources(&self.graph);
        let saved_referenced = reference_sources(&loaded.graph);
        let own = |entity: &Entity, refs: Option<&Vec<SourceRef>>| {
            entity
                .mentions
                .iter()
                .filter(|m| refs.is_none_or(|refs| !refs.contains(m)))
                .map(|m| serde_json::to_string(m).unwrap_or_default())
                .collect::<BTreeSet<_>>()
        };
        for (id, entity) in &self.graph.entities {
            if loaded.graph.entities.get(id).is_none_or(|saved| {
                own(saved, saved_referenced.get(id)) != own(entity, referenced.get(id))
            }) {
                return Err(format!("saved authored mentions differ on {id}"));
            }
        }
        if loaded.docs.len() != self.docs.len() {
            return Err("saved source inventory differs".into());
        }
        for (doc, record) in &self.docs {
            let Some(saved) = loaded.docs.get(doc) else {
                return Err(format!("missing saved source {doc}"));
            };
            if doc_record_value(record) != doc_record_value(saved) {
                return Err(format!("saved source differs: {doc}"));
            }
        }
        Ok(loaded)
    }

    // A commit's write: the mentions in their canonical order, then the files.
    pub(super) fn persist(&mut self) {
        if let Err(error) = self.persist_retiring_sources(&[]) {
            eprintln!("[jazyk] error: {error}");
        }
    }

    pub(super) fn persist_retiring_sources(
        &mut self,
        retired_sources: &[String],
    ) -> Result<(), String> {
        let roots = self.status.roots.clone();
        normalize_mentions(&mut self.graph, &self.docs, &roots, false);
        if self.unreadable().is_none() {
            self.project_decisions();
            self.prune_tombstones();
        }
        self.save_retiring_sources(retired_sources)
    }
}

pub(super) fn collect_yaml(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = crate::vfs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if e.is_dir() {
                collect_yaml(&p, out);
            } else if p.extension().map(|e| e == "yaml").unwrap_or(false) {
                out.push(p);
            }
        }
    }
}

// The refusal for a store written by a newer Jazyk: never archived, never written.
// Mirrors docs/compiler/graph.md#store-version.
fn newer_refusal(out: &Path, version: u32) -> String {
    format!(
        "store-newer: {} holds a version {} store and this jazyk writes version {}; upgrade jazyk to open it",
        out.display(),
        version,
        STORE_VERSION
    )
}
