// Document sync, alignment proposals, and stale anchors.
use super::*;

#[test]
fn document_intake_retires_only_the_removed_source_on_publication() {
    let mut store = Store {
        out: tmp(),
        ..Default::default()
    };
    let parse = |text| (hash_hex(text), crate::md::parse_sections(text));
    let kept = "docs/keep.md";
    let retired = "docs/nested/retire.md";
    let mut parsed = BTreeMap::from([
        (
            kept.into(),
            parse("# Keep\n\nAn inventory card shows its count.\n"),
        ),
        (
            retired.into(),
            parse("# Retire\n\nAn order shows its recipient.\n"),
        ),
    ]);
    store.sync_docs(&parsed);
    let generation = store.status.generation;
    let retired_file = crate::layout::source_file(&store.out, retired);
    let kept_file = crate::layout::source_file(&store.out, kept);
    let original_retired = crate::vfs::read(&retired_file).unwrap();
    let original_kept = crate::vfs::read(&kept_file).unwrap();

    parsed.remove(retired);
    let mut preview = Store::load(&store.out);
    preview.sync_docs_in_memory(&parsed);
    assert!(!preview.docs.contains_key(retired));
    assert_eq!(read_generation(&store.out), generation);
    assert_eq!(crate::vfs::read(&retired_file).unwrap(), original_retired);

    store.sync_docs(&parsed);
    let reloaded = Store::load(&store.out);
    assert_eq!(reloaded.status.generation, generation + 1);
    assert_eq!(
        reloaded.docs.keys().map(String::as_str).collect::<Vec<_>>(),
        [kept]
    );
    assert!(!crate::vfs::exists(&retired_file));
    assert_eq!(crate::vfs::read(&kept_file).unwrap(), original_kept);
    assert!(reloaded
        .status
        .has_change(CHANGE_SECTION_REMOVED, "docs/nested/retire.md#/retire"));
}

#[test]
fn sync_docs_journals_an_edit_entry_with_section_records() {
    let mut s = Store {
        out: own_dir("edit"),
        ..Default::default()
    };
    let v1 = "# T\nintro\n\n## Alpha\nalpha body\n\n## Beta\nbeta body\n";
    let mut parsed = BTreeMap::new();
    parsed.insert(
        "t.md".to_string(),
        (hash_hex(v1), crate::md::parse_sections(v1)),
    );
    s.sync_docs(&parsed);
    assert_eq!(s.status.generation, 1);
    let entry: JournalEntry = yaml_to(&crate::layout::journal_dir(&s.out).join("g1.yaml")).unwrap();
    assert_eq!(entry.kind, "edit");
    assert_eq!(entry.dirtied.len(), 3);
    assert!(entry
        .mutations
        .iter()
        .all(|m| m["op"] == CHANGE_SECTION_DIRTY));
    assert!(s.status.has_change(CHANGE_SECTION_DIRTY, "t.md#/t/alpha"));
    let rec = s
        .status
        .changes
        .iter()
        .find(|c| c.subject == "t.md#/t/alpha")
        .unwrap();
    assert_eq!(rec.generation, 1);
    assert_eq!(rec.via, "section");
    assert_eq!(rec.detail["section"], "/t/alpha");
    // Nothing changed: no entry, no generation.
    s.sync_docs(&parsed);
    assert_eq!(s.status.generation, 1);
    // Beta removed, Alpha edited: the entry lists both, the removed record is a trail
    // the sweep clears, and Alpha's stale anchor is recorded on its section.
    s.graph.requirements.insert(
        "req:t-1".into(),
        Requirement {
            statement: "alpha body".into(),
            entities: vec![],
            sources: vec![mention("t.md", "/t/alpha", "alpha body")],
            ..Default::default()
        },
    );
    s.graph.requirements.insert(
        "req:t-2".into(),
        Requirement {
            statement: "beta body".into(),
            entities: vec![],
            sources: vec![mention("t.md", "/t/beta", "beta body")],
            ..Default::default()
        },
    );
    let v2 = "# T\nintro\n\n## Alpha\nalpha CHANGED\n";
    let mut parsed2 = BTreeMap::new();
    parsed2.insert(
        "t.md".to_string(),
        (hash_hex(v2), crate::md::parse_sections(v2)),
    );
    let d2 = s.sync_docs(&parsed2);
    assert!(d2[0].stale_anchors.contains(&"req:t-1".to_string()) || !s.status.alignment.is_empty());
    let edit_gen = s
        .status
        .changes
        .iter()
        .find(|c| c.kind == CHANGE_SECTION_REMOVED)
        .map(|c| c.generation)
        .expect("section-removed");
    let entry: JournalEntry =
        yaml_to(&crate::layout::journal_dir(&s.out).join(format!("g{}.yaml", edit_gen))).unwrap();
    assert_eq!(entry.kind, "edit");
    assert!(entry.dirtied.contains(&"t.md#/t/beta".to_string()));
    assert!(entry
        .mutations
        .iter()
        .any(|m| m["op"] == CHANGE_SECTION_REMOVED && m["section"] == "/t/beta"));
    assert!(entry
        .mutations
        .iter()
        .any(|m| m["op"] == CHANGE_SECTION_DIRTY && m["section"] == "/t/alpha"));
    assert!(
        s.status.has_change(CHANGE_ANCHOR_STALE, "t.md#/t/beta")
            || s.status.has_change(CHANGE_ALIGNMENT_PENDING, "t.md"),
        "{:?}",
        s.status.changes
    );
    // The sweep deletes the homeless requirement and clears the trail.
    s.gc();
    assert!(!s.graph.requirements.contains_key("req:t-2") || !s.status.alignment.is_empty());
    assert!(!s.status.has_change(CHANGE_SECTION_REMOVED, "t.md#/t/beta"));
}

#[test]
fn sync_docs_dirty_moved_removed() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    let v1 = "# T\nintro\n\n## Group\ngroup body\n\n### Alpha\nalpha body\n\n## Beta\nbeta body\n";
    let mut parsed = BTreeMap::new();
    parsed.insert(
        "t.md".to_string(),
        (hash_hex(v1), crate::md::parse_sections(v1)),
    );
    let d1 = s.sync_docs(&parsed);
    assert_eq!(d1.len(), 1);
    assert_eq!(d1[0].dirty_sections.len(), 4);

    // Anchor nodes in Alpha (which will move) and Beta (which will change).
    s.graph.entities.insert(
        "ent:a".into(),
        Entity {
            name: "A".into(),
            mentions: vec![mention("t.md", "/t/group/alpha", "alpha body")],
            ..Default::default()
        },
    );
    s.graph.requirements.insert(
        "req:t-1".into(),
        Requirement {
            statement: "The A alphas.".into(),
            entities: vec!["ent:a".into()],
            sources: vec![mention("t.md", "/t/group/alpha", "alpha body")],
            ..Default::default()
        },
    );
    s.graph.requirements.insert(
        "req:t-2".into(),
        Requirement {
            statement: "The B betas.".into(),
            entities: vec!["ent:a".into()],
            sources: vec![mention("t.md", "/t/beta", "beta body")],
            ..Default::default()
        },
    );
    s.docs.get_mut("t.md").unwrap().coverage.insert(
        "/t/group/alpha".into(),
        Coverage {
            state: "covered".into(),
            note: None,
            claimed_by: None,
        },
    );

    // Rename the Group heading (Alpha moves under the new reference, its raw unchanged)
    // and edit Beta so the anchored quote no longer locates.
    let v2 = "# T\nintro\n\n## Bunch\ngroup body\n\n### Alpha\nalpha body\n\n## Beta\nbeta CHANGED body\n";
    let mut parsed2 = BTreeMap::new();
    parsed2.insert(
        "t.md".to_string(),
        (hash_hex(v2), crate::md::parse_sections(v2)),
    );
    let d2 = s.sync_docs(&parsed2);
    assert_eq!(d2.len(), 1);
    // Bunch is a changed section, Beta is a changed section; the moved Alpha is not dirty.
    assert_eq!(
        d2[0].dirty_sections,
        vec!["/t/beta".to_string(), "/t/bunch".to_string()]
    );
    // Beta's quote no longer locates, but the section was edited in place: the anchor
    // stays and is stale there. Alpha's references were rewritten.
    assert!(d2[0].stale_anchors.contains(&"req:t-2".to_string()));
    assert!(s.status.alignment.iter().all(|b| b.proposals.is_empty()));
    assert!(!s.status.has_change(CHANGE_ALIGNMENT_PENDING, "t.md"));
    assert!(!d2[0].stale_anchors.contains(&"req:t-1".to_string()));
    assert_eq!(
        s.graph.requirements["req:t-1"]
            .sources
            .first()
            .unwrap()
            .section,
        "/t/bunch/alpha"
    );
    assert_eq!(
        s.graph.entities["ent:a"].mentions[0].section,
        "/t/bunch/alpha"
    );
    let rec = &s.docs["t.md"];
    assert!(rec.coverage.contains_key("/t/bunch/alpha"));
}

