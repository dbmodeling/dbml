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

/// Esquema de três tabelas, um grupo com duas, um enum e duas relações.
fn amostra() -> (Schema, HashMap<String, (f32, f32)>) {
    let table = |name: &str, cols: &[&str]| schema::Table {
        name: name.into(),
        columns: cols
            .iter()
            .map(|c| schema::Column {
                name: (*c).into(),
                ty: "int".into(),
                pk: *c == "id",
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let endpoint = |table: &str, column: &str| schema::Endpoint {
        schema: None,
        table: table.into(),
        column: column.into(),
        columns: vec![],
    };
    let relation = |from: (&str, &str), to: (&str, &str)| schema::Ref {
        from: endpoint(from.0, from.1),
        to: endpoint(to.0, to.1),
        kind: schema::RefKind::ManyToOne,
        ..Default::default()
    };
    let schema = Schema {
        tables: vec![
            table("a", &["id", "b_id"]),
            table("b", &["id"]),
            table("c", &["id", "a_id", "b_id"]),
        ],
        enums: vec![schema::EnumDef {
            name: "status".into(),
            values: vec![schema::EnumValue {
                name: "ativo".into(),
                ..Default::default()
            }],
            ..Default::default()
        }],
        groups: vec![schema::Group {
            name: "nucleo".into(),
            tables: vec!["a".into(), "b".into()],
            color: Some("#4ab074".into()),
            ..Default::default()
        }],
        refs: vec![
            relation(("a", "b_id"), ("b", "id")),
            relation(("c", "a_id"), ("a", "id")),
            relation(("c", "b_id"), ("b", "id")),
        ],
        ..Default::default()
    };
    let positions = HashMap::from([
        ("a".into(), (0.0, 0.0)),
        ("b".into(), (0.0, 200.0)),
        ("c".into(), (600.0, 80.0)),
        ("enum:status".into(), (600.0, 400.0)),
    ]);
    (schema, positions)
}

#[test]
fn sem_recolhidos_o_svg_e_identico_ao_golden() {
    let golden = include_str!("testdata/sem_recolhidos.svg").replace("\r\n", "\n");
    let (schema, positions) = amostra();
    let none = crate::EdgeStyles::new();
    let svg = to_svg(&schema, &positions, &none, &Theme::dark());
    assert_eq!(svg, golden);
    let vazio = HashSet::new();
    let svg = to_svg_with_collapsed(
        &schema,
        &positions,
        &none,
        &Theme::dark(),
        &Selection::default(),
        &vazio,
    );
    assert_eq!(svg, golden);
}

fn recolhido(schema: &Schema, positions: &HashMap<String, (f32, f32)>) -> String {
    let collapsed = HashSet::from(["nucleo".to_owned()]);
    to_svg_with_collapsed(
        schema,
        positions,
        &crate::EdgeStyles::new(),
        &Theme::dark(),
        &Selection::default(),
        &collapsed,
    )
}

#[test]
fn grupo_recolhido_vira_bloco_sem_moldura_nem_tabelas() {
    let (schema, positions) = amostra();
    let svg = recolhido(&schema, &positions);
    assert!(svg.contains(">2 tabelas</text>"), "{svg}");
    assert!(svg.contains(">nucleo</text>"));
    assert!(svg.contains("fill=\"#4ab074\" fill-opacity=\"0.1\""));
    // as tabelas do grupo somem; a de fora continua
    assert!(!svg.contains(">a</text>") && !svg.contains(">b</text>"));
    assert!(svg.contains(">c</text>"));
    // a moldura (rx 20) cede lugar ao bloco
    assert!(!svg.contains("rx=\"20\""));
    // a relação interna (a -> b) some; as duas de c para o grupo viram uma ligação com contador
    assert!(!svg.contains(">N</text>") && !svg.contains(">1</text>"));
    assert!(svg.contains(">2</text>"), "contador da ligação agrupada");
    assert_eq!(svg.matches("<path d=\"M ").count(), 1);
}

#[test]
fn ligacao_agrupada_de_uma_relacao_mostra_cardinalidade_sem_contador() {
    let (mut schema, positions) = amostra();
    schema.refs.pop();
    let svg = recolhido(&schema, &positions);
    assert_eq!(svg.matches("<path d=\"M ").count(), 1);
    assert!(
        svg.contains(">N</text>") && svg.contains(">1</text>"),
        "uma única relação no bloco deve mostrar cardinalidade normal: {svg}"
    );
    assert!(
        !svg.contains("height=\"16\""),
        "não deve desenhar pílula de contador para uma relação: {svg}"
    );
    assert!(!svg.contains(">2</text>"));
}

#[test]
fn singular_e_grupo_inexistente_no_recolhimento() {
    let (mut schema, positions) = amostra();
    schema.groups[0].tables = vec!["a".into()];
    assert!(recolhido(&schema, &positions).contains(">1 tabela</text>"));
    let desconhecido = HashSet::from(["nao_existe".to_owned()]);
    let svg = to_svg_with_collapsed(
        &schema,
        &positions,
        &crate::EdgeStyles::new(),
        &Theme::dark(),
        &Selection::default(),
        &desconhecido,
    );
    assert_eq!(
        svg,
        to_svg(
            &schema,
            &positions,
            &crate::EdgeStyles::new(),
            &Theme::dark()
        )
    );
}

#[test]
fn bloco_entra_nos_limites_do_documento() {
    let (schema, mut positions) = amostra();
    positions.insert("a".into(), (-900.0, 0.0));
    positions.insert("b".into(), (-900.0, 200.0));
    let svg = recolhido(&schema, &positions);
    // o bloco ocupa o canto superior esquerdo das tabelas escondidas
    assert!(svg.contains("viewBox=\"-948 "), "{svg}");
}
