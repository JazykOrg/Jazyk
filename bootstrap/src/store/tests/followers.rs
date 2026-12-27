// What names a section goes with it, and what quotes a requirement's sentence goes with the
// requirement. Mirrors docs/compiler/alignment.md#what-goes-along.
use super::*;

const LEAD: &str = "A reminder fires ten minutes before its event starts.";
const CASE: &str = "E.g.: a meeting at 09:00 is announced at 08:50 on every device.";
const SPAN: &str = "Quiet hours last from 22:00 to 07:00.";

const PLAN: &str = "# Planner

The planner keeps the events of one person.

## Reminders

A reminder fires ten minutes before its event starts.
It names the event and the place where the event happens.
The reader dismisses a reminder with one tap on the screen.
E.g.: a meeting at 09:00 is announced at 08:50 on every device.

## Quiet hours

Quiet hours last from 22:00 to 07:00.
No reminder fires while quiet hours last.
A reminder that was held back fires when they end.
";

fn parsed(files: &[(&str, &str)]) -> crate::reconcile::ParsedDocs {
    let parse = |text: &str| (hash_hex(text), crate::md::parse_sections(text));
    files
        .iter()
        .map(|(doc, text)| (doc.to_string(), parse(text)))
        .collect()
}

fn criterion(requirement: &str, source: SourceRef) -> Criterion {
    Criterion {
        requirement: requirement.into(),
        statement: format!("Observed: {}", source.quote),
        kind: "positive".into(),
        source: Some(source),
        ..Default::default()
    }
}

// A compiled planner: two requirements, a criterion on the sentence of one of them, one
// with a quote of its own, a quoted attribute, and a question about a section.
fn planner() -> Store {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    s.sync_docs(&parsed(&[("plan.md", PLAN)]));
    let reminders = "/planner/reminders";
    let quiet = "/planner/quiet-hours";
    let mut hours = entity("Quiet hours");
    hours.mentions = vec![mention("plan.md", quiet, SPAN)];
    hours.attributes = vec![Attribute {
        name: "start".into(),
        r#type: None,
        value: Some("22:00".into()),
        provenance: Provenance::Quote(mention("plan.md", quiet, SPAN)),
    }];
    s.graph.entities.insert("ent:quiet".into(), hours);
    let mut span = req_at("plan.md", quiet, SPAN);
    span.entities = vec!["ent:quiet".into()];
    s.graph.requirements.insert("req:span".into(), span);
    let lead = req_at("plan.md", reminders, LEAD);
    s.graph.requirements.insert("req:lead".into(), lead);
    let lead = criterion("req:lead", mention("plan.md", reminders, LEAD));
    s.graph.criteria.insert("crit:lead".into(), lead);
    let case = criterion("req:lead", mention("plan.md", reminders, CASE));
    s.graph.criteria.insert("crit:case".into(), case);
    let question = Diagnostic {
        rule: "question".into(),
        severity: "info".into(),
        subjects: vec![format!("plan.md#{quiet}")],
        message: "Do quiet hours follow the reader's time zone?".into(),
        reasoning: None,
        lifecycle: "open".into(),
        triage: None,
        prompt: Some(DiagnosticPrompt {
            question: "Which one?".into(),
            options: vec![PromptOption {
                label: "Say so".into(),
                edit: Some(SuggestedEdit {
                    doc: "plan.md".into(),
                    section: quiet.into(),
                    old_text: SPAN.into(),
                    new_text: "Quiet hours last from 22:00 to 07:00 local time.".into(),
                    facts: Vec::new(),
                }),
                answer: None,
            }],
            freeform: false,
        }),
        answer: None,
        goal: None,
        created: None,
        updated: None,
    };
    s.graph.diagnostics.insert("diag:zone".into(), question);
    s
}

// Where the quote of a criterion stands.
fn at(s: &Store, id: &str) -> String {
    let source = s.graph.criteria[id].source.as_ref().unwrap();
    format!("{}#{}", source.doc, source.section)
}

fn start(s: &Store) -> &SourceRef {
    match &s.graph.entities["ent:quiet"].attributes[0].provenance {
        Provenance::Quote(source) => source,
        other => panic!("{other:?}"),
    }
}

fn commit(s: &mut Store, ops: Vec<Op>) -> CommitReport {
    let report = s.apply(ops, &Commit::store("chat-graph-edit"));
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    report
}

fn restate(id: &str, statement: Option<&str>, source: SourceRef) -> Op {
    Op::UpdateRequirement {
        id: id.into(),
        statement: statement.map(String::from),
        entities: None,
        edges: None,
        transition: None,
        clear_transition: false,
        source: Some(source),
        provenance: None,
    }
}

#[test]
fn a_renamed_heading_takes_its_criteria_attributes_and_questions_along() {
    let mut s = planner();
    let text = PLAN
        .replace("## Reminders", "## Reminder rules")
        .replace("## Quiet hours", "## Silent hours");
    s.sync_docs(&parsed(&[("plan.md", &text)]));
    assert!(s.sweep().is_empty());
    assert_eq!(at(&s, "crit:lead"), "plan.md#/planner/reminder-rules");
    assert_eq!(at(&s, "crit:case"), "plan.md#/planner/reminder-rules");
    assert_eq!(start(&s).section, "/planner/silent-hours");
    let question = &s.graph.diagnostics["diag:zone"];
    assert_eq!(question.subjects, vec!["plan.md#/planner/silent-hours"]);
    let edit = question.prompt.as_ref().unwrap().options[0].edit.as_ref();
    assert_eq!(edit.unwrap().section, "/planner/silent-hours");
    assert!(s.stale_extras("plan.md").0.is_empty());
}

