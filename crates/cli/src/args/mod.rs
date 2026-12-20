use anyhow::Context;
use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

/// Output format for `dbml export`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    /// SQL DDL (`CREATE TABLE`, `FOREIGN KEY`, `CREATE INDEX`).
    Sql,
}

/// Output format for `dbml docs`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocsFormat {
    /// Self-contained single-page static HTML documentation.
    Html,
    /// Structured Markdown documentation with Mermaid `erDiagram`.
    #[value(alias = "markdown")]
    Md,
}

/// Output format for `dbml diff`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffFormat {
    /// Human-readable text (`+` added, `-` removed, `~` modified).
    #[default]
    Text,
    /// The serialized `SchemaDiff` as JSON.
    Json,
    /// SQL migration script from OLD to NEW (see --dialect, --rename and --down).
    Sql,
}

/// Target SQL dialect for `dbml export --format sql`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliDialect {
    /// PostgreSQL
    #[value(alias = "postgresql", alias = "pg")]
    Postgres,
    /// MySQL
    Mysql,
    /// SQLite
    #[value(alias = "sqlite3")]
    Sqlite,
    /// Microsoft SQL Server / T-SQL
    #[value(alias = "mssql", alias = "tsql")]
    Sqlserver,
    /// Oracle Database
    #[value(alias = "ora")]
    Oracle,
}

impl CliDialect {
    /// Converts this CLI dialect flag into [`dbml_analysis::SqlDialect`].
    #[must_use]
    pub const fn to_sql_dialect(self) -> dbml_analysis::SqlDialect {
        match self {
            Self::Postgres => dbml_analysis::SqlDialect::Postgres,
            Self::Mysql => dbml_analysis::SqlDialect::Mysql,
            Self::Sqlite => dbml_analysis::SqlDialect::Sqlite,
            Self::Sqlserver => dbml_analysis::SqlDialect::SqlServer,
            Self::Oracle => dbml_analysis::SqlDialect::Oracle,
        }
    }
}

/// TLS mode for `dbml import --url`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CliTlsMode {
    /// Verified TLS on remote hosts; driver default on loopback
    #[default]
    Auto,
    /// Require TLS and verify server certificate and hostname
    Verify,
    /// Require TLS without verifying the server certificate (self-signed)
    Require,
    /// Disable TLS (clear text — explicit opt-out)
    Disable,
}

impl CliTlsMode {
    /// Converts this CLI flag into [`db_introspect::TlsMode`].
    #[must_use]
    pub const fn to_tls_mode(self) -> db_introspect::TlsMode {
        match self {
            Self::Auto => db_introspect::TlsMode::Auto,
            Self::Verify => db_introspect::TlsMode::Verify,
            Self::Require => db_introspect::TlsMode::Require,
            Self::Disable => db_introspect::TlsMode::Disable,
        }
    }
}

/// Source SQL dialect for `dbml import`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportDialect {
    /// PostgreSQL
    #[value(alias = "postgresql", alias = "pg")]
    Postgres,
    /// MySQL / MariaDB
    #[value(alias = "mariadb")]
    Mysql,
    /// SQLite
    #[value(alias = "sqlite3")]
    Sqlite,
    /// Microsoft SQL Server / T-SQL
    #[value(alias = "mssql", alias = "tsql")]
    Sqlserver,
    /// Oracle Database
    #[value(alias = "ora")]
    Oracle,
}

impl ImportDialect {
    /// Converts this CLI dialect flag into [`sql_import::SqlDialect`].
    #[must_use]
    pub const fn to_sql_dialect(self) -> sql_import::SqlDialect {
        match self {
            Self::Postgres => sql_import::SqlDialect::Postgres,
            Self::Mysql => sql_import::SqlDialect::Mysql,
            Self::Sqlite => sql_import::SqlDialect::Sqlite,
            Self::Sqlserver => sql_import::SqlDialect::SqlServer,
            Self::Oracle => sql_import::SqlDialect::Oracle,
        }
    }
}

