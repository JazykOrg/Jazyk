//! Recoverable staged graph work. Runtime records, never committed project state.
//! See docs/compiler/graph.md#commit-conflicts and
//! docs/compiler/jazyk-folder.md#open-changeset-records.
use crate::model::Graph;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub id: String,
    pub epoch: u64,
    pub owner: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub version: u32,
    pub receipt: Receipt,
    pub identity: Value,
    pub batch: String,
    pub goals: Vec<String>,
    pub snapshot_generation: u64,
    pub created_at: u64,
    pub last_activity: u64,
    #[serde(default)]
    pub heartbeat_at: u64,
    pub expires_at: u64,
    pub sequence: u64,
    pub state: String,
    pub targets: BTreeSet<String>,
    pub mutations: Vec<Value>,
    #[serde(default)]
    pub mutation_ids: Vec<u64>,
    #[serde(default)]
    pub next_mutation_id: u64,
    #[serde(default)]
    pub call_groups: Vec<Vec<u64>>,
    /// What each mutation touches, in their order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footprints: Vec<BTreeSet<String>>,
    /// The file beside the events that holds what the batch opened with. Without one the
    /// payload holds it: a host keeps one record per changeset, and so did earlier versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening: Option<String>,
    pub payload: Value,
    pub result: Value,
}
impl Record {
    pub fn active(&self) -> bool {
        self.state == "open" && self.expires_at > crate::sys::now_unix()
    }
    /// Whether the work is still open under this receipt. A lease that ran out refuses
    /// nothing: whoever adopts the work changes its epoch.
    pub fn check(&self, receipt: &Receipt) -> Result<(), String> {
        if self.version != 1
            || self.state != "open"
            || self.receipt.epoch != receipt.epoch
            || self.receipt.owner != receipt.owner
        {
            return Err(include_str!(concat!(
                env!("OUT_DIR"),
                "/payloads/goals/prompts/inline/open-work/ownership-lost.md"
            ))
            .into());
        }
        Ok(())
    }
    /// Closed work keeps who had it and what became of it.
    pub fn clear(&mut self) {
        self.payload = Value::Null;
        self.mutations.clear();
        self.footprints.clear();
        self.targets.clear();
    }
    /// Take mutations out by their IDs.
    pub fn withdraw(&mut self, ids: &BTreeSet<u64>) {
        let stays: Vec<bool> = (self.mutation_ids.iter())
            .map(|id| !ids.contains(id))
            .collect();
        let keep = |at: &mut usize| {
            *at += 1;
            stays.get(*at - 1).copied().unwrap_or(true)
        };
        let (mut m, mut f, mut i) = (0, 0, 0);
        self.mutations.retain(|_| keep(&mut m));
        self.footprints.retain(|_| keep(&mut f));
        self.mutation_ids.retain(|_| keep(&mut i));
        self.call_groups
            .retain(|group| !group.iter().any(|id| ids.contains(id)));
    }
    pub fn summary(&self) -> Value {
        json!({"setId":self.identity["setId"],"workId":self.receipt.id,"epoch":self.receipt.epoch,"identity":self.identity,
            "batch":self.batch,"goals":self.goals,"snapshotGeneration":self.snapshot_generation,
            "createdAt":self.created_at,"lastActivity":self.last_activity,"heartbeatAt":self.heartbeat_at,"expiresAt":self.expires_at,
            "state":if self.state=="open" && !self.active(){"expired"}else{&self.state},"targets":self.targets})
    }
}

// What the batch found when it opened, beside its events.
const OPENING: &str = "opening.json";

fn dir(out: &Path) -> PathBuf {
    out.join("local/open")
}
fn path(out: &Path, id: &str) -> Result<PathBuf, String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("invalid work id".into());
    }
    Ok(dir(out).join(id))
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn key(out: &Path, id: &str) -> String {
    format!("{}:{id}", crate::model::hash_hex(&out.to_string_lossy()))
}