#[test]
fn a_section_carried_to_another_page_asks_for_no_placement() {
    let mut s = planner();
    let page = "# Reminders and quiet hours

## Reminders

A reminder fires ten minutes before the event.
It names the event and the place where the event happens.
The reader dismisses a reminder with one tap on the screen.
E.g.: a meeting at 09:00 is announced at 08:50 on every device.

## Quiet hours

Quiet hours last from 22:00 to 07:00.
No reminder fires while quiet hours last.
Held reminders fire when they end.
";
    let front = "# Planner\n\nThe planner keeps the events of one person.\n";
    s.sync_docs(&parsed(&[("plan.md", front), ("reminders.md", page)]));
    assert!(s.status.alignment.is_empty(), "{:?}", s.status.alignment);
    assert!(s.sweep().is_empty());
    let reminders = "reminders.md#/reminders-and-quiet-hours/reminders";
    let quiet = "reminders.md#/reminders-and-quiet-hours/quiet-hours";
    assert!(s.graph.requirements["req:lead"]
        .anchored_at("reminders.md", "/reminders-and-quiet-hours/reminders"));
    // The sentence of the first criterion was reworded with its requirement's, so the
    // requirement's entry stands for both. The other one's stands as it was.
    assert_eq!(at(&s, "crit:lead"), reminders);
    assert_eq!(at(&s, "crit:case"), reminders);
    assert_eq!(s.stale_extras("reminders.md").0, vec!["req:lead"]);
    assert_eq!(start(&s).doc, "reminders.md");
    assert_eq!(s.graph.diagnostics["diag:zone"].subjects, vec![quiet]);
    // The reader of the moved section sees what changed in it, and the journal the move.
    let dirty = s.status.changes.iter().find(|c| c.subject == reminders);
    let detail = &dirty.expect("the carried section is dirty").detail;
    assert_eq!(
        detail["removedLines"],
        serde_json::json!([LEAD]),
        "{detail}"
    );
    assert!(!(s.status.changes.iter()).any(|c| c.kind == CHANGE_SECTION_REMOVED));
    let entry: JournalEntry = yaml_to(&crate::layout::journal_file(&s.out, 3)).unwrap();
    assert_eq!(entry.kind, "align");
    assert_eq!(entry.mutations[0]["op"], "move");
    assert_eq!(entry.mutations[0]["to"], quiet);
}

// Two sections of the same title trade their pages, and each quote goes with its text.
#[test]
fn sections_that_trade_places_keep_their_own_quotes() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    let page = |body: &str| format!("# Page\n\n## Notes\n\n{body}\n");
    let red = "Red lamps are switched off at midnight by the night porter.";
    let blue = "Blue doors open outward so that nobody is caught behind one.";
    s.sync_docs(&parsed(&[("a.md", &page(red)), ("b.md", &page(blue))]));
    for (id, doc, quote) in [("red", "a.md", red), ("blue", "b.md", blue)] {
        let source = mention(doc, "/page/notes", quote);
        let requirement = req_at(doc, "/page/notes", quote);
        (s.graph.requirements).insert(format!("req:{id}"), requirement);
        let criterion = criterion(&format!("req:{id}"), source);
        s.graph.criteria.insert(format!("crit:{id}"), criterion);
    }
    s.sync_docs(&parsed(&[("a.md", &page(blue)), ("b.md", &page(red))]));
    for (id, doc) in [("red", "b.md"), ("blue", "a.md")] {
        assert!(s.graph.requirements[&format!("req:{id}")].anchored_at(doc, "/page/notes"));
        assert_eq!(at(&s, &format!("crit:{id}")), format!("{doc}#/page/notes"));
    }
}

#[test]
fn a_criterion_takes_the_new_quote_of_its_requirement_while_the_statement_stays() {
    let reworded = "A reminder fires ten minutes ahead of its event.";
    let text = PLAN.replace(LEAD, reworded);
    let new = mention("plan.md", "/planner/reminders", reworded);
    let edited = || {
        let mut s = planner();
        s.sync_docs(&parsed(&[("plan.md", &text)]));
        s
    };

    let mut s = edited();
    commit(&mut s, vec![restate("req:lead", None, new.clone())]);
    assert_eq!(s.graph.criteria["crit:lead"].source.as_ref(), Some(&new));
    assert_eq!(
        s.graph.criteria["crit:case"].source.as_ref().unwrap().quote,
        CASE
    );
    assert!(s.stale_extras("plan.md").0.is_empty());

    // Another obligation leaves the old evidence behind, where the section's goal lists it.
    let mut s = edited();
    let other = Some("A reminder fires ahead of the event.");
    commit(&mut s, vec![restate("req:lead", other, new.clone())]);
    assert_eq!(
        s.graph.criteria["crit:lead"].source.as_ref().unwrap().quote,
        LEAD
    );
    assert_eq!(s.stale_extras("plan.md").0, vec!["crit:lead"]);

    // Revised with it, the criterion follows.
    let mut s = edited();
    let revised = Op::UpdateCriterion {
        id: "crit:lead".into(),
        statement: Some("Ten minutes before the event the reminder is on the screen.".into()),
        kind: None,
        measure: None,
        given: None,
        when: None,
        then: None,
        entities: None,
    };
    let ops = vec![restate("req:lead", other, new.clone()), revised];
    commit(&mut s, ops);
    assert_eq!(s.graph.criteria["crit:lead"].source.as_ref(), Some(&new));
    assert!(s.stale_extras("plan.md").0.is_empty());
}

// A criterion that was derived from the statement of a requirement.
fn derived(statement: &str) -> Criterion {
    Criterion {
        requirement: "req:lead".into(),
        statement: statement.into(),
        kind: "negative".into(),
        provenance: Some(Provenance::Derived {
            from: vec!["req:lead".into()],
            reasoning: "The other side of the rule.".into(),
        }),
        ..Default::default()
    }
}

// Mirrors docs/compiler/model/criterion.md#lifecycle.
#[test]
fn a_derived_criterion_that_comes_with_the_new_statement_stays_current() {
    const EARLY: &str = "No reminder fires an hour early.";
    let place = mention("plan.md", "/planner/reminders", LEAD);
    let other = Some("A reminder fires ahead of the event.");
    let confirm: Op = serde_json::from_value(serde_json::json!({
        "op": "update_criterion", "id": "crit:early", "statement": EARLY,
    }))
    .unwrap();
    let stale = |ops: Vec<Op>| {
        let mut s = planner();
        s.graph.criteria.insert("crit:early".into(), derived(EARLY));
        commit(&mut s, ops);
        s.graph.criteria["crit:early"].stale
    };
    let reword = || restate("req:lead", other, place.clone());
    assert!(stale(vec![reword()]));
    assert!(!stale(vec![reword(), confirm.clone()]));
    assert!(!stale(vec![confirm, reword()]));
}

// The board of a store on its documents.
fn board(s: &Store) -> crate::board::Board {
    let project = crate::board::tests::project_for(s);
    crate::board::Board::derive(s, &project, &crate::board::tests::control_auto())
}

