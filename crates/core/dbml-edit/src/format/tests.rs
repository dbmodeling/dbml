use super::*;
use dbml_analysis::{Severity, lint};

const SAMPLE: &str = include_str!("../../../../app/assets/sample.dbml");
const CORPUS: [(&str, &str); 4] = [
    (
        "custom_properties",
        include_str!("../../../dbml-syntax/tests/corpus/2026/custom_properties.dbml"),
    ),
    (
        "dep",
        include_str!("../../../dbml-syntax/tests/corpus/2026/dep.dbml"),
    ),
    (
        "records",
        include_str!("../../../dbml-syntax/tests/corpus/2026/records.dbml"),
    ),
    (
        "table_partial",
        include_str!("../../../dbml-syntax/tests/corpus/2026/table_partial.dbml"),
    ),
];

/// Mensagens de erro do linter, sem posição (a formatação muda os offsets).
fn errors(text: &str) -> Vec<String> {
    let mut out: Vec<String> = lint(text)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.message)
        .collect();
    out.sort();
    out
}

/// Formata e confere as propriedades que valem para qualquer entrada.
fn fmt(src: &str) -> String {
    let once = format(src);
    assert_eq!(format(&once), once, "formatar duas vezes muda o texto");
    assert_eq!(errors(&once), errors(src), "a formatação criou erros novos");
    once
}

#[test]
fn issue_example() {
    let src = "Table   users{\nid   int  [pk]\n   email varchar(255)   [not null,unique]\n  created_at   timestamp\n}\nRef:orders.user_id>users.id\n";
    assert_eq!(
        fmt(src),
        "Table users {\n  id         int          [pk]\n  email      varchar(255) [not null, unique]\n  created_at timestamp\n}\n\nRef: orders.user_id > users.id\n"
    );
}

