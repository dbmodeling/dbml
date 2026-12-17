use super::*;

const S: &str = "// loja\nTable users {\n  id int [pk]\n  email text\n}\n\nTable posts {\n  id int [pk]\n  user_id int [ref: > users.id]\n}\n\nRef: posts.user_id > users.id\n\nTableGroup g {\n  users\n  posts\n}\n";

#[test]
fn table_lifecycle() {
    let n = unique_table_name(S, "users");
    assert_eq!(n, "users_2");
    let added = add_table(S, "tags");
    assert!(
        added.ends_with("\n\nTable tags {\n  id int [pk]\n}\n"),
        "{added}"
    );
    let renamed = rename_table(S, "users", "people");
    assert!(renamed.contains("Table people {"));
    assert!(renamed.contains("[ref: > people.id]"));
    assert!(renamed.contains("Ref: posts.user_id > people.id"));
    assert!(renamed.contains("  people\n  posts"));
    assert!(renamed.starts_with("// loja\n"));
    let deleted = delete_table(S, "users");
    assert!(!deleted.contains("Table users"), "{deleted}");
    assert!(!deleted.contains("Ref: posts.user_id"), "{deleted}");
    assert!(deleted.contains("TableGroup g {\n  posts\n}"), "{deleted}");
}

#[test]
fn column_edits() {
    let r = rename_column(S, "users", "id", "uid").unwrap();
    assert!(
        r.contains("  uid int [pk]") && r.contains("> users.uid]") && r.contains("> users.uid\n"),
        "{r}"
    );
    assert!(
        r.contains("Table posts {\n  id int [pk]"),
        "não mexe em posts.id: {r}"
    );
    let t = set_column_type(S, "users", "email", "varchar(255)").unwrap();
    assert!(t.contains("  email varchar(255)\n"), "{t}");
    let d = delete_column(S, "users", "email").unwrap();
    assert!(d.contains("Table users {\n  id int [pk]\n}"), "{d}");
    assert_eq!(unique_column_name(S, "users", "email"), "email_2");
    let a = add_column(S, "users", "name", "text").unwrap();
    assert!(a.contains("  email text\n  name text\n"), "{a}");
}

#[test]
fn flags() {
    let on = set_column_flag(S, "users", "email", "unique", true).unwrap();
    assert!(on.contains("  email text [unique]\n"), "{on}");
    let both = set_column_flag(&on, "users", "email", "not null", true).unwrap();
    assert!(both.contains("[not null, unique]"), "{both}");
    let off = set_column_flag(&both, "users", "email", "unique", false).unwrap();
    assert!(off.contains("[not null]"), "{off}");
    let none = set_column_flag(&off, "users", "email", "not null", false).unwrap();
    assert!(none.contains("  email text\n"), "{none}");
    let pk_off = set_column_flag(S, "users", "id", "pk", false).unwrap();
    assert!(pk_off.contains("Table users {\n  id int\n"), "{pk_off}");
}

#[test]
fn refs() {
    let r = add_ref(S, ("posts", "id"), ("users", "id"));
    assert!(r.ends_with("}\n\nRef: posts.id > users.id\n"), "{r}");
    let only = add_ref("Table a {\n}\nRef: a.x > b.y\n", ("a", "z"), ("b", "w"));
    assert!(only.ends_with("Ref: a.x > b.y\nRef: a.z > b.w\n"), "{only}");
}

#[test]
fn link_tables_creates_fk_and_delete_ref_removes_column() {
    let src =
        "Table tabela {\n  id int [pk]\n  coluna int\n}\n\nTable tabela_2 {\n  id int [pk]\n}\n";
    let linked = link_tables(src, "tabela", "tabela_2");
    assert!(
        linked.contains("Table tabela_2 {\n  id int [pk]\n  id_tabela int\n}"),
        "Deve criar id_tabela em tabela_2: {linked}"
    );
    assert!(
        linked.contains("Ref: tabela_2.id_tabela > tabela.id\n"),
        "Deve criar Ref apontando id_tabela para tabela.id: {linked}"
    );

    // Idempotência: linkar de novo não duplica
    let again = link_tables(&linked, "tabela", "tabela_2");
    assert_eq!(again, linked);

    // Permite marcar id_tabela também como PK (relacionamento 1:1 / herança)
    let with_pk_fk = set_column_flag(&linked, "tabela_2", "id_tabela", "pk", true).unwrap();
    assert!(with_pk_fk.contains("id_tabela int [pk]"), "{with_pk_fk}");

    // Excluir a linha (Ref) apaga também a coluna id_tabela
    let after_del = delete_ref(&linked, ("tabela_2", "id_tabela"), ("tabela", "id"));
    assert!(
        !after_del.contains("id_tabela"),
        "Coluna id_tabela deve ser removida ao excluir a linha: {after_del}"
    );
    assert!(
        !after_del.contains("Ref:"),
        "Ref deve ser removida: {after_del}"
    );
}