// Nobody is asked where a sentence went that stands word for word in one other place, and
// the section it came to is read with it.
// Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
#[test]
fn a_sentence_that_moved_takes_all_that_quotes_it_along() {
    let mut s = planner();
    let text = PLAN
        .replace(&format!("{SPAN}\n"), "")
        .replace(&format!("{LEAD}\n"), "");
    let night = format!("{text}\n## Night\n\n{SPAN}\nThe screen is dark at night.\n");
    let alerts = format!("# Alerts\n\n{LEAD}\n");
    s.sync_docs(&parsed(&[("plan.md", &night), ("alerts.md", &alerts)]));
    assert!(s.status.alignment.is_empty(), "{:?}", s.status.alignment);
    let at_night = mention("plan.md", "/planner/night", SPAN);
    let night = std::slice::from_ref(&at_night);
    assert_eq!(s.graph.requirements["req:span"].sources, night);
    assert_eq!(s.graph.entities["ent:quiet"].mentions, night);
    assert_eq!(start(&s), &at_night);
    assert_eq!(at(&s, "crit:lead"), "alerts.md#/alerts");
    // The case it illustrates stayed behind.
    assert_eq!(at(&s, "crit:case"), "plan.md#/planner/reminders");
    assert!(s.stale_extras("plan.md").0.is_empty());
    assert!(s.sweep().is_empty());

    let entry: JournalEntry =
        yaml_to(&crate::layout::journal_file(&s.out, s.status.generation)).unwrap();
    assert_eq!(entry.kind, "align");
    let quiet = "plan.md#/planner/quiet-hours";
    let moved = serde_json::json!({"op": "move", "anchor": "req:span", "from": quiet,
        "to": "plan.md#/planner/night"});
    assert!(entry.mutations.contains(&moved), "{:?}", entry.mutations);

    // No goal places it. The section's own goal says where it came from, while it is there.
    let reads = "g:reconcile-section:plan.md#/planner/night";
    let open = board(&s);
    assert!(open.goals.iter().all(|g| g.kind != "place-anchors"));
    let goal = open.goal(reads).unwrap();
    assert_eq!(
        goal.change["dirty"]["movedHere"],
        serde_json::json!([{"anchor": "req:span", "from": quiet}])
    );
    let hint = format!("moved here from {quiet}: req:span");
    assert!(goal.hints.contains(&hint), "{:?}", goal.hints);
    let gone = Op::DeleteRequirement {
        id: "req:span".into(),
        reason: "said elsewhere".into(),
    };
    commit(&mut s, vec![gone]);
    let goal = board(&s).goal(reads).unwrap().clone();
    assert!(goal.change["dirty"].get("movedHere").is_none());
    assert!(!goal.hints.iter().any(|h| h.starts_with("moved here")));
}

// The planner with every section read, as the last batch of its build left it.
fn read_planner() -> Store {
    let mut s = planner();
    s.status.changes.clear();
    for section in ["/planner", "/planner/reminders", "/planner/quiet-hours"] {
        let mark = Coverage {
            state: "covered".into(),
            note: Some(format!("read {section}")),
            claimed_by: None,
        };
        let coverage = &mut s.docs.get_mut("plan.md").unwrap().coverage;
        coverage.insert(section.into(), mark);
    }
    s
}

// The sections of the plan that a goal asks somebody to read.
fn to_read(s: &Store) -> Vec<String> {
    let goals = board(s).goals.into_iter();
    let read = goals.filter(|g| g.kind == "reconcile-section");
    let mut places: Vec<String> = read
        .filter_map(|g| Some(g.target.strip_prefix("plan.md#")?.to_string()))
        .collect();
    places.sort();
    places
}

// Sentences gathered in a new section: only that one is to read. The sections they left are
// what they were, so they keep their marks.
// Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
#[test]
fn a_section_that_only_lost_sentences_to_another_stays_read() {
    const DEVICE: &str = "It names the event and the place where the event happens.";
    let reminders = "/planner/reminders";
    let gathered = |sentence: &str, more: &str| {
        let text = PLAN.replace(&format!("{sentence}\n"), "");
        format!("{text}\n## Defaults\n\n{sentence}\n{more}")
    };
    let mut s = read_planner();
    s.sync_docs(&parsed(&[("plan.md", &gathered(DEVICE, ""))]));
    assert_eq!(to_read(&s), ["/planner/defaults"]);
    let coverage = &s.docs["plan.md"].coverage;
    let note = coverage[reminders].note.as_deref();
    assert_eq!(note, Some("read /planner/reminders"));

    // A section that nobody read before is still to read.
    let mut s = read_planner();
    let coverage = &mut s.docs.get_mut("plan.md").unwrap().coverage;
    coverage.remove(reminders);
    s.sync_docs(&parsed(&[("plan.md", &gathered(DEVICE, ""))]));
    assert_eq!(to_read(&s), ["/planner/defaults", reminders]);

    // So is one that lost another sentence for good, or says something new.
    for (was, now) in [
        (
            "The reader dismisses a reminder with one tap on the screen.\n",
            "",
        ),
        ("with one tap on the screen", "with two taps on the screen"),
    ] {
        let mut s = read_planner();
        let text = gathered(DEVICE, "").replace(was, now);
        s.sync_docs(&parsed(&[("plan.md", &text)]));
        assert_eq!(to_read(&s), ["/planner/defaults", reminders], "{was}");
    }

    // A short sentence can stand anywhere by chance.
    let short = PLAN.replace(DEVICE, "It is on.");
    let mut s = read_planner();
    s.docs.get_mut("plan.md").unwrap().sections = crate::md::parse_sections(&short);
    let text = short.replace("It is on.\n", "");
    let text = format!("{text}\n## Defaults\n\nIt is on.\n");
    s.sync_docs(&parsed(&[("plan.md", &text)]));
    assert_eq!(to_read(&s), ["/planner/defaults", reminders]);
}

// Sentences that moved keep their requirements, so the section they came to has nothing to
// extract. One that says more has.
// Mirrors docs/compiler/goals/reconcile-section.md#nothing-new.
#[test]
fn a_section_of_moved_sentences_asks_for_no_skill() {
    let at_night = "plan.md#/planner/night";
    let goal_of = |more: &str| {
        let text = PLAN.replace(&format!("{SPAN}\n"), "");
        let mut s = read_planner();
        let text = format!("{text}\n## Night\n\n{SPAN}\n{more}");
        s.sync_docs(&parsed(&[("plan.md", &text)]));
        let open = board(&s);
        let goal = open.goal(&format!("g:reconcile-section:{at_night}"));
        let last = goal.unwrap().hints.last().unwrap().clone();
        let skills = crate::goals::skills_for("reconcile-section", &s, at_night);
        (skills, last.starts_with("nothing here is new"))
    };
    assert_eq!(goal_of(""), (vec![], true));
    let more = "The screen is dark at night.\n";
    assert_eq!(goal_of(more), (vec!["extraction"], false));

    // The same for a section somebody read, once only sentences are gone.
    let reminders = "plan.md#/planner/reminders";
    let after = |text: &str, marked: bool| {
        let mut s = read_planner();
        if !marked {
            let coverage = &mut s.docs.get_mut("plan.md").unwrap().coverage;
            coverage.remove("/planner/reminders");
        }
        s.sync_docs(&parsed(&[("plan.md", text)]));
        let open = board(&s);
        let goal = open.goal(&format!("g:reconcile-section:{reminders}"));
        let was = goal.unwrap().change["dirty"]["wasMarked"].clone();
        let skills = crate::goals::skills_for("reconcile-section", &s, reminders);
        (was, skills.is_empty())
    };
    let tap = "The reader dismisses a reminder with one tap on the screen.\n";
    let shorter = PLAN.replace(tap, "");
    let covered = serde_json::json!("covered");
    assert_eq!(after(&shorter, true), (covered.clone(), true));
    assert_eq!(after(&shorter, false), (serde_json::Value::Null, false));
    let longer = PLAN.replace("with one tap", "with two taps");
    assert_eq!(after(&longer, true), (covered, false));
}