// A save that dirties a section writes its edit records and, in the same
// generation, the standing alignment block's record: every id stays unique.
#[test]
fn sync_docs_numbers_one_generation_without_duplicate_record_ids() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    let parse = |docs: &[(&str, &str)]| -> crate::reconcile::ParsedDocs {
        docs.iter()
            .map(|(d, t)| (d.to_string(), (hash_hex(t), crate::md::parse_sections(t))))
            .collect()
    };
    let t1 = format!("# T\n\n## Cart\n{CART}\n");
    let u1 = "# U\nunder body\n";
    s.sync_docs(&parse(&[("t.md", &t1), ("u.md", u1)]));
    s.graph.requirements.insert(
        "req:t-1".into(),
        req_at(
            "t.md",
            "/t/cart",
            "A cart may hold up to fifty items at once.",
        ),
    );
    // Cart is renamed and edited, and two sections say its sentence now: its anchor becomes a
    // pending proposal.
    let t2 = format!(
        "# T\n\n## Basket\n{}\n\n## Limits\nA cart may hold up to seventy items at once.\n",
        CART.replace("fifty", "sixty")
    );
    s.sync_docs(&parse(&[("t.md", &t2), ("u.md", u1)]));
    assert!(s.status.has_change(CHANGE_ALIGNMENT_PENDING, "t.md"));
    // Another document's edit opens no proposal: its section records and the
    // standing alignment record share one generation.
    let u2 = "# U\nunder body, revised\n";
    s.sync_docs(&parse(&[("t.md", &t2), ("u.md", u2)]));
    let generation = s.status.generation;
    let here: Vec<&ChangeRecord> = s
        .status
        .changes
        .iter()
        .filter(|c| c.generation == generation)
        .collect();
    assert!(here.iter().any(|c| c.kind == CHANGE_SECTION_DIRTY));
    assert!(here.iter().any(|c| c.kind == CHANGE_ALIGNMENT_PENDING));
    let ids: BTreeSet<&str> = s.status.changes.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids.len(), s.status.changes.len(), "{:?}", s.status.changes);
}

// A moved-and-edited section whose sentences two places say now yields proposals, not stale
// anchors; the block persists with the graph and the anchor survives the sweep until the
// session decides.
#[test]
fn sync_docs_proposes_for_a_moved_and_edited_section_and_gc_waits() {
    let mut s = Store {
        out: own_dir("proposal"),
        ..Default::default()
    };
    let v1 = format!("# T\nintro\n\n## Cart\n{}\n\n## Orders\n{}\n", CART, ORDERS);
    let mut parsed = BTreeMap::new();
    parsed.insert(
        "t.md".to_string(),
        (hash_hex(&v1), crate::md::parse_sections(&v1)),
    );
    s.sync_docs(&parsed);
    s.graph.entities.insert(
        "ent:a".into(),
        Entity {
            name: "A".into(),
            mentions: vec![mention("t.md", "/t/cart", "Items stay until checkout.")],
            ..Default::default()
        },
    );
    s.graph.requirements.insert(
        "req:t-1".into(),
        req_at("t.md", "/t/cart", "Items stay until checkout."),
    );
    s.graph.requirements.insert(
        "req:t-2".into(),
        req_at(
            "t.md",
            "/t/cart",
            "A cart may hold up to fifty items at once.",
        ),
    );

    let v2 = format!(
        "# T\nintro\n\n## Orders\n{}\n\n## Basket\n{}\n\n## Summary\n{}\n",
        ORDERS,
        CART.replace("fifty", "sixty")
            .replace("Items stay until", "Items remain until"),
        "Items wait until checkout. A cart may hold up to sixty items."
    );
    let mut parsed2 = BTreeMap::new();
    parsed2.insert(
        "t.md".to_string(),
        (hash_hex(&v2), crate::md::parse_sections(&v2)),
    );
    let d2 = s.sync_docs(&parsed2);
    assert_eq!(d2.len(), 1);
    assert_eq!(d2[0].dirty_sections, ["/t/basket", "/t/summary"]);
    assert!(d2[0].stale_anchors.is_empty(), "{:?}", d2[0].stale_anchors);
    let block = s
        .status
        .alignment
        .iter()
        .find(|b| b.doc == "t.md")
        .expect("alignment block");
    // ent:a's mention coincides with req:t-1's source: derived, it follows the
    // requirement and is no proposal of its own.
    let anchors: BTreeSet<&str> = block.proposals.iter().map(|p| p.anchor.as_str()).collect();
    assert_eq!(anchors, ["req:t-1", "req:t-2"].into_iter().collect());
    assert!(block
        .changes
        .iter()
        .any(|c| c.op == "moved" && c.to == vec!["t.md#/t/basket"]));
    // The align entry carries the proposals.
    let entry: JournalEntry =
        yaml_to(&crate::layout::journal_dir(&s.out).join(format!("g{}.yaml", s.status.generation)))
            .unwrap();
    assert_eq!(entry.kind, "align");
    assert!(entry
        .mutations
        .iter()
        .any(|m| m["op"] == "propose" && m["anchor"] == "req:t-2"));
    // The persisted form round-trips.
    let reloaded = Store::load(&s.out);
    assert_eq!(reloaded.status.alignment, s.status.alignment);
    // Anchors still point at the vanished section, and the sweep leaves them alone.
    assert_eq!(
        s.graph.requirements["req:t-1"]
            .sources
            .first()
            .unwrap()
            .section,
        "/t/cart"
    );
    s.gc();
    assert!(s.graph.requirements.contains_key("req:t-1"));
    assert_eq!(s.graph.entities["ent:a"].mentions.len(), 1);
}

// A mention that repeats a requirement's sentence with other line breaks is the same one, so
// it follows the requirement and asks for no placement of its own.
// Mirrors docs/compiler/model.md#provenance.
#[test]
fn a_mention_with_other_line_breaks_follows_its_requirement() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    let text = |title: &str, stay: &str, more: &str| {
        let cart = CART.replace("Items stay until", stay);
        format!("# T\nintro\n\n## Orders\n{ORDERS}\n\n## {title}\n{cart}\n{more}")
    };
    let parsed = |text: String| {
        let sections = crate::md::parse_sections(&text);
        BTreeMap::from([("t.md".to_string(), (hash_hex(&text), sections))])
    };
    s.sync_docs(&parsed(text("Cart", "Items stay until", "")));
    let holder = Entity {
        mentions: vec![mention("t.md", "/t/cart", "Items stay\nuntil checkout.")],
        ..entity("A")
    };
    s.graph.entities.insert("ent:a".into(), holder);
    let stays = req_at("t.md", "/t/cart", "Items stay until checkout.");
    s.graph.requirements.insert("req:t-1".into(), stays);
    let twice = "\n## Summary\nItems wait until checkout.\n";
    s.sync_docs(&parsed(text("Basket", "Items remain until", twice)));
    let block = &s.status.alignment[0];
    let anchors: Vec<&str> = block.proposals.iter().map(|p| p.anchor.as_str()).collect();
    assert_eq!(anchors, ["req:t-1"]);
}

