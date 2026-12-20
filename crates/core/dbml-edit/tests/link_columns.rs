//! Relação por arraste de coluna (#307): `Ref: origem.coluna > destino.coluna_solta`.

use dbml_edit::{LinkError, link_columns};

const S: &str = "// loja\nTable pedidos {\n  id int [pk]\n  cliente_ref int\n}\n\nTable clientes {\n  cliente_id int [pk]\n  nome text\n}\n\nTable itens {\n  pedido_id int\n  produto_id int\n\n  indexes {\n    (pedido_id, produto_id) [pk]\n  }\n}\n\nTable notas {\n  texto text\n}\n";

#[test]
fn soltar_na_coluna_de_destino_sem_id_cria_a_ref_para_ela() {
    let out = link_columns(
        S,
        ("pedidos", "cliente_ref"),
        ("clientes", Some("cliente_id")),
    )
    .unwrap();
    assert!(
        out.ends_with("}\n\nRef: pedidos.cliente_ref > clientes.cliente_id\n"),
        "{out}"
    );
    assert!(
        out.starts_with(S.trim_end()),
        "o resto do texto fica intacto"
    );
    assert!(!out.contains("clientes.id"), "nunca inventa a coluna id");
}

#[test]
fn soltar_numa_coluna_que_nao_e_pk_usa_essa_coluna() {
    let out = link_columns(S, ("pedidos", "cliente_ref"), ("clientes", Some("nome"))).unwrap();
    assert!(
        out.contains("Ref: pedidos.cliente_ref > clientes.nome\n"),
        "{out}"
    );
}

#[test]
fn cabecalho_com_pk_unica_usa_a_pk() {
    let out = link_columns(S, ("pedidos", "cliente_ref"), ("clientes", None)).unwrap();
    assert!(
        out.contains("Ref: pedidos.cliente_ref > clientes.cliente_id\n"),
        "{out}"
    );
}

#[test]
fn cabecalho_sem_pk_ou_com_pk_composta_e_recusado() {
    assert_eq!(
        link_columns(S, ("pedidos", "cliente_ref"), ("notas", None)),
        Err(LinkError::NoSinglePrimaryKey("notas".into()))
    );
    assert_eq!(
        link_columns(S, ("pedidos", "cliente_ref"), ("itens", None)),
        Err(LinkError::NoSinglePrimaryKey("itens".into()))
    );
}

#[test]
fn autorrelacao_e_recusada() {
    assert_eq!(
        link_columns(S, ("pedidos", "cliente_ref"), ("pedidos", Some("id"))),
        Err(LinkError::SameTable)
    );
}

#[test]
fn tabela_ou_coluna_inexistente_e_recusada() {
    assert_eq!(
        link_columns(S, ("pedidos", "cliente_ref"), ("x", None)),
        Err(LinkError::TableNotFound("x".into()))
    );
    assert_eq!(
        link_columns(S, ("pedidos", "nada"), ("clientes", None)),
        Err(LinkError::ColumnNotFound {
            table: "pedidos".into(),
            column: "nada".into()
        })
    );
    assert_eq!(
        link_columns(S, ("pedidos", "cliente_ref"), ("clientes", Some("nada"))),
        Err(LinkError::ColumnNotFound {
            table: "clientes".into(),
            column: "nada".into()
        })
    );
}

#[test]
fn ref_identica_nao_duplica() {
    let once = link_columns(
        S,
        ("pedidos", "cliente_ref"),
        ("clientes", Some("cliente_id")),
    )
    .unwrap();
    let twice = link_columns(
        &once,
        ("pedidos", "cliente_ref"),
        ("clientes", Some("cliente_id")),
    )
    .unwrap();
    assert_eq!(twice, once);
    let inline =
        "Table a {\n  id int [pk]\n  b_id int [ref: > b.id]\n}\nTable b {\n  id int [pk]\n}\n";
    assert_eq!(
        link_columns(inline, ("a", "b_id"), ("b", None)).unwrap(),
        inline
    );
}

#[test]
fn preserva_crlf() {
    let crlf = S.replace('\n', "\r\n");
    let out = link_columns(&crlf, ("pedidos", "cliente_ref"), ("clientes", None)).unwrap();
    assert!(out.ends_with("Ref: pedidos.cliente_ref > clientes.cliente_id\r\n"));
    assert!(!out.replace("\r\n", "").contains('\n'));
}