// A batch that has nothing to extract carries the short contract. One section that says
// something new brings the full one, which stands for the short one from then on.
// Mirrors docs/compiler/goals/reconcile-section.md#nothing-new.
#[test]
fn a_batch_of_moved_sentences_carries_the_short_contract() {
    use crate::session::{contract_keys, initial_loaded, preview, session_prompt_elided};
    use crate::session::{Delivered, ProjectBlock, Protocol};
    const SHORT: &str = "This goal checks one section after an edit";
    const FULL: &str = "This goal reconciles one section";
    let gathered = |more: &str| {
        let text = PLAN.replace(&format!("{SPAN}\n"), "");
        let mut s = read_planner();
        let text = format!("{text}\n## Night\n\n{SPAN}\n\n## Screen\n\n{more}");
        s.sync_docs(&parsed(&[("plan.md", &text)]));
        let goals = board(&s).goals.into_iter();
        let read = goals.filter(|g| g.kind == "reconcile-section");
        (read.collect::<Vec<Goal>>(), s)
    };
    let forms = |prompt: &str| (prompt.matches(SHORT).count(), prompt.matches(FULL).count());
    // The new section, and the one that lost the last sentence the graph quotes.
    let (moved, s) = gathered("");
    assert_eq!(moved.len(), 2);
    assert_eq!(forms(&preview(&s, &moved)), (1, 0));
    let short = contract_keys(&s, &moved, Protocol::Serving);
    let (both, news) = gathered("The screen is dark at night.\n");
    assert_eq!(both.len(), 3);
    assert_eq!(forms(&preview(&news, &both)), (0, 1));
    let full = contract_keys(&news, &both, Protocol::Serving);

    let later = |store: &Store, goals: &[Goal], kinds: &BTreeSet<String>| {
        let (loaded, skills) = initial_loaded(store, goals);
        let block = ProjectBlock::compute(store, goals, "auto");
        let read = Delivered {
            kinds: kinds.clone(),
            ..Default::default()
        };
        let protocol = Protocol::Serving;
        let prompt = session_prompt_elided(store, goals, &loaded, &skills, &block, &read, protocol);
        forms(&prompt)
    };
    assert_eq!(later(&s, &moved, &full), (0, 0));
    assert_eq!(later(&s, &moved, &short), (0, 0));
    assert_eq!(later(&news, &both, &short), (0, 1));
}

// A requirement brings a mention to each of its entities. Its sentence is gone, so the goal
// names the requirement alone. A mention of the entity's own is named with its repair.
// Mirrors docs/compiler/goals/reconcile-section.md#created-when.
#[test]
fn a_mention_that_a_requirement_quotes_too_is_not_named_apart() {
    let stale = |quoted: &str| {
        let mut s = read_planner();
        let lead = s.graph.requirements.get_mut("req:lead").unwrap();
        lead.entities = vec!["ent:quiet".into()];
        let hours = s.graph.entities.get_mut("ent:quiet").unwrap();
        hours
            .mentions
            .push(mention("plan.md", "/planner/reminders", quoted));
        let text = PLAN.replace(quoted, "A reminder fires when somebody asks for it.");
        s.sync_docs(&parsed(&[("plan.md", &text)]));
        let goals = board(&s).goals.into_iter();
        let goal = goals
            .into_iter()
            .find(|g| !g.change["staleAnchors"].is_null());
        goal.map(|g| (g.change["staleAnchors"].clone(), g.hints))
    };
    let (anchors, hints) = stale(LEAD).unwrap();
    assert_eq!(anchors, serde_json::json!(["req:lead"]), "{hints:?}");
    const NAMES: &str = "It names the event and the place where the event happens.";
    let (anchors, hints) = stale(NAMES).unwrap();
    assert_eq!(anchors, serde_json::json!(["ent:quiet"]), "{hints:?}");
    let hint = hints.iter().find(|h| h.starts_with("stale ent:quiet"));
    let hint = hint.unwrap_or_else(|| panic!("{hints:?}"));
    assert!(
        hint.contains("`upsert_entity` with a new `mention`"),
        "{hint}"
    );
}

// The opening of a small batch that reads every changed section, and what it leaves with the
// agent.
fn small_batch(s: &Store, read: &mut crate::session::Delivered) -> String {
    use crate::session::{contract_keys, initial_loaded, is_small, session_prompt_elided};
    use crate::session::{ProjectBlock, Protocol};
    let goals = board(s).goals.into_iter();
    let goals: Vec<Goal> = goals.filter(|g| g.kind == "reconcile-section").collect();
    assert!(is_small(s, &goals));
    let (loaded, skills) = initial_loaded(s, &goals);
    let block = ProjectBlock::compute(s, &goals, "auto");
    let small = Protocol::SmallBatch;
    let prompt = session_prompt_elided(s, &goals, &loaded, &skills, &block, read, small);
    assert!(!prompt.contains("\n\n\n"), "{prompt}");
    read.kinds.extend(contract_keys(s, &goals, small));
    prompt
}