// place_anchor moves the source; reevaluate lists it as a stale anchor on the
// target document; a commit naming it pays the debt. orphan_anchor leaves the
// anchor where it was, and the decided proposals clear the block.
#[test]
fn place_and_orphan_anchor_apply_and_clear_the_block() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    // The notes say one sentence too, and the summary says the others in other words, so where
    // each went is a question.
    let notes = "\n## Notes\nItems stay until checkout.\n";
    let summary = "\n## Summary\nA cart may hold up to seventy items. The cart holds what a customer intends to buy.\n";
    let v1 = format!("# T\nintro\n\n## Cart\n{CART}\n{notes}");
    let mut parsed = BTreeMap::new();
    parsed.insert(
        "t.md".to_string(),
        (hash_hex(&v1), crate::md::parse_sections(&v1)),
    );
    s.sync_docs(&parsed);
    s.graph.entities.insert(
        "ent:a".into(),
        Entity {
            name: "A".into(),
            mentions: vec![mention("t.md", "/t/cart", "Items stay until checkout.")],
            ..Default::default()
        },
    );
    s.graph.requirements.insert(
        "req:t-1".into(),
        req_at("t.md", "/t/cart", "Items stay until checkout."),
    );
    s.graph.requirements.insert(
        "req:t-2".into(),
        req_at(
            "t.md",
            "/t/cart",
            "A cart may hold up to fifty items at once.",
        ),
    );
    s.graph.requirements.insert(
        "req:t-3".into(),
        req_at(
            "t.md",
            "/t/cart",
            "The cart holds items a customer intends to buy.",
        ),
    );
    let v2 = format!(
        "# T\nintro\n\n## Basket\n{}\n{notes}{summary}",
        CART.replace("fifty", "sixty")
            .replace("holds items", "holds the items")
    );
    let mut parsed2 = BTreeMap::new();
    parsed2.insert(
        "t.md".to_string(),
        (hash_hex(&v2), crate::md::parse_sections(&v2)),
    );
    s.sync_docs(&parsed2);
    assert_eq!(s.status.alignment.len(), 1);
    assert_eq!(s.pending_placements().count(), 3);
    assert!(s.status.has_change(CHANGE_ALIGNMENT_PENDING, "t.md"));

    let align_item = WorkItem {
        task: "align-doc".into(),
        target: "t.md".into(),
        dirty_sections: vec![],
        stale_anchors: vec![],
        proposals: vec!["req:t-1".into(), "req:t-2".into(), "req:t-3".into()],
    };
    let from = |q: &str| mention("t.md", "/t/cart", q);
    let report = s.apply(
        vec![
            Op::PlaceAnchor {
                id: "req:t-1".into(),
                from: from("Items stay until checkout."),
                to: mention("t.md", "/t/basket", "Items stay until checkout."),
                reevaluate: false,
            },
            Op::PlaceAnchor {
                id: "req:t-2".into(),
                from: from("A cart may hold up to fifty items at once."),
                to: mention(
                    "t.md",
                    "/t/basket",
                    "A cart may hold up to sixty items at once.",
                ),
                reevaluate: true,
            },
            Op::OrphanAnchor {
                id: "req:t-3".into(),
                from: from("The cart holds items a customer intends to buy."),
            },
        ],
        &align_item.commit(1, None),
    );
    assert_eq!(report.applied, 3, "{:?}", report.skipped);
    assert!(s.status.alignment.is_empty());
    assert!(Store::load(&s.out).status.alignment.is_empty());
    assert!(!s.status.has_change(CHANGE_ALIGNMENT_PENDING, "t.md"));
    assert_eq!(
        s.graph.requirements["req:t-1"]
            .sources
            .first()
            .unwrap()
            .section,
        "/t/basket"
    );
    assert_eq!(
        s.graph.requirements["req:t-2"]
            .sources
            .first()
            .unwrap()
            .quote,
        "A cart may hold up to sixty items at once."
    );
    // The mention derived from req:t-1's source followed the requirement.
    assert_eq!(s.graph.entities["ent:a"].mentions[0].section, "/t/basket");
    // The orphaned anchor's section is gone and no proposal names it any more:
    // the sweep behind the commit deletes the requirement, journaled, and the
    // report says so. Mirrors docs/compiler/graph.md#the-sweep.
    assert!(!s.graph.requirements.contains_key("req:t-3"));
    assert!(
        report.swept.iter().any(|a| a.contains("req:t-3")),
        "{:?}",
        report.swept
    );
    assert!(s.status.has_change(CHANGE_REQ_DELETED, "req:t-3"));
    assert_eq!(s.status.reevaluate_sources.len(), 1);
    assert!(s.source_needs_reevaluation("req:t-2", &s.graph.requirements["req:t-2"].sources[0]));
    // A substantive quote change is a revision owed a pair judgment: the commit
    // records it, and the sweep behind it clears the record at once because
    // req:t-2 has no candidate pair (docs/compiler/reconciler.md#pairs). The
    // flagged anchor is recorded stale on its new section.
    assert!(!report.changed_requirements.contains("req:t-2"));
    assert!(!report
        .changes
        .iter()
        .any(|c| c.kind == CHANGE_REQ_REVISED && c.subject == "req:t-2"));
    assert!(!s.status.has_change(CHANGE_REQ_REVISED, "req:t-2"));
    let stale = s
        .status
        .changes
        .iter()
        .find(|c| c.kind == CHANGE_ANCHOR_STALE && c.subject == "t.md#/t/basket")
        .expect("anchor-stale");
    assert_eq!(stale.detail["anchors"], serde_json::json!(["req:t-2"]));

    // The next sync lists the flagged anchor as stale on its document even though
    // its quote locates; the orphan is gone, so it is nobody's stale anchor.
    let d3 = s.sync_docs(&parsed2);
    let t = d3.iter().find(|d| d.doc == "t.md").expect("item");
    assert!(t.stale_anchors.contains(&"req:t-2".to_string()));
    assert!(!t.stale_anchors.contains(&"req:t-3".to_string()));
    assert!(!t.stale_anchors.contains(&"req:t-1".to_string()));
    assert!(t.dirty_sections.contains(&"/t/basket".to_string()));

    // A commit that leaves the flagged anchor alone leaves the flag; resolving
    // the section's reconcile goal clears it.
    s.apply(vec![], &session());
    assert_eq!(s.status.reevaluate_sources.len(), 1);
    assert!(s.source_needs_reevaluation("req:t-2", &s.graph.requirements["req:t-2"].sources[0]));
    let mut commit = session();
    commit.resolved.push(Resolved {
        goal: "g:reconcile-section:t.md#/t/basket".into(),
        justification: "re-evaluated".into(),
        evidence: serde_json::Value::Null,
    });
    s.apply(vec![], &commit);
    assert!(s.status.reevaluate_sources.is_empty());
}

