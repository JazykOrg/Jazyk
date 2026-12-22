// Links and follow-ups in the editor. A thread of its own reads them, and the server
// publishes what it found when the read ends.
// Mirrors docs/frontends/lsp.md#capabilities and #rebuilds-and-refresh.
use super::document::{line_len, path_to_uri, section_anchor};
use super::Lsp;
use crate::followups::Severity;
use crate::gen::{artifact_path, locate_head, GenSettings, Ledger};
use crate::md;
use crate::model::Section;
use crate::project::Project;
use crate::trace::{surface, At, Mark, ShownLink, Spot, Surface};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvError, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

// A read rests this many times as long as the last one took.
const REST: u32 = 10;
// How old a read gets while the editor is in use.
const STALE: Duration = Duration::from_secs(10);
// How often a host looks whether a running read ended.
const LOOK: Duration = Duration::from_millis(100);
// How many files a lens over a text names, and how many lenses the first line of a source
// file gets for its links.
const NAMED: usize = 3;

type Range = (usize, usize, usize, usize);

#[derive(Default)]
pub(super) struct Reading {
    pub(super) seen: Surface,
    running: Option<(Instant, Receiver<Surface>)>,
    due: bool,
    ended: Option<Instant>,
    took: Duration,
}

impl Reading {
    // How long the last read still rests.
    fn rest(&self) -> Duration {
        self.ended.map_or(Duration::ZERO, |ended| {
            (self.took * REST).saturating_sub(ended.elapsed())
        })
    }

    fn is_stale(&self) -> bool {
        self.ended
            .is_none_or(|ended| ended.elapsed() > STALE.max(self.took * REST))
    }

    // How long a host may sleep, or None when no read is going on or due.
    fn patience(&self) -> Option<Duration> {
        if self.running.is_some() {
            return Some(LOOK);
        }
        self.due.then(|| self.rest().max(LOOK))
    }
}

// A document's text with its sections as they stand in the editor.
struct Sheet {
    text: String,
    sections: BTreeMap<String, Section>,
}

impl Sheet {
    fn heading(&self, section: &str) -> Option<Range> {
        let s = self.sections.get(section)?;
        section_anchor(&self.text, s).or(Some((s.lines[0], 0, s.lines[0], 0)))
    }

    fn quote(&self, section: Option<&str>, quote: &str) -> Option<Range> {
        // A long excerpt ends in an ellipsis the text does not have.
        let quote = quote.trim_end_matches('…');
        match section {
            Some(section) => {
                md::locate_in_lines(&self.text, self.sections.get(section)?.lines, quote)
            }
            None => md::locate(&self.text, quote),
        }
    }

    fn first_line(&self) -> Range {
        (0, 0, 0, line_len(&self.text, 0))
    }

    // Where a spot stands: its sentence, else its section's heading, else the first line
    // for a whole file. None once its section is gone.
    fn find(&self, spot: &Spot, excerpt: Option<&str>) -> Option<Range> {
        spot.quote
            .as_deref()
            .or(excerpt)
            .and_then(|q| self.quote(spot.section.as_deref(), q))
            .or_else(|| match &spot.section {
                Some(section) => self.heading(section),
                None => Some(self.first_line()),
            })
    }

    // The section whose own text a line belongs to.
    fn section_at(&self, line: usize) -> Option<&str> {
        self.sections
            .iter()
            .filter(|(_, s)| matches!(s.kind.as_str(), "preamble" | "root" | "heading"))
            .find(|(_, s)| (s.lines[0]..s.lines[1]).contains(&line))
            .map(|(section, _)| section.as_str())
    }
}

