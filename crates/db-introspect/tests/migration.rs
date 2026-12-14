#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Migrações aplicadas a bancos reais: up leva a head, down volta a base, e o drift confirma.
//!
//! O SQLite roda sempre. Os outros precisam de um servidor e ficam ignorados:
//! `DBI_POSTGRES_URL=... DBI_MYSQL_URL=... DBI_MSSQL_URL=... cargo test -p db-introspect --test migration -- --ignored`

use db_introspect::{Dialect, Drift, Options, detect_dialect, read_catalog_with};
use dbml_analysis::migration::{MigrationScript, RenameHint, WarningCode, migrate};
use dbml_analysis::{SqlDialect, analyze, export_sql_ddl};
use sqlx::{Connection, MySqlConnection, PgConnection};
use tiberius::{AuthMethod, Client, Config};
use tokio::net::TcpStream;
use tokio_util::compat::TokioAsyncWriteCompatExt;

/// Schema e banco só destes testes, recriados a cada caso.
const SANDBOX: &str = "dbml_migracao";

struct Case {
    name: &'static str,
    base: &'static str,
    head: &'static str,
    renames: &'static [&'static str],
    /// Linhas inseridas no estado base: a migração precisa funcionar com dados.
    seed: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case {
        name: "geral",
        base: "Enum status {\n new\n paid\n}\nTable customers {\n id int [pk, increment]\n name varchar(80) [not null]\n legacy_id int\n}\nTable orders {\n id int [pk]\n customer_id int [ref: > customers.id]\n status status [not null, default: 'new']\n total int [default: 0]\n note varchar(200)\n indexes {\n note\n }\n}\nTable audit {\n id int [pk]\n order_id int [ref: > orders.id]\n}\n",
        head: "Enum status {\n new\n paid\n refunded\n}\nTable customers {\n id int [pk, increment]\n name varchar(120) [not null]\n email varchar(255) [unique]\n}\nTable orders {\n id int [pk]\n customer_id int [not null]\n status status [not null, default: 'new']\n total decimal(10,2) [not null, default: 0, check: `total >= 0`]\n note varchar(200)\n indexes {\n (customer_id, status)\n }\n}\nTable items {\n order_id int\n line int\n indexes {\n (order_id, line) [pk]\n }\n}\nRef: orders.customer_id > customers.id [delete: cascade]\nRef: items.order_id > orders.id\n",
        renames: &[],
        seed: &[
            "INSERT INTO customers (name, legacy_id) VALUES ('Ana', 7)",
            "INSERT INTO orders (id, customer_id, status, total, note) VALUES (1, 1, 'paid', 10, 'x')",
            "INSERT INTO audit (id, order_id) VALUES (1, 1)",
        ],
    },
    Case {
        name: "chaves e tipos",
        base: "Table parents {\n id int [pk]\n code varchar(20) [unique, not null]\n}\nTable children {\n id int [pk]\n parent_id int [not null]\n parent_code varchar(20)\n active boolean [not null, default: true]\n}\nRef: children.parent_id > parents.id\nRef: children.parent_code > parents.code\n",
        head: "Table parents {\n id bigint [pk]\n code varchar(20) [not null]\n}\nTable children {\n id int\n parent_id bigint [not null]\n parent_code varchar(40) [default: 'n/a']\n active boolean [not null, default: false]\n indexes {\n (id, parent_id) [pk]\n (parent_code, active) [unique, name: 'uq_codigo_ativo']\n }\n}\nRef: parents.id < children.parent_id [delete: cascade, update: cascade]\n",
        renames: &[],
        seed: &[
            "INSERT INTO parents (id, code) VALUES (1, 'a')",
            "INSERT INTO children (id, parent_id, parent_code) VALUES (1, 1, 'a')",
        ],
    },
    Case {
        name: "ciclo de FKs",
        base: "Table keep {\n id int [pk]\n}\n",
        head: "Table keep {\n id int [pk]\n}\nTable a {\n id int [pk]\n b_id int [ref: > b.id]\n}\nTable b {\n id int [pk]\n a_id int [ref: > a.id]\n}\nTable tree {\n id int [pk]\n parent_id int [ref: > tree.id]\n}\n",
        renames: &[],
        seed: &["INSERT INTO keep (id) VALUES (1)"],
    },
    Case {
        name: "valor de enum removido",
        base: "Enum mood {\n happy\n sad\n}\nTable people {\n id int [pk]\n mood mood [not null, default: 'happy']\n}\n",
        head: "Enum mood {\n calm\n happy\n}\nTable people {\n id int [pk]\n mood mood [not null, default: 'calm']\n}\n",
        renames: &[],
        seed: &["INSERT INTO people (id, mood) VALUES (1, 'happy')"],
    },
    Case {
        name: "renomeações",
        base: "Table users {\n id int [pk]\n nick varchar(50) [unique]\n age int [check: `age > 0`]\n points int [check: `points > 0`]\n}\nTable posts {\n id int [pk]\n user_id int\n indexes {\n user_id\n }\n}\nRef: posts.user_id > users.id\n",
        head: "Table accounts {\n id int [pk]\n handle varchar(50) [unique]\n age int [check: `age > 0`]\n score int [check: `score > 0`]\n}\nTable posts {\n id int [pk]\n account_id int\n indexes {\n account_id\n }\n}\nRef: posts.account_id > accounts.id\n",
        renames: &[
            "users=accounts",
            "users.nick=accounts.handle",
            "users.points=accounts.score",
            "posts.user_id=posts.account_id",
        ],
        seed: &[
            "INSERT INTO users (id, nick, age, points) VALUES (1, 'ana', 30, 5)",
            "INSERT INTO posts (id, user_id) VALUES (1, 1)",
        ],
    },
    Case {
        name: "nulidade de coluna com FK",
        base: "Table p {\n id int [pk]\n email varchar(20) [unique]\n name varchar(20)\n}\nTable c {\n id int [pk]\n p_email varchar(20)\n}\nRef: c.p_email > p.email\n",
        head: "Table p {\n id int [pk]\n email varchar(20) [unique, not null]\n name varchar(20) [not null]\n}\nTable c {\n id int [pk]\n p_email varchar(20) [not null]\n}\nRef: c.p_email > p.email\n",
        renames: &[],
        seed: &[
            "INSERT INTO p (id, email, name) VALUES (1, 'a', 'b')",
            "INSERT INTO c (id, p_email) VALUES (1, 'a')",
        ],
    },
];

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name} to run this test"))
}