/// Flags que controlam a exposição do servidor além do loopback (demo pública atrás de proxy).
/// Sem nenhuma delas o servidor continua restrito a `localhost` com token aleatório por execução.
#[derive(clap::Args, Debug, Clone, Default)]
pub struct ExposureArgs {
    /// Extra `Host` accepted besides loopback/bind (with or without port; repeatable or
    /// comma-separated). Needed behind a reverse proxy, e.g. `meu-app.onrender.com`
    #[arg(
        long = "allowed-host",
        env = "DBML_ALLOWED_HOSTS",
        value_delimiter = ',',
        value_name = "HOST"
    )]
    pub allowed_hosts: Vec<String>,

    /// Fixed session token instead of a random one per start (min 16 chars)
    #[arg(long, env = "DBML_TOKEN", value_name = "TOKEN", hide_env_values = true)]
    pub token: Option<String>,

    /// DANGEROUS: no session token required. Anyone who can reach the server can read and write
    /// the workspace and use the database-connection feature. Only for throwaway public demos
    #[arg(long, env = "DBML_PUBLIC_DEMO")]
    pub public_demo: bool,

    /// Max simultaneous WebSocket connections (one per open tab; default 256)
    #[arg(long, env = "DBML_MAX_CONNECTIONS", value_name = "N")]
    pub max_connections: Option<usize>,
}

/// Flags for starting a Live Collaborative Room alongside `dbml run`.
#[derive(clap::Args, Debug, Clone, Default)]
pub struct ShareArgs {
    /// Start an E2EE Live Collaborative Room on boot and print invite links
    #[arg(long)]
    pub share: bool,

    /// Optional display name for the room host
    #[arg(long, value_name = "NAME")]
    pub room_name: Option<String>,

    /// Optional stateless relay base URL (e.g. `https://relay.example.com`)
    #[arg(long, value_name = "URL")]
    pub relay: Option<String>,

    /// Optional Bearer secret of the external relay (the one `dbml relay --secret` was started with)
    #[arg(
        long,
        env = crate::constants::ENV_RELAY_SECRET,
        value_name = "SECRET",
        hide_env_values = true
    )]
    pub relay_secret: Option<String>,

    /// Opt-in P2P WebRTC `DataChannel` transport (disabled by default; participants see your IP)
    #[arg(long)]
    pub p2p: bool,

    /// Configurable STUN server URIs for P2P NAT traversal (repeatable or comma-separated;
    /// pass `--stun ""` to disable STUN). Defaults to Cloudflare & Google public STUN servers.
    #[arg(long = "stun", value_delimiter = ',', value_name = "URI")]
    pub stun: Option<Vec<String>>,
}

impl ShareArgs {
    /// Resolves configured STUN servers: defaults to `collab::constants::DEFAULT_STUN_SERVERS`
    /// when `--stun` is omitted, or the filtered user-provided list (`--stun ""` disables STUN).
    #[must_use]
    pub fn resolved_stun_servers(&self) -> Vec<String> {
        match &self.stun {
            None => collab::constants::DEFAULT_STUN_SERVERS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            Some(list) => list
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect(),
        }
    }
}