#[test]
fn placement_reevaluation_completes_independently_at_each_source() {
    use crate::goals::{GoalKind, ReconcileSection};
    let mut store = Store {
        out: own_dir("source-reevaluation"),
        ..Default::default()
    };
    let id = "req:queue";
    let sources = [
        mention("root.md", "/root", "The queue preserves accepted tickets."),
        mention("worker.md", "/worker/old", "Tickets stay in the queue."),
        mention(
            "report.md",
            "/report/old",
            "The report shows accepted tickets.",
        ),
    ];
    let targets = [
        mention(
            "worker.md",
            "/worker/current",
            "Accepted tickets stay in the queue.",
        ),
        mention(
            "report.md",
            "/report/current",
            "The report lists accepted tickets.",
        ),
    ];
    seed_doc(
        &mut store,
        "root.md",
        "# Root\n\nThe queue preserves accepted tickets.",
    );
    seed_doc(&mut store, "worker.md", "# Worker\n\n## Old\n\nTickets stay in the queue.\n\n## Current\n\nAccepted tickets stay in the queue.");
    seed_doc(&mut store, "report.md", "# Report\n\n## Old\n\nThe report shows accepted tickets.\n\n## Current\n\nThe report lists accepted tickets.");
    store.graph.requirements.insert(
        id.into(),
        Requirement {
            statement: "Preserve accepted tickets.".into(),
            sources: sources.to_vec(),
            ..Default::default()
        },
    );
    let coverage = sources
        .iter()
        .chain(&targets)
        .map(|source| Op::SetCoverage {
            doc: source.doc.clone(),
            section: source.section.clone(),
            state: "covered".into(),
            note: None,
        })
        .collect();
    store.apply(coverage, &session());
    let pending = |store: &Store| {
        ReconcileSection
            .derive_goals(store, &crate::gen::GenSettings::from_out(&store.out))
            .into_iter()
            .map(|goal| goal.target)
            .collect::<BTreeSet<_>>()
    };
    assert!(pending(&store).is_empty());

    store.apply(
        sources[1..]
            .iter()
            .zip(&targets)
            .map(|(from, to)| Op::PlaceAnchor {
                id: id.into(),
                from: from.clone(),
                to: to.clone(),
                reevaluate: true,
            })
            .collect(),
        &session(),
    );
    let mut store = Store::load(&store.out);
    let worker = "worker.md#/worker/current".to_string();
    let report = "report.md#/report/current".to_string();
    assert_eq!(
        pending(&store),
        BTreeSet::from([worker.clone(), report.clone()])
    );
    assert!(!store.source_needs_reevaluation(id, &sources[0]));

    let reaffirm = |source: &SourceRef| Op::AddRequirementSource {
        id: id.into(),
        source: source.clone(),
    };
    let worker_sections = vec![targets[0].section.clone()];
    let worker_scope = &[("worker.md", worker_sections.as_slice())];
    assert_eq!(
        crate::goals::untouched_stale(&store, &[reaffirm(&sources[0])], &[], worker_scope),
        vec![id]
    );
    assert!(
        crate::goals::untouched_stale(&store, &[reaffirm(&targets[0])], &[], worker_scope)
            .is_empty()
    );
    let finish = |store: &mut Store, target: &str, source: &SourceRef| {
        let mut commit = session();
        commit.resolved.push(Resolved {
            goal: format!("g:reconcile-section:{target}"),
            justification: "The current quote supports the same obligation.".into(),
            evidence: serde_json::Value::Null,
        });
        let result = store.apply(vec![reaffirm(source)], &commit);
        assert!(result.skipped.is_empty(), "{:?}", result.skipped);
    };
    finish(&mut store, &worker, &targets[0]);
    assert_eq!(
        pending(&Store::load(&store.out)),
        BTreeSet::from([report.clone()])
    );
    finish(&mut store, &report, &targets[1]);
    store = Store::load(&store.out);
    assert!(pending(&store).is_empty());
    assert_eq!(
        store.graph.requirements[id].sources,
        vec![sources[0].clone(), targets[0].clone(), targets[1].clone()]
    );

    // A pre-upgrade ID had no source identity. It retains all existing evidence,
    // but completing a secondary section must not schedule that section again.
    store.status.reevaluate.push(id.into());
    store.save_for_test();
    store = Store::load(&store.out);
    assert!(pending(&store).contains(&worker));
    finish(&mut store, &worker, &targets[0]);
    store = Store::load(&store.out);
    assert_eq!(
        pending(&store),
        BTreeSet::from(["root.md#/root".into(), report])
    );
}

#[test]
fn pending_alignment_survives_a_canonical_transfer_and_a_second_edit() {
    let mut original = Store {
        out: own_dir("portable-alignment"),
        ..Default::default()
    };
    let before = "# T\n\n## Rule\n\nThe queue rejects stale tickets. The queue keeps every accepted ticket in order. The implementation records queue events beside the ticket history.";
    let after = before
        .replace("## Rule", "## Handling")
        .replace("stale tickets", "expired tickets");
    let after = format!("{after}\n\n## Summary\n\nThe queue rejects old tickets.");
    let parse = |text: &str| {
        BTreeMap::from([(
            "docs/main.md".into(),
            (hash_hex(text), crate::md::parse_sections(text)),
        )])
    };
    original.sync_docs(&parse(before));
    let quote = "The queue rejects stale tickets.";
    original
        .graph
        .requirements
        .insert("req:queue".into(), req_at("docs/main.md", "/t/rule", quote));
    original.sync_docs(&parse(&after));
    let evidence = original.status.alignment.clone();
    assert_eq!(evidence.len(), 1);
    assert_eq!(evidence[0].proposals.len(), 1);
    let first = &evidence[0].proposals[0];
    assert_eq!(first.from, "docs/main.md#/t/rule");
    assert_eq!(first.quote, quote);
    assert!(first.excerpt.contains(quote));
    assert_eq!(first.candidates[0].section, "docs/main.md#/t/handling");
    assert!(!original.docs["docs/main.md"]
        .sections
        .contains_key("/t/rule"));

    // An existing local-only record upgrades on the first write.
    let portable = crate::layout::alignment_file(&original.out);
    std::fs::remove_file(&portable).unwrap();
    let mut legacy = Store::load(&original.out);
    assert_eq!(legacy.status.alignment, evidence);
    legacy.write_status("save portable evidence").unwrap();
    assert!(portable.exists());

    let transfer = own_dir("portable-alignment-copy");
    std::fs::copy(original.out.join("store.yaml"), transfer.join("store.yaml")).unwrap();
    for folder in ["graph", "sources"] {
        copy_dir(&original.out.join(folder), &transfer.join(folder));
    }
    let mut copied = Store::load(&transfer);
    assert_eq!(copied.status.alignment, evidence);
    assert!(copied
        .status
        .has_change(CHANGE_ALIGNMENT_PENDING, "docs/main.md"));
    copied.sync_docs_in_memory(&parse(&after));
    copied.gc();
    assert_eq!(
        copied.graph.requirements["req:queue"].sources[0].quote,
        quote
    );

    let second = format!(
        "{}\n\n## Unrelated\n\nThis describes a different feature.",
        after.replace("expired tickets", "revised tickets")
    );
    for mut store in [Store::load(&original.out), Store::load(&transfer)] {
        store.sync_docs(&parse(&second));
        let replanned = &store.status.alignment[0].proposals[0];
        assert_eq!(replanned.from, first.from);
        assert_eq!(replanned.quote, first.quote);
        assert_eq!(replanned.excerpt, first.excerpt);
        assert_eq!(replanned.candidates[0].section, "docs/main.md#/t/handling");
        assert!(replanned.candidates[0].excerpt.contains("revised tickets"));
        store.gc();
        assert_eq!(
            store.graph.requirements["req:queue"].sources[0].section,
            "/t/rule"
        );
        let reloaded = Store::load(&store.out);
        assert_eq!(reloaded.status.alignment, store.status.alignment);

        // A fresh search can still prove that the anchor has no home.
        let local_path = crate::layout::run_file(&store.out);
        let stale_local = std::fs::read(&local_path).unwrap();
        store.sync_docs(&parse("# Zodiac\n\nPlanets travel."));
        assert!(store.status.alignment.is_empty());
        let settled: Vec<DocAlignment> = yaml_to(&crate::layout::alignment_file(&store.out))
            .expect("settled alignment retains its canonical list");
        assert!(settled.is_empty(), "expected an empty list: {settled:?}");
        std::fs::write(&local_path, stale_local).unwrap();
        assert!(Store::load(&store.out).status.alignment.is_empty());
        store.gc();
        assert!(!store.graph.requirements.contains_key("req:queue"));
    }
}

// Earlier versions parked every open goal when a build ran out of budget, tried or not.
// Mirrors docs/compiler/reconciler.md#a-build-that-stops-early.
#[test]
fn a_load_drops_what_a_stopped_build_left_parked() {
    let mut store = Store {
        out: own_dir("parked-by-a-stop"),
        ..Default::default()
    };
    let text = "# Main\n\nThe queue keeps its order.\n";
    let read = (hash_hex(text), crate::md::parse_sections(text));
    store.sync_docs(&[("docs/main.md".to_string(), read)].into());
    let goal = |n: usize| crate::model::Goal {
        id: format!("g:review-entity:ent:e{n}"),
        kind: "review-entity".into(),
        target: format!("ent:e{n}"),
        ..Default::default()
    };
    let reasons = [
        "the build cap of 1096 sessions ran out",
        "the session limit of 1 (--sessions) ran out",
        "the endpoint answers only errors (HTTP 429: try later); the build stopped early",
        "left open after 4 attempts in session b12-3",
        "reopened-after-resolve: resolved and re-derived with the same change 2 times in this build",
    ];
    let named = reasons.iter().enumerate();
    store.status.parked = named
        .map(|(n, why)| crate::model::ParkedGoal::new(goal(n), *why))
        .collect();
    store.status.parked.push(goal(9).into());
    store.save_for_test();
    let run = crate::layout::run_file(&store.out);
    assert!(std::fs::read_to_string(&run).unwrap().contains("build cap"));

    let mut loaded = Store::load(&store.out);
    let kept: Vec<&str> = (loaded.status.parked.iter())
        .map(|p| p.goal.target.as_str())
        .collect();
    assert_eq!(kept, ["ent:e3", "ent:e4", "ent:e9"]);
    // The next write leaves them out of the file too.
    loaded.write_status("test").unwrap();
    let text = std::fs::read_to_string(&run).unwrap();
    assert!(text.contains("left open after 4 attempts"), "{text}");
    assert!(!text.contains("ran out") && !text.contains("stopped early"));
}