#[test]
fn rename_and_delete_parent_table_cascades_to_fk_column() {
    let src = "Table tabela {\n  id int [pk]\n}\n\nTable tabela_2 {\n  id int [pk]\n}\n";
    let linked = link_tables(src, "tabela", "tabela_2");
    let renamed = rename_table(&linked, "tabela", "clientes");
    assert!(
        renamed.contains("id_clientes int"),
        "Deve renomear id_tabela para id_clientes: {renamed}"
    );
    assert!(
        renamed.contains("Ref: tabela_2.id_clientes > clientes.id"),
        "Deve atualizar a Ref: {renamed}"
    );

    let deleted = delete_table(&renamed, "clientes");
    assert!(
        !deleted.contains("id_clientes"),
        "Excluir tabela pai deve remover coluna FK na tabela filha: {deleted}"
    );
}

#[test]
fn update_ref_changes_top_level_cardinality_and_keeps_comment() {
    let src = "Table users {\n  id int [pk]\n}\nTable posts {\n  id int [pk]\n  user_id int\n}\nRef: posts.user_id > users.id // keep comment\n";
    let updated = update_ref(
        src,
        ("posts", "user_id"),
        ("users", "id"),
        RefUpdate {
            kind: RefKind::OneToOne,
            on_delete: None,
            on_update: None,
        },
    );
    assert!(updated.contains("Ref: posts.user_id - users.id // keep comment"));
}

#[test]
fn update_ref_sets_and_clears_actions_on_top_level_ref() {
    let src = "Table users {\n  id int [pk]\n}\nTable posts {\n  id int [pk]\n  user_id int\n}\nRef: posts.user_id > users.id\n";
    let with_actions = update_ref(
        src,
        ("posts", "user_id"),
        ("users", "id"),
        RefUpdate {
            kind: RefKind::ManyToOne,
            on_delete: Some(RefAction::Cascade),
            on_update: Some(RefAction::NoAction),
        },
    );
    assert!(
        with_actions.contains("Ref: posts.user_id > users.id [delete: cascade, update: no action]")
    );

    let cleared = update_ref(
        &with_actions,
        ("posts", "user_id"),
        ("users", "id"),
        RefUpdate {
            kind: RefKind::ManyToOne,
            on_delete: None,
            on_update: None,
        },
    );
    assert!(cleared.ends_with("Ref: posts.user_id > users.id\n"));
}

#[test]
fn update_ref_updates_inline_ref_and_preserves_other_settings() {
    let src = "Table users {\n  id int [pk]\n}\nTable posts {\n  id int [pk]\n  user_id int [not null, ref: > users.id]\n}\n";
    let updated = update_ref(
        src,
        ("posts", "user_id"),
        ("users", "id"),
        RefUpdate {
            kind: RefKind::OneToMany,
            on_delete: Some(RefAction::SetNull),
            on_update: None,
        },
    );
    assert!(updated.contains("user_id int [not null, ref: < users.id, delete: set null]"));
}

#[test]
fn qualified_schema_table_operations_preserve_namespaces() {
    let src = "\
Table auth.users {
  id int [pk]
}

Table billing.users {
  id int [pk]
}

Table billing.invoices {
  id int [pk]
}
";
    let linked = link_tables(src, "auth.users", "billing.invoices");
    assert!(linked.contains("id_users int"), "{linked}");
    assert!(
        linked.contains("Ref: billing.invoices.id_users > auth.users.id"),
        "{linked}"
    );

    let renamed_col = rename_column(&linked, "auth.users", "id", "user_pk").expect("rename_column");
    assert!(renamed_col.contains("user_pk int [pk]"), "{renamed_col}");
    assert!(
        renamed_col.contains("Ref: billing.invoices.id_users > auth.users.user_pk"),
        "{renamed_col}"
    );

    let grouped = crate::group_tables(&renamed_col, &["auth.users", "billing.users"], "ident");
    assert!(
        grouped.contains("TableGroup ident {\n  auth.users\n  billing.users\n}\n"),
        "{grouped}"
    );

    let colored =
        crate::set_table_color(&grouped, "auth.users", Some("#3b82f6")).expect("set_table_color");
    assert!(
        colored.contains("Table auth.users [headercolor: #3b82f6] {"),
        "{colored}"
    );

    let renamed_tbl = rename_table(&colored, "auth.users", "auth.accounts");
    assert!(
        renamed_tbl.contains("Table auth.accounts [headercolor: #3b82f6] {"),
        "{renamed_tbl}"
    );
    assert!(
        renamed_tbl.contains("Table billing.users {"),
        "other schema table must remain untouched: {renamed_tbl}"
    );
    assert!(
        renamed_tbl.contains("id_accounts int"),
        "FK column should update to id_accounts: {renamed_tbl}"
    );
    assert!(
        renamed_tbl.contains("Ref: billing.invoices.id_accounts > auth.accounts.user_pk"),
        "{renamed_tbl}"
    );
    assert!(
        renamed_tbl.contains("TableGroup ident {\n  auth.accounts\n  billing.users\n}\n"),
        "{renamed_tbl}"
    );

    let ungrouped = crate::ungroup_table(&renamed_tbl, "auth.accounts");
    assert!(
        ungrouped.contains("TableGroup ident {\n  billing.users\n}\n"),
        "{ungrouped}"
    );

    let deleted_tbl = delete_table(&ungrouped, "auth.accounts");
    assert!(!deleted_tbl.contains("auth.accounts"), "{deleted_tbl}");
    assert!(
        !deleted_tbl.contains("id_accounts"),
        "FK column should be removed when parent table is deleted: {deleted_tbl}"
    );
    assert!(
        deleted_tbl.contains("Table billing.users {"),
        "{deleted_tbl}"
    );
}

