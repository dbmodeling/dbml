use super::*;

#[test]
fn exposure_flags_parse_and_default_to_restricted() {
    let cli = Cli::try_parse_from(["dbml", "run", "a.dbml"]).unwrap();
    let cfg = cli.resolve_config().unwrap();
    assert_eq!(cfg.exposure.allowed_hosts, Vec::<String>::new());
    assert!(cfg.exposure.token.is_none() && !cfg.exposure.public_demo);

    let cli = Cli::try_parse_from([
        "dbml",
        "run",
        "a.dbml",
        "--allowed-host",
        "a.example.com,b.example.com",
        "--allowed-host",
        "c.example.com:8080",
        "--token",
        "0123456789abcdef",
        "--public-demo",
    ])
    .unwrap();
    let cfg = cli.resolve_config().unwrap();
    assert_eq!(cfg.exposure.allowed_hosts.len(), 3);
    assert_eq!(cfg.exposure.token.as_deref(), Some("0123456789abcdef"));
    assert!(cfg.exposure.public_demo);
}

#[test]
fn share_p2p_and_stun_flags_default_to_opt_in_and_parse_custom_servers() {
    // D15: --p2p MUST default to false and STUN defaults to DEFAULT_STUN_SERVERS.
    let cli = Cli::try_parse_from(["dbml", "run", "a.dbml", "--share"]).unwrap();
    let cfg = cli.resolve_config().unwrap();
    assert!(cfg.share.share);
    assert!(!cfg.share.p2p);
    assert_eq!(
        cfg.share.resolved_stun_servers(),
        collab::constants::DEFAULT_STUN_SERVERS
            .iter()
            .map(|s| (*s).to_string())
            .collect::<Vec<_>>()
    );

    // Repeatable and comma-separated --stun
    let cli = Cli::try_parse_from([
        "dbml",
        "run",
        "a.dbml",
        "--share",
        "--p2p",
        "--stun",
        "stun:a.example:3478,stun:b.example:3478",
        "--stun",
        "stun:c.example:3478",
    ])
    .unwrap();
    let cfg = cli.resolve_config().unwrap();
    assert!(cfg.share.p2p);
    assert_eq!(
        cfg.share.resolved_stun_servers(),
        vec![
            "stun:a.example:3478",
            "stun:b.example:3478",
            "stun:c.example:3478"
        ]
    );

    // Empty --stun disables STUN (D10: [])
    let cli =
        Cli::try_parse_from(["dbml", "run", "a.dbml", "--share", "--p2p", "--stun", ""]).unwrap();
    let cfg = cli.resolve_config().unwrap();
    assert!(cfg.share.p2p);
    assert_eq!(cfg.share.resolved_stun_servers(), Vec::<String>::new());
}

#[test]
fn max_connections_parses_and_rejects_zero() {
    let cli = Cli::try_parse_from(["dbml", "run", "a.dbml", "--max-connections", "500"]).unwrap();
    assert_eq!(
        cli.resolve_config().unwrap().exposure.max_connections,
        Some(500)
    );
    let cli = Cli::try_parse_from(["dbml", "run", "a.dbml", "--max-connections", "0"]).unwrap();
    assert!(cli.resolve_config().is_err());
}

#[test]
fn short_or_odd_fixed_token_is_rejected() {
    for bad in ["short", "has space 0123456789", "with?query=0123456789"] {
        let cli = Cli::try_parse_from(["dbml", "run", "a.dbml", "--token", bad]).unwrap();
        assert!(cli.resolve_config().is_err(), "{bad}");
    }
}

#[test]
fn cli_parses_export_subcommand_with_all_dialects() {
    for (flag, expected) in [
        ("postgres", dbml_analysis::SqlDialect::Postgres),
        ("mysql", dbml_analysis::SqlDialect::Mysql),
        ("sqlite", dbml_analysis::SqlDialect::Sqlite),
        ("sqlserver", dbml_analysis::SqlDialect::SqlServer),
        ("mssql", dbml_analysis::SqlDialect::SqlServer),
        ("oracle", dbml_analysis::SqlDialect::Oracle),
    ] {
        let cli = Cli::try_parse_from([
            "dbml",
            "export",
            "schema.dbml",
            "--format",
            "sql",
            "--dialect",
            flag,
            "-o",
            "out.sql",
        ])
        .unwrap();
        match cli.command {
            Some(Commands::Export {
                file,
                format,
                dialect,
                with_records,
                output,
                force,
            }) => {
                assert!(!with_records);
                assert_eq!(file, PathBuf::from("schema.dbml"));
                assert_eq!(format, ExportFormat::Sql);
                assert_eq!(dialect.to_sql_dialect(), expected);
                assert_eq!(output, Some(PathBuf::from("out.sql")));
                assert!(!force);
            }
            other => panic!("expected Export command, got {other:?}"),
        }
    }
}