/// Um banco em que o teste roda SQL. Cada `run` é uma ida ao servidor.
enum Db {
    Postgres(PgConnection),
    Mysql(MySqlConnection),
    SqlServer(Box<Client<tokio_util::compat::Compat<TcpStream>>>),
    Sqlite(rusqlite::Connection),
}

impl Db {
    async fn run(&mut self, sql: &str) {
        let outcome: Result<(), String> = match self {
            Self::Postgres(c) => sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(c)
                .await
                .map(drop)
                .map_err(|e| e.to_string()),
            Self::Mysql(c) => sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(c)
                .await
                .map(drop)
                .map_err(|e| e.to_string()),
            Self::SqlServer(c) => match c.simple_query(sql).await {
                Ok(s) => s.into_results().await.map(drop).map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            },
            Self::Sqlite(c) => c.execute_batch(sql).map_err(|e| e.to_string()),
        };
        if let Err(e) = outcome {
            panic!("{e}\n--- SQL ---\n{sql}");
        }
    }

    /// Roda um script gerado. O Postgres precisa que o que fica fora da transação vá em comandos
    /// separados, como o `psql` faz; os demais recebem o texto inteiro, como o usuário o colaria.
    async fn run_script(&mut self, script: &MigrationScript, up: bool) {
        let (stmts, text) = if up {
            (&script.up, script.render_up())
        } else {
            (&script.down, script.render_down())
        };
        if matches!(self, Self::Postgres(_)) {
            let (inside, outside): (Vec<_>, Vec<_>) = stmts.iter().partition(|s| s.transactional);
            for s in outside {
                self.run(&s.sql).await;
            }
            let body: Vec<&str> = inside.iter().map(|s| s.sql.as_str()).collect();
            self.run(&format!("BEGIN;\n{}\nCOMMIT;", body.join("\n")))
                .await;
        } else {
            self.run(&text).await;
        }
    }
}