// An agent that edited a few sentences reads them once: what is new, what the edit left, the
// text, and the requirements there.
// Mirrors docs/frontends/mcp.md#a-small-batch.
#[test]
fn a_small_batch_says_each_thing_once() {
    use crate::model::{ReqEdge, Transition};
    use crate::session::Delivered;
    let opened = |s: &Store, read: &Delivered| small_batch(s, &mut read.clone());
    let mut s = read_planner();
    for r in s.graph.requirements.values_mut() {
        r.statement = r.sources[0].quote.clone();
    }
    let lead = s.graph.requirements.get_mut("req:lead").unwrap();
    lead.entities = vec!["ent:order".into()];
    lead.edges.push(ReqEdge {
        a: "ent:quiet".into(),
        b: "ent:order".into(),
        rel_type: Some("dependency".into()),
        cardinality: None,
    });
    lead.transition = Some(Transition {
        subject: "ent:order".into(),
        from: "set".into(),
        to: "fired".into(),
        trigger: Some("ten minutes before".into()),
        guard: None,
    });
    let text = PLAN
        .replace("ten minutes before its", "five minutes before its")
        .replace(&format!("{SPAN}\n"), "")
        .replace("last.\n", "last.\nAn alarm fires\nat any time.\n");
    s.sync_docs(&parsed(&[(
        "plan.md",
        &format!("{text}\n## Night\n\n{SPAN}\n"),
    )]));
    let prompt = opened(&s, &Delivered::default());
    let (contracts, goals) = prompt.split_once("## Goals\n").unwrap();
    assert!(contracts.contains("## What these goals ask for"));
    assert!(contracts.contains("\n### New sentences"), "{contracts}");
    for left_out in ["## Project", "## Loaded", "Hints:", "Gate:", "[skill:"] {
        assert!(!prompt.contains(left_out), "{left_out}");
    }
    let expected = r#"
### g:reconcile-section:plan.md#/planner/night

- New: nothing, the graph quotes every sentence that stands here
- moved here from plan.md#/planner/quiet-hours: req:span
- 1 known entities named in the document: Quiet hours (ent:quiet); the graph has 1 in all; search before creating

Text under "Night":

Quiet hours last from 22:00 to 07:00.

Requirements here:

- req:span (ent:quiet): Quiet hours last from 22:00 to 07:00.

### g:reconcile-section:plan.md#/planner/quiet-hours

- New: "An alarm fires at any time."
- moved away to plan.md#/planner/night: req:span

Text under "Quiet hours":

No reminder fires while quiet hours last.
An alarm fires
at any time.
A reminder that was held back fires when they end.

Requirements here: none

### g:reconcile-section:plan.md#/planner/reminders

- stale req:lead "A reminder fires ten minutes before its event starts." was quoted "A reminder fires ten minutes before its event starts.", nearest now "A reminder fires five minutes before its event starts."; the same sentence: crit:lead

Text under "Reminders":

A reminder fires five minutes before its event starts.
It names the event and the place where the event happens.
The reader dismisses a reminder with one tap on the screen.
E.g.: a meeting at 09:00 is announced at 08:50 on every device.

Requirements here:

- req:lead (ent:order): A reminder fires ten minutes before its event starts.
  - edges: ent:quiet → ent:order (dependency)
  - transition: ent:order set → fired (ten minutes before)
  - crit:case: Observed: E.g.: a meeting at 09:00 is announced at 08:50 on every device.
  - crit:lead: Observed: A reminder fires ten minutes before its event starts.
"#;
    assert_eq!(goals, expected);
    // The next batch refers to the contracts.
    let read = Delivered {
        contract: true,
        kinds: BTreeSet::from(["reconcile-section".to_string()]),
        ..Default::default()
    };
    let later = opened(&s, &read);
    assert!(later.ends_with(goals) && later.len() < prompt.len() / 2);
    assert!(!later.contains("### New sentences"), "{later}");
    // A placement can ask to read a statement again whose quote stands.
    assert!(!prompt.contains("read again req:"), "{prompt}");
    s.status.reevaluate = vec!["req:span".into()];
    let asked = opened(&s, &read);
    let night = asked.split("\n### ").find(|goal| goal.contains("/night"));
    let line = "\n- read again req:span: a placement put the quote here";
    assert!(night.unwrap().contains(line), "{asked}");
    assert_eq!(asked.matches("read again req:").count(), 1, "{asked}");
}

// The contract of a small batch explains what its goals hold and nothing else, and an agent
// reads each part once.
// Mirrors docs/compiler/goals/reconcile-section.md#a-few-new-sentences.
#[test]
fn a_small_batch_explains_what_its_goals_hold() {
    use crate::session::Delivered;
    const READ: &str = "The contract that came with an earlier batch still holds.";
    let contract = |text: &str, read: &mut Delivered| {
        let mut s = read_planner();
        s.sync_docs(&parsed(&[("plan.md", text)]));
        let prompt = small_batch(&s, read);
        let (_, contract) = prompt
            .split_once("## What these goals ask for\n\n")
            .unwrap();
        let (contract, _) = contract.split_once("\n\n## Goals\n").unwrap();
        contract.to_string()
    };
    let parts = |contract: &str| -> Vec<&str> {
        let all = [
            "Each goal is one section",
            "### New sentences",
            "### What the edit left",
            "- `moved here`",
            "- `moved away`",
            "- `stale`",
            "that lost its sentence",
            "### The mark",
        ];
        all.into_iter()
            .filter(|part| contract.contains(part))
            .collect()
    };
    let longer = PLAN.replace("last.\n", "last.\nAn alarm fires at any time.\n");
    let mut read = Delivered::default();
    let first = contract(&longer, &mut read);
    let plain = [
        "Each goal is one section",
        "### New sentences",
        "### The mark",
    ];
    assert_eq!(parts(&first), plain, "{first}");
    assert_eq!(contract(&longer, &mut read), READ);
    // A later batch brings what is new to the agent.
    let text = longer
        .replace("ten minutes before its", "five minutes before its")
        .replace(&format!("{SPAN}\n"), "");
    let text = format!("{text}\n## Night\n\n{SPAN}\n");
    let later = contract(&text, &mut read);
    let left = "### What the edit left\n\n- `moved here`: the sentence of these requirements";
    assert!(later.starts_with(&format!("{READ}\n\n{left}")), "{later}");
    assert_eq!(parts(&later).len(), 4, "{later}");
    let items = later.lines().filter(|line| line.starts_with("- "));
    assert_eq!(items.count(), 3, "{later}");
    assert_eq!(later.matches("\n\n").count(), 2, "{later}");
    assert_eq!(contract(&text, &mut read), READ);
    // The contract of a larger batch says all of it.
    let mut read = Delivered {
        kinds: BTreeSet::from(["reconcile-section".to_string()]),
        ..Default::default()
    };
    assert_eq!(contract(&text, &mut read), READ);
}

// Evidence that was written for a statement needs a look when the statement changes, and the
// contract says so where such evidence is shown.
// Mirrors docs/frontends/mcp.md#a-small-batch.
#[test]
fn a_small_batch_marks_the_criteria_derived_from_a_statement() {
    let text = PLAN.replace("ten minutes before its", "five minutes before its");
    let asks = "\n- A criterion marked `derived` was written for the `statement` above it.";
    let opened = |has: bool, read: &mut crate::session::Delivered| {
        let mut s = read_planner();
        if has {
            let early = derived("No reminder fires an hour early.");
            s.graph.criteria.insert("crit:early".into(), early);
        }
        s.sync_docs(&parsed(&[("plan.md", &text)]));
        small_batch(&s, read)
    };
    let mut read = Default::default();
    let prompt = opened(false, &mut read);
    assert!(!prompt.contains(asks), "{prompt}");
    assert!(prompt.contains("\n  - crit:lead: Observed: "), "{prompt}");
    let row = "\n  - crit:early (derived): No reminder fires an hour early.";
    for told in [1, 0] {
        let prompt = opened(true, &mut read);
        assert_eq!(prompt.matches(asks).count(), told, "{prompt}");
        assert!(prompt.contains(row), "{prompt}");
    }
}

