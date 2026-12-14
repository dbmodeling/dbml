use super::*;

#[test]
fn exporta_curva_e_extremidades_da_relacao() {
    let table = |name: &str| schema::Table {
        name: name.into(),
        columns: vec![schema::Column {
            name: "id".into(),
            ty: "int".into(),
            pk: name == "b",
            unique: name == "a",
            not_null: name == "a",
            ..Default::default()
        }],
        ..Default::default()
    };
    let endpoint = |table: &str| schema::Endpoint {
        schema: None,
        table: table.into(),
        column: "id".into(),
        columns: vec![],
    };
    let schema = Schema {
        tables: vec![table("a"), table("b")],
        groups: vec![schema::Group {
            name: "sample".into(),
            tables: vec!["a".into(), "b".into()],
            color: Some("#4ab074".into()),
            ..Default::default()
        }],
        refs: vec![schema::Ref {
            from: endpoint("a"),
            to: endpoint("b"),
            kind: schema::RefKind::ManyToOne,
            ..Default::default()
        }],
        ..Default::default()
    };
    let positions = HashMap::from([("a".into(), (0.0, 0.0)), ("b".into(), (400.0, 40.0))]);
    let none = crate::EdgeStyles::new();
    let svg = to_svg(&schema, &positions, &none, &Theme::dark());
    assert!(svg.contains("M 260.00 63.00 C 330.00 63.00 330.00 103.00 400.00 103.00"));
    assert!(svg.contains("cx=\"260\" cy=\"63\" r=\"3\""));
    assert!(svg.contains("cx=\"400\" cy=\"103\" r=\"3.5\""));
    assert!(svg.contains(">N</text>"));
    assert!(svg.contains(">1</text>"));
    assert!(svg.contains("fill=\"url(#canvas-grid)\""));
    assert!(svg.contains("height=\"178\" rx=\"20\" fill=\"#4ab074\""));
    assert!(svg.contains("stroke=\"#4ab074\" stroke-width=\"2\""));
    assert!(svg.contains("stroke=\"#589aed\" stroke-width=\"2\"") && svg.contains(LINK));
    assert!(svg.contains("stroke=\"#e56731\" stroke-width=\"2\"") && svg.contains(KEY));
    assert!(svg.contains("font-family=\"Geist Mono, monospace\""));
    assert!(svg.contains(">NN</text>") && svg.contains(">UQ</text>"));
    assert!(!svg.contains(">PK</text>"));

    let selected = to_svg_with_selection(
        &schema,
        &positions,
        &none,
        &Theme::light(),
        &Selection {
            tables: &["a".into()],
            ..Selection::default()
        },
    );
    assert!(selected.contains("fill=\"#fbfbfa\""));
    assert!(selected.contains("stroke=\"#e56731\" stroke-width=\"1.8\""));
    assert!(selected.contains("stroke-opacity=\"0.18\" stroke-width=\"6\""));
    // o export honra o estilo do sidecar
    let bent = crate::EdgeStyles::from([(
        "a.id->b.id".into(),
        crate::EdgeStyle {
            straight: false,
            dx: 10.0,
            dy: -20.0,
        },
    )]);
    let svg = to_svg(&schema, &positions, &bent, &Theme::dark());
    assert!(
        svg.contains("M 260.00 63.00 C 340.00 43.00 340.00 83.00 400.00 103.00"),
        "{svg}"
    );
    let bent = crate::EdgeStyles::from([(
        "a.id->b.id".into(),
        crate::EdgeStyle {
            dx: 900.0,
            dy: -400.0,
            ..Default::default()
        },
    )]);
    let svg = to_svg(&schema, &positions, &bent, &Theme::dark());
    assert!(svg.contains("viewBox=\"-72 -385 1350 579\""), "{svg}");
}