/// Cria um banco vazio e devolve a conexão com a URL para a introspecção.
async fn fresh(dialect: SqlDialect, case: usize) -> (Db, String) {
    match dialect {
        SqlDialect::Postgres => {
            let url = env("DBI_POSTGRES_URL");
            let mut c = PgConnection::connect(&url).await.unwrap();
            let reset = format!(
                "DROP SCHEMA IF EXISTS {SANDBOX} CASCADE; CREATE SCHEMA {SANDBOX}; DROP SCHEMA public CASCADE; CREATE SCHEMA public"
            );
            sqlx::raw_sql(sqlx::AssertSqlSafe(reset))
                .execute(&mut c)
                .await
                .unwrap();
            (Db::Postgres(c), url)
        }
        SqlDialect::Mysql => {
            let url = env("DBI_MYSQL_URL");
            let mut c = MySqlConnection::connect(&url).await.unwrap();
            let reset = format!(
                "DROP DATABASE IF EXISTS {SANDBOX}; CREATE DATABASE {SANDBOX}; USE {SANDBOX}"
            );
            sqlx::raw_sql(sqlx::AssertSqlSafe(reset))
                .execute(&mut c)
                .await
                .unwrap();
            let mut target = url::Url::parse(&url).unwrap();
            target.set_path(SANDBOX);
            (Db::Mysql(c), target.into())
        }
        SqlDialect::SqlServer => {
            let mut target = url::Url::parse(&env("DBI_MSSQL_URL")).unwrap();
            let mut config = Config::new();
            config.host(target.host_str().unwrap());
            config.port(target.port().unwrap_or(1433));
            config.database("master");
            let pass = percent_encoding::percent_decode_str(target.password().unwrap())
                .decode_utf8_lossy()
                .into_owned();
            config.authentication(AuthMethod::sql_server(target.username(), pass));
            config.trust_cert();
            let tcp = TcpStream::connect(config.get_addr()).await.unwrap();
            let client = Box::pin(Client::connect(config, tcp.compat_write()))
                .await
                .unwrap();
            let mut db = Db::SqlServer(Box::new(client));
            for sql in [
                format!(
                    "IF DB_ID('{SANDBOX}') IS NOT NULL BEGIN ALTER DATABASE {SANDBOX} SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE {SANDBOX}; END"
                ),
                format!("CREATE DATABASE {SANDBOX}"),
                format!("USE {SANDBOX}"),
            ] {
                db.run(&sql).await;
            }
            target.set_path(SANDBOX);
            (db, target.into())
        }
        SqlDialect::Sqlite => {
            let path = std::env::temp_dir()
                .join(format!("dbml_migracao_{}_{case}.db", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let c = rusqlite::Connection::open(&path).unwrap();
            (Db::Sqlite(c), path.display().to_string())
        }
        SqlDialect::Oracle => unreachable!("sem introspecção"),
    }
}

async fn drift(url: &str, model: &str) -> Drift {
    let dialect: Dialect = detect_dialect(url).unwrap();
    let db = read_catalog_with(url, &Options::default()).await.unwrap();
    Drift::compare(&analyze(model), &db, dialect.into(), &[])
}

async fn assert_in_sync(url: &str, model: &str, step: &str) {
    let d = drift(url, model).await;
    assert!(d.is_empty(), "{step}: {:#?}", d.diff);
}

async fn round_trip(dialect: SqlDialect) {
    for (i, case) in CASES.iter().enumerate() {
        let step = |what: &str| format!("[{dialect}] {}: {what}", case.name);
        let hints: Vec<RenameHint> = case.renames.iter().map(|h| h.parse().unwrap()).collect();
        let (base, head) = (analyze(case.base), analyze(case.head));

        // Entre dois documentos: up, conferir, down, conferir, e de novo, para provar que o down
        // deixa o banco como o up o espera.
        let (mut db, url) = fresh(dialect, i).await;
        db.run(&export_sql_ddl(case.base, dialect)).await;
        for sql in case.seed {
            db.run(sql).await;
        }
        assert_in_sync(&url, case.base, &step("base recém-criada")).await;
        let script = migrate(&base, &head, dialect, &hints).unwrap();
        for _ in 0..2 {
            db.run_script(&script, true).await;
            assert_in_sync(&url, case.head, &step("depois do up")).await;
            db.run_script(&script, false).await;
            assert_in_sync(&url, case.base, &step("depois do down")).await;
        }

        // A partir do drift, com os nomes reais do catálogo.
        let found = drift(&url, case.head).await;
        assert!(!found.is_empty(), "{}", step("drift não detectado"));
        // "Trazer para o modelo": o texto passa a descrever o banco, e continua sem divergência.
        let adopted = dbml_edit::apply_diff(case.head, &head, &found.diff);
        let errors: Vec<_> = dbml_analysis::lint(&adopted)
            .into_iter()
            .filter(|d| d.severity == dbml_analysis::Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{}: {errors:?}\n{adopted}", case.name);
        assert_in_sync(&url, &adopted, &step("depois de trazer para o modelo")).await;
        let script = found.migration(&hints).unwrap();
        // O aviso pede para derrubar antes o check que a introspecção não lê.
        for w in &script.warnings {
            if w.code == WarningCode::CheckBlocksRename && w.target == "accounts.points" {
                db.run("ALTER TABLE users DROP CONSTRAINT chk_users_points")
                    .await;
            }
        }
        db.run_script(&script, true).await;
        assert_in_sync(&url, case.head, &step("depois do drift")).await;
        if dialect == SqlDialect::Sqlite {
            drop(db);
            let _ = std::fs::remove_file(&url);
        }
    }
}

#[tokio::test]
async fn sqlite_round_trip() {
    round_trip(SqlDialect::Sqlite).await;
}

#[tokio::test]
#[ignore = "needs a PostgreSQL server (DBI_POSTGRES_URL)"]
async fn postgres_round_trip() {
    round_trip(SqlDialect::Postgres).await;
}

#[tokio::test]
#[ignore = "needs a MySQL server (DBI_MYSQL_URL)"]
async fn mysql_round_trip() {
    round_trip(SqlDialect::Mysql).await;
}

#[tokio::test]
#[ignore = "needs a SQL Server (DBI_MSSQL_URL)"]
async fn sqlserver_round_trip() {
    Box::pin(round_trip(SqlDialect::SqlServer)).await;
}

/// Um banco criado por outra ferramenta, com nomes de constraint que o modelo desconhece.
#[tokio::test]
#[ignore = "needs a PostgreSQL server (DBI_POSTGRES_URL)"]
async fn postgres_database_with_its_own_constraint_names() {
    let url = env("DBI_POSTGRES_URL");
    let mut c = PgConnection::connect(&url).await.unwrap();
    for sql in [
        format!("DROP SCHEMA IF EXISTS {SANDBOX}_nomes CASCADE"),
        format!("CREATE SCHEMA {SANDBOX}_nomes"),
        format!(
            "CREATE TABLE {SANDBOX}_nomes.users (id serial PRIMARY KEY, email text NOT NULL UNIQUE)"
        ),
        format!(
            "CREATE TABLE {SANDBOX}_nomes.posts (id serial PRIMARY KEY, user_id int REFERENCES {SANDBOX}_nomes.users, title varchar(10) DEFAULT 'x')"
        ),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
    let same = format!(
        "Table {SANDBOX}_nomes.users {{\n id int [pk, increment]\n email text [not null, unique]\n}}\nTable {SANDBOX}_nomes.posts {{\n id int [pk, increment]\n user_id int\n title varchar(10) [default: 'x']\n}}\nRef: {SANDBOX}_nomes.users.id < {SANDBOX}_nomes.posts.user_id\n"
    );
    assert_in_sync(&url, &same, "mesmo schema, outros nomes").await;
    // Muda a PK, derruba o único e a FK: tudo pelo nome que o Postgres escolheu.
    let changed = format!(
        "Table {SANDBOX}_nomes.users {{\n id int [not null, unique]\n email text [pk]\n}}\nTable {SANDBOX}_nomes.posts {{\n id int [pk, increment]\n user_id int\n title varchar(10) [default: 'x']\n}}\n"
    );
    let script = drift(&url, &changed).await.migration(&[]).unwrap();
    let mut db = Db::Postgres(c);
    db.run_script(&script, true).await;
    assert_in_sync(&url, &changed, "depois da migração").await;
}

#[tokio::test]
#[ignore = "needs a PostgreSQL server (DBI_POSTGRES_URL)"]
async fn postgres_identity_continues_after_the_existing_rows() {
    let mut c = PgConnection::connect(&env("DBI_POSTGRES_URL"))
        .await
        .unwrap();
    let script = migrate(
        &analyze("Table tmp_ids {\n id int [pk]\n n int\n}\n"),
        &analyze("Table tmp_ids {\n id int [pk, increment]\n n int\n}\n"),
        SqlDialect::Postgres,
        &[],
    )
    .unwrap();
    // Uma tabela temporária some com a conexão.
    let sql = format!(
        "CREATE TEMP TABLE tmp_ids (id int PRIMARY KEY, n int); INSERT INTO tmp_ids VALUES (1), (7); {} INSERT INTO tmp_ids (n) VALUES (1);",
        script.render_up()
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(&mut c)
        .await
        .unwrap();
    let last: i32 = sqlx::query_scalar("SELECT max(id) FROM tmp_ids")
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(last, 8);
}

/// O `sqlite3` sem `-bail` continua depois de um erro: mesmo assim nenhuma linha pode sumir.
#[test]
fn a_failed_sqlite_rebuild_keeps_every_row() {
    let base = "Table a {\n id int [pk]\n n text\n}\nTable b {\n id int [pk]\n n text\n}\nTable c {\n id text [pk]\n n text\n}\n";
    let head = base
        .replace("n text", "n text [not null]")
        .replace("id text", "id int");
    let script = migrate(&analyze(base), &analyze(&head), SqlDialect::Sqlite, &[]).unwrap();
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&export_sql_ddl(base, SqlDialect::Sqlite))
        .unwrap();
    conn.execute_batch(
        "INSERT INTO a VALUES (1, NULL), (2, 'x'); INSERT INTO b VALUES (1, NULL); INSERT INTO c VALUES ('abc', 'x'); CREATE VIEW v AS SELECT n FROM a;",
    )
    .unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF; BEGIN")
        .unwrap();
    let failures = script
        .up
        .iter()
        .filter(|s| conn.execute_batch(&s.sql).is_err())
        .count();
    let _ = conn.execute_batch("COMMIT");
    assert!(failures > 0);
    for (table, rows) in [("a", 2), ("b", 1), ("c", 1), ("v", 2)] {
        let found: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(found, rows, "{table}");
    }
}