#[derive(Parser, Debug)]
#[command(name = "dbml")]
#[command(about = "DB Modeling CLI - Interactive database schema viewer and editor")]
#[command(version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,

    /// Path to the .dbml file or project folder (optional: defaults to the previous session's target,
    /// then the current directory)
    #[arg(value_name = "FILE")]
    pub file: Option<PathBuf>,

    /// Local web server port
    #[arg(short, long, default_value_t = 3000)]
    pub port: u16,

    /// Bind address
    #[arg(long, default_value = "127.0.0.1")]
    pub host: String,

    /// Do not open browser automatically on startup
    #[arg(long)]
    pub no_open: bool,

    /// Disable watching for external file changes
    #[arg(long)]
    pub no_watch: bool,

    #[command(flatten)]
    pub exposure: ExposureArgs,

    #[command(flatten)]
    pub share: ShareArgs,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Start the local server and open the visual canvas in the browser
    Run {
        /// Path to the .dbml file or project folder (optional: defaults to the previous session's
        /// target, then the current directory)
        #[arg(value_name = "FILE")]
        file: Option<PathBuf>,

        /// Local web server port
        #[arg(short, long, default_value_t = 3000)]
        port: u16,

        /// Bind address
        #[arg(long, default_value = "127.0.0.1")]
        host: String,

        /// Do not open browser automatically
        #[arg(long)]
        no_open: bool,

        /// Disable watching for external file changes
        #[arg(long)]
        no_watch: bool,

        #[command(flatten)]
        exposure: ExposureArgs,

        #[command(flatten)]
        share: ShareArgs,
    },
    /// Alias to start the web server
    Serve {
        /// Path to the .dbml file or project folder (optional: defaults to the previous session's
        /// target, then the current directory)
        #[arg(value_name = "FILE")]
        file: Option<PathBuf>,

        /// Local web server port
        #[arg(short, long, default_value_t = 3000)]
        port: u16,

        /// Bind address
        #[arg(long, default_value = "127.0.0.1")]
        host: String,

        /// Do not open browser automatically
        #[arg(long)]
        no_open: bool,

        /// Disable watching for external file changes
        #[arg(long)]
        no_watch: bool,

        #[command(flatten)]
        exposure: ExposureArgs,

        #[command(flatten)]
        share: ShareArgs,
    },
    /// Export a .dbml file to SQL DDL
    Export {
        /// Path to the input .dbml file
        #[arg(value_name = "FILE")]
        file: PathBuf,

        /// Export format
        #[arg(long, value_enum, default_value_t = ExportFormat::Sql)]
        format: ExportFormat,

        /// Target SQL dialect
        #[arg(long, value_enum, default_value_t = CliDialect::Postgres)]
        dialect: CliDialect,

        /// Append `INSERT` statements for the `Records` blocks (except those marked `[example]`)
        #[arg(long)]
        with_records: bool,

        /// Optional output file path (writes to stdout if omitted)
        #[arg(short, long, value_name = "OUTPUT")]
        output: Option<PathBuf>,

        /// Overwrite an existing output file.
        #[arg(long, requires = "output")]
        force: bool,
    },
    /// Generate static navigable documentation (HTML or Markdown) from a .dbml file
    Docs {
        /// Path to the input .dbml file
        #[arg(value_name = "FILE")]
        file: PathBuf,

        /// Documentation format (`html` or `md`)
        #[arg(long, value_enum, default_value_t = DocsFormat::Html)]
        format: DocsFormat,

        /// Output file or directory path (writes to stdout if omitted)
        #[arg(short, long, value_name = "OUTPUT")]
        output: Option<PathBuf>,

        /// Optional documentation title (defaults to the input filename)
        #[arg(long)]
        title: Option<String>,

        /// Overwrite an existing output file
        #[arg(long, requires = "output")]
        force: bool,
    },
    /// Compare two .dbml files, or a .dbml file with a live database (`--against`).
    ///
    /// Exit code: 0 when nothing changes in a database, 1 when something does (like `diff`),
    /// 2 on errors (unreadable file, DBML syntax error, failed connection, unsupported database).
    /// Notes, colors and aliases are printed but do not change the exit code.
    Diff {
        /// Baseline .dbml file
        #[arg(value_name = "OLD")]
        old: PathBuf,

        /// .dbml file to compare against the baseline
        #[arg(
            value_name = "NEW",
            required_unless_present = "against",
            conflicts_with = "against"
        )]
        new: Option<PathBuf>,

        /// Output format (`text`, `json` or `sql`)
        #[arg(long, value_enum, default_value_t = DiffFormat::Text)]
        format: DiffFormat,

        /// With --format sql: target SQL dialect (with --against, the database decides)
        #[arg(long, value_enum, conflicts_with = "against")]
        dialect: Option<CliDialect>,

        /// With --format sql: declare a rename, `table=table` or `table.column=table.column`
        /// (repeatable). Without it, a renamed object is dropped and created again.
        #[arg(long = "rename", value_name = "OLD=NEW")]
        renames: Vec<dbml_analysis::migration::RenameHint>,

        /// With --format sql: print the script that undoes the migration
        #[arg(long)]
        down: bool,

        /// Compare OLD with a live database (read-only). Takes the same URLs as `import --url`;
        /// keep the password out of it with `--password-stdin` or `DBML_PASSWORD`. With
        /// --format sql, prints the migration that brings the database to the state of OLD.
        #[arg(long, value_name = "URL")]
        against: Option<String>,

        /// With --against: only compare this schema (repeatable). Default: the ones OLD uses.
        #[arg(long = "schema", value_name = "SCHEMA", requires = "against")]
        schemas: Vec<String>,

        /// With --against: read the password from the first line of stdin
        #[arg(long, requires = "against")]
        password_stdin: bool,

        /// With --against: TLS mode (`auto`, `verify`, `require`, `disable`)
        #[arg(long, value_enum, default_value_t = CliTlsMode::Auto, requires = "against")]
        tls: CliTlsMode,
    },
    /// Import a SQL DDL file, or the live catalog of a database (`--url`), into DBML
    Import {
        /// Path to the input .sql file
        #[arg(
            value_name = "FILE",
            required_unless_present = "url",
            conflicts_with = "url"
        )]
        file: Option<PathBuf>,

        /// Source SQL dialect (required with FILE)
        #[arg(long, value_enum, required_unless_present = "url")]
        dialect: Option<ImportDialect>,

        /// Read the schema from a live database (read-only): `postgres://`, `mysql://`,
        /// `sqlserver://` (add `?trustServerCertificate=true` for self-signed certificates) or a
        /// SQLite file path / `sqlite:` URL. Oracle is not available yet. The password is never
        /// printed; keep it out of the URL with `--password-stdin` or `DBML_PASSWORD`.
        #[arg(long, value_name = "URL")]
        url: Option<String>,

        /// With --url: only read this schema (repeatable). Default: every user schema.
        #[arg(long = "schema", value_name = "SCHEMA", requires = "url")]
        schemas: Vec<String>,

        /// With --url: read the password from the first line of stdin
        #[arg(long, requires = "url")]
        password_stdin: bool,

        /// With --url: TLS mode (`auto`, `verify`, `require`, `disable`)
        #[arg(long, value_enum, default_value_t = CliTlsMode::Auto, requires = "url")]
        tls: CliTlsMode,

        /// With --url: keep the real names of foreign keys, indexes and unique constraints, so the
        /// output can be compared with a model
        #[arg(long, requires = "url")]
        constraint_names: bool,

        /// With --url: only test the connection and print `{"server":..,"schemas":[..]}` as JSON
        #[arg(long, requires = "url")]
        test: bool,

        /// With FILE: a base .dbml document. Foreign keys may point at its tables, which are
        /// not repeated in the output (same as importing in Insert mode)
        #[arg(
            long = crate::constants::IMPORT_INTO_FLAG,
            value_name = "BASE_DBML",
            conflicts_with = "url"
        )]
        into: Option<PathBuf>,

        /// Optional output .dbml file path (writes to stdout if omitted)
        #[arg(short, long, value_name = "OUTPUT")]
        output: Option<PathBuf>,

        /// Overwrite the output file if it already exists
        #[arg(long)]
        force: bool,
    },
    /// WebRTC sidecar for the VS Code extension (secrets via stdin, JSON events on stdout)
    #[command(name = "rtc-edge", hide = true)]
    RtcEdge,
    /// ACP agent for the VS Code extension (JSON lines on stdin/stdout, see ADR 0015)
    #[command(name = crate::constants::ACP_BRIDGE_SUBCOMMAND, hide = true)]
    AcpBridge {
        /// Workspace folder the agent may read and write
        #[arg(long, value_name = "DIR")]
        root: PathBuf,
    },
    /// Start a stateless, zero-knowledge E2EE WebSocket relay for Live Collaborative Rooms
    Relay {
        /// Bind address
        #[arg(long, default_value = "0.0.0.0")]
        host: String,

        /// Relay HTTP/WebSocket port
        #[arg(short, long, default_value_t = crate::constants::DEFAULT_RELAY_PORT)]
        port: u16,

        /// Optional Bearer secret required on `POST /api/relay/rooms`
        #[arg(
            long,
            env = crate::constants::ENV_RELAY_SECRET,
            value_name = "SECRET",
            hide_env_values = true
        )]
        secret: Option<String>,

        /// Maximum concurrent active rooms held in memory
        #[arg(long, default_value_t = crate::constants::DEFAULT_RELAY_MAX_ROOMS)]
        max_rooms: usize,

        /// Trust the last IP in `X-Forwarded-For` (the one appended by the immediate proxy) as the
        /// client IP (per-IP limits). Enable only behind a reverse proxy that appends this header.
        #[arg(long, env = crate::constants::ENV_RELAY_TRUST_PROXY)]
        trust_proxy: bool,
    },
}

