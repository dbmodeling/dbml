use super::*;

fn p(d: Dialect) -> ConnectionParams {
    let mut c = ConnectionParams::new(d);
    c.user = "app".into();
    c.password = "p@ss:w/rd&1".into();
    c.database = "shop".into();
    c
}

#[test]
fn builds_urls_with_encoded_secrets_and_default_ports() {
    assert_eq!(
        p(Dialect::Postgres).to_url().unwrap(),
        "postgres://app:p%40ss%3Aw%2Frd%261@localhost:5432/shop"
    );
    let mut my = p(Dialect::Mysql);
    my.host = "db.internal".into();
    my.port = Some(3307);
    assert_eq!(
        my.to_url().unwrap(),
        "mysql://app:p%40ss%3Aw%2Frd%261@db.internal:3307/shop"
    );
    let mut ms = p(Dialect::SqlServer);
    ms.trust_server_certificate = true;
    assert_eq!(
        ms.to_url().unwrap(),
        "sqlserver://app:p%40ss%3Aw%2Frd%261@localhost:1433/shop?trustServerCertificate=true"
    );
}

#[test]
fn tls_mode_is_spelled_out_per_engine() {
    let cases = [
        (Dialect::Postgres, TlsMode::Verify, "?sslmode=verify-full"),
        (Dialect::Postgres, TlsMode::Require, "?sslmode=require"),
        (Dialect::Postgres, TlsMode::Disable, "?sslmode=disable"),
        (Dialect::Mysql, TlsMode::Verify, "?ssl-mode=VERIFY_IDENTITY"),
        (Dialect::Mysql, TlsMode::Require, "?ssl-mode=REQUIRED"),
        (Dialect::Mysql, TlsMode::Disable, "?ssl-mode=DISABLED"),
        (Dialect::SqlServer, TlsMode::Verify, "?encrypt=true"),
        (
            Dialect::SqlServer,
            TlsMode::Require,
            "?encrypt=true&trustServerCertificate=true",
        ),
        (Dialect::SqlServer, TlsMode::Disable, "?encrypt=false"),
    ];
    for (dialect, tls, suffix) in cases {
        let mut c = p(dialect);
        c.tls = tls;
        let url = c.to_url().unwrap();
        assert!(url.ends_with(suffix), "{dialect:?} {tls:?}: {url}");
    }
    // Auto não escreve nada: o padrão seguro é aplicado na conexão.
    assert!(!p(Dialect::Postgres).to_url().unwrap().contains('?'));
}

#[test]
fn remote_detection_follows_the_host() {
    let mut c = p(Dialect::Postgres);
    assert!(!c.is_remote(), "host vazio é localhost");
    c.host = "db.example.com".into();
    assert!(c.is_remote());
    assert!(!ConnectionParams::new(Dialect::Sqlite).is_remote());
}

#[test]
fn url_round_trips_through_detection_and_masking() {
    let url = p(Dialect::Postgres).to_url().unwrap();
    assert_eq!(crate::detect_dialect(&url), Ok(Dialect::Postgres));
    assert!(!crate::mask_url(&url).contains("p%40ss"));
}

#[test]
fn handles_missing_password_ipv6_and_sqlite() {
    let mut c = ConnectionParams::new(Dialect::Postgres);
    c.user = "u".into();
    c.host = "::1".into();
    assert_eq!(c.to_url().unwrap(), "postgres://u@[::1]:5432");
    let mut s = ConnectionParams::new(Dialect::Sqlite);
    assert!(s.to_url().is_err());
    s.path = " /data/app.db ".into();
    assert_eq!(s.to_url().unwrap(), "/data/app.db");
}

#[test]
fn requires_user_and_rejects_oracle_for_now() {
    let c = ConnectionParams::new(Dialect::Mysql);
    assert!(matches!(c.to_url(), Err(Error::InvalidTarget(_))));
    let mut o = ConnectionParams::new(Dialect::Oracle);
    o.user = "u".into();
    assert_eq!(o.to_url(), Err(Error::Unsupported(Dialect::Oracle)));
}

fn parse(url: &str) -> ParsedUrl {
    ConnectionParams::from_url(url).unwrap()
}

fn code(url: &str) -> UrlErrorCode {
    ConnectionParams::from_url(url).unwrap_err().code()
}

/// `from_url(to_url(p))` devolve `p`, normalizando o que `to_url` completa (porta padrão).
fn assert_round_trip(original: &ConnectionParams) {
    let url = original.to_url().unwrap();
    let parsed = parse(&url);
    assert!(!parsed.password_masked, "{url}");
    let mut expected = original.clone();
    expected.port = expected
        .port
        .or(ConnectionParams::default_port(expected.dialect));
    if expected.dialect == Dialect::SqlServer && expected.tls == TlsMode::Require {
        expected.trust_server_certificate = true; // `Require` escreve trustServerCertificate
    }
    if expected.dialect != Dialect::Sqlite && expected.host.trim().is_empty() {
        expected.host = "localhost".into(); // `to_url` completa o host vazio
    }
    assert_eq!(parsed.params, expected, "{url}");
}

