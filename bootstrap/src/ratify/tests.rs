// The ratification queue by document. Mirrors docs/compiler/goals/ratify.md#by-document.
use super::*;
use crate::model::{Criterion, Entity, Provenance, Requirement, SourceRef};
use std::path::PathBuf;

const ORDERS: &str = "docs/orders.md";
const CHECKOUT: &str = "docs/checkout.md";
const TOTAL: &str = "An Order of 2 items at 5 EUR shows a total of 10 EUR.";
const HELD: &str = "A held Order is not shipped on day 1.";
const CARD: &str = "A checkout of 10 EUR charges the card 10 EUR.";
const REFUSED: &str = "An Order with 0 items answers with an error.";

fn derived(from: &str) -> Option<Provenance> {
    Some(Provenance::Derived {
        from: vec![from.into()],
        reasoning: "a fixture derivation".into(),
    })
}

// Two compiled documents. Orders has criteria of two requirements and a derived
// requirement with a criterion of its own waiting, checkout one criterion.
struct Sample {
    project: Project,
    out: PathBuf,
}

impl Sample {
    fn new(tag: &str) -> Sample {
        let root = std::env::temp_dir().join(format!("jazyk-ratify-{tag}-{}", std::process::id()));
        crate::vfs::remove_dir_all(&root).ok();
        crate::vfs::create_dir_all(root.join("docs")).unwrap();
        let orders = "# Orders\n\nAn Order has a total.\n\n## Holds\n\nA held Order waits.\n";
        crate::vfs::write(root.join(ORDERS), orders).unwrap();
        crate::vfs::write(
            root.join(CHECKOUT),
            "# Checkout\n\nCheckout charges the card.\n",
        )
        .unwrap();
        let project = Project {
            root: root.clone(),
            docs_glob: vec!["docs/**/*.md".into()],
            out: root.join("out"),
            ..Default::default()
        };
        let sample = Sample {
            out: project.out.clone(),
            project,
        };
        let entity =
            |id: &str, name: &str, doc: &str, section: &str, quote: &str| Op::CreateEntity {
                id: id.into(),
                entity: Entity {
                    name: name.into(),
                    mentions: vec![place(doc, section, quote)],
                    ..Default::default()
                },
            };
        let quoted =
            |id: &str, entity: &str, doc: &str, section: &str, quote: &str| Op::CreateRequirement {
                id: id.into(),
                requirement: Requirement {
                    statement: quote.into(),
                    entities: vec![entity.into()],
                    sources: vec![place(doc, section, quote)],
                    ..Default::default()
                },
            };
        sample.commit(vec![
            entity(
                "ent:order",
                "Order",
                ORDERS,
                "/orders",
                "An Order has a total.",
            ),
            entity(
                "ent:checkout",
                "Checkout",
                CHECKOUT,
                "/checkout",
                "Checkout charges the card.",
            ),
            quoted(
                "req:order-1",
                "ent:order",
                ORDERS,
                "/orders",
                "An Order has a total.",
            ),
            quoted(
                "req:order-2",
                "ent:order",
                ORDERS,
                "/orders/holds",
                "A held Order waits.",
            ),
            quoted(
                "req:checkout-1",
                "ent:checkout",
                CHECKOUT,
                "/checkout",
                "Checkout charges the card.",
            ),
            covered(ORDERS, "/orders"),
            covered(ORDERS, "/orders/holds"),
            covered(CHECKOUT, "/checkout"),
        ]);
        for (requirement, statement) in [
            ("req:order-2", HELD),
            ("req:order-1", TOTAL),
            ("req:checkout-1", CARD),
        ] {
            sample.commit(vec![criterion(requirement, statement)]);
        }
        sample
    }

    fn store(&self) -> Store {
        Store::load(&self.out)
    }

    fn commit(&self, ops: Vec<Op>) {
        let mut s = self.store();
        s.sync_docs(&crate::reconcile::parse_all(&self.project).0);
        let report = s.apply(ops, &Commit::store("session"));
        assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    }