#[test]
fn pending_alignment_tracks_a_matched_destination_across_files() {
    let mut store = Store {
        out: own_dir("portable-alignment-cross-file"),
        ..Default::default()
    };
    let quote = "The queue rejects stale tickets.";
    let body = format!(
        "{quote} The queue keeps every accepted ticket in order. The implementation records queue events beside the ticket history."
    );
    let docs = |original: &str, destination: &str| {
        [("source.md", original), ("destination.md", destination)]
            .into_iter()
            .map(|(path, text)| {
                (
                    path.into(),
                    (hash_hex(text), crate::md::parse_sections(text)),
                )
            })
            .collect()
    };
    store.sync_docs(&docs(
        &format!("# Reference\n\n## Rule\n\n{body}"),
        "# Guide",
    ));
    store.graph.requirements.insert(
        "req:queue".into(),
        req_at("source.md", "/reference/rule", quote),
    );
    let edited = body.replace("stale tickets", "expired tickets");
    let edited = format!("{edited}\n\n## Summary\n\nThe queue rejects old tickets.");
    store.sync_docs(&docs(
        "# Reference",
        &format!("# Guide\n\n## Handling\n\n{edited}"),
    ));
    let first = &store.status.alignment[0].proposals[0];
    assert_eq!(
        first.candidates[0].section,
        "destination.md#/guide/handling"
    );
    assert!(!first.candidates[0].quote_locates);

    let mut store = Store::load(&store.out);
    store.sync_docs(&docs(
        "# Reference",
        &format!("# Guide\n\n## Ticket Handling\n\n{edited}"),
    ));
    let proposal = &store.status.alignment[0].proposals[0];
    assert_eq!(proposal.from, "source.md#/reference/rule");
    assert_eq!(proposal.quote, quote);
    assert_eq!(
        proposal.candidates[0].section,
        "destination.md#/guide/ticket-handling"
    );
    assert!(!proposal.candidates[0].quote_locates);
    store.gc();
    assert_eq!(
        store.graph.requirements["req:queue"].sources[0].quote,
        quote
    );
}

// Exact moves are journaled, and a heading level change is an exact move: nothing
// dirty beyond the new heading, coverage carried.
#[test]
fn exact_moves_are_journaled_and_survive_a_level_change() {
    let mut s = Store {
        out: own_dir("align-journal"),
        ..Default::default()
    };
    let v1 = format!("# T\nintro\n\n## Cart\n{}\n", CART);
    let mut parsed = BTreeMap::new();
    parsed.insert(
        "t.md".to_string(),
        (hash_hex(&v1), crate::md::parse_sections(&v1)),
    );
    s.sync_docs(&parsed);
    s.graph.entities.insert("ent:a".into(), entity("A"));
    s.graph.requirements.insert(
        "req:t-1".into(),
        req_at("t.md", "/t/cart", "Items stay until checkout."),
    );
    s.docs.get_mut("t.md").unwrap().coverage.insert(
        "/t/cart".into(),
        Coverage {
            state: "covered".into(),
            note: None,
            claimed_by: None,
        },
    );
    let gen_before = s.status.generation;
    let v2 = format!("# T\nintro\n\n## Group\n\n### Cart\n{}\n", CART);
    let mut parsed2 = BTreeMap::new();
    parsed2.insert(
        "t.md".to_string(),
        (hash_hex(&v2), crate::md::parse_sections(&v2)),
    );
    let d2 = s.sync_docs(&parsed2);
    assert_eq!(d2[0].dirty_sections, vec!["/t/group".to_string()]);
    assert!(d2[0].stale_anchors.is_empty());
    assert_eq!(
        s.graph.requirements["req:t-1"]
            .sources
            .first()
            .unwrap()
            .section,
        "/t/group/cart"
    );
    assert!(s.docs["t.md"].coverage.contains_key("/t/group/cart"));
    // The edit entry, then the align entry.
    assert_eq!(s.status.generation, gen_before + 2);
    let edit: JournalEntry =
        yaml_to(&crate::layout::journal_dir(&s.out).join(format!("g{}.yaml", gen_before + 1)))
            .unwrap();
    assert_eq!(edit.kind, "edit");
    assert_eq!(edit.dirtied, vec!["t.md#/t/group".to_string()]);
    let entry: JournalEntry =
        yaml_to(&crate::layout::journal_dir(&s.out).join(format!("g{}.yaml", gen_before + 2)))
            .unwrap();
    assert_eq!(entry.kind, "align");
    assert!(entry.batch.is_empty());
    assert_eq!(entry.mutations[0]["from"], "t.md#/t/cart");
}

// A heading renamed in place is an edit: its anchors follow the new reference
// without a proposal, its coverage does not, the section is dirty, and the align
// entry records the rename. Mirrors docs/compiler/alignment.md#what-applies-and-what-is-proposed.
#[test]
fn renamed_heading_carries_anchors_and_dirties_the_section() {
    let mut s = Store {
        out: own_dir("align-rename"),
        ..Default::default()
    };
    let v1 = format!("# T\nintro\n\n## Cart\n{}\n", CART);
    let mut parsed = BTreeMap::new();
    parsed.insert(
        "t.md".to_string(),
        (hash_hex(&v1), crate::md::parse_sections(&v1)),
    );
    s.sync_docs(&parsed);
    s.graph.entities.insert("ent:a".into(), entity("A"));
    s.graph.requirements.insert(
        "req:t-1".into(),
        req_at("t.md", "/t/cart", "Items stay until checkout."),
    );
    s.docs.get_mut("t.md").unwrap().coverage.insert(
        "/t/cart".into(),
        Coverage {
            state: "covered".into(),
            note: None,
            claimed_by: None,
        },
    );
    let gen_before = s.status.generation;
    let v2 = format!("# T\nintro\n\n## Basket\n{}\n", CART);
    let mut parsed2 = BTreeMap::new();
    parsed2.insert(
        "t.md".to_string(),
        (hash_hex(&v2), crate::md::parse_sections(&v2)),
    );
    let d2 = s.sync_docs(&parsed2);
    assert_eq!(d2.len(), 1, "{:?}", d2);
    assert_eq!(d2[0].dirty_sections, vec!["/t/basket".to_string()]);
    assert!(d2[0].stale_anchors.is_empty(), "{:?}", d2[0].stale_anchors);
    assert_eq!(
        s.graph.requirements["req:t-1"]
            .sources
            .first()
            .unwrap()
            .section,
        "/t/basket"
    );
    assert!(!s.docs["t.md"].coverage.contains_key("/t/basket"));
    assert!(!s.docs["t.md"].coverage.contains_key("/t/cart"));
    assert!(s.status.alignment.is_empty(), "{:?}", s.status.alignment);
    // The edit entry dirties the renamed section only; the align entry records
    // the rename, no section-removed record for the old reference.
    assert_eq!(s.status.generation, gen_before + 2);
    let edit: JournalEntry =
        yaml_to(&crate::layout::journal_dir(&s.out).join(format!("g{}.yaml", gen_before + 1)))
            .unwrap();
    assert_eq!(edit.kind, "edit");
    assert_eq!(edit.dirtied, vec!["t.md#/t/basket".to_string()]);
    let entry: JournalEntry =
        yaml_to(&crate::layout::journal_dir(&s.out).join(format!("g{}.yaml", gen_before + 2)))
            .unwrap();
    assert_eq!(entry.kind, "align");
    assert_eq!(entry.mutations[0]["op"], "rename");
    assert_eq!(entry.mutations[0]["from"], "t.md#/t/cart");
    assert_eq!(entry.mutations[0]["to"], "t.md#/t/basket");
    assert!(!s
        .status
        .changes
        .iter()
        .any(|c| c.kind == CHANGE_SECTION_REMOVED));
}