#[test]
fn from_url_round_trips_every_dialect_and_tls_mode() {
    for dialect in [Dialect::Postgres, Dialect::Mysql, Dialect::SqlServer] {
        for tls in [
            TlsMode::Auto,
            TlsMode::Verify,
            TlsMode::Require,
            TlsMode::Disable,
        ] {
            let mut c = p(dialect);
            c.host = "db.internal".into();
            c.port = Some(2345);
            c.tls = tls;
            assert_round_trip(&c);
        }
    }
    let mut ms = p(Dialect::SqlServer);
    ms.trust_server_certificate = true;
    assert_round_trip(&ms);
    let mut s = ConnectionParams::new(Dialect::Sqlite);
    s.path = "/data/app.db".into();
    assert_round_trip(&s);
}

#[test]
fn from_url_round_trips_awkward_secrets_ipv6_and_missing_parts() {
    for password in ["p@ss:w/rd%41 x", "100%", "a b", "ç~é?#&=+", "@", ":", "/"] {
        let mut c = p(Dialect::Postgres);
        c.password = password.into();
        c.user = "us@er:name".into();
        c.database = "my db/x".into();
        assert_round_trip(&c);
    }
    let mut v6 = ConnectionParams::new(Dialect::Mysql);
    v6.user = "u".into();
    v6.host = "::1".into();
    assert_round_trip(&v6);
    v6.host = "2001:db8::7".into();
    v6.port = Some(3307);
    assert_round_trip(&v6);
    let mut bare = ConnectionParams::new(Dialect::Postgres);
    bare.user = "u".into();
    assert_round_trip(&bare); // sem senha, sem banco, host vazio
}

#[test]
fn from_url_reads_each_part() {
    let r = parse("postgres://app:p%40ss@db.example.com:6543/shop?sslmode=require");
    assert_eq!(r.params.dialect, Dialect::Postgres);
    assert_eq!(r.params.host, "db.example.com");
    assert_eq!(r.params.port, Some(6543));
    assert_eq!(r.params.user, "app");
    assert_eq!(r.params.password.expose(), "p@ss");
    assert_eq!(r.params.database, "shop");
    assert_eq!(r.params.tls, TlsMode::Require);
    let r = parse("postgresql://app@[::1]/shop");
    assert_eq!(r.params.host, "::1");
    assert_eq!(r.params.port, None, "sem porta = padrão do motor");
    assert_eq!(r.params.password.expose(), "");
}

#[test]
fn from_url_accepts_every_scheme_alias() {
    for (scheme, dialect) in [
        ("postgres", Dialect::Postgres),
        ("postgresql", Dialect::Postgres),
        ("mysql", Dialect::Mysql),
        ("mariadb", Dialect::Mysql),
        ("sqlserver", Dialect::SqlServer),
        ("mssql", Dialect::SqlServer),
        ("MySQL", Dialect::Mysql),
    ] {
        assert_eq!(parse(&format!("{scheme}://u@h/d")).params.dialect, dialect);
    }
}

#[test]
fn from_url_reads_tls_from_the_query() {
    let cases = [
        ("postgres://u@h/d?sslmode=disable", TlsMode::Disable, false),
        (
            "postgres://u@h/d?sslmode=verify-full",
            TlsMode::Verify,
            false,
        ),
        ("postgres://u@h/d?sslmode=verify-ca", TlsMode::Verify, false),
        ("postgres://u@h/d?sslmode=prefer", TlsMode::Auto, false),
        ("mysql://u@h/d?ssl-mode=DISABLED", TlsMode::Disable, false),
        ("mysql://u@h/d?ssl-mode=REQUIRED", TlsMode::Require, false),
        (
            "mysql://u@h/d?ssl-mode=VERIFY_IDENTITY",
            TlsMode::Verify,
            false,
        ),
        ("mysql://u@h/d?ssl-mode=PREFERRED", TlsMode::Auto, false),
        ("sqlserver://u@h/d?encrypt=false", TlsMode::Disable, false),
        ("sqlserver://u@h/d?encrypt=true", TlsMode::Verify, false),
        (
            "sqlserver://u@h/d?encrypt=true&trustServerCertificate=true",
            TlsMode::Require,
            true,
        ),
        (
            "sqlserver://u@h/d?trustServerCertificate=true",
            TlsMode::Auto,
            true,
        ),
        (
            "sqlserver://u@h/d?foo=bar&encrypt=true",
            TlsMode::Verify,
            false,
        ),
        ("postgres://u@h/d", TlsMode::Auto, false),
    ];
    for (url, tls, trust) in cases {
        let r = parse(url).params;
        assert_eq!((r.tls, r.trust_server_certificate), (tls, trust), "{url}");
    }
}