#[test]
fn turning_fk_flag_on_creates_real_ref_instead_of_invalid_fk_setting() {
    let src = "Table users {\n  id integer [pk]\n}\n\nTable orders {\n  id integer [pk]\n  user_id integer\n}\n";
    let next = set_column_flag(src, "orders", "user_id", "fk", true).expect("should create Ref");
    assert!(!next.contains("[fk]"), "must never emit [fk]: {next}");
    assert!(
        next.contains("Ref: orders.user_id > users.id"),
        "should infer users.id Ref: {next}"
    );

    // Without any other table, turning FK on is a no-op (never writes [fk]).
    let solo = "Table orders {\n  id integer [pk]\n  user_id integer\n}\n";
    assert!(set_column_flag(solo, "orders", "user_id", "fk", true).is_none());

    // Turning FK off on a legacy `[fk]` column still strips `[fk]`.
    let legacy = "Table orders {\n  id integer [pk]\n  user_id integer [fk]\n}\n";
    let cleaned = set_column_flag(legacy, "orders", "user_id", "fk", false).unwrap();
    assert!(!cleaned.contains("[fk]"), "{cleaned}");
}

const SHOP: &str = "Table products {\n  id integer [pk]\n}\n\nTable users {\n  id integer [pk]\n}\n\nTable orders {\n  id integer [pk]\n  buyer_id integer\n  user_id integer\n}\n";

#[test]
fn fk_flag_never_guesses_first_table_when_name_has_no_target() {
    // #239: `buyer_id` não indica destino; não pode cair em `products` (a primeira tabela).
    assert!(set_column_flag(SHOP, "orders", "buyer_id", "fk", true).is_none());
    assert_eq!(
        fk_target(SHOP, "orders", "buyer_id"),
        FkTarget::Ambiguous(vec!["products".to_string(), "users".to_string()])
    );
}

#[test]
fn fk_flag_still_infers_target_from_column_name() {
    let next = set_column_flag(SHOP, "orders", "user_id", "fk", true).expect("Ref");
    assert!(next.contains("Ref: orders.user_id > users.id"), "{next}");
    assert_eq!(
        fk_target(SHOP, "orders", "user_id"),
        FkTarget::Inferred {
            table: "users".to_string(),
            column: "id".to_string()
        }
    );
}

#[test]
fn fk_target_is_unavailable_for_own_pk_or_lonely_table() {
    assert_eq!(fk_target(SHOP, "orders", "id"), FkTarget::Unavailable);
    let solo = "Table orders {\n  id integer [pk]\n  buyer_id integer\n}\n";
    assert_eq!(fk_target(solo, "orders", "buyer_id"), FkTarget::Unavailable);
}

#[test]
fn explicit_fk_target_creates_ref_to_chosen_table_pk() {
    let next = add_fk_ref(SHOP, "orders", "buyer_id", "users").expect("Ref");
    assert!(next.contains("Ref: orders.buyer_id > users.id"), "{next}");
    assert!(!next.contains("products.id"), "{next}");
    assert!(add_fk_ref(SHOP, "orders", "buyer_id", "missing").is_none());
    assert!(add_fk_ref(SHOP, "orders", "buyer_id", "orders").is_none());
}

#[test]
fn update_and_delete_ref_support_optional_question_mark_operators() {
    let src = "Table users { id int [pk] }\nTable orders {\n  id int [pk]\n  user_id int [ref: >? users.id]\n  coupon_id int\n}\nTable coupons { id int [pk] }\nRef: orders.coupon_id ?> coupons.id\n";
    let updated = update_ref(
        src,
        ("orders", "coupon_id"),
        ("coupons", "id"),
        RefUpdate {
            kind: RefKind::OneToOne,
            on_delete: None,
            on_update: None,
        },
    );
    assert!(
        updated.contains("Ref: orders.coupon_id - coupons.id"),
        "{updated}"
    );
    let deleted = delete_ref(src, ("orders", "coupon_id"), ("coupons", "id"));
    assert!(!deleted.contains("Ref: orders.coupon_id"), "{deleted}");
}