// An entity mention whose quote stopped locating in a changed section is a stale
// anchor too, not only a requirement source.
// An edit that adds a line to a reconciled section: the record carries the line, the
// loaded body marks it, and a covered claim that stages nothing for it bounces until
// a staged quote or the coverage note accounts for it. The case that motivated the
// rule: a layout lead-in added above three quoted paragraphs whose sentences were
// already extracted. Mirrors docs/compiler/goals/reconcile-section.md#gate.
#[test]
fn an_added_line_rides_the_record_and_gates_the_covered_claim() {
    use crate::goals::GoalKind;
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    let parse = |text: &str| {
        let mut parsed = BTreeMap::new();
        parsed.insert(
            "t.md".to_string(),
            (hash_hex(text), crate::md::parse_sections(text)),
        );
        parsed
    };
    let v1 = "# T\nintro\n\n## Content\n\n> First. Second.\n\n> Third.\n";
    s.sync_docs(&parse(v1));
    let req = |quote: &str| Requirement {
        statement: format!("The page displays \"{}\"", quote),
        sources: vec![SourceRef {
            doc: "t.md".into(),
            section: "/t/content".into(),
            quote: quote.into(),
        }],
        ..Default::default()
    };
    s.graph.requirements.insert("req:t-1".into(), req("First."));
    s.graph
        .requirements
        .insert("req:t-2".into(), req("Second."));
    s.graph.requirements.insert("req:t-3".into(), req("Third."));
    let v2 = "# T\nintro\n\n## Content\n\nWritten as separate paragraphs:\n\n> First. Second.\n\n> Third.\n";
    s.sync_docs(&parse(v2));
    let rec = s
        .status
        .changes
        .iter()
        .find(|c| c.kind == CHANGE_SECTION_DIRTY && c.subject == "t.md#/t/content")
        .expect("a section-dirty record");
    assert_eq!(rec.detail["added"], 1, "{}", rec.detail);
    assert_eq!(rec.detail["removed"], 0, "{}", rec.detail);
    assert_eq!(
        rec.detail["addedLines"],
        serde_json::json!(["Written as separate paragraphs:"])
    );
    assert!(rec.detail["previous"].is_string(), "{}", rec.detail);

    // The loaded body marks the line from the record, though the store on disk
    // already holds the new body.
    let mut set = crate::context::LoadedSet::new(20_000);
    let text = set.load(&s, "t.md#/t/content", 1).unwrap();
    assert!(
        text.contains("+ Written as separate paragraphs:"),
        "{}",
        text
    );
    assert!(!text.contains("+ > First."), "{}", text);

    let gate = |staged: Vec<Op>| -> Vec<String> {
        crate::goals::ReconcileSection
            .gates(&s, &staged)
            .into_iter()
            .map(|v| v.rule.clone())
            .collect()
    };
    let cover = |note: &str| Op::SetCoverage {
        doc: "t.md".into(),
        section: "/t/content".into(),
        state: "covered".into(),
        note: Some(note.into()),
    };
    // The claim from the failed build: nothing staged, the old requirements cited.
    assert!(gate(vec![cover(
        "All sentences are already extracted. No new sentences."
    )])
    .contains(&"added-line-unaccounted".to_string()));
    // A requirement quoting the added line accounts for it.
    let staged = vec![
        Op::CreateRequirement {
            id: "req:t-4".into(),
            requirement: req("Written as separate paragraphs:"),
        },
        cover("req:t-4 carries the layout."),
    ];
    assert!(gate(staged).is_empty());
    // So does a note that repeats the line and says why it states nothing.
    assert!(gate(vec![cover(
        "\"Written as separate paragraphs:\" restates how the quotes already render."
    )])
    .is_empty());
}

// Somebody discards what a run wrote under `.jazyk/` and keeps the document: git takes the
// source record back, and the local hash of the document stays. The edit is unread again, and
// nothing else is.
// Mirrors docs/compiler/graph.md#storage-layout.
#[test]
fn a_source_record_taken_back_is_unread_again() {
    let parse = |text: &str| {
        let sections = crate::md::parse_sections(text);
        BTreeMap::from([("t.md".to_string(), (hash_hex(text), sections))])
    };
    let (before, after) = (
        "# T\n\nA Cart holds items.\n\n## Page\n\nIt lists the items.\n",
        "# T\n\nA Cart holds ten items.\n\n## Page\n\nIt lists the items.\n",
    );
    let mut s = Store {
        out: own_dir("taken-back"),
        ..Default::default()
    };
    s.sync_docs(&parse(before));
    let covered = |section: &str| Op::SetCoverage {
        doc: "t.md".into(),
        section: section.into(),
        state: "non-normative".into(),
        note: Some("a fixture".into()),
    };
    let marks = vec![covered("/t"), covered("/t/page")];
    assert_eq!(s.apply(marks, &session()).applied, 2);
    let record = crate::layout::source_file(&s.out, "t.md");
    let committed = crate::vfs::read(&record).unwrap();

    let dirty = |s: &mut Store| -> Vec<String> {
        let docs = s.sync_docs(&parse(after)).into_iter();
        docs.flat_map(|d| d.dirty_sections).collect()
    };
    assert_eq!(dirty(&mut s), ["/t"]);
    assert!(
        dirty(&mut Store::load(&s.out)).is_empty(),
        "it is on record"
    );

    crate::vfs::write(&record, committed).unwrap();
    let mut again = Store::load(&s.out);
    assert_eq!(again.docs["t.md"].coverage.len(), 2, "it reads as covered");
    assert_eq!(dirty(&mut again), ["/t"]);
    let saved = Store::load(&s.out);
    let read: Vec<&String> = saved.docs["t.md"].coverage.keys().collect();
    assert_eq!(read, ["/t/page"]);
    crate::vfs::remove_dir_all(s.out).unwrap();
}

// A project that an older version compiled has no record of its fenced blocks. Their text
// stands in the sections that hold them, so a new version asks nobody to read them again,
// also not when another part of the document changes.
// Mirrors docs/compiler/graph.md#storage-layout and alignment.md#phases.
#[test]
fn a_record_without_its_code_blocks_is_no_change() {
    let parse = |text: &str| {
        let sections = crate::md::parse_sections(text);
        BTreeMap::from([("t.md".to_string(), (hash_hex(text), sections))])
    };
    let text = "# T\n\nThe files are:\n\n```\na.md\nb.md\n```\n\n## Page\n\nIt lists the items.\n";
    let mut s = Store {
        out: own_dir("no-block-record"),
        ..Default::default()
    };
    s.sync_docs(&parse(text));
    s.status.changes.clear();
    let mark = Coverage {
        state: "covered".into(),
        note: None,
        claimed_by: Some("g1".into()),
    };
    let record = s.docs.get_mut("t.md").unwrap();
    assert!(record.sections.remove("/t/code-block-1").is_some());
    for section in ["/t", "/t/page"] {
        record.coverage.insert(section.into(), mark.clone());
    }
    let dirty = |s: &Store, text: &str| -> Vec<String> {
        let mut now = s.clone();
        let found = now.sync_docs_in_memory(&parse(text));
        found.into_iter().flat_map(|d| d.dirty_sections).collect()
    };
    assert!(s.changed_docs(&parse(text)).is_empty());
    let page = text.replace("lists the items", "lists ten items");
    assert_eq!(dirty(&s, &page), ["/t/page"]);
    let files = text.replace("b.md", "c.md");
    assert_eq!(dirty(&s, &files), ["/t", "/t/code-block-1"]);
}