/// Serializes short metadata operations, never an agent's execution.
pub(crate) struct Lock {
    #[cfg(not(target_arch = "wasm32"))]
    _file: Option<std::fs::File>,
}
impl Drop for Lock {
    fn drop(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(file) = &self._file {
            // Closing only this descriptor can leave the lock held by a concurrent
            // fork until the child execs.
            let _ = fs2::FileExt::unlock(file);
        }
    }
}
impl Lock {
    pub fn acquire(out: &Path) -> Result<Self, String> {
        Self::acquire_inner(out, true)?
            .ok_or_else(|| "open-work-busy: metadata lock timed out".into())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn try_acquire(out: &Path) -> Result<Option<Self>, String> {
        Self::acquire_inner(out, false)
    }

    fn acquire_inner(out: &Path, wait: bool) -> Result<Option<Self>, String> {
        #[cfg(not(target_arch = "wasm32"))]
        if !crate::vfs::is_scoped() {
            crate::vfs::create_dir_all(out.join("local")).map_err(|e| e.to_string())?;
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(out.join("local/.open.lock"))
                .map_err(|e| e.to_string())?;
            let start = std::time::Instant::now();
            loop {
                match fs2::FileExt::try_lock_exclusive(&file) {
                    Ok(()) => break,
                    Err(e)
                        if e.raw_os_error() == fs2::lock_contended_error().raw_os_error()
                            || e.kind() == std::io::ErrorKind::WouldBlock =>
                    {
                        if !wait || start.elapsed().as_secs() >= crate::limits::STORE_LOCK_WAIT_SECS
                        {
                            return Ok(None);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(e) => return Err(format!("open-work-busy: {e}")),
                }
            }
            return Ok(Some(Self { _file: Some(file) }));
        }
        let _ = (out, wait);
        Ok(Some(Self {
            #[cfg(not(target_arch = "wasm32"))]
            _file: None,
        }))
    }
}

pub fn read(out: &Path, id: &str) -> Result<Record, String> {
    // Somebody has to find the record that is damaged.
    let named = |why: String| match why.starts_with("open-work-corrupt") {
        true => format!("{why} ({id})"),
        false => why,
    };
    read_latest(out, id).map_err(named)
}

fn read_latest(out: &Path, id: &str) -> Result<Record, String> {
    let p = path(out, id)?;
    #[cfg(not(target_arch = "wasm32"))]
    if keeps_one_record() {
        let store = crate::hosted::records::store()?;
        let meta = store
            .meta(crate::hosted::records::Stream::OpenWork, &key(out, id))?
            .ok_or("unknown open work")?;
        let record: Record = serde_json::from_value(meta).map_err(|e| e.to_string())?;
        return completed_from_journal(out, record);
    }
    let events = p.join("events.jsonl");
    if !crate::vfs::exists(&events) {
        return Err(match crate::vfs::is_dir(&p) {
            true => "open-work-corrupt: no complete event".into(),
            false => "unknown open work".into(),
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    if !crate::vfs::is_scoped() {
        let record = read_native_event(&events)?;
        if record.receipt.id != id {
            return Err("open-work-corrupt: event work ID does not match its directory".into());
        }
        let mut record = completed_from_journal(out, record)?;
        if record.state == "open" {
            apply_native_lease(&p, &mut record)?;
        }
        return Ok(record);
    }
    let data = crate::vfs::read_to_string(&events).map_err(|e| e.to_string())?;
    let mut last = None;
    for line in data.split_inclusive('\n') {
        if !line.ends_with('\n') {
            break;
        }
        let record: Record =
            serde_json::from_str(line).map_err(|e| format!("open-work-corrupt: {e}"))?;
        if record.version != 1 {
            return Err("unsupported open work version".into());
        }
        last = Some(record);
    }
    completed_from_journal(
        out,
        last.ok_or_else(|| "open-work-corrupt: no complete event".to_string())?,
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn complete_event_boundary(file: &mut std::fs::File, mut end: u64) -> std::io::Result<u64> {
    use std::io::{Read, Seek, SeekFrom};

    const CHUNK_SIZE: usize = 8192;
    let mut chunk = Vec::with_capacity(CHUNK_SIZE);
    while end != 0 {
        let len = end.min(CHUNK_SIZE as u64);
        let start = end - len;
        file.seek(SeekFrom::Start(start))?;
        // A reader without the metadata lock may see the torn tail being truncated.
        chunk.clear();
        (&mut *file).take(len).read_to_end(&mut chunk)?;
        if let Some(index) = chunk.iter().rposition(|byte| *byte == b'\n') {
            return Ok(start + index as u64 + 1);
        }
        end = start;
    }
    Ok(0)
}

#[cfg(not(target_arch = "wasm32"))]
fn read_native_event(path: &Path) -> Result<Record, String> {
    use std::io::{BufReader, Read, Seek, SeekFrom};

    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let end = complete_event_boundary(&mut file, size).map_err(|e| e.to_string())?;
    if end == 0 {
        return Err("open-work-corrupt: no complete event".into());
    }
    let start = complete_event_boundary(&mut file, end - 1).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    serde_json::from_reader(BufReader::new(file.take(end - start)))
        .map_err(|e| format!("open-work-corrupt: {e}"))
}

fn completed_from_journal(out: &Path, mut record: Record) -> Result<Record, String> {
    if record.version != 1 {
        return Err("unsupported open work version".into());
    }
    #[cfg(not(target_arch = "wasm32"))]
    if crate::vfs::is_scoped()
        && crate::hosted::has_execution()
        && record.state == "committed"
        && !record.payload.is_null()
    {
        // The host may not have checkpointed the graph after the commit tool yet.
        // Keep the accepted changeset recoverable until a durable workspace proves
        // its journal receipt. A host crash can then replay it instead of losing it.
        let mut published = false;
        for g in record.snapshot_generation + 1..=crate::store::read_generation(out) {
            if crate::goals::read_journal_entry(&crate::layout::journal_file(out, g), g)
                .is_some_and(|e| e.work_id.as_deref() == Some(&record.receipt.id))
            {
                published = true;
                break;
            }
        }
        if !published {
            record.state = "open".into();
            record.result = Value::Null;
            return Ok(record);
        }
    }
    if record.state == "open" && !crate::vfs::exists(&out.join("local/pending-commit.json")) {
        for generation in record.snapshot_generation + 1..=crate::store::read_generation(out) {
            if let Some(entry) = crate::goals::read_journal_entry(
                &crate::layout::journal_file(out, generation),
                generation,
            ) {
                if entry.work_id.as_deref() == Some(&record.receipt.id) {
                    record.state = "committed".into();
                    record.result = json!({"committed":true,"generation":generation,"workId":record.receipt.id,"overwrites":entry.overwrites,"replayed":true});
                    break;
                }
            }
        }
    }
    Ok(record)
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NativeLease {
    sequence: u64,
    epoch: u64,
    heartbeat_at: u64,
    expires_at: u64,
}

#[cfg(not(target_arch = "wasm32"))]
fn apply_native_lease(work_dir: &Path, record: &mut Record) -> Result<(), String> {
    let bytes = match crate::vfs::read(work_dir.join("lease.json")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    if let Ok(lease) = serde_json::from_slice::<NativeLease>(&bytes) {
        if lease.sequence == record.sequence
            && lease.epoch == record.receipt.epoch
            && lease.heartbeat_at >= record.heartbeat_at
            && lease.heartbeat_at < lease.expires_at
            && lease.expires_at > record.expires_at
        {
            record.heartbeat_at = lease.heartbeat_at;
            record.expires_at = lease.expires_at;
        }
    }
    Ok(())
}

/// Renew a native local receipt while the caller holds the open-work metadata lock.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn renew_native_lease(
    out: &Path,
    receipt: &Receipt,
    stopped: impl FnOnce() -> bool,
) -> Result<(), String> {
    let record = read(out, &receipt.id)?;
    if stopped() {
        return Err("open-work-heartbeat-stopped".into());
    }
    let heartbeat_at = crate::sys::now_unix();
    record.check(receipt)?;
    if record.expires_at <= heartbeat_at {
        return Err("open-work-expired: the next call of the owner renews it".into());
    }
    let expires_at = heartbeat_at + crate::limits::OPEN_WORK_TTL_SECS;
    if expires_at <= record.expires_at {
        return Ok(());
    }
    let lease = NativeLease {
        sequence: record.sequence,
        epoch: record.receipt.epoch,
        heartbeat_at,
        expires_at,
    };
    let bytes = serde_json::to_vec(&lease).map_err(|e| e.to_string())?;
    let work_dir = path(out, &receipt.id)?;
    crate::store::write_atomic(&work_dir.join("lease.json"), &bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    std::fs::File::open(&work_dir)
        .and_then(|file| file.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// A host keeps one record per changeset. Everywhere else the opening has its own file.
pub fn keeps_one_record() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return crate::vfs::is_scoped() && crate::hosted::has_execution();
    #[cfg(target_arch = "wasm32")]
    false
}

/// Write what the batch found when it opened. The record names the file from its next event
/// on, so an interrupted write leaves the earlier record as it was.
pub fn save_opening(
    out: &Path,
    record: &mut Record,
    opening: &impl Serialize,
) -> Result<(), String> {
    let bytes = serde_json::to_vec(opening).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&path(out, &record.receipt.id)?.join(OPENING), &bytes)
        .map_err(|e| e.to_string())?;
    record.opening = Some(OPENING.into());
    Ok(())
}

/// What the batch found when it opened, when its record has a file for it.
pub fn read_opening<T: serde::de::DeserializeOwned>(
    out: &Path,
    record: &Record,
) -> Result<Option<T>, String> {
    let Some(name) = &record.opening else {
        return Ok(None);
    };
    if name != OPENING {
        return Err(format!("open-work-corrupt: unknown opening file `{name}`"));
    }
    let bytes = crate::vfs::read(path(out, &record.receipt.id)?.join(OPENING))
        .map_err(|e| format!("open-work-corrupt: {OPENING}: {e}"))?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| format!("open-work-corrupt: {OPENING}: {e}"))
}

/// Caller holds the metadata lock. Hosted compare-and-append is atomic across hosts.
pub fn save(out: &Path, record: &mut Record, expected: Option<u64>) -> Result<(), String> {
    let p = path(out, &record.receipt.id)?;
    let previous = match read(out, &record.receipt.id) {
        Ok(r) => Some(r),
        Err(error) if crate::vfs::exists(&p.join("events.jsonl")) => return Err(error),
        Err(_) => None,
    };
    if previous.as_ref().map(|r| r.sequence) != expected {
        return Err("open-work-moved: retry with current epoch".into());
    }
    record.sequence = expected.map_or(0, |n| n + 1);
    record.heartbeat_at = record
        .expires_at
        .saturating_sub(crate::limits::OPEN_WORK_TTL_SECS);
    #[cfg(not(target_arch = "wasm32"))]
    if keeps_one_record() {
        let result = crate::hosted::records::store()?.compare_open_work(
            &key(out, &record.receipt.id),
            expected,
            &serde_json::to_value(&*record).map_err(|e| e.to_string())?,
        );
        if result.is_ok() {
            crate::portable::emit_event("open-work", record.summary());
        }
        return result;
    }
    crate::vfs::create_dir_all(&p).map_err(|e| e.to_string())?;
    if expected.is_none()
        || previous
            .as_ref()
            .is_some_and(|r| r.receipt.epoch != record.receipt.epoch || r.state != record.state)
    {
        let kind = if record.state == "discarded" {
            "discard"
        } else if record.state == "committed" {
            "commit"
        } else if expected.is_none() {
            "open"
        } else {
            "adopt"
        };
        audit(
            out,
            &json!({"kind":kind,"workId":record.receipt.id,"epoch":record.receipt.epoch,"sequence":record.sequence,"state":record.state,"identity":record.identity,"at":crate::sys::now_unix()}),
        )?;
    }
    let closed = record.state != "open";
    if closed {
        record.opening = None;
    }
    let mut bytes = serde_json::to_vec(record).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    let events = p.join("events.jsonl");
    // Explicit close removes uncommitted payload history. The lifecycle journal keeps
    // identity-only receipts and the graph journal keeps committed changes. A long log
    // ends the same way, because only its last event is read.
    let whole = closed || log_is_long(&events);
    append_event(&events, &bytes, expected.is_none() || whole)?;
    if closed {
        let _ = crate::vfs::remove_file(p.join(OPENING));
    }
    // Events are authoritative; a stale projection is harmless after a crash.
    if let Err(error) = crate::store::write_atomic(
        &p.join("manifest.yaml"),
        format!("# Jazyk open work: persisted uncommitted graph changeset metadata.\n# yaml-language-server: $schema=https://jazyk.org/schemas/tools.json#/definitions/openWorkSummary\n{}",serde_norway::to_string(&record.summary()).map_err(|e|e.to_string())?).as_bytes(),
    ) {
        eprintln!("[jazyk] open work saved; manifest projection unavailable: {error}");
    }
    #[cfg(unix)]
    if !crate::vfs::is_scoped() {
        std::fs::File::open(&p)
            .and_then(|f| crate::store::sync_file(&f))
            .map_err(|e| e.to_string())?;
    }

    #[cfg(target_arch = "wasm32")]
    crate::portable::emit_event("open-work", record.summary());
    Ok(())
}

// An in-memory log is copied for every append, so there the last event alone is kept.
fn log_is_long(events: &Path) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    if !crate::vfs::is_scoped() {
        return std::fs::metadata(events)
            .is_ok_and(|m| m.len() > crate::limits::OPEN_WORK_LOG_BYTES);
    }
    let _ = events;
    true
}

// `whole` puts the event in the place of the log.
fn append_event(events: &Path, event: &[u8], whole: bool) -> Result<(), String> {
    if whole {
        return crate::store::write_atomic(events, event).map_err(|e| e.to_string());
    }
    #[cfg(not(target_arch = "wasm32"))]
    if !crate::vfs::is_scoped() {
        use std::io::{Seek, SeekFrom, Write};
        let append = || -> std::io::Result<()> {
            let mut f = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(events)?;
            let size = f.metadata()?.len();
            let complete = complete_event_boundary(&mut f, size)?;
            if complete != size {
                f.set_len(complete)?;
            }
            f.seek(SeekFrom::Start(complete))?;
            f.write_all(event)?;
            crate::store::sync_file(&f)
        };
        return append().map_err(|e| e.to_string());
    }
    crate::vfs::append(events, event).map_err(|e| e.to_string())
}

/// The work that somebody holds now. A changeset nobody wrote or renewed for as long as a
/// lease lasts is not read at all.
pub fn active(out: &Path) -> Result<Vec<Record>, String> {
    let mut records = match keeps_one_record() {
        true => list(out)?,
        false => (ids(out)?.iter())
            .filter(|id| !lease_ran_out(&dir(out).join(id)))
            .map(|id| read(out, id))
            .collect::<Result<_, _>>()?,
    };
    records.retain(Record::active);
    Ok(records)
}

// Whether the files of the work alone say that its lease ran out. An in-memory tree keeps
// no time that says so.
fn lease_ran_out(work_dir: &Path) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    if !crate::vfs::is_scoped() {
        let written = |name: &str| std::fs::metadata(work_dir.join(name))?.modified();
        let old = |at: std::time::SystemTime| {
            let age = std::time::SystemTime::now().duration_since(at);
            age.is_ok_and(|age| age.as_secs() > crate::limits::OPEN_WORK_TTL_SECS)
        };
        return written("events.jsonl").is_ok_and(old) && written("lease.json").map_or(true, old);
    }
    let _ = work_dir;
    false
}

// The changesets that have a folder here, in order.
pub(crate) fn ids(out: &Path) -> Result<Vec<String>, String> {
    let mut ids = Vec::new();
    if !crate::vfs::exists(&dir(out)) {
        return Ok(ids);
    }
    for entry in crate::vfs::read_dir(dir(out)).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if crate::vfs::is_dir(&entry.path()) {
            ids.push(entry.file_name().to_string_lossy().to_string());
        }
    }
    ids.sort();
    Ok(ids)
}

pub fn list(out: &Path) -> Result<Vec<Record>, String> {
    #[cfg(not(target_arch = "wasm32"))]
    if keeps_one_record() {
        let prefix = format!("{}:", crate::model::hash_hex(&out.to_string_lossy()));
        return crate::hosted::records::store()?
            .keys(crate::hosted::records::Stream::OpenWork)?
            .into_iter()
            .filter(|(k, _)| k.starts_with(&prefix))
            .map(|(_, v)| {
                let r: Record = serde_json::from_value(v).map_err(|e| e.to_string())?;
                completed_from_journal(out, r)
            })
            .collect();
    }
    ids(out)?.iter().map(|id| read(out, id)).collect()
}

/// The changesets that can be read, and why the others cannot, by ID. Only with `old_too` it
/// opens the ones that nobody can hold any more.
/// Mirrors docs/frontends/mcp.md#recoverable-changesets.
pub(crate) fn readable(
    out: &Path,
    old_too: bool,
) -> Result<(Vec<Record>, Vec<(String, String)>), String> {
    let (mut records, mut damaged) = (Vec::new(), Vec::new());
    if keeps_one_record() {
        return Ok((list(out)?, damaged));
    }
    for id in ids(out)? {
        if !old_too && lease_ran_out(&dir(out).join(&id)) {
            continue;
        }
        match read(out, &id) {
            Ok(record) => records.push(record),
            Err(why) => damaged.push((id, why)),
        }
    }
    Ok((records, damaged))
}

/// Remove a changeset that cannot be read, and tell the lifecycle audit. The caller holds the
/// metadata lock, so nobody is writing it.
pub(crate) fn discard_damaged(out: &Path, id: &str, reason: &Value) -> Result<(), String> {
    let record = path(out, id)?;
    let at = crate::sys::now_unix();
    audit(
        out,
        &json!({"kind":"discard","workId":id,"state":"damaged","identity":{"reason":reason},"at":at}),
    )?;
    crate::vfs::remove_dir_all(record).map_err(|e| e.to_string())
}

fn audit(out: &Path, line: &Value) -> Result<(), String> {
    let dir = out.join("local/journal");
    crate::vfs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    crate::vfs::append_line(dir.join("open-work.jsonl"), &line.to_string())
        .map_err(|e| e.to_string())
}

/// A changeset before its first event.
pub struct New<'a> {
    pub owner: &'a str,
    pub identity: Value,
    pub batch: String,
    /// The generation of the store the batch read.
    pub generation: u64,
    pub payload: Value,
}

/// Persist a changeset under a fresh ID. `opening` is what its batch found, unless the
/// payload holds that too.
pub fn create(
    out: &Path,
    new: New,
    opening: Option<&impl Serialize>,
    graph: &Graph,
) -> Result<Record, String> {
    let mut entropy = [0u8; 16];
    getrandom::fill(&mut entropy).map_err(|e| e.to_string())?;
    let id = format!(
        "w-{}",
        entropy
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let now = crate::sys::now_unix();
    let mut r = Record {
        version: 1,
        receipt: Receipt {
            id,
            epoch: 1,
            owner: new.owner.into(),
        },
        identity: new.identity,
        batch: new.batch,
        goals: Vec::new(),
        snapshot_generation: new.generation,
        created_at: now,
        last_activity: now,
        heartbeat_at: now,
        expires_at: now + crate::limits::OPEN_WORK_TTL_SECS,
        sequence: 0,
        state: "open".into(),
        targets: BTreeSet::new(),
        mutations: Vec::new(),
        mutation_ids: Vec::new(),
        next_mutation_id: 0,
        call_groups: Vec::new(),
        footprints: Vec::new(),
        opening: None,
        payload: new.payload,
        result: Value::Null,
    };
    update_targets(&mut r, graph);
    let opening_dir = path(out, &r.receipt.id)?;
    if crate::vfs::exists(&opening_dir) {
        return Err("open-work identity collision".into());
    }
    let saved = opening
        .map_or(Ok(()), |opening| save_opening(out, &mut r, opening))
        .and_then(|()| save(out, &mut r, None));
    if let Err(error) = saved {
        // A failed initial save must leave no partial record for discovery to read.
        crate::vfs::remove_dir_all(&opening_dir).ok();
        return Err(error);
    }
    Ok(r)
}

/// Take the staged mutations and the goals out of the payload, and note what each new
/// mutation touches in the graph its batch read.
pub fn update_targets(r: &mut Record, graph: &Graph) {
    let next = r.payload["session"]["staged"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut used = BTreeSet::new();
    let mut ids = Vec::new();
    let mut footprints = Vec::new();
    let mut group = Vec::new();
    for mutation in &next {
        let old =
            r.mutations.iter().enumerate().find(|(i, m)| {
                !used.contains(i) && *m == mutation && r.mutation_ids.get(*i).is_some()
            });
        let (id, footprint) = if let Some((i, _)) = old {
            used.insert(i);
            (r.mutation_ids[i], r.footprints.get(i).cloned())
        } else {
            let id = r.next_mutation_id;
            r.next_mutation_id += 1;
            group.push(id);
            (id, None)
        };
        ids.push(id);
        footprints.push(footprint.unwrap_or_else(|| mutation_targets(mutation, graph)));
    }
    r.call_groups
        .iter_mut()
        .for_each(|g| g.retain(|id| ids.contains(id)));
    r.call_groups.retain(|g| !g.is_empty());
    if !group.is_empty() {
        r.call_groups.push(group);
    }
    r.mutation_ids = ids;
    r.mutations = next;
    r.targets = footprints.iter().flatten().cloned().collect();
    r.footprints = footprints;
    r.goals = r.payload["goals"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|g| g["id"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
}

/// The explicit and collateral write footprint. References read for validation are not locks.
pub fn targets(m: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["id", "keep", "absorb"] {
        if let Some(id) = m[key].as_str() {
            out.push(id.into());
        }
    }
    if let Some(doc) = m["doc"].as_str() {
        out.push(
            m["section"]
                .as_str()
                .map_or_else(|| format!("input:{doc}"), |s| format!("{doc}#{s}")),
        );
    }
    if let Some(children) = m["children"].as_array() {
        out.extend(children.iter().filter_map(|v| v.as_str().map(String::from)));
    }
    for key in ["from", "to"] {
        if let (Some(doc), Some(sec)) = (m[key]["doc"].as_str(), m[key]["section"].as_str()) {
            out.push(format!("{doc}#{sec}"));
        }
    }
    out
}

fn refers(v: &Value, id: &str) -> bool {
    match v {
        Value::String(s) => s == id,
        Value::Array(a) => a.iter().any(|v| refers(v, id)),
        Value::Object(m) => m.values().any(|v| refers(v, id)),
        _ => false,
    }
}

// The nodes of one kind that name `id` anywhere. A node whose text does not hold the quoted
// id is not read into fields.
fn add_referrers<'a, T: Serialize + 'a>(
    nodes: impl Iterator<Item = (&'a String, &'a T)>,
    id: &str,
    touched: &mut BTreeSet<String>,
) {
    let quoted = Value::from(id).to_string();
    for (node, value) in nodes {
        let text = serde_json::to_string(value).unwrap_or_default();
        let names = |text: &str| serde_json::from_str(text).is_ok_and(|v: Value| refers(&v, id));
        if text.contains(&quoted) && names(&text) {
            touched.insert(node.clone());
        }
    }
}

fn mutation_targets(m: &Value, graph: &Graph) -> BTreeSet<String> {
    let mut touched: BTreeSet<_> = targets(m).into_iter().collect();
    if m["op"].as_str().is_some_and(|op| {
        op.starts_with("delete_")
            || matches!(
                op,
                "merge_entities" | "merge_requirements" | "dissolve_entity"
            )
    }) {
        if let Some(id) = m["absorb"].as_str().or_else(|| m["id"].as_str()) {
            add_referrers(graph.entities.iter(), id, &mut touched);
            add_referrers(graph.requirements.iter(), id, &mut touched);
            add_referrers(graph.criteria.iter(), id, &mut touched);
            add_referrers(graph.views.iter(), id, &mut touched);
            add_referrers(graph.diagnostics.iter(), id, &mut touched);
        }
    }
    touched
}

// What one mutation of a record touches. An earlier version kept the graph instead.
fn footprint(r: &Record, at: usize) -> BTreeSet<String> {
    r.footprints.get(at).cloned().unwrap_or_else(|| {
        let graph = &r.payload["session"]["snapshot"]["graph"];
        let graph = Graph::deserialize(graph).unwrap_or_default();
        mutation_targets(&r.mutations[at], &graph)
    })
}

/// The other work that touches what this changeset touches.
pub fn warnings(out: &Path, mine: &Record) -> Result<Vec<Value>, String> {
    let others: Vec<Record> = (active(out)?.into_iter())
        .filter(|r| r.receipt.id != mine.receipt.id && !r.targets.is_empty())
        .collect();
    if others.is_empty() {
        return Ok(Vec::new());
    }
    let redirects = crate::store::Store::committed_redirects(out);
    let canon = |targets: &BTreeSet<String>| {
        targets
            .iter()
            .map(|id| crate::store::Store::resolve_redirect(&redirects, id).to_string())
            .collect::<BTreeSet<_>>()
    };
    let mine_targets = canon(&mine.targets);
    let overlaps = others
        .into_iter()
        .filter(|r| !canon(&r.targets).is_disjoint(&mine_targets));
    Ok(overlaps.map(|r|{
        let mutations:Vec<_>=(0..r.mutations.len()).filter(|i|!canon(&footprint(&r,*i)).is_disjoint(&mine_targets)).map(|i|&r.mutations[i]).collect();
        json!({"work":r.summary(),"mutations":mutations,"message":include_str!(concat!(env!("OUT_DIR"),"/payloads/goals/prompts/session/open-work-warning.md"))})
    }).collect())
}
