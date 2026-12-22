use super::*;
use crate::board::Board;
use crate::context::LoadedSet;
use crate::model::{GoalState, ParkedGoal};

const DOC: &str = "t.md";
const RULE: &str = "/t/rule";
const FIRST: &str = "req:queue-1";
const SECOND: &str = "req:queue-2";
const FIRST_QUOTE: &str = "The queue rejects stale tickets.";
const SECOND_QUOTE: &str = "The queue keeps every accepted ticket in order.";
const BEFORE: &str = concat!(
    "# T\n\n## Rule\n\n",
    "The queue rejects stale tickets. The queue keeps every accepted ticket in order. ",
    "The implementation records queue events beside the ticket history.\n"
);
// Both sentences were reworded on their way, so both are a question.
const MOVED: &str = concat!(
    "# T\n\n## Handling\n\n",
    "The queue rejects expired tickets. The queue keeps each accepted ticket in order. ",
    "The implementation records queue events beside the ticket history.\n"
);

fn parse(docs: &[(&str, &str)]) -> crate::reconcile::ParsedDocs {
    docs.iter()
        .map(|&(path, text)| {
            (
                path.into(),
                (hash_hex(text), crate::md::parse_sections(text)),
            )
        })
        .collect()
}

fn fixture(docs: &[(&str, &str)]) -> Store {
    let mut store = Store {
        out: tmp(),
        ..Store::default()
    };
    store.sync_docs(&parse(docs));
    store
        .graph
        .entities
        .insert("ent:queue".into(), entity("Queue"));
    store
}

fn requirement(store: &mut Store, id: &str, sources: Vec<SourceRef>) {
    store.graph.requirements.insert(
        id.into(),
        Requirement {
            statement: sources[0].quote.clone(),
            entities: vec!["ent:queue".into()],
            sources,
            ..Requirement::default()
        },
    );
}

fn board(store: &Store) -> Board {
    Board::derive(
        store,
        &crate::board::tests::project_for(store),
        &crate::board::tests::control_auto(),
    )
}

#[test]
fn one_document_opening_shows_both_previous_anchors_and_candidate_excerpts() {
    let mut store = fixture(&[(DOC, BEFORE)]);
    requirement(&mut store, FIRST, vec![mention(DOC, RULE, FIRST_QUOTE)]);
    requirement(&mut store, SECOND, vec![mention(DOC, RULE, SECOND_QUOTE)]);
    store.sync_docs(&parse(&[(DOC, MOVED)]));
    let board = board(&store);
    let placement: Vec<_> = board
        .goals
        .iter()
        .filter(|g| g.kind == "place-anchors")
        .collect();
    assert_eq!(placement.len(), 1);
    assert_eq!(placement[0].target, DOC);
    assert_eq!(placement[0].change["proposals"], 2);
    let text = LoadedSet::new(32_000)
        .load(&store, "alignment:t.md", 1)
        .unwrap();
    for evidence in [
        FIRST_QUOTE,
        SECOND_QUOTE,
        "t.md#/t/rule",
        "t.md#/t/handling",
        "The queue rejects expired tickets.",
    ] {
        assert!(text.contains(evidence), "missing {evidence}: {text}");
    }
    crate::vfs::remove_dir_all(store.out).unwrap();
}

#[test]
fn a_parked_placement_keeps_its_document_waiting() {
    let mut store = fixture(&[(DOC, BEFORE)]);
    requirement(&mut store, FIRST, vec![mention(DOC, RULE, FIRST_QUOTE)]);
    store.sync_docs(&parse(&[
        (DOC, MOVED),
        ("index.md", "# Index\n\nGeneral usage notes.\n"),
    ]));
    let placement = "g:place-anchors:t.md";
    let initial = board(&store);
    let goal = initial.goal(placement).expect("pending placement").clone();
    store
        .status
        .parked
        .push(ParkedGoal::new(goal, "needs a human decision"));
    let derived = board(&store);
    assert_eq!(derived.goal(placement).unwrap().state, GoalState::Parked);
    assert!(!derived.is_ready("g:reconcile-section:t.md#/t/handling"));
    assert!(derived
        .goal("g:reconcile-section:index.md#/index")
        .is_some());
    assert!(derived.goal("g:place-anchors:index.md").is_none());
    crate::vfs::remove_dir_all(store.out).unwrap();
}

