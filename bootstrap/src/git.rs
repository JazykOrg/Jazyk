//! Read-only questions to git, for the integration context and the trace. A question
//! never runs a repository's configured monitor or diff driver, never takes an optional
//! lock, and gives up at its limit. Mirrors docs/compiler/trace.md#the-change.
use std::cell::Cell;
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

// For an answer that only informs.
// Mirrors docs/frontends/mcp.md#project-integration-context.
pub(crate) const LIMIT: Duration = Duration::from_secs(5);
// For an answer the change rests on. Mirrors docs/compiler/trace.md#the-change.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

// Questions about one directory. It remembers an answer that came too late: without it the
// others would tell a part of a change as all of it.
pub(crate) struct Git<'a> {
    root: &'a Path,
    limit: Duration,
    late: Cell<bool>,
}

impl<'a> Git<'a> {
    pub(crate) fn new(root: &'a Path, limit: Duration) -> Git<'a> {
        Git {
            root,
            limit,
            late: Cell::new(false),
        }
    }

    pub(crate) fn is_late(&self) -> bool {
        self.late.get()
    }

    // The raw output of a question, or None when it fails or runs past the limit.
    pub(crate) fn ask(&self, args: &[&str]) -> Option<Vec<u8>> {
        self.output(args, None)
    }

    // The answer as trimmed text.
    pub(crate) fn text(&self, args: &[&str]) -> Option<String> {
        self.ask(args)
            .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
    }

    fn output(&self, args: &[&str], input: Option<Vec<u8>>) -> Option<Vec<u8>> {
        let asked = Instant::now();
        let answer = output_within(command(self.root, args), self.limit, input);
        if answer.is_none() && asked.elapsed() >= self.limit {
            self.late.set(true);
        }
        answer
    }

    // The ones among these paths that the repository ignores, in one process.
    pub(crate) fn ignored(&self, paths: impl Iterator<Item = String>) -> BTreeSet<String> {
        let input = paths.flat_map(|path| (path + "\0").into_bytes()).collect();
        let told = self.output(&["check-ignore", "-z", "--stdin"], Some(input));
        records(&told.unwrap_or_default())
            .map(String::from)
            .collect()
    }

    // The contents of several objects in one process, each None when git has no such object.
    pub(crate) fn objects(&self, names: &[String]) -> Option<Vec<Option<Vec<u8>>>> {
        if names.is_empty() {
            return Some(Vec::new());
        }
        let input = names.iter().flat_map(|n| [n.as_bytes(), b"\n"].concat());
        let out = self.output(&["cat-file", "--batch"], Some(input.collect()))?;
        let mut found = Vec::with_capacity(names.len());
        let mut at = 0;
        for _ in names {
            let end = at + out.get(at..)?.iter().position(|b| *b == b'\n')?;
            let head = std::str::from_utf8(&out[at..end]).ok()?;
            at = end + 1;
            // `<id> <type> <size>`, or `<name> missing`.
            let size = match head.rsplit_once(' ') {
                Some((_, "missing" | "ambiguous")) | None => None,
                Some((_, size)) => Some(size.parse::<usize>().ok()?),
            };
            found.push(match size {
                Some(size) => {
                    let bytes = out.get(at..at + size)?.to_vec();
                    at += size + 1;
                    Some(bytes)
                }
                None => None,
            });
        }
        Some(found)
    }
}

// One question, asked from `root`: git answers with paths relative to it.
pub(crate) fn command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(["-c", "core.fsmonitor=false", "-C"])
        .arg(root)
        .args(args);
    command
}

// The `-z` records of an answer. A path that is not UTF-8 names nothing Jazyk reads.
pub(crate) fn records(bytes: &[u8]) -> impl Iterator<Item = &str> {
    bytes
        .split(|b| *b == 0)
        .filter_map(|r| std::str::from_utf8(r).ok())
        .filter(|r| !r.is_empty())
}

// A successful command's output, or None on failure or past the limit.
pub(crate) fn output_within(
    mut command: Command,
    limit: Duration,
    input: Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(input) = input {
        let mut stdin = child.stdin.take()?;
        // Written beside the read: two full pipes would wait for each other.
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let mut stdout = child.stdout.take()?;
    let (send, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.read_to_end(&mut bytes).is_ok();
        let _ = send.send(read.then_some(bytes));
    });
    let Ok(bytes) = answer.recv_timeout(limit) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let status = child.wait().ok()?;
    if status.success() {
        bytes
    } else {
        None
    }
}