// A paragraph wrapped anew says what it said. So the record holds the sentence an edit
// changed, wherever its lines break, and the gate asks for that sentence alone.
// Mirrors docs/compiler/goals/reconcile-section.md#created-when.
#[test]
fn a_wrapped_paragraph_is_compared_by_its_sentences() {
    use crate::goals::GoalKind;
    use serde_json::json;

    let parse = |text: &str| {
        let sections = crate::md::parse_sections(text);
        BTreeMap::from([("t.md".to_string(), (hash_hex(text), sections))])
    };
    let before = "# T\n\nThe agenda lists every event of the day.\nIt opens with the first one. A day without\nevents says so.\n";
    let wrapped = "# T\n\nThe agenda lists every event of the day. It opens\nwith the first one. A day without events says so.\n";
    let after = "# T\n\nThe agenda lists every event of the day. It\nopens with the next one. A day without events\nsays so.\n";
    let edited = |to: &str| {
        let mut s = Store {
            out: own_dir("wrapped"),
            ..Default::default()
        };
        s.sync_docs(&parse(before));
        s.sync_docs(&parse(to));
        s
    };
    let record = |s: &Store| {
        let mut changes = s.status.changes.iter().map(|c| &c.detail);
        changes.find(|d| !d["previous"].is_null()).cloned()
    };
    assert_eq!(record(&edited(wrapped)), None);

    let mut s = edited(after);
    let changed = "It opens with the next one.";
    let kept = "The agenda lists every event of the day.";
    let record = record(&s).unwrap();
    assert_eq!(record["addedSentences"], json!([changed]), "{record}");
    assert_eq!(
        record["addedLines"],
        json!([
            "The agenda lists every event of the day. It",
            "opens with the next one. A day without events"
        ])
    );
    assert_eq!(
        record["removedLines"],
        json!(["It opens with the first one. A day without"])
    );

    let requirement = |quote: &str| Requirement {
        statement: quote.into(),
        sources: vec![mention("t.md", "/t", quote)],
        ..Default::default()
    };
    let quoting = |quote: &str| Op::CreateRequirement {
        id: "req:t-9".into(),
        requirement: requirement(quote),
    };
    let covered = |note: Option<&str>| Op::SetCoverage {
        doc: "t.md".into(),
        section: "/t".into(),
        state: "covered".into(),
        note: note.map(String::from),
    };
    let refusals = |s: &Store, staged: &[Op]| -> Vec<String> {
        let found = crate::goals::ReconcileSection.gates(s, staged).into_iter();
        found
            .filter(|v| v.rule == "added-line-unaccounted")
            .map(|v| v.message)
            .collect()
    };
    s.graph
        .requirements
        .insert("req:t-1".into(), requirement(kept));
    let refused = refusals(&s, &[covered(None)]);
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].contains(changed), "{refused:?}");
    assert!(!refused[0].contains("The agenda lists"), "{refused:?}");
    // A clause of the sentence is about it, and so is a note that repeats it.
    let clause = [quoting("opens with the next one"), covered(None)];
    assert!(refusals(&s, &clause).is_empty());
    let note = Some("\"It opens with the next one\" restates the order.");
    assert!(refusals(&s, &[covered(note)]).is_empty());
    let beside = [quoting("A day without events says so."), covered(None)];
    assert_eq!(refusals(&s, &beside), refused);
    // A quote on record that holds the sentence whole has said it already.
    let whole = format!("{kept} {changed}");
    s.graph
        .requirements
        .insert("req:t-2".into(), requirement(&whole));
    assert!(refusals(&s, &[covered(None)]).is_empty());
    s.graph.requirements.remove("req:t-2");

    // A record of an older version has lines alone. The sentences on them count.
    for c in &mut s.status.changes {
        if let Some(detail) = c.detail.as_object_mut() {
            detail.remove("addedSentences");
        }
    }
    let refused = refusals(&s, &[covered(None)]);
    let sentences = [changed, "A day without events says so."];
    assert!(
        sentences.iter().all(|one| refused[0].contains(one)),
        "{refused:?}"
    );
    assert!(!refused[0].contains(kept), "{refused:?}");
    let note = Some("\"It opens with the next\" and \"A day without events\" repeat the intro.");
    assert!(refusals(&s, &[covered(note)]).is_empty());
    crate::vfs::remove_dir_all(s.out).unwrap();
}

// A note names a sentence by a few of its words, the text of a link for the link. A
// sentence that only leads to another page needs no note.
// Mirrors docs/compiler/goals/reconcile-section.md#gate.
#[test]
fn a_note_names_an_added_sentence_by_a_few_of_its_words() {
    use crate::goals::GoalKind;

    let parse = |text: &str| {
        let sections = crate::md::parse_sections(text);
        BTreeMap::from([("t.md".to_string(), (hash_hex(text), sections))])
    };
    let mut s = Store {
        out: own_dir("noted"),
        ..Default::default()
    };
    s.sync_docs(&parse("# T\n\nThe agenda lists every event.\n"));
    let added = "The [day view](day.md) opens beside it. See [Reminders](reminders.md). Both stay.";
    s.sync_docs(&parse(&format!(
        "# T\n\nThe agenda lists every event. {added}\n"
    )));
    let refused = |note: &str| -> Vec<String> {
        let staged = [Op::SetCoverage {
            doc: "t.md".into(),
            section: "/t".into(),
            state: "covered".into(),
            note: Some(note.into()),
        }];
        let found = crate::goals::ReconcileSection
            .gates(&s, &staged)
            .into_iter();
        let unnamed = found.filter(|v| v.rule == "added-line-unaccounted");
        unnamed.map(|v| v.message).collect()
    };
    let told = refused("The added text repeats another page.");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("opens beside it") && told[0].contains("Both stay."),
        "{told:?}"
    );
    assert!(!told[0].contains("reminders.md"), "{told:?}");

    let named = "\"The day view opens\" is stated on its page, and \"both stay\" repeats it.";
    assert_eq!(refused(named), Vec::<String>::new());
    // Three words of a longer sentence can be of any.
    let told = refused("The day view is stated on its page, and both stay.");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(!told[0].contains("Both stay."), "{told:?}");
    crate::vfs::remove_dir_all(s.out).unwrap();
}

#[test]
fn fenced_dirty_lines_match_the_owner_board_context_and_coverage_gate() {
    use crate::goals::{GoalKind, ReconcileSection};
    use serde_json::json;

    let doc = "t.md";
    let section = "/exporter";
    let target = "t.md#/exporter";
    let block = "t.md#/exporter/code-block-1";
    let goal_id = "g:reconcile-section:t.md#/exporter";
    let retained = "The exporter retains monthly archives for ten days.";
    let checksum = "Reject an archive whose checksum is missing.";
    let document = |outside: &str, inside: &str| {
        format!(
            "# Exporter\n\n{retained}\n\n```text\nCheck the archive.\n{inside}```\n\n{outside}\n"
        )
    };
    let plain = document("", "");
    let outside = document(checksum, "");
    let inside = document("", &format!("{checksum}\n"));
    let parse = |text: &str| {
        BTreeMap::from([(
            doc.into(),
            (hash_hex(text), crate::md::parse_sections(text)),
        )])
    };
    let coverage = |state: &str, note: Option<&str>| Op::SetCoverage {
        doc: doc.into(),
        section: section.into(),
        state: state.into(),
        note: note.map(String::from),
    };
    let requirement = |quote: &str| Requirement {
        statement: quote.into(),
        entities: vec!["ent:exporter".into()],
        sources: vec![mention(doc, section, quote)],
        ..Default::default()
    };
    let derive = |s: &Store| {
        crate::board::Board::derive(
            s,
            &crate::board::tests::project_for(s),
            &crate::board::tests::control_auto(),
        )
    };

    for (case, before, after, added, removed, changed_block) in [
        ("move in", &outside, &inside, vec![checksum], vec![], true),
        ("move out", &inside, &outside, vec![], vec![checksum], true),
        ("new inside", &plain, &inside, vec![checksum], vec![], true),
        (
            "new outside",
            &plain,
            &outside,
            vec![checksum],
            vec![],
            false,
        ),
    ] {
        let mut s = Store {
            out: tmp(),
            ..Default::default()
        };
        s.sync_docs(&parse(before));
        s.graph
            .entities
            .insert("ent:exporter".into(), entity("Exporter"));
        s.graph
            .requirements
            .insert("req:retention".into(), requirement(retained));
        let initial = s.apply(vec![coverage("covered", None)], &session());
        assert_eq!(initial.applied, 1, "{case}: {:?}", initial.skipped);
        assert!(derive(&s).goal(goal_id).is_none(), "{case}");

        s.sync_docs(&parse(after));
        let parent_record = s
            .status
            .changes
            .iter()
            .find(|c| c.kind == CHANGE_SECTION_DIRTY && c.subject == target)
            .unwrap();
        let block_record = s
            .status
            .changes
            .iter()
            .find(|c| c.kind == CHANGE_SECTION_DIRTY && c.subject == block)
            .unwrap();
        assert_eq!(
            block_record.generation == parent_record.generation,
            changed_block,
            "{case}"
        );
        if case.starts_with("move ") {
            assert_eq!(parent_record.detail["addedLines"], json!([]), "{case}");
            assert_eq!(parent_record.detail["removedLines"], json!([]), "{case}");
        }
        let block_record_id = block_record.id.clone();

        if case == "move in" {
            // The parent diff is empty. The child record can stand on its own.
            s.status.changes.retain(|c| c.subject != target);
        }
        let board = derive(&s);
        let goal = board.goal(goal_id).unwrap();
        assert_eq!(goal.change["dirty"]["addedLines"], json!(added), "{case}");
        assert_eq!(
            goal.change["dirty"]["removedLines"],
            json!(removed),
            "{case}"
        );
        assert!(board
            .goal(&format!("g:reconcile-section:{block}"))
            .is_none());
        assert!(
            board.records_of(goal_id).contains(&block_record_id),
            "{case}"
        );
        assert!(!board.lapsed.contains(&block_record_id), "{case}");
        let mut context = crate::context::LoadedSet::new(20_000);
        let text = context.load(&s, target, 1).unwrap();
        assert_eq!(
            text.contains(&format!("+ {checksum}")),
            !added.is_empty(),
            "{case}"
        );
        assert_eq!(
            text.contains(&format!("- {checksum}")),
            !removed.is_empty(),
            "{case}"
        );

        let cover = coverage("covered", None);
        let unquoted = ReconcileSection.gates(&s, std::slice::from_ref(&cover));
        if added.is_empty() {
            assert!(unquoted.is_empty(), "{case}: {unquoted:?}");
        } else {
            assert_eq!(unquoted.len(), 1, "{case}: {unquoted:?}");
            assert_eq!(unquoted[0].rule, "added-line-unaccounted", "{case}");
            assert!(unquoted[0].message.contains(checksum), "{case}");
        }
        let mut staged = Vec::new();
        if !added.is_empty() {
            staged.push(Op::CreateRequirement {
                id: "req:checksum".into(),
                requirement: requirement(checksum),
            });
        }
        staged.push(cover);
        let violations = ReconcileSection.gates(&s, &staged);
        assert!(violations.is_empty(), "{case}: {violations:?}");
        let expected = staged.len();
        let report = s.apply(staged, &session());
        assert_eq!(report.applied, expected, "{case}: {:?}", report.skipped);

        // The coverage generation answers even a child record still on disk.
        let s = Store::load(&s.out);
        assert_eq!(s.docs[doc].coverage[section].state, "covered", "{case}");
        assert!(
            s.status.changes.iter().any(|c| c.id == block_record_id),
            "{case}"
        );
        assert!(derive(&s).goal(goal_id).is_none(), "{case}");
        assert!(
            crate::goals::section_diff(&s, doc, section).is_none(),
            "{case}"
        );
        assert!(
            ReconcileSection
                .gates(&s, &[coverage("covered", None)])
                .is_empty(),
            "{case}"
        );
        crate::vfs::remove_dir_all(s.out).unwrap();
    }
}