    // A requirement no document states, with the proposal the write tools file for it.
    fn derive_requirement(&self) {
        let sentence = "An Order without items is refused.";
        let requirement = Requirement {
            statement: sentence.into(),
            entities: vec!["ent:order".into()],
            provenance: derived("req:order-1"),
            ..Default::default()
        };
        let entities = &requirement.entities;
        let from = derived("req:order-1").unwrap();
        let proposal = self.store().ratification_proposal(
            "req:order-3",
            sentence,
            &from,
            None,
            entities,
            None,
        );
        self.commit(vec![
            Op::CreateRequirement {
                id: "req:order-3".into(),
                requirement,
            },
            Op::ReportDiagnostic {
                id: String::new(),
                diagnostic: proposal,
            },
        ]);
        self.commit(vec![criterion("req:order-3", REFUSED)]);
    }

    // The criterion with this statement: a commit mints its own ids.
    fn criterion(&self, statement: &str) -> Criterion {
        let store = self.store();
        let mut all = store.graph.criteria.values();
        let found = all.find(|c| c.statement == statement);
        found
            .unwrap_or_else(|| panic!("no criterion says {statement}"))
            .clone()
    }

    fn text(&self, doc: &str) -> String {
        crate::vfs::read_to_string(self.project.root.join(doc)).unwrap()
    }

    fn waiting(&self, doc: &str) -> Vec<String> {
        let list = of_document(&self.store(), doc);
        list.into_iter().map(|p| p.id).collect()
    }

    fn answer(&self, doc: &str, decision: Decision) -> Value {
        answer_document(&self.project, &self.out, doc, decision, None).unwrap()
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        crate::vfs::remove_dir_all(&self.project.root).ok();
    }
}

fn place(doc: &str, section: &str, quote: &str) -> SourceRef {
    SourceRef {
        doc: doc.into(),
        section: section.into(),
        quote: quote.into(),
    }
}

fn covered(doc: &str, section: &str) -> Op {
    Op::SetCoverage {
        doc: doc.into(),
        section: section.into(),
        state: "covered".into(),
        note: None,
    }
}

fn criterion(requirement: &str, statement: &str) -> Op {
    Op::CreateCriterion {
        id: String::new(),
        criterion: Criterion {
            requirement: requirement.into(),
            statement: statement.into(),
            kind: "positive".into(),
            provenance: derived(requirement),
            ..Default::default()
        },
    }
}

#[test]
fn the_queue_lists_documents_with_the_longest_list_first() {
    let s = Sample::new("queue");
    assert_eq!(
        queue_value(&s.store()),
        json!({"documents": [
            {"document": ORDERS, "proposals": 2, "criteria": 2},
            {"document": CHECKOUT, "proposals": 1, "criteria": 1},
        ]})
    );
    let draft = draft_value(&s.store(), ORDERS);
    assert_eq!(draft["document"], ORDERS);
    // The draft follows the document, not the order the proposals were made in.
    let read: Vec<(&str, &str)> = draft["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["section"].as_str().unwrap(),
                p["sentence"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            ("docs/orders.md#/orders", TOTAL),
            ("docs/orders.md#/orders/holds", HELD)
        ]
    );
    assert_eq!(
        draft_value(&s.store(), "docs/none.md")["proposals"],
        json!([])
    );
}

#[test]
fn accepting_a_document_lands_every_sentence_in_one_commit() {
    let s = Sample::new("accept");
    s.derive_requirement();
    let ids = s.waiting(ORDERS);
    assert_eq!(ids.len(), 4);
    let before = s.store().status.generation;
    let reply = s.answer(ORDERS, Decision::Accept);
    assert_eq!(reply["answered"], json!(ids), "{reply}");
    assert!(reply["open"].is_null(), "{reply}");
    let after = s.store();
    let entries = crate::goals::read_journal_range(&s.out, before, after.status.generation);
    let ratified: Vec<_> = entries.iter().filter(|e| e.kind == "ratify").collect();
    assert_eq!(ratified.len(), 1, "one changeset for the document");
    // Every fact is quoted from the sentence as it stands in its section.
    for statement in [TOTAL, HELD, REFUSED] {
        let c = s.criterion(statement);
        let source = c.source.as_ref().expect("a quote");
        assert_eq!(source.quote, c.statement);
        assert!(after.docs[ORDERS].sections[&source.section]
            .raw
            .contains(&c.statement));
    }
    assert!(after.graph.requirements["req:order-3"].provenance.is_none());
    let text = s.text(ORDERS);
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("{needle} in {text}"))
    };
    assert!(at("shows a total of 10 EUR") < at("## Holds"));
    assert!(at("## Holds") < at("not shipped on day 1"));
    assert_eq!(text.matches("without items is refused").count(), 1);
    // The other document keeps its queue, and nothing here waits for the compiler.
    assert_eq!(s.waiting(CHECKOUT).len(), 1);
    assert!(s.waiting(ORDERS).is_empty());
    let board = crate::board::Board::compute(&s.project, &s.out);
    assert!(
        !board
            .goals
            .iter()
            .any(|g| g.kind == "reconcile-section" && g.target.contains("orders")),
        "{:?}",
        board.goals.iter().map(|g| &g.id).collect::<Vec<_>>()
    );
}