// A line of a build cuts a long sentence. A small batch says it nowhere else, and the agent
// has to quote it.
// Mirrors docs/frontends/mcp.md#a-small-batch.
#[test]
fn a_long_changed_sentence_stands_in_full_beside_its_old_quote() {
    let says = |town: &str| {
        let places = (1..25).map(|n| format!("hall {n} of the {town} town"));
        let places = places.collect::<Vec<_>>().join(", ");
        format!("A reminder names the event and its place, e.g. {places}.")
    };
    let was = says("old");
    let now = was.replace("hall 20 of the old", "hall 20 of the new");
    let mut s = read_planner();
    let old = PLAN.replace(LEAD, &was);
    s.docs.get_mut("plan.md").unwrap().sections = crate::md::parse_sections(&old);
    let place = mention("plan.md", "/planner/reminders", &was);
    s.graph.requirements.get_mut("req:lead").unwrap().sources = vec![place.clone()];
    s.graph.criteria.get_mut("crit:lead").unwrap().source = Some(place);
    s.sync_docs(&parsed(&[("plan.md", &old.replace(&was, &now))]));

    let goals = board(&s).goals.into_iter();
    let mut hints = goals.flat_map(|goal| goal.hints);
    let cut = hints
        .find(|hint| hint.starts_with("stale req:lead"))
        .unwrap();
    assert!(cut.contains("nearest now \"…"), "{cut}");
    let prompt = small_batch(&s, &mut Default::default());
    let (_, goal) = prompt.split_once("## Goals\n").unwrap();
    let whole = format!("nearest now \"{now}\"; the same sentence: crit:lead");
    assert!(goal.contains(&whole), "{goal}");
    assert!(!goal.contains("- New:"), "{goal}");
    // Once in that line, and once in the text of the section.
    assert_eq!(goal.matches(now.as_str()).count(), 2, "{goal}");
}

// A changed sentence stands beside the quote it replaces. Without a requirement or a
// criterion to renew, somebody still has to record it, so it is listed as new.
// Mirrors docs/frontends/mcp.md#a-small-batch.
#[test]
fn a_changed_sentence_that_no_requirement_quotes_is_listed_as_new() {
    let later = SPAN.replace(" to ", " until ");
    let opened = |keep: bool| {
        let mut s = read_planner();
        if !keep {
            s.graph.requirements.remove("req:span");
        }
        s.sync_docs(&parsed(&[("plan.md", &PLAN.replace(SPAN, &later))]));
        small_batch(&s, &mut Default::default())
    };
    let new = format!("- New: \"{later}\"");
    for (keep, listed) in [(true, 0), (false, 1)] {
        let prompt = opened(keep);
        assert_eq!(prompt.matches(&new).count(), listed, "{prompt}");
        assert!(prompt.contains(&format!("nearest now \"{later}\"")));
        assert!(prompt.contains("\n### New sentences"), "{prompt}");
    }
}

// A long quote that is gone is shown where it differs from the sentence that stands now. Its
// beginning alone would read the same.
// Mirrors docs/compiler/goals/reconcile-section.md#hints.
#[test]
fn a_long_dead_quote_is_shown_where_it_differs() {
    let hint = |now: &str| {
        let mut s = read_planner();
        s.sync_docs(&parsed(&[("plan.md", &PLAN.replace(CASE, now))]));
        let hints = board(&s).goals.into_iter().flat_map(|goal| goal.hints);
        let mut hints = hints.filter(|hint| hint.starts_with("stale crit:case"));
        hints.next().unwrap()
    };
    let end = CASE.replace("on every device", "on each phone");
    let told = hint(&end);
    let was = format!("was quoted \"…at 08:50 on every device.\", nearest now \"{end}\"");
    assert!(told.contains(&was), "{told}");
    let start = CASE.replace("a meeting at 09:00", "one at 09:00");
    let told = hint(&start);
    let was = "was quoted \"E.g.: a meeting at 09:00 is announced at 08:50 on every devi…\"";
    assert!(told.contains(was), "{told}");
}

// A statement says what its sentence left to the heading above it. Under another heading
// only the quote still stands, so the goal names the words. A sentence that moved along can
// say them too.
// Mirrors docs/compiler/goals/reconcile-section.md#hints.
#[test]
fn a_statement_with_the_words_of_its_old_heading_is_pointed_out() {
    const HELD: &str = "A reminder that was held back fires when they end.";
    let moved = |along: bool, heading: &str, statement: &str| {
        let mut s = read_planner();
        let mut held = req_at("plan.md", "/planner/quiet-hours", HELD);
        held.statement = statement.into();
        held.entities = vec!["ent:keeper".into()];
        let keeper = entity("Quiet hours keeper");
        s.graph.entities.insert("ent:keeper".into(), keeper);
        s.graph.requirements.insert("req:held".into(), held);
        let mut text = PLAN.replace(&format!("{HELD}\n"), "");
        let mut there = HELD.to_string();
        if along {
            text = text.replace(&format!("{SPAN}\n"), "");
            there = format!("{SPAN} {HELD}");
        }
        let text = format!("{text}\n## {heading}\n\n{there}\n");
        s.sync_docs(&parsed(&[("plan.md", &text)]));
        let goals = board(&s).goals.into_iter();
        let place = format!("plan.md#/planner/{}", crate::ids::slug(heading));
        let goal = goals.into_iter().find(|g| g.target == place).unwrap();
        let names = if along {
            ": req:held, req:span"
        } else {
            ": req:held"
        };
        let moved = goal.hints.iter().any(|h| h.ends_with(names));
        assert!(moved, "{:?}", goal.hints);
        let told = goal.hints.into_iter();
        told.filter(|h| h.contains("in the statement of"))
            .collect::<Vec<_>>()
    };
    let hints = |heading: &str, statement: &str| moved(false, heading, statement);
    let borrowed = "A held back reminder fires at the end of the quiet hours.";
    let told = hints("Night", borrowed);
    assert_eq!(told.len(), 1, "{told:?}");
    let begins = "\"quiet hours\" in the statement of req:held came from";
    assert!(told[0].starts_with(begins), "{told:?}");
    assert!(hints("Hours that are quiet", borrowed).len() == 1);
    assert!(hints("Quiet hour rules", borrowed).is_empty());
    assert!(hints("Night", "A held back reminder fires later.").is_empty());
    // An entity can stand for the heading. The longest name that nothing says counts.
    let named = "The quiet hours keeper fires a held back reminder when they end.";
    let told = hints("Night", named);
    assert_eq!(told.len(), 1, "{told:?}");
    let begins = "\"Quiet hours keeper\" in the statement of req:held came from";
    assert!(told[0].starts_with(begins), "{told:?}");
    assert!(hints("Quiet hours keeper", named).is_empty());
    // The sentence that moved along speaks of the quiet hours, and of no keeper.
    assert!(moved(true, "Night", borrowed).is_empty());
    assert_eq!(moved(true, "Night", named), told);
}