#[test]
fn cli_should_parse_import_from_url_without_file_or_dialect() {
    let cli = Cli::try_parse_from(["dbml", "import", "--url", "app.sqlite"]).unwrap();
    match cli.command {
        Some(Commands::Import {
            file, dialect, url, ..
        }) => {
            assert_eq!(file, None);
            assert_eq!(dialect, None);
            assert_eq!(url.as_deref(), Some("app.sqlite"));
        }
        other => panic!("expected Import command, got {other:?}"),
    }
    assert!(Cli::try_parse_from(["dbml", "import"]).is_err());
    assert!(
        Cli::try_parse_from(["dbml", "import", "a.sql", "--dialect", "pg", "--url", "x"]).is_err()
    );
}

#[test]
fn cli_should_parse_import_with_dialect_and_output() {
    for (flag, expected) in [
        ("postgres", sql_import::SqlDialect::Postgres),
        ("pg", sql_import::SqlDialect::Postgres),
        ("postgresql", sql_import::SqlDialect::Postgres),
        ("mysql", sql_import::SqlDialect::Mysql),
        ("mariadb", sql_import::SqlDialect::Mysql),
        ("sqlite", sql_import::SqlDialect::Sqlite),
        ("sqlite3", sql_import::SqlDialect::Sqlite),
        ("sqlserver", sql_import::SqlDialect::SqlServer),
        ("mssql", sql_import::SqlDialect::SqlServer),
        ("tsql", sql_import::SqlDialect::SqlServer),
        ("oracle", sql_import::SqlDialect::Oracle),
        ("ora", sql_import::SqlDialect::Oracle),
    ] {
        let cli = Cli::try_parse_from([
            "dbml",
            "import",
            "schema.sql",
            "--dialect",
            flag,
            "-o",
            "schema.dbml",
            "--force",
        ])
        .unwrap();
        match cli.command {
            Some(Commands::Import {
                file,
                dialect,
                url,
                output,
                force,
                ..
            }) => {
                assert_eq!(file, Some(PathBuf::from("schema.sql")));
                assert_eq!(dialect.unwrap().to_sql_dialect(), expected);
                assert_eq!(url, None);
                assert_eq!(output, Some(PathBuf::from("schema.dbml")));
                assert!(force);
            }
            other => panic!("expected Import command, got {other:?}"),
        }
    }
}

#[test]
fn cli_should_require_dialect_for_import() {
    let err = Cli::try_parse_from(["dbml", "import", "schema.sql"]);
    assert!(err.is_err());
}

#[test]
fn cli_parses_diff_subcommand() {
    let cli = Cli::try_parse_from(["dbml", "diff", "a.dbml", "b.dbml"]).unwrap();
    match cli.command {
        Some(Commands::Diff {
            old, new, format, ..
        }) => {
            assert_eq!(old, PathBuf::from("a.dbml"));
            assert_eq!(new, Some(PathBuf::from("b.dbml")));
            assert_eq!(format, DiffFormat::Text);
        }
        other => panic!("expected Diff command, got {other:?}"),
    }
    let cli =
        Cli::try_parse_from(["dbml", "diff", "a.dbml", "b.dbml", "--format", "json"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Commands::Diff {
            format: DiffFormat::Json,
            ..
        })
    ));
    assert!(Cli::try_parse_from(["dbml", "diff", "a.dbml"]).is_err());
    let live = ["dbml", "diff", "a.dbml", "--against", "app.db"];
    assert!(Cli::try_parse_from(live).is_ok());
    for bad in [
        vec!["dbml", "diff", "a.dbml", "b.dbml", "--against", "app.db"],
        vec!["dbml", "diff", "a.dbml", "b.dbml", "--rename", "sem-igual"],
    ] {
        assert!(Cli::try_parse_from(&bad).is_err(), "{bad:?}");
    }
}

#[test]
fn cli_parses_docs_subcommand() {
    let cli = Cli::try_parse_from([
        "dbml",
        "docs",
        "schema.dbml",
        "--format",
        "html",
        "-o",
        "docs/",
    ])
    .unwrap();
    match cli.command {
        Some(Commands::Docs {
            file,
            format,
            output,
            title,
            force,
        }) => {
            assert_eq!(file, PathBuf::from("schema.dbml"));
            assert_eq!(format, DocsFormat::Html);
            assert_eq!(output, Some(PathBuf::from("docs/")));
            assert_eq!(title, None);
            assert!(!force);
        }
        other => panic!("expected Docs command, got {other:?}"),
    }

    let cli_md = Cli::try_parse_from(["dbml", "docs", "schema.dbml", "--format", "md"]).unwrap();
    assert!(matches!(
        cli_md.command,
        Some(Commands::Docs {
            format: DocsFormat::Md,
            ..
        })
    ));
}