#[test]
fn orphan_placement_preserves_the_stale_anchor_in_a_surviving_section() {
    let mut store = fixture(&[(DOC, BEFORE)]);
    let source = mention(DOC, RULE, FIRST_QUOTE);
    requirement(&mut store, FIRST, vec![source.clone()]);
    // The old sentence stands in another section too, so its placement is a choice.
    let edited = format!(
        "{}\n## History\n\nThe first release said this. {FIRST_QUOTE}\n",
        BEFORE.replace("stale tickets", "expired tickets")
    );
    store.sync_docs(&parse(&[(DOC, &edited)]));
    assert_eq!(store.status.alignment[0].proposals[0].anchor, FIRST);
    let report = store.apply(
        vec![Op::OrphanAnchor {
            id: FIRST.into(),
            from: source.clone(),
        }],
        &session(),
    );
    assert_eq!(report.applied, 1, "{:?}", report.skipped);
    assert!(store.status.alignment.is_empty());
    let saved = Store::load(&store.out);
    assert_eq!(saved.graph.requirements[FIRST].sources, [source]);
    assert!(!saved.quote_locates(DOC, RULE, FIRST_QUOTE));
    assert!(board(&saved)
        .goal("g:reconcile-section:t.md#/t/rule")
        .is_some());
    crate::vfs::remove_dir_all(store.out).unwrap();
}

#[test]
fn a_locating_quote_stays_attached_through_nearby_edits() {
    let mut store = fixture(&[(DOC, BEFORE)]);
    let source = mention(DOC, RULE, FIRST_QUOTE);
    requirement(&mut store, FIRST, vec![source.clone()]);
    let edited = BEFORE.replace("beside the ticket history", "in the dated audit log");
    let dirty = store.sync_docs(&parse(&[(DOC, &edited)]));
    assert_eq!(dirty[0].dirty_sections, [RULE]);
    assert!(dirty[0].stale_anchors.is_empty());
    assert!(store.status.alignment.is_empty());
    assert_eq!(store.graph.requirements[FIRST].sources, [source]);
    let context = LoadedSet::new(32_000)
        .load(&store, "t.md#/t/rule", 1)
        .unwrap();
    assert!(
        context.contains(FIRST) && context.contains(FIRST_QUOTE),
        "{context}"
    );
    crate::vfs::remove_dir_all(store.out).unwrap();
}

#[test]
fn the_sweep_removes_only_the_vanished_location_of_a_requirement() {
    let mut store = fixture(&[
        (DOC, BEFORE),
        ("rules.md", "# Rules\n\nReject obsolete queue entries.\n"),
    ]);
    let retained = mention("rules.md", "/rules", "Reject obsolete queue entries.");
    requirement(
        &mut store,
        FIRST,
        vec![mention(DOC, RULE, FIRST_QUOTE), retained.clone()],
    );
    store.sync_docs(&parse(&[(
        "rules.md",
        "# Rules\n\nReject obsolete queue entries.\n",
    )]));
    assert!(store.status.alignment.is_empty());
    store.gc();
    let saved = Store::load(&store.out);
    assert_eq!(saved.graph.requirements[FIRST].sources, [retained]);
    crate::vfs::remove_dir_all(store.out).unwrap();
}

#[test]
fn an_exact_move_to_another_file_carries_coverage_and_the_source_quote() {
    let mut store = fixture(&[(DOC, BEFORE)]);
    requirement(&mut store, FIRST, vec![mention(DOC, RULE, FIRST_QUOTE)]);
    store.docs.get_mut(DOC).unwrap().coverage.insert(
        RULE.into(),
        Coverage {
            state: "covered".into(),
            note: None,
            claimed_by: None,
        },
    );
    let generation = store.status.generation;
    let moved = BEFORE.replacen("# T", "# Destination", 1);
    store.sync_docs(&parse(&[("new.md", &moved)]));
    let saved = Store::load(&store.out);
    let new_section = "/destination/rule";
    assert_eq!(
        saved.graph.requirements[FIRST].sources,
        [mention("new.md", new_section, FIRST_QUOTE)]
    );
    assert_eq!(saved.docs["new.md"].coverage[new_section].state, "covered");
    assert!(saved.status.alignment.is_empty());
    let entries: Vec<JournalEntry> = (generation + 1..=saved.status.generation)
        .map(|g| {
            yaml_to(&crate::layout::journal_dir(&store.out).join(format!("g{g}.yaml"))).unwrap()
        })
        .collect();
    let alignment: Vec<_> = entries
        .iter()
        .filter(|entry| entry.kind == "align")
        .collect();
    assert_eq!(alignment.len(), 1);
    assert!(alignment[0]
        .mutations
        .iter()
        .any(|m| m["from"] == "t.md#/t/rule" && m["to"] == "new.md#/destination/rule"));
    crate::vfs::remove_dir_all(store.out).unwrap();
}