// The criteria of a moved requirement restate what it said in its old place, so the goal
// names them, and the ones that kept words of the old heading.
// Mirrors docs/compiler/goals/reconcile-section.md#hints.
#[test]
fn the_criteria_of_a_moved_requirement_are_named_with_it() {
    const HELD: &str = "A reminder that was held back fires when they end.";
    let mut s = read_planner();
    let held = mention("plan.md", "/planner/quiet-hours", HELD);
    let requirement = req_at("plan.md", "/planner/quiet-hours", HELD);
    s.graph.requirements.insert("req:held".into(), requirement);
    let mut end = criterion("req:held", held);
    end.statement = "The reminder fires at 07:00, the end of the quiet hours.".into();
    s.graph.criteria.insert("crit:end".into(), end);
    // A case that stands in a section of its own has its words from there.
    let mut case = criterion("req:held", mention("plan.md", "/planner/reminders", CASE));
    case.statement = "Outside the quiet hours a reminder is announced at once.".into();
    s.graph.criteria.insert("crit:outside".into(), case);
    let text = PLAN.replace(&format!("{HELD}\n"), "");
    s.sync_docs(&parsed(&[(
        "plan.md",
        &format!("{text}\n## Night\n\n{HELD}\n"),
    )]));
    let goals = board(&s).goals.into_iter();
    let goal = goals
        .into_iter()
        .find(|g| g.target == "plan.md#/planner/night");
    let hints = goal.unwrap().hints;
    let moved = "moved here from plan.md#/planner/quiet-hours: \
        req:held (criteria: crit:end, crit:outside)";
    assert!(hints.iter().any(|h| h == moved), "{hints:?}");
    let told = "\"quiet hours\" in the statement of crit:end came from";
    assert!(hints.iter().any(|h| h.starts_with(told)), "{hints:?}");
}

// A lead-in over one section per module stays as it is when a module joins, and only the
// statement names them. Mirrors docs/compiler/goals/reconcile-section.md#hints.
#[test]
fn a_new_section_points_at_the_list_above_it() {
    const KEEPS: &str = "The planner keeps the events of one person.";
    let hints = |statement: &str, heading: &str| {
        let mut s = read_planner();
        let mut parts = req_at("plan.md", "/planner", KEEPS);
        parts.statement = statement.into();
        s.graph.requirements.insert("req:parts".into(), parts);
        let text = format!("{PLAN}\n## {heading}\n\nThe screen is dark at night.\n");
        s.sync_docs(&parsed(&[("plan.md", &text)]));
        let goals = board(&s).goals.into_iter();
        let place = format!("plan.md#/planner/{}", crate::ids::slug(heading));
        let goal = goals.into_iter().find(|g| g.target == place).unwrap();
        let told = goal.hints.into_iter();
        told.filter(|h| h.contains("of the section above"))
            .collect::<Vec<_>>()
    };
    let told = hints("The planner has reminders and quiet hours.", "Screen");
    let begins = "req:parts of the section above names Reminders, Quiet hours and not";
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with(begins), "{told:?}");
    assert!(hints(
        "The planner has reminders, quiet hours, and a screen.",
        "Screen"
    )
    .is_empty());
    assert!(hints("The planner has reminders.", "Screen").is_empty());
}

// A line about a requirement of another section is answered with the requirement at hand: a
// small batch shows its row, with the relationships an update has to repeat.
// Mirrors docs/frontends/mcp.md#a-small-batch.
#[test]
fn a_small_batch_shows_the_requirement_of_the_section_above() {
    use crate::model::ReqEdge;
    const KEEPS: &str = "The planner keeps the events of one person.";
    let mut s = read_planner();
    let mut parts = req_at("plan.md", "/planner", KEEPS);
    parts.statement = "The planner has reminders and quiet hours.".into();
    parts.entities = vec!["ent:quiet".into()];
    parts.edges = vec![ReqEdge {
        a: "ent:quiet".into(),
        b: "ent:quiet".into(),
        rel_type: Some("dependency".into()),
        cardinality: None,
    }];
    s.graph.requirements.insert("req:parts".into(), parts);
    let text = format!("{PLAN}\n## Screen\n\nThe screen is dark at night.\n");
    s.sync_docs(&parsed(&[("plan.md", &text)]));
    let prompt = small_batch(&s, &mut Default::default());
    let (_, elsewhere) = prompt
        .split_once("Requirements of another section that a line above begins with:\n\n")
        .unwrap();
    let rows: Vec<&str> = elsewhere.lines().take_while(|l| !l.is_empty()).collect();
    let row = "- req:parts (ent:quiet): The planner has reminders and quiet hours.";
    assert_eq!(rows[0], row, "{elsewhere}");
    assert!(rows[1].starts_with("  - edges: ent:quiet"), "{rows:?}");
    assert_eq!(rows.len(), 2, "{elsewhere}");
}

// The mark says that the section is in the graph. Without its last quote nothing shows that,
// so somebody reads what is left and sees where the requirement went.
// Mirrors docs/compiler/goals/reconcile-section.md#hints.
#[test]
fn a_section_that_lost_its_last_quoted_sentence_is_read_again() {
    let quiet = "/planner/quiet-hours";
    let text = PLAN.replace(&format!("{SPAN}\n"), "");
    let text = format!("{text}\n## Night\n\n{SPAN}\n");
    let mut s = read_planner();
    s.sync_docs(&parsed(&[("plan.md", &text)]));
    assert_eq!(to_read(&s), ["/planner/night", quiet]);
    let goal = board(&s);
    let goal = goal.goal("g:reconcile-section:plan.md#/planner/quiet-hours");
    let goal = goal.unwrap();
    let night = "plan.md#/planner/night";
    assert_eq!(
        goal.change["dirty"]["movedAway"],
        serde_json::json!([{"anchor": "req:span", "to": night}])
    );
    assert!(goal.change["dirty"].get("movedHere").is_none());
    let hint = format!("moved away to {night}: req:span");
    assert!(goal.hints.contains(&hint), "{:?}", goal.hints);

    // A section without requirements has nothing to show, and its mark stays.
    let mut s = read_planner();
    let coverage = &mut s.docs.get_mut("plan.md").unwrap().coverage;
    coverage.get_mut(quiet).unwrap().state = "non-normative".into();
    s.sync_docs(&parsed(&[("plan.md", &text)]));
    assert_eq!(to_read(&s), ["/planner/night"]);
    let coverage = &s.docs["plan.md"].coverage;
    assert_eq!(coverage[quiet].state, "non-normative");
}

