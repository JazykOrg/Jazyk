// Text normalization, quotes, and the search over names.
use super::*;

#[test]
fn normalize_statement_keeps_operators_signs_and_decimals() {
    assert_eq!(
        normalize_statement("The reply arrives, under 30 s."),
        "the reply arrives under 30 s"
    );
    assert_ne!(
        normalize_statement("latency > 30 s"),
        normalize_statement("latency < 30 s")
    );
    assert_ne!(
        normalize_statement("under 30 s"),
        normalize_statement("under 3.0 s")
    );
    assert_ne!(
        normalize_statement("an offset of -1"),
        normalize_statement("an offset of 1")
    );
    assert_eq!(
        normalize_statement("Read-only mode."),
        normalize_statement("read only mode")
    );
    assert_eq!(normalize_statement("on 2024-09-27"), "on 2024 09 27");
    assert_eq!(normalize_statement("x >= 5"), "x > = 5");
}

#[test]
fn search_tiers() {
    let mut s = Store {
        out: tmp(),
        ..Default::default()
    };
    s.graph.entities.insert(
        "ent:shopping-cart".into(),
        Entity {
            name: "Shopping Cart".into(),
            aliases: vec!["cart".into()],
            ..Default::default()
        },
    );
    s.graph.entities.insert(
        "ent:card".into(),
        Entity {
            name: "Credit Card".into(),
            ..Default::default()
        },
    );
    let hits = s.search("cart");
    assert_eq!(hits[0].0, "ent:shopping-cart");
    let hits2 = s.search("credit card");
    assert_eq!(hits2[0].0, "ent:card");
}

// The quote checks of one pass keep each section's text, and answer every quote the way
// the plain check does: wrapped lines hold, an empty quote holds nowhere, and a section
// nobody knows is not a stale one.
#[test]
fn kept_section_texts_answer_like_the_plain_check() {
    let raw = "## Cart\n\nA cart holds\n  one item.\n";
    let docs = BTreeMap::from([(
        "shop.md".to_string(),
        DocRecord {
            sections: crate::md::parse_sections(raw),
            ..Default::default()
        },
    )]);
    let section = docs["shop.md"].sections.keys().next().unwrap().clone();
    let held = &docs["shop.md"].sections[&section].raw;
    let checks = super::super::text::QuoteChecks::new(&docs);
    let source = |section: &str, quote: &str| SourceRef {
        doc: "shop.md".into(),
        section: section.into(),
        quote: quote.into(),
    };
    for quote in [
        "A cart holds one item.",
        "holds\n one",
        "two items",
        "",
        "  ",
    ] {
        let source = source(&section, quote);
        let plain = text_contains(held, quote);
        assert_eq!(checks.holds(&source), plain, "{quote:?}");
        assert_eq!(checks.stale(&source), !plain, "{quote:?}");
    }
    let elsewhere = source("/nowhere", "A cart holds one item.");
    assert!(!checks.holds(&elsewhere) && !checks.stale(&elsewhere));
}
