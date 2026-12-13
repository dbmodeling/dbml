use dbml_syntax::{SyntaxKind, lex, parse, unescape_string};

const CORPUS_FILES: &[(&str, &str)] = &[
    (
        "table_partial.dbml",
        include_str!("corpus/2026/table_partial.dbml"),
    ),
    ("records.dbml", include_str!("corpus/2026/records.dbml")),
    (
        "custom_properties.dbml",
        include_str!("corpus/2026/custom_properties.dbml"),
    ),
    ("dep.dbml", include_str!("corpus/2026/dep.dbml")),
];

#[test]
fn corpus_2026_roundtrips_byte_for_byte() {
    for (name, src) in CORPUS_FILES {
        let root = parse(src).syntax();
        assert_eq!(
            root.text().to_string(),
            *src,
            "round-trip mismatch for {name}"
        );
    }
}

#[test]
fn lexer_handles_escapes_tilde_numbers_comments_colors_and_arrows() {
    let toks = lex(r"'O\'Brien' -1.5e10 /* block\ncomment */ #3498DB ~partial -> <-");
    let sig: Vec<(SyntaxKind, &str)> = toks
        .into_iter()
        .filter(|(k, _)| *k != SyntaxKind::Whitespace)
        .collect();
    assert_eq!(sig[0], (SyntaxKind::Str, r"'O\'Brien'"));
    assert_eq!(unescape_string(sig[0].1), "O'Brien");
    assert_eq!(sig[1], (SyntaxKind::Number, "-1.5e10"));
    assert_eq!(sig[2].0, SyntaxKind::Comment);
    assert_eq!(sig[3], (SyntaxKind::Color, "#3498DB"));
    assert_eq!(sig[4], (SyntaxKind::Tilde, "~"));
    assert_eq!(sig[5], (SyntaxKind::Ident, "partial"));
    assert_eq!(sig[6], (SyntaxKind::Arrow, "->"));
    assert_eq!(sig[7], (SyntaxKind::Arrow, "<-"));
}

#[test]
fn table_and_column_named_records_are_not_confused_with_records_block() {
    let src = "Table records {\n  id int [pk]\n  records varchar\n}\n";
    let root = parse(src).syntax();
    assert_eq!(root.text().to_string(), src);
    let tables: Vec<_> = root
        .children()
        .filter(|n| n.kind() == SyntaxKind::Table)
        .collect();
    assert_eq!(tables.len(), 1);
    let records_nodes: Vec<_> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::Records)
        .collect();
    assert_eq!(records_nodes.len(), 0);
    let cols: Vec<_> = tables[0]
        .children()
        .filter(|n| n.kind() == SyntaxKind::Column)
        .collect();
    assert_eq!(cols.len(), 2);
}

#[test]
fn corpus_cst_contains_expected_new_node_kinds() {
    let tp = parse(include_str!("corpus/2026/table_partial.dbml")).syntax();
    assert_eq!(
        tp.children()
            .filter(|n| n.kind() == SyntaxKind::TablePartial)
            .count(),
        4
    );
    assert_eq!(
        tp.descendants()
            .filter(|n| n.kind() == SyntaxKind::Injection)
            .count(),
        5
    );

    let rec = parse(include_str!("corpus/2026/records.dbml")).syntax();
    assert_eq!(
        rec.descendants()
            .filter(|n| n.kind() == SyntaxKind::Records)
            .count(),
        3
    );
    assert_eq!(
        rec.descendants()
            .filter(|n| n.kind() == SyntaxKind::RecordRow)
            .count(),
        6
    );

    let cp = parse(include_str!("corpus/2026/custom_properties.dbml")).syntax();
    assert_eq!(
        cp.children()
            .filter(|n| n.kind() == SyntaxKind::Metadata)
            .count(),
        4
    );

    let dep = parse(include_str!("corpus/2026/dep.dbml")).syntax();
    assert_eq!(
        dep.children()
            .filter(|n| n.kind() == SyntaxKind::Dep)
            .count(),
        5
    );
    assert_eq!(
        dep.descendants()
            .filter(|n| n.kind() == SyntaxKind::DepEdge)
            .count(),
        3
    );
}