#[test]
fn keeps_line_and_block_comments() {
    let src = "// topo\n/* bloco\n   de várias linhas */\nTable users {   // cabeçalho\nid int [pk]// chave\n      /* no meio */\nname   varchar [not null,note:'a , b:c']\n}\n} // nunca\n";
    // `}` sobrando é erro de sintaxe: nada muda
    assert_eq!(fmt(src), src);
    let src = src.replace("} // nunca\n", "");
    insta::assert_snapshot!(fmt(&src), @r"
    // topo
    /* bloco
       de várias linhas */
    Table users { // cabeçalho
      id   int     [pk] // chave
      /* no meio */
      name varchar [not null, note: 'a , b:c']
    }
    ");
}

#[test]
fn reindents_collapses_blank_lines_and_keeps_strings() {
    let src = "// topo\nTable users {\nid int [pk]   \n      // comentário\n  note text [note: '{ não conta }']\n\n\n}\n\n\n\nRef: a.b > c.d\n";
    insta::assert_snapshot!(fmt(src), @r"
    // topo
    Table users {
      id   int  [pk]
      // comentário
      note text [note: '{ não conta }']
    }

    Ref: a.b > c.d
    ");
}

#[test]
fn ref_operators_get_spaces() {
    let src = "Table a {\n  id int\n}\nTable b {\n  id int\n}\nRef:a.id<b.id\nRef x:a.id-b.id\nRef:a.id<>b.id [delete:cascade]\nRef {\n  a.id>b.id\n}\n";
    insta::assert_snapshot!(fmt(src), @r"
    Table a {
      id int
    }

    Table b {
      id int
    }

    Ref: a.id < b.id
    Ref x: a.id - b.id
    Ref: a.id <> b.id [delete: cascade]

    Ref {
      a.id > b.id
    }
    ");
}

#[test]
fn inline_refs_headers_and_arrays() {
    let src = "Table a as A [headercolor:#fff,note:'x']{\n  id int [pk,ref:>b.id]\n  tags text[] [ref:<>c.id]\n  price decimal(10,2) [default:`now( )`]\n}\n";
    insta::assert_snapshot!(fmt(src), @r"
    Table a as A [headercolor: #fff, note: 'x'] {
      id    int           [pk, ref: > b.id]
      tags  text[]        [ref: <> c.id]
      price decimal(10,2) [default: `now( )`]
    }
    ");
}

#[test]
fn other_blocks() {
    let src = "Project   loja{\ndatabase_type:'PostgreSQL'\nNote:'''\n  várias\n    linhas\n'''\n}\nEnum   status{\npending  [note:'a']\npaid\n}\nTableGroup g[color:#fff]{\nusers\n}\nTable users {\nid int\nindexes{\n(id,name)[unique]\n}\n}\n";
    insta::assert_snapshot!(fmt(src), @r"
    Project loja {
      database_type: 'PostgreSQL'
      Note: '''
      várias
        linhas
    '''
    }

    Enum status {
      pending [note: 'a']
      paid
    }

    TableGroup g [color: #fff] {
      users
    }

    Table users {
      id int
      indexes {
        (id, name) [unique]
      }
    }
    ");
}

#[test]
fn syntax_error_returns_input_unchanged() {
    for src in [
        "Table   users{\n  id   int\n",
        "Table users { id int [pk }\n",
        "Table users {\n  id int [note: 'aberta]\n}\n",
        "Table users {\n  /* sem fim\n}\n",
        "solto  aqui\nTable t {\n}\n",
        "Table   sem_chave\n",
    ] {
        assert_eq!(format(src), src, "{src:?}");
    }
}

#[test]
fn keeps_leading_bom_and_adds_final_newline() {
    assert_eq!(fmt("\u{feff}Table t {\n}"), "\u{feff}Table t {\n}\n");
    assert_eq!(fmt(""), "");
}

#[test]
fn sample_is_stable() {
    // o exemplo do projeto já segue o estilo, exceto pelo alinhamento das colunas
    insta::assert_snapshot!(fmt(SAMPLE));
}

#[test]
fn corpus_is_idempotent_and_lint_clean() {
    for (name, src) in CORPUS {
        insta::assert_snapshot!(name, fmt(src));
    }
}

#[test]
fn swap_lines_up_and_down() {
    let t = "a\nb\nc";
    let (r, s) = swap_lines(t, 1, true).unwrap();
    assert_eq!(format!("{}{}{}", &t[..r.start], s, &t[r.end..]), "b\na\nc");
    let (r, s) = swap_lines(t, 1, false).unwrap();
    assert_eq!(format!("{}{}{}", &t[..r.start], s, &t[r.end..]), "a\nc\nb");
    assert!(swap_lines(t, 0, true).is_none());
    assert!(swap_lines(t, 2, false).is_none());
}

#[test]
fn idempotent_on_nested_blocks() {
    let once = fmt("Table t {\n    indexes {\n  id\n }\n}\n");
    assert_eq!(once, "Table t {\n  indexes {\n    id\n  }\n}\n");
}

#[test]
fn single_line_blocks_and_trailing_comments() {
    let src = "Table a {}\nTable   b {  id  int  [pk]  }   // fim\nRef:b.id>a.id // rel\n";
    insta::assert_snapshot!(fmt(src), @r"
    Table a {}

    Table b { id int [pk] } // fim

    Ref: b.id > a.id // rel
    ");
}

#[test]
fn optional_ref_operators_stay_intact() {
    let src = "\
Table a {
  id int [pk]
  b_id int [ref:>?b.id]
  c_id int [ref:?>c.id]
  d_id int [ref:<?d.id]
  e_id int [ref:?<e.id]
  f_id int [ref:-?f.id]
  g_id int [ref:?-g.id]
  h_id int [ref:<>?h.id]
}
Table b {
  id int [pk]
}
Table c {
  id int [pk]
}
Table d {
  id int [pk]
}
Table e {
  id int [pk]
}
Table f {
  id int [pk]
}
Table g {
  id int [pk]
}
Table h {
  id int [pk]
}
Ref:a.b_id?>b.id
Ref:a.c_id>?c.id
Ref:a.d_id<?d.id
Ref:a.e_id?<e.id
Ref:a.f_id-?f.id
Ref:a.g_id?-g.id
Ref:a.h_id<>?h.id
Ref {
  a.b_id ?> b.id
  a.c_id ?<>? c.id
}
";
    let expected = "\
Table a {
  id   int [pk]
  b_id int [ref: >? b.id]
  c_id int [ref: ?> c.id]
  d_id int [ref: <? d.id]
  e_id int [ref: ?< e.id]
  f_id int [ref: -? f.id]
  g_id int [ref: ?- g.id]
  h_id int [ref: <>? h.id]
}

Table b {
  id int [pk]
}

Table c {
  id int [pk]
}

Table d {
  id int [pk]
}

Table e {
  id int [pk]
}

Table f {
  id int [pk]
}

Table g {
  id int [pk]
}

Table h {
  id int [pk]
}

Ref: a.b_id ?> b.id
Ref: a.c_id >? c.id
Ref: a.d_id <? d.id
Ref: a.e_id ?< e.id
Ref: a.f_id -? f.id
Ref: a.g_id ?- g.id
Ref: a.h_id <>? h.id

Ref {
  a.b_id ?> b.id
  a.c_id ?<>? c.id
}
";
    assert_eq!(fmt(src), expected);
}

proptest::proptest! {
    #[test]
    fn idempotent_on_dbmlish_text(
        s in "(Table|Ref|Enum|Note|indexes|ref|pk|a|b\\.c|int|'x'|`y`|//z|/\\*w\\*/|[{}\\[\\]():,<>~ -]|\n){0,60}"
    ) {
        let once = format(&s);
        proptest::prop_assert_eq!(format(&once), once);
    }
}