#[test]
fn resolve_target_prioriza_argumento_depois_sessao_depois_diretorio_atual() {
    let cwd = || Ok(PathBuf::from("/cwd/atual"));
    let existente = std::env::temp_dir();

    // Argumento vence a sessão e o diretório atual.
    let alvo = resolve_target(Some(PathBuf::from("a.dbml")), Some(existente.clone()), cwd);
    assert_eq!(alvo.unwrap(), PathBuf::from("a.dbml"));

    // Sem argumento, a sessão anterior (se ainda existe) vence o diretório atual.
    let alvo = resolve_target(None, Some(existente.clone()), cwd);
    assert_eq!(alvo.unwrap(), existente);
}

#[test]
fn resolve_target_sem_argumento_nem_sessao_valida_usa_diretorio_atual() {
    let cwd = || Ok(PathBuf::from("/cwd/atual"));
    assert_eq!(
        resolve_target(None, None, cwd).unwrap(),
        PathBuf::from("/cwd/atual")
    );
    // Sessão apontando para um caminho que não existe mais é ignorada.
    let sumido = std::env::temp_dir().join("dbml_alvo_que_nao_existe_xyz");
    assert_eq!(
        resolve_target(None, Some(sumido), cwd).unwrap(),
        PathBuf::from("/cwd/atual")
    );
}

#[test]
fn resolve_target_propaga_erro_do_diretorio_atual() {
    let cwd = || Err(std::io::Error::other("sem cwd"));
    assert!(resolve_target(None, None, cwd).is_err());
}

#[test]
fn comando_run_sem_arquivo_parseia_e_o_arquivo_fica_opcional() {
    for argv in [["dbml", "run"], ["dbml", "serve"]] {
        let cli = Cli::try_parse_from(argv).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Run { file: None, .. } | Commands::Serve { file: None, .. })
        ));
    }
    assert!(Cli::try_parse_from(["dbml"]).unwrap().file.is_none());
}

#[test]
fn contrato_cli_v1_subcomandos_e_exit_codes_estaveis() {
    let cases: &[&[&str]] = &[
        &[
            "dbml",
            "run",
            "schema.dbml",
            "--port",
            "3000",
            "--host",
            "127.0.0.1",
            "--no-open",
            "--no-watch",
        ],
        &["dbml", "serve", "schema.dbml", "-p", "4000", "--no-open"],
        &[
            "dbml",
            "export",
            "schema.dbml",
            "--format",
            "sql",
            "--dialect",
            "postgres",
            "--with-records",
            "-o",
            "out.sql",
            "--force",
        ],
        &[
            "dbml",
            "docs",
            "schema.dbml",
            "--format",
            "html",
            "-o",
            "docs.html",
            "--title",
            "API",
            "--force",
        ],
        &[
            "dbml",
            "diff",
            "a.dbml",
            "b.dbml",
            "--format",
            "sql",
            "--dialect",
            "mysql",
            "--rename",
            "a=b",
            "--down",
        ],
        &[
            "dbml",
            "diff",
            "a.dbml",
            "--against",
            "postgres://localhost/db",
            "--schema",
            "public",
            "--password-stdin",
            "--tls",
            "auto",
        ],
        &["dbml", "import", "init.sql", "--dialect", "sqlite"],
        &["dbml", "relay"],
    ];
    for argv in cases {
        assert!(
            Cli::try_parse_from(*argv).is_ok(),
            "contrato CLI v1 quebrou para: {argv:?}"
        );
    }
    assert_eq!(crate::diff::EXIT_SAME, 0);
    assert_eq!(crate::diff::EXIT_DIFFERENT, 1);
    assert_eq!(crate::diff::EXIT_ERROR, 2);
}

#[test]
fn share_relay_secret_vem_da_flag_e_e_opcional() {
    let cli = Cli::try_parse_from(["dbml", "run", "a.dbml", "--share"]).unwrap();
    assert_eq!(cli.resolve_config().unwrap().share.relay_secret, None);

    let cli = Cli::try_parse_from([
        "dbml",
        "run",
        "a.dbml",
        "--share",
        "--relay",
        "wss://relay.exemplo.com",
        "--relay-secret",
        "s3gredo",
    ])
    .unwrap();
    let cfg = cli.resolve_config().unwrap();
    assert_eq!(cfg.share.relay_secret.as_deref(), Some("s3gredo"));
}