// The anchor and the quote of every placement nobody decided.
fn pending(store: &Store) -> Vec<(&str, &str)> {
    store
        .pending_placements()
        .map(|p| (p.anchor.as_str(), p.quote.as_str()))
        .collect()
}

// A placement is about one source of one node. A merge hands it on, and it goes with the
// source and with the node. Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
#[test]
fn a_placement_goes_where_its_source_goes() {
    let mut store = fixture(&[(DOC, BEFORE)]);
    requirement(&mut store, FIRST, vec![mention(DOC, RULE, FIRST_QUOTE)]);
    requirement(&mut store, SECOND, vec![mention(DOC, RULE, SECOND_QUOTE)]);
    store.sync_docs(&parse(&[(DOC, MOVED)]));
    assert_eq!(
        pending(&store),
        [(FIRST, FIRST_QUOTE), (SECOND, SECOND_QUOTE)]
    );

    let merge = Op::MergeRequirements {
        keep: FIRST.into(),
        absorb: SECOND.into(),
        reason: "one rule".into(),
    };
    let report = store.apply(vec![merge], &session());
    assert_eq!(report.applied, 1, "{:?}", report.skipped);
    assert_eq!(
        pending(&store),
        [(FIRST, FIRST_QUOTE), (FIRST, SECOND_QUOTE)]
    );
    // It still protects the source from the sweep, whose section is gone.
    assert_eq!(store.graph.requirements[FIRST].sources.len(), 2);
    assert_eq!(pending(&Store::load(&store.out)), pending(&store));

    let remove = Op::RemoveRequirementSource {
        id: FIRST.into(),
        source: mention(DOC, RULE, SECOND_QUOTE),
        reason: "said once".into(),
    };
    store.apply(vec![remove], &session());
    assert_eq!(pending(&store), [(FIRST, FIRST_QUOTE)]);

    let delete = Op::DeleteRequirement {
        id: FIRST.into(),
        reason: "the feature is gone".into(),
    };
    store.apply(vec![delete], &session());
    let saved = Store::load(&store.out);
    assert_eq!(pending(&saved), []);
    // Nothing holds the document's own goal back any more.
    let board = board(&saved);
    assert!(board.goal("g:place-anchors:t.md").is_none());
    assert!(board.is_ready("g:reconcile-section:t.md#/t/handling"));
    crate::vfs::remove_dir_all(store.out).unwrap();
}

// A git merge can bring a deletion and a placement together, and an older release left
// the placement of a deleted requirement behind.
#[test]
fn a_load_leaves_out_a_placement_whose_source_nothing_holds() {
    let mut store = fixture(&[(DOC, BEFORE)]);
    requirement(&mut store, FIRST, vec![mention(DOC, RULE, FIRST_QUOTE)]);
    requirement(&mut store, SECOND, vec![mention(DOC, RULE, SECOND_QUOTE)]);
    store.sync_docs(&parse(&[(DOC, MOVED)]));
    let file = crate::layout::alignment_file(&store.out);
    let before = crate::vfs::read_to_string(&file).unwrap();
    crate::vfs::remove_file(store.out.join("graph/requirements/req~queue-1.yaml")).unwrap();

    let mut saved = Store::load(&store.out);
    assert_eq!(pending(&saved), [(SECOND, SECOND_QUOTE)]);
    // Reading writes nothing. The next commit does.
    assert_eq!(crate::vfs::read_to_string(&file).unwrap(), before);
    let note = Op::UpdateEntity {
        id: "ent:queue".into(),
        name: None,
        definition: Some("Holds tickets.".into()),
        add_aliases: Vec::new(),
        remove_aliases: Vec::new(),
        clear_parent: false,
        not_about_add: Vec::new(),
        add_mention: None,
        stereotype: None,
        parent: None,
        set_attributes: None,
        add_attributes: Vec::new(),
        remove_attributes: Vec::new(),
        provenance: None,
    };
    let report = saved.apply(vec![note], &session());
    assert_eq!(report.applied, 1, "{:?}", report.skipped);
    assert!(!crate::vfs::read_to_string(&file).unwrap().contains(FIRST));
    crate::vfs::remove_dir_all(store.out).unwrap();
}