#[test]
fn from_url_reads_sqlite_paths() {
    for (target, path) in [
        ("sqlite:app.db", "app.db"),
        ("sqlite:/data/app.db", "/data/app.db"),
        ("sqlite:///data/app.db", "/data/app.db"),
        ("/data/app.db", "/data/app.db"),
        ("./a b.db", "./a b.db"),
        ("C:\\data\\app.db", "C:\\data\\app.db"),
        ("  /data/app.db  ", "/data/app.db"),
    ] {
        let r = parse(target).params;
        assert_eq!(
            (r.dialect, r.path.as_str()),
            (Dialect::Sqlite, path),
            "{target}"
        );
    }
}

#[test]
fn from_url_reports_stable_error_codes() {
    assert_eq!(code("ftp://u@h/d"), UrlErrorCode::UnknownScheme);
    assert_eq!(code("oracle://u@h/d"), UrlErrorCode::UnsupportedEngine);
    assert_eq!(code("postgres://u@/d"), UrlErrorCode::MissingHost);
    assert_eq!(code("postgres://u@:5432/d"), UrlErrorCode::MissingHost);
    assert_eq!(code("postgres://u@h:abc/d"), UrlErrorCode::InvalidPort);
    assert_eq!(code("postgres://u@h:70000/d"), UrlErrorCode::InvalidPort);
    assert_eq!(code("postgres://u@h:0/d"), UrlErrorCode::InvalidPort);
    assert_eq!(code("postgres:u@h/d"), UrlErrorCode::Malformed);
    assert_eq!(code("postgres://u@[::1/d"), UrlErrorCode::Malformed);
    assert_eq!(code("postgres://u@a:b:c/d"), UrlErrorCode::Malformed);
    assert_eq!(code("postgres://u:%FF@h/d"), UrlErrorCode::Malformed);
    assert_eq!(code("   "), UrlErrorCode::Empty);
    assert_eq!(code("sqlite:"), UrlErrorCode::Empty);
}

#[test]
fn url_error_has_stable_keys_and_message_and_converts_to_invalid_target() {
    let err = ConnectionParams::from_url("ftp://x").unwrap_err();
    assert_eq!(err.code().key(), "unknown_scheme");
    assert_eq!(err.message(), "unknown scheme `ftp`");
    assert_eq!(err.to_string(), "unknown scheme `ftp`");
    assert_eq!(
        Error::from(err),
        Error::InvalidTarget("unknown scheme `ftp`".into())
    );
    let keys: Vec<_> = [
        UrlErrorCode::Empty,
        UrlErrorCode::UnknownScheme,
        UrlErrorCode::UnsupportedEngine,
        UrlErrorCode::Malformed,
        UrlErrorCode::MissingHost,
        UrlErrorCode::InvalidPort,
    ]
    .map(UrlErrorCode::key)
    .into();
    assert_eq!(
        keys,
        [
            "empty",
            "unknown_scheme",
            "unsupported_engine",
            "malformed",
            "missing_host",
            "invalid_port"
        ]
    );
}

#[test]
fn from_url_flags_a_masked_password_and_keeps_it_empty() {
    let r = parse("postgres://app:***@h:5432/shop");
    assert!(r.password_masked);
    assert_eq!(r.params.password.expose(), "");
    assert_eq!(r.params.user, "app");
    // Saída de `mask_url` é entendida de volta.
    let masked = crate::mask_url(&p(Dialect::Mysql).to_url().unwrap());
    assert!(parse(&masked).password_masked);
    // Senha real "***" é escrita como %2A%2A%2A: não é o marcador.
    let mut c = p(Dialect::Postgres);
    c.password = PASSWORD_MASK.into();
    let r = parse(&c.to_url().unwrap());
    assert!(!r.password_masked);
    assert_eq!(r.params.password.expose(), "***");
    // Sem senha não há o que manter.
    assert!(!parse("postgres://app@h/shop").password_masked);
}

#[test]
fn debug_and_display_redact_password() {
    let mut c = ConnectionParams::new(Dialect::Postgres);
    c.user = "app".into();
    c.password = "TopSecret#2026".into();
    let parsed = ParsedUrl {
        params: c.clone(),
        password_masked: false,
    };
    let dbg_params = format!("{c:?}");
    let dbg_parsed = format!("{parsed:?}");
    let disp_secret = format!("{}", c.password);
    assert!(!dbg_params.contains("TopSecret#2026"), "{dbg_params}");
    assert!(!dbg_parsed.contains("TopSecret#2026"), "{dbg_parsed}");
    assert_eq!(disp_secret, PASSWORD_MASK);
}