pub struct RunConfig {
    pub file: PathBuf,
    pub port: u16,
    pub host: String,
    pub no_open: bool,
    pub no_watch: bool,
    pub exposure: ExposureArgs,
    pub share: ShareArgs,
}

/// Alvo do servidor, por prioridade: argumento > sessão anterior (se ainda existe) > diretório atual.
///
/// Sem argumento e sem sessão válida o servidor abre a pasta atual como workspace (mesmo sem
/// nenhum `.dbml`), então `dbml run` nunca exige um arquivo.
fn resolve_target(
    file: Option<PathBuf>,
    last_target: Option<PathBuf>,
    current_dir: impl FnOnce() -> std::io::Result<PathBuf>,
) -> anyhow::Result<PathBuf> {
    if let Some(file) = file {
        return Ok(file);
    }
    if let Some(previous) = last_target.filter(|p| p.exists()) {
        return Ok(previous);
    }
    current_dir().context("Could not determine the current directory; pass a .dbml file or folder")
}

/// Tamanho mínimo de um token fixo (`--token`/`DBML_TOKEN`).
pub const MIN_FIXED_TOKEN_LEN: usize = 16;

impl Cli {
    /// Resolves CLI flags and fallback session target into a [`RunConfig`].
    ///
    /// # Errors
    ///
    /// Returns an error if the flags are invalid or the current directory cannot be read.
    pub fn resolve_config(self) -> anyhow::Result<RunConfig> {
        let (file, port, host, no_open, no_watch, exposure, share) = match self.command {
            Some(
                Commands::Run {
                    file,
                    port,
                    host,
                    no_open,
                    no_watch,
                    exposure,
                    share,
                }
                | Commands::Serve {
                    file,
                    port,
                    host,
                    no_open,
                    no_watch,
                    exposure,
                    share,
                },
            ) => (file, port, host, no_open, no_watch, exposure, share),
            Some(Commands::Export { .. }) => {
                anyhow::bail!("export command should be handled before starting the web server")
            }
            Some(Commands::Docs { .. }) => {
                anyhow::bail!("docs command should be handled before starting the web server")
            }
            Some(Commands::Diff { .. }) => {
                anyhow::bail!("diff command should be handled before starting the web server")
            }
            Some(Commands::Import { .. }) => {
                anyhow::bail!("import command should be handled before starting the web server")
            }
            Some(Commands::Relay { .. }) => {
                anyhow::bail!("relay command should be handled before starting the web server")
            }
            Some(Commands::RtcEdge) => {
                anyhow::bail!("rtc-edge command should be handled before starting the web server")
            }
            Some(Commands::AcpBridge { .. }) => {
                anyhow::bail!("acp-bridge command should be handled before starting the web server")
            }
            None => (
                self.file,
                self.port,
                self.host,
                self.no_open,
                self.no_watch,
                self.exposure,
                self.share,
            ),
        };

        let resolved_file = resolve_target(
            file,
            crate::session::load().last_target,
            std::env::current_dir,
        )?;

        anyhow::ensure!(
            exposure.max_connections != Some(0),
            "--max-connections/DBML_MAX_CONNECTIONS must be at least 1"
        );
        if let Some(token) = &exposure.token {
            anyhow::ensure!(
                token.len() >= MIN_FIXED_TOKEN_LEN,
                "--token/DBML_TOKEN needs at least {MIN_FIXED_TOKEN_LEN} characters"
            );
            anyhow::ensure!(
                token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b)),
                "--token/DBML_TOKEN accepts only A-Z a-z 0-9 - _ . ~"
            );
        }

        Ok(RunConfig {
            file: resolved_file,
            port,
            host,
            no_open,
            no_watch,
            exposure,
            share,
        })
    }
}

#[cfg(test)]
mod tests;