// The section of a criterion is gone, and its own words with it. It stays with the
// requirement whose sentence moved.
#[test]
fn a_reworded_criterion_goes_to_the_section_that_took_its_requirement() {
    let mut s = planner();
    let front = "# Planner\n\nThe planner keeps the events of one person.\n";
    let alerts = format!("# Alerts\n\n{LEAD}\nA meeting at nine is announced ten minutes early.\n");
    s.sync_docs(&parsed(&[("plan.md", front), ("alerts.md", &alerts)]));
    assert_eq!(at(&s, "crit:lead"), "alerts.md#/alerts");
    assert_eq!(at(&s, "crit:case"), "alerts.md#/alerts");
    assert_eq!(s.stale_extras("alerts.md").0, vec!["crit:case"]);
}

const RETITLED: &str = "# Planner

The planner keeps the events of one person.

## Alerts

A reminder fires ten minutes before the event begins.
It names the event and the place where the event happens.
The reader dismisses a reminder with one tap on the screen.
E.g.: a meeting at 09:00 is announced at 08:50 on every device.

## Silence

Quiet hours last from 22:00 until 07:00.
No reminder fires while quiet hours last.
A reminder that was held back fires when they end.
";

// The text went to a section with another title, which says two sentences in other words.
// No other section says them, so the facts go there, and their quotes read as stale.
// Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
#[test]
fn a_reworded_sentence_with_one_home_takes_what_quotes_it_along() {
    let mut s = planner();
    s.sync_docs(&parsed(&[("plan.md", RETITLED)]));
    assert_eq!(s.pending_placements().count(), 0);
    let source = |id: &str| s.graph.requirements[id].sources[0].clone();
    assert_eq!(
        source("req:lead"),
        mention("plan.md", "/planner/alerts", LEAD)
    );
    assert_eq!(
        source("req:span"),
        mention("plan.md", "/planner/silence", SPAN)
    );
    for id in ["crit:lead", "crit:case"] {
        assert_eq!(at(&s, id), "plan.md#/planner/alerts");
    }
    assert_eq!(start(&s), &mention("plan.md", "/planner/silence", SPAN));
    // The goal of the new section names them as stale, not as sentences that came over.
    let goal = "g:reconcile-section:plan.md#/planner/alerts";
    let goal = board(&s).goal(goal).unwrap().clone();
    assert!(goal.change["dirty"].get("movedHere").is_none());
    let stale = |h: &&String| h.starts_with("stale req:lead") && h.contains("nearest now");
    assert_eq!(goal.hints.iter().filter(stale).count(), 1);
    assert!(s.sweep().is_empty());
}

// Two sections say it in other words. Nothing of it is swept while the placement is open,
// and all of it goes where the requirement goes.
#[test]
fn what_quotes_the_same_sentence_waits_for_the_placement_and_follows_it() {
    let mut s = planner();
    let twice = "
## Summary

A reminder fires ten minutes before its event.
Quiet hours last until 07:00.
";
    s.sync_docs(&parsed(&[("plan.md", &format!("{RETITLED}{twice}"))]));
    let asked: Vec<&str> = s.pending_placements().map(|p| p.anchor.as_str()).collect();
    assert_eq!(asked, vec!["req:span", "req:lead"]);
    // The quote of its own stands word for word in the new section.
    assert_eq!(at(&s, "crit:case"), "plan.md#/planner/alerts");
    assert_eq!(at(&s, "crit:lead"), "plan.md#/planner/reminders");
    assert!(s.sweep().is_empty());
    assert!(s.stale_criteria("plan.md").is_empty());

    let place = |s: &Store, id: &str, section: &str, quote: &str| Op::PlaceAnchor {
        id: id.into(),
        from: s.graph.requirements[id].sources[0].clone(),
        to: mention("plan.md", section, quote),
        reevaluate: false,
    };
    let lead = "A reminder fires ten minutes before the event begins.";
    let span = "Quiet hours last from 22:00 until 07:00.";
    let ops = vec![
        place(&s, "req:lead", "/planner/alerts", lead),
        place(&s, "req:span", "/planner/silence", span),
    ];
    let report = commit(&mut s, ops);
    assert!(report.swept.is_empty(), "{:?}", report.swept);
    let followed = s.graph.criteria["crit:lead"].source.as_ref();
    assert_eq!(followed, Some(&mention("plan.md", "/planner/alerts", lead)));
    assert_eq!(start(&s), &mention("plan.md", "/planner/silence", span));
}

#[test]
fn the_sweep_names_a_criterion_and_an_attribute_whose_text_is_gone() {
    let mut s = planner();
    // The question keeps its subject, and what else holds the entity stays.
    s.graph.entities.get_mut("ent:quiet").unwrap().provenance = Some(Provenance::Derived {
        from: vec!["req:lead".into()],
        reasoning: "The planner needs a span without reminders.".into(),
    });
    let front = "# Planner\n\nThe planner keeps the events of one person.\n";
    s.sync_docs(&parsed(&[("plan.md", front)]));
    let swept = s.sweep();
    let has = |line: &str| assert!(swept.iter().any(|l| l == line), "{line}: {swept:?}");
    has("deleted req:lead (source section gone)");
    has("deleted crit:lead (requirement gone)");
    has("deleted start of ent:quiet (source section gone)");
    let question = &s.graph.diagnostics["diag:zone"];
    assert_eq!(question.subjects, vec!["plan.md#/planner/quiet-hours"]);
}

// A revert puts back what followed the edit as well.
#[test]
fn a_revert_takes_the_followers_back_too() {
    let mut s = planner();
    let reworded = "A reminder fires ten minutes ahead of its event.";
    let text = PLAN.replace(CASE, &format!("{CASE} {reworded}"));
    s.sync_docs(&parsed(&[("plan.md", &text)]));
    // The old sentence is no longer there when the requirement takes the new one.
    let text = text.replace(LEAD, "");
    s.sync_docs(&parsed(&[("plan.md", &text)]));
    let new = mention("plan.md", "/planner/reminders", reworded);
    let edit = Commit::store("chat-graph-edit").open();
    let report = s.apply(vec![restate("req:lead", None, new.clone())], &edit);
    assert_eq!(s.graph.criteria["crit:lead"].source.as_ref(), Some(&new));
    let plan = s
        .plan_revert(report.generation)
        .expect("the edit can be undone");
    s.apply(plan.ops, &edit);
    let back = s.graph.criteria["crit:lead"].source.as_ref().unwrap();
    assert_eq!(back.quote, LEAD);
}