#[test]
fn a_sentence_that_cannot_land_stays_open_and_the_others_land() {
    let s = Sample::new("stale");
    // The person decided another total; the sentence it would replace is rewritten since.
    let store = s.store();
    let r = &store.graph.requirements["req:order-1"];
    let decree = Provenance::Decree {
        author: "owner".into(),
        at: "now".into(),
        note: None,
    };
    let sentence = "An Order has a net total.";
    let former = r.sources.first();
    let proposal =
        store.ratification_proposal("req:order-1", sentence, &decree, former, &r.entities, None);
    s.commit(vec![
        Op::UpdateRequirement {
            id: "req:order-1".into(),
            statement: Some(sentence.into()),
            entities: None,
            edges: None,
            transition: None,
            clear_transition: false,
            source: None,
            provenance: Some(decree),
        },
        Op::ReportDiagnostic {
            id: String::new(),
            diagnostic: proposal,
        },
    ]);
    let text = s
        .text(ORDERS)
        .replace("An Order has a total.", "Every Order carries one sum.");
    crate::vfs::write(s.project.root.join(ORDERS), text).unwrap();
    let reply = s.answer(ORDERS, Decision::Accept);
    let open = reply["open"].as_array().expect("one stays open");
    assert_eq!(open.len(), 1, "{reply}");
    let stale = open[0]["id"].as_str().unwrap();
    assert!(
        open[0]["reason"]
            .as_str()
            .unwrap()
            .contains("no longer locates"),
        "{reply}"
    );
    assert_eq!(s.waiting(ORDERS), [stale]);
    let after = s.store();
    assert_eq!(after.graph.diagnostics[stale].subjects, ["req:order-1"]);
    assert!(s.criterion(HELD).source.is_some());
    assert!(s.text(ORDERS).contains("Every Order carries one sum."));
}

#[test]
fn retracting_a_document_withdraws_every_fact_it_would_state() {
    let s = Sample::new("retract");
    // Withdrawing the derived requirement takes its criterion along, whose own proposal
    // the same answer covers.
    s.derive_requirement();
    let before = s.text(ORDERS);
    let ids = s.waiting(ORDERS);
    let reply = s.answer(ORDERS, Decision::Retract);
    assert_eq!(reply["answered"], json!(ids), "{reply}");
    assert!(reply["open"].is_null(), "{reply}");
    let after = s.store();
    assert!(!after.graph.requirements.contains_key("req:order-3"));
    let left: Vec<&str> = after
        .graph
        .criteria
        .values()
        .map(|c| c.statement.as_str())
        .collect();
    assert_eq!(left, [CARD]);
    assert_eq!(s.text(ORDERS), before, "a retract writes no prose");
    // Nothing is left to answer, which a second request says.
    let again = answer_document(&s.project, &s.out, ORDERS, Decision::Retract, None);
    assert_eq!(
        again.unwrap_err(),
        "docs/orders.md has no open ratification proposals"
    );
}

#[test]
fn a_reply_an_answer_session_works_on_is_left_to_it() {
    let s = Sample::new("handling");
    let busy = s.waiting(ORDERS)[0].clone();
    let text = Reply::Text("Say it for three items instead.".into());
    crate::answer::answer(&s.project, &s.out, &busy, text, None).unwrap();
    let draft = draft_value(&s.store(), ORDERS);
    assert_eq!(draft["proposals"][0]["handling"], true, "{draft}");
    let reply = s.answer(ORDERS, Decision::Accept);
    assert_eq!(reply["answered"].as_array().unwrap().len(), 1, "{reply}");
    assert_eq!(reply["open"][0]["id"], busy, "{reply}");
    assert!(reply["open"][0]["reason"]
        .as_str()
        .unwrap()
        .contains("answer session"));
}