#[test]
fn a_second_source_supports_its_own_section_coverage() {
    let mut store = Store {
        out: tmp(),
        ..Default::default()
    };
    let doc = "queue.md";
    let quote = "The queue preserves item order.";
    seed_doc(
        &mut store,
        doc,
        &format!("# Queue\n\n{quote}\n\n## Restatement\n\n{quote}\n"),
    );
    let id = "req:preserve-item-order";
    let primary = mention(doc, "/queue", quote);
    let secondary = mention(doc, "/queue/restatement", quote);
    let initial = store.apply(
        vec![
            create("ent:queue", "Queue"),
            Op::CreateRequirement {
                id: id.into(),
                requirement: Requirement {
                    statement: quote.into(),
                    entities: vec!["ent:queue".into()],
                    sources: vec![primary.clone()],
                    ..Default::default()
                },
            },
        ],
        &session(),
    );
    assert_eq!(initial.applied, 2, "{:?}", initial.skipped);
    let cover = Op::SetCoverage {
        doc: doc.into(),
        section: secondary.section.clone(),
        state: "covered".into(),
        note: None,
    };
    let refusal = crate::goals::dishonest_covered(&store, std::slice::from_ref(&cover))
        .expect("the first occurrence cannot cover the restatement");
    assert_eq!(refusal.rule, "uncovered-claim");
    let additions = vec![
        Op::AddRequirementSource {
            id: id.into(),
            source: secondary.clone(),
        },
        cover,
    ];
    assert!(crate::goals::dishonest_covered(&store, &additions).is_none());
    let applied = store.apply(additions, &session());
    assert_eq!(applied.applied, 2, "{:?}", applied.skipped);
    let saved = Store::load(&store.out);
    assert_eq!(saved.graph.requirements.len(), 1);
    assert_eq!(
        saved.graph.requirements[id].sources,
        [primary, secondary.clone()]
    );
    assert_eq!(
        saved.docs[doc].coverage[&secondary.section].state,
        "covered"
    );
    crate::vfs::remove_dir_all(store.out).unwrap();
}

#[test]
fn diagram_dirt_keeps_its_own_coverage_gate() {
    use crate::goals::{GoalKind, ReconcileSection};

    let doc = "t.md";
    let parent = "/t";
    let diagram = "/t/diagram-1";
    let arrow = "Cart --> Item";
    let before = "# T\nCart --> Item\n\n```plantuml\n@startuml\n@enduml\n```\n";
    let after = "# T\n\n```plantuml\n@startuml\nCart --> Item\n@enduml\n```\n";
    let parse = |text: &str| {
        BTreeMap::from([(
            doc.into(),
            (hash_hex(text), crate::md::parse_sections(text)),
        )])
    };
    let mut s = Store::default();
    s.sync_docs_in_memory(&parse(before));
    s.sync_docs_in_memory(&parse(after));
    assert!(crate::goals::section_added_sentences(&s, doc, parent).is_empty());
    assert_eq!(
        crate::goals::section_added_sentences(&s, doc, diagram),
        vec![arrow]
    );
    let board = crate::board::Board::derive_for_selection(
        &s,
        &crate::board::tests::project_for(&s),
        &crate::board::tests::control_auto(),
    );
    let diagram_goal = "g:reconcile-section:t.md#/t/diagram-1";
    let parent_goal = "g:reconcile-section:t.md#/t";
    let records = board.records_of(diagram_goal);
    assert_eq!(records.len(), 1);
    assert!(!board.records_of(parent_goal).contains(&records[0]));
    let note = |note: Option<&str>| Op::SetCoverage {
        doc: doc.into(),
        section: diagram.into(),
        state: "non-normative".into(),
        note: note.map(String::from),
    };
    assert!(ReconcileSection
        .gates(
            &s,
            &[note(Some("This diagram illustrates sample topology."))]
        )
        .is_empty());
    assert_eq!(
        ReconcileSection.gates(&s, &[note(None)])[0].rule,
        "note-required"
    );
}

#[test]
fn dirty_section_checks_entity_mention_quotes() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    let v1 = "# T\nintro\n\n## Cart\nThe cart holds items.\nA customer owns the cart.\n";
    let mut parsed = BTreeMap::new();
    parsed.insert(
        "t.md".to_string(),
        (hash_hex(v1), crate::md::parse_sections(v1)),
    );
    s.sync_docs(&parsed);
    s.graph.entities.insert(
        "ent:a".into(),
        Entity {
            name: "A".into(),
            mentions: vec![mention("t.md", "/t/cart", "A customer owns the cart.")],
            ..Default::default()
        },
    );
    let v2 = "# T\nintro\n\n## Cart\nThe cart holds items.\nNobody owns anything here at all.\n";
    let mut parsed2 = BTreeMap::new();
    parsed2.insert(
        "t.md".to_string(),
        (hash_hex(v2), crate::md::parse_sections(v2)),
    );
    let d2 = s.sync_docs(&parsed2);
    let all: Vec<String> = d2[0].stale_anchors.clone();
    let proposed: Vec<String> = s
        .status
        .alignment
        .iter()
        .flat_map(|b| b.proposals.iter().map(|p| p.anchor.clone()))
        .collect();
    assert!(
        all.contains(&"ent:a".to_string()) || proposed.contains(&"ent:a".to_string()),
        "stale {:?} proposed {:?}",
        all,
        proposed
    );
}
