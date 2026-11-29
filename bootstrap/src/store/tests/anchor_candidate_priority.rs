use super::*;

#[test]
fn equal_anchor_scores_prefer_the_matched_section_then_the_original_document() {
    let local_doc = "t.md";
    let foreign_doc = "example.md";
    let former_section = "/t/rule";
    let best_quote = "The queue keeps every accepted ticket in order.";
    let changed_quote = "The queue rejects stale tickets.";
    let before = concat!(
        "# T\n\n## Additional Example\n\nThe queue keeps every accepted ticket in order.\n\n",
        "## Rule\n\n",
        "The queue rejects stale tickets. The queue keeps every accepted ticket in order. ",
        "The implementation records queue events beside the ticket history.\n"
    );
    let after = concat!(
        "# T\n\n## Additional Example\n\nThe queue keeps every accepted ticket in order.\n\n",
        "## Handling\n\n",
        "The queue rejects expired tickets. The queue keeps every accepted ticket in order. ",
        "The implementation records queue events beside the ticket history.\n"
    );
    let foreign = "# Example\n\nThe queue keeps every accepted ticket in order.\nThe queue rejects stale tickets.\n";
    let parsed = |local: &str| {
        [(local_doc, local), (foreign_doc, foreign)]
            .into_iter()
            .map(|(doc, text)| {
                (
                    doc.into(),
                    (hash_hex(text), crate::md::parse_sections(text)),
                )
            })
            .collect()
    };
    let mut store = Store {
        out: tmp(),
        ..Default::default()
    };
    store.sync_docs(&parsed(before));
    let old = mention(local_doc, former_section, best_quote);
    let mut queue = entity("Queue");
    queue.mentions.push(old.clone());
    store.graph.entities.insert("ent:queue".into(), queue);
    for (id, quote) in [
        ("req:tied", best_quote),
        ("req:higher-score", changed_quote),
    ] {
        store.graph.requirements.insert(
            id.into(),
            Requirement {
                statement: quote.into(),
                entities: vec!["ent:queue".into()],
                sources: vec![mention(local_doc, former_section, quote)],
                ..Default::default()
            },
        );
    }
    store.sync_docs(&parsed(after));

    let local = store
        .status
        .alignment
        .iter()
        .find(|block| block.doc == local_doc)
        .unwrap();
    assert_eq!(local.proposals.len(), 1);
    assert_eq!(local.proposals[0].anchor, "req:tied");
    let candidates = &local.proposals[0].candidates;
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| (candidate.section.as_str(), candidate.similarity))
            .collect::<Vec<_>>(),
        [
            ("t.md#/t/handling", 1.0),
            ("t.md#/t/additional-example", 1.0),
            ("example.md#/example", 1.0)
        ]
    );
    let foreign = store
        .status
        .alignment
        .iter()
        .find(|block| block.doc == foreign_doc)
        .unwrap();
    assert_eq!(foreign.proposals.len(), 1);
    assert_eq!(foreign.proposals[0].anchor, "req:higher-score");
    let candidates = &foreign.proposals[0].candidates;
    assert_eq!(candidates[0].section, "example.md#/example");
    assert!(candidates[0].similarity > candidates[1].similarity);

    let placed = mention(local_doc, "/t/handling", best_quote);
    let result = store.apply(
        vec![Op::PlaceAnchor {
            id: "req:tied".into(),
            from: old.clone(),
            to: placed.clone(),
            reevaluate: false,
        }],
        &session(),
    );
    assert_eq!(result.applied, 1, "{:?}", result.skipped);
    let saved = Store::load(&store.out);
    assert_eq!(
        saved.graph.requirements["req:tied"].sources.as_slice(),
        std::slice::from_ref(&placed)
    );
    assert!(saved.graph.entities["ent:queue"].mentions.contains(&placed));
    assert!(!saved.graph.entities["ent:queue"].mentions.contains(&old));
    crate::vfs::remove_dir_all(store.out).unwrap();
}