fn holds(range: Range, line: usize, character: usize) -> bool {
    (range.0, range.1) <= (line, character) && (line, character) <= (range.2, range.3)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn titled(spot: &Spot) -> String {
    match spot.title.as_str() {
        "" => spot.path.clone(),
        title => format!("{} › {}", spot.path, title),
    }
}

fn unless_current(status: &str) -> String {
    match status {
        "current" => String::new(),
        status => format!(" · {status}"),
    }
}

impl Lsp {
    // ---- reading ----

    pub(super) fn reread(&mut self) {
        self.reading.due = true;
    }

    // The next event of a host, or None when it is time to look at a read again.
    pub(crate) fn wait<T>(&self, events: &Receiver<T>) -> Result<Option<T>, RecvError> {
        let Some(patience) = self.reading.patience() else {
            return events.recv().map(Some);
        };
        match events.recv_timeout(patience) {
            Ok(event) => Ok(Some(event)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(RecvError),
        }
    }

    // Publish a read that ended, and start one that is due.
    pub(crate) fn follow<W: Write>(&mut self, out: &mut W) {
        if let Some((started, read)) = &self.reading.running {
            let seen = match read.try_recv() {
                Ok(seen) => Some(seen),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => None,
            };
            self.reading.took = started.elapsed();
            self.reading.ended = Some(Instant::now());
            self.reading.running = None;
            if let Some(seen) = seen.filter(|seen| *seen != self.reading.seen) {
                self.reading.seen = seen;
                self.publish_all(out);
                self.repaint(out);
            }
        }
        if self.reading.due && self.reading.rest().is_zero() {
            self.reading.due = false;
            let (done, read) = std::sync::mpsc::channel();
            self.reading.running = Some((Instant::now(), read));
            let (root, set) = (self.root.clone(), self.own_set());
            std::thread::spawn(move || {
                // A project that selects no documents has nothing to show.
                done.send(with_project(&root, set.as_deref(), surface).unwrap_or_default())
                    .ok();
            });
        }
    }

    // While the editor is in use, what it shows does not grow old.
    pub(super) fn keep_fresh(&mut self) {
        if self.reading.running.is_none() && self.reading.is_stale() {
            self.reading.due = true;
        }
    }

    #[cfg(test)]
    pub(super) fn is_reading(&self) -> bool {
        self.reading.patience().is_some()
    }

    fn own_set(&self) -> Option<String> {
        self.serves_one_set()
            .then(|| self.out.file_name()?.to_str().map(str::to_string))
            .flatten()
    }

    // ---- places ----

    fn sheet(&self, path: &str) -> Sheet {
        let file = Path::new(path);
        let text = self.doc_text(path);
        let sections = if md::supported_format(file) {
            md::parse_document(file, &text)
        } else {
            BTreeMap::new()
        };
        Sheet { text, sections }
    }

    // The follow-ups about a file, each where it stands in the open text.
    fn marks_in(&self, path: &str) -> Vec<(Range, &Mark)> {
        let own = |m: &&Mark| m.spots.iter().any(|s| s.path == path);
        let marks: Vec<&Mark> = self.reading.seen.marks.iter().filter(own).collect();
        if marks.is_empty() {
            return Vec::new();
        }
        let sheet = self.sheet(path);
        let mut out: Vec<(Range, &Mark)> = Vec::new();
        for m in marks {
            for spot in m.spots.iter().filter(|s| s.path == path) {
                let found = sheet.find(spot, m.excerpt.as_deref());
                if let Some(range) = found.filter(|r| !out.contains(&(*r, m))) {
                    out.push((range, m));
                }
            }
        }
        out
    }

    pub(super) fn follow_up_diagnostics(&self, path: &str) -> Vec<Value> {
        self.marks_in(path)
            .into_iter()
            .map(|(range, m)| {
                let severity = match m.severity {
                    Severity::Error => 1,
                    Severity::Warning => 2,
                    Severity::Info => 3,
                };
                json!({
                    "range": self.range(range), "severity": severity, "source": "jazyk",
                    "code": m.kind, "message": format!("{}\n{}", m.note, m.action),
                    "data": {"jazykFollowUp": m.id},
                })
            })
            .collect()
    }

    pub(super) fn follow_up_actions(&self, path: &str, lines: (usize, usize)) -> Vec<Value> {
        let mut out = Vec::new();
        for (range, m) in self.marks_in(path) {
            if range.0 > lines.1 || range.2 < lines.0 {
                continue;
            }
            let (title, command, argument) = match (&m.confirms, m.kind.as_str()) {
                (Some(what), _) => (
                    "The code still matches",
                    "jazyk.confirmLink",
                    json!({"link": what}),
                ),
                (None, "review-intent") => {
                    ("Reviewed", "jazyk.dismissFollowUp", json!({"id": m.id}))
                }
                _ => continue,
            };
            out.push(json!({
                "title": title, "kind": "quickfix",
                "command": {"title": title, "command": command, "arguments": [argument]},
            }));
        }
        out.dedup();
        out
    }

    // The line of a test in its file, the first when the file does not name it.
    fn test_line(&self, file: &Path, name: Option<&str>) -> usize {
        let Some(name) = name.filter(|n| !n.is_empty()) else {
            return 0;
        };
        // A runner's name can carry the path of its module.
        let name = name.rsplit("::").next().unwrap_or(name);
        crate::vfs::read_to_string(file)
            .ok()
            .and_then(|text| text.lines().position(|l| l.contains(name)))
            .unwrap_or(0)
    }

    // The files of a link, then its tests, each with a line.
    fn code_of(&self, link: &ShownLink) -> Vec<(PathBuf, usize)> {
        let files = link.files.iter().map(|f| (self.root.join(f), 0));
        let tests = link.tests.iter().map(|t| {
            let file = self.root.join(&t.path);
            let line = self.test_line(&file, t.name.as_deref());
            (file, line)
        });
        files.chain(tests).collect()
    }

    // ---- lenses ----

    // Mirrors docs/frontends/lsp.md#capabilities.
    pub(super) fn link_lenses(&self, path: &str) -> Vec<(usize, usize, Value)> {
        let seen = &self.reading.seen;
        let lens = |line: usize, character: usize, title: String, link: &str, side: &str| {
            (
                line,
                character,
                json!({
                    "range": self.range((line, character, line, character)),
                    "command": {"title": title, "command": "jazyk.openLink",
                        "arguments": [{"link": link, "side": side}]},
                }),
            )
        };
        let mut out = Vec::new();
        let mut sheet = None;
        for link in self.links() {
            for spot in link.spots.iter().filter(|s| s.path == path) {
                let sheet = sheet.get_or_insert_with(|| self.sheet(path));
                let Some(range) = sheet.find(spot, None) else {
                    continue;
                };
                let title = format!("⇄ {}{}", names(link), unless_current(link.status));
                out.push(lens(range.0, range.1, title, &link.id, "code"));
            }
        }
        let carried = self.carried_by(path);
        for (n, (link, verb)) in carried.iter().take(NAMED).enumerate() {
            let place = link.spots.first().map(titled).unwrap_or_default();
            let mut title = format!("{verb} {place}{}", unless_current(link.status));
            if n + 1 == NAMED && carried.len() > NAMED {
                title.push_str(&format!(" (+{} more)", carried.len() - NAMED));
            }
            out.push(lens(0, 0, title, &link.id, "intent"));
        }
        if let Some(c) = seen.owners.get(path).map(|i| &seen.components[*i]) {
            out.push(lens(0, 0, format!("part of {}", c.name), &c.id, "intent"));
        }
        out
    }

    // The links as a document shows them. What only the ledger binds stands there as its
    // requirement.
    fn links(&self) -> impl Iterator<Item = &ShownLink> {
        self.reading.seen.links.iter().filter(|l| !l.bound)
    }

    // The links that name a source file, and what the file does for each. What only the
    // ledger binds is one here.
    fn carried_by(&self, path: &str) -> Vec<(&ShownLink, &'static str)> {
        let links = self.reading.seen.links.iter();
        links
            .filter(|l| !l.spots.is_empty())
            .filter_map(|l| {
                if l.files.iter().any(|f| f == path) {
                    Some((l, "implements"))
                } else if l.tests.iter().any(|t| t.path == path) {
                    Some((l, "tests"))
                } else {
                    None
                }
            })
            .collect()
    }

    // ---- what stands at a position ----

    // The links a position means: the one of the sentence there, or on a heading all of
    // its section's.
    fn links_at(&self, sheet: &Sheet, path: &str, line: usize, ch: usize) -> Vec<&ShownLink> {
        let here = |s: &&Spot| s.path == path;
        let quoted: Vec<&ShownLink> = self
            .links()
            .filter(|l| {
                l.spots.iter().filter(here).any(|s| {
                    s.quote
                        .as_deref()
                        .and_then(|q| sheet.quote(s.section.as_deref(), q))
                        .is_some_and(|r| holds(r, line, ch))
                })
            })
            .collect();
        if !quoted.is_empty() {
            return quoted;
        }
        let section = sheet.section_at(line);
        let heads = section.and_then(|s| sheet.heading(s)).map(|r| r.0) == Some(line);
        self.links()
            .filter(|l| {
                l.spots.iter().filter(here).any(|s| match &s.section {
                    Some(at) => heads && Some(at.as_str()) == section,
                    None => line == 0,
                })
            })
            .collect()
    }

    // What the links say at a position: what carries a text, or what a file is for.
    // Mirrors docs/frontends/lsp.md#capabilities.
    pub(super) fn link_card(&self, path: &str, line: usize, ch: usize) -> Option<(String, Range)> {
        let seen = &self.reading.seen;
        let named = seen.links.iter().flat_map(|l| &l.spots);
        if !named.map(|s| &s.path).any(|p| p == path) {
            return (line == 0).then(|| self.code_card(path)).flatten();
        }
        let sheet = self.sheet(path);
        let mut cards = Vec::new();
        for link in self.links_at(&sheet, path, line, ch) {
            let place = link.spots.iter().find(|s| s.path == path);
            let mut s = format!(
                "**{}** · {}\n\n",
                place.map(titled).unwrap_or_default(),
                link.status
            );
            if let Some(quote) = place.and_then(|p| p.quote.as_deref()) {
                s.push_str(&format!("> {quote}\n\n"));
            }
            for f in &link.files {
                s.push_str(&format!("- [{f}]({})\n", path_to_uri(&self.root.join(f))));
            }
            for t in &link.tests {
                let file = self.root.join(&t.path);
                let at = self.test_line(&file, t.name.as_deref()) + 1;
                s.push_str(&format!("- [{}]({}#L{at})", t.path, path_to_uri(&file)));
                let result = t.result.as_ref().map(|r| match t.reported {
                    true => format!("reported {r}"),
                    false => r.clone(),
                });
                for said in [t.name.as_ref().map(|n| format!("`{n}`")), result] {
                    s.push_str(&said.map(|x| format!(" · {x}")).unwrap_or_default());
                }
                s.push('\n');
            }
            let owned = link.files.iter().find_map(|f| self.owned(f));
            s.push_str(&owned.map(|o| format!("\n{o}\n")).unwrap_or_default());
            cards.push(s);
        }
        let len = line_len(&sheet.text, line);
        (!cards.is_empty()).then(|| (cards.join("\n---\n\n"), (line, 0, line, len)))
    }

    fn owned(&self, file: &str) -> Option<String> {
        let seen = &self.reading.seen;
        let c = &seen.components[*seen.owners.get(file)?];
        Some(format!(
            "part of **{}** (`{}`)",
            c.name,
            c.paths.join("`, `")
        ))
    }

    fn code_card(&self, path: &str) -> Option<(String, Range)> {
        let mut lines: Vec<String> = Vec::new();
        for (link, verb) in self.carried_by(path) {
            for spot in &link.spots {
                let at = self
                    .sheet(&spot.path)
                    .find(spot, None)
                    .map_or(1, |r| r.0 + 1);
                lines.push(format!(
                    "- {verb} [{}]({}#L{at}){}",
                    titled(spot),
                    self.doc_to_uri(&spot.path),
                    unless_current(link.status)
                ));
            }
        }
        let owned = self.owned(path).map(|o| format!("\n{o}"));
        lines.extend(owned);
        let len = line_len(&self.doc_text(path), 0);
        (!lines.is_empty()).then(|| (lines.join("\n"), (0, 0, 0, len)))
    }

    // Go to implementation: the files and tests of what stands at the position.
    // Mirrors docs/frontends/lsp.md#capabilities.
    pub(super) fn on_implementation(&self, params: &Value) -> Value {
        let Some((path, line, ch)) = self.pos(params) else {
            return Value::Null;
        };
        let mut found: Vec<(PathBuf, usize)> = Vec::new();
        if let Some((rid, _)) = self.requirement_at(&path, line, ch) {
            found.extend(self.bound_to(&rid));
        }
        let sheet = self.sheet(&path);
        let mut links = self.links_at(&sheet, &path, line, ch);
        if links.is_empty() {
            links = self.links_above(&path, sheet.section_at(line));
        }
        found.extend(links.into_iter().flat_map(|l| self.code_of(l)));
        let mut out: Vec<Value> = Vec::new();
        for (file, line) in found {
            let one = json!({"uri": path_to_uri(&file), "range": self.range((line, 0, line, 0))});
            if !out.contains(&one) {
                out.push(one);
            }
        }
        if out.is_empty() {
            Value::Null
        } else {
            json!(out)
        }
    }

    // The links that stand for a section as a whole, the nearest ones above it.
    fn links_above(&self, path: &str, section: Option<&str>) -> Vec<&ShownLink> {
        let mut best: (usize, Vec<&ShownLink>) = (0, Vec::new());
        for link in self.links() {
            let depth = link
                .spots
                .iter()
                .filter(|s| s.path == path && s.quote.is_none())
                .filter_map(|s| match (&s.section, section) {
                    (None, _) => Some(1),
                    (Some(at), Some(here)) => (here == at
                        || here
                            .strip_prefix(at.as_str())
                            .is_some_and(|r| r.starts_with('/')))
                    .then_some(at.len() + 1),
                    _ => None,
                })
                .max();
            match depth {
                Some(d) if d > best.0 => best = (d, vec![link]),
                Some(d) if d == best.0 => best.1.push(link),
                _ => {}
            }
        }
        best.1
    }

    // What a requirement's ledger row names, each file at the line its site sits on.
    fn bound_to(&self, rid: &str) -> Vec<(PathBuf, usize)> {
        let (set, local) = crate::webapi::sets::unqualify(rid);
        let project = set.and_then(|id| Project::load_set(&self.root, &id).ok());
        let (out, gen) = match &project {
            Some(p) => (p.out.clone(), GenSettings::resolve(p)),
            None => (self.out.clone(), self.gen.clone()),
        };
        let ledger = Ledger::load(&out);
        let Some(row) = ledger.requirements.get(&local) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for site in &row.sites {
            let file = gen.deliverable.join(&site.file);
            let text = crate::vfs::read_to_string(&file).unwrap_or_default();
            if let Some((line, _)) = locate_head(&text, &site.head, site.line) {
                found.push((file, line - 1));
            }
        }
        for f in &row.files {
            let file = gen.deliverable.join(f);
            if !found.iter().any(|(known, _)| *known == file) {
                found.push((file, 0));
            }
        }
        for test in std::iter::once(&row.test).chain(row.tests.values().map(|t| &t.test)) {
            if test.kind == "programmatic" {
                let file = artifact_path(&out, &gen, test);
                let line = self.test_line(&file, Some(&test.name));
                found.push((file, line));
            }
        }
        found
    }

    // ---- commands ----

    // `jazyk.openLink {link, side}`: one side of a link, or what describes a component.
    pub(super) fn on_open_link<W: Write>(&mut self, arg: &Value, out: &mut W) -> Value {
        let id = arg["link"].as_str().unwrap_or_default();
        let seen = &self.reading.seen;
        let link = seen.links.iter().find(|l| l.id == id);
        let target = if arg["side"] == "code" {
            link.and_then(|l| self.code_of(l).into_iter().next())
                .map(|(file, line)| (path_to_uri(&file), (line, 0, line, 0)))
        } else {
            let component = seen.components.iter().find(|c| c.id == id);
            link.and_then(|l| l.spots.first())
                .or_else(|| component.and_then(|c| c.spot.as_ref()))
                .and_then(|spot| {
                    let range = self.sheet(&spot.path).find(spot, None)?;
                    Some((self.doc_to_uri(&spot.path), range))
                })
        };
        let Some((uri, range)) = target else {
            return json!({"error": format!("nothing to open for {id}")});
        };
        let range = self.range(range);
        self.show_document(&uri, Some(range), out);
        json!({"uri": uri})
    }

    // `jazyk.confirmLink {link}`: a person says that the code still matches. A file stands
    // for every link that names it.
    pub(super) fn on_confirm_link<W: Write>(&mut self, arg: &Value, out: &mut W) -> Value {
        let Some(id) = arg["link"].as_str().map(str::to_string) else {
            return json!({"error": "jazyk.confirmLink needs {link}"});
        };
        let reply = with_project(&self.root, self.own_set().as_deref(), |at| {
            let args = json!({"confirm": [id]});
            crate::trace::sync(at, &args, &crate::mcp::record_requirements)
        });
        if reply.as_ref().is_ok_and(|v| v["rejected"].is_null()) {
            self.reading
                .seen
                .marks
                .retain(|m| m.confirms.as_ref() != Some(&id));
        }
        self.acted(reply, out)
    }

    // `jazyk.dismissFollowUp {id, reason}`. Reading a text is reason enough to close the
    // follow-up that asks for it, and no other.
    pub(super) fn on_dismiss<W: Write>(&mut self, arg: &Value, out: &mut W) -> Value {
        let id = arg["id"].as_str().unwrap_or_default().to_string();
        let reviews = id.starts_with("f:review-intent:");
        let reason = match arg["reason"].as_str().map(str::trim).unwrap_or_default() {
            "" if reviews => "reviewed",
            reason => reason,
        };
        let reply = with_project(&self.root, self.own_set().as_deref(), |at| {
            crate::trace::dismiss(at, &json!({"id": id, "reason": reason}))
        });
        if reply.is_ok() {
            self.reading.seen.marks.retain(|m| m.id != id);
        }
        self.acted(reply, out)
    }

    // What a click closed goes at once. The next read says what else it changed.
    fn acted<W: Write>(
        &mut self,
        reply: Result<Value, crate::trace::Refusal>,
        out: &mut W,
    ) -> Value {
        self.publish_all(out);
        self.reread();
        self.refresh(out);
        match reply {
            Ok(v) => v,
            Err(why) => json!({"error": why.message}),
        }
    }
}

// The project as a call of the trace names it.
fn with_project<T>(root: &Path, set: Option<&str>, f: impl FnOnce(&At) -> T) -> T {
    let project = Project::load(root);
    f(&At {
        root,
        project: Some(&project),
        set,
        base: None,
        looks: false,
    })
}

// The files a link names, tests last, by their names alone.
fn names(link: &ShownLink) -> String {
    let mut names: Vec<&str> = Vec::new();
    let paths = link.files.iter().chain(link.tests.iter().map(|t| &t.path));
    for name in paths.map(|p| file_name(p)) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let mut out = names
        .iter()
        .take(NAMED)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > NAMED {
        out.push_str(&format!(" (+{} more)", names.len() - NAMED));
    }
    out
}
