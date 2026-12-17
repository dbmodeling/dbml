//! View-model for the "Conectar ao banco…" modal (parity with `connect-db.ts` on the web).

use db_introspect::saved::{
    ConnectionId, GroupId, SavedConnection, SavedConnections, find_duplicate, has_name_clash,
    needs_weak_tls_warning, suggest_name,
};
use db_introspect::{ConnectionParams, Dialect, Options, Secret, TlsMode, UrlErrorCode, mask_url};
use std::sync::OnceLock;
use std::time::Duration;

/// Runtime tokio compartilhado entre chamadas de introspecção (#115).
fn introspect_runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    static RT: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    match RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(crate::constants::INTROSPECT_WORKER_THREADS)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
    }) {
        Ok(rt) => Ok(rt),
        Err(e) => Err(e.clone()),
    }
}

/// Where the connection attempt is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Nothing attempted yet.
    Idle,
    /// A background introspection is running.
    Connecting,
    /// The last attempt failed; the message never contains the password.
    Failed(String),
    /// The last "Testar conexão" succeeded; the message names the server and the schemas.
    Tested(String),
    /// DBML was generated and can be applied.
    Ready,
}

/// Which side of the form the user edited last: it decides the direction of the sync, so a
/// field edit rewrites the connection string and a string edit fills the fields, never both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditOrigin {
    /// A form field (host, port, database, user, password, file, TLS or engine).
    Fields,
    /// The "Connection string" field.
    String,
}

/// Text of the form fields that go into the connection string (never the password).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormFields {
    pub host: String,
    pub port: String,
    pub database: String,
    pub user: String,
    pub path: String,
}

/// What a valid string edit asks the dialog to do with the password field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StringApplied {
    /// `None`: keep the password field (the string had the `***` marker or is a SQLite path);
    /// `Some(p)`: write `p` into it. Handed straight to the widget, never stored in the model.
    pub password: Option<Secret>,
}

/// One entry of the engine dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineItem {
    pub dialect: Dialect,
    pub label: &'static str,
    pub enabled: bool,
    pub checked: bool,
}

/// One entry of the Schemas dropdown (filtered by the typed text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaOption {
    pub name: String,
    pub selected: bool,
}

/// Engines of the dropdown, in order; Oracle is listed but has no introspector yet.
const ENGINES: [(Dialect, &str, bool); 5] = [
    (Dialect::Postgres, "PostgreSQL", true),
    (Dialect::Mysql, "MySQL", true),
    (Dialect::SqlServer, "SQL Server", true),
    (Dialect::Sqlite, "SQLite", true),
    (Dialect::Oracle, "Oracle (em breve)", false),
];

/// Entries of the engine dropdown with the current one checked.
#[must_use]
pub fn engine_menu(current: Dialect) -> Vec<EngineItem> {
    ENGINES
        .iter()
        .map(|&(dialect, label, enabled)| EngineItem {
            dialect,
            label: crate::i18n::t(label),
            enabled,
            checked: dialect == current,
        })
        .collect()
}

/// Label of `dialect` in the dropdown trigger.
#[must_use]
pub fn engine_label(dialect: Dialect) -> &'static str {
    ENGINES
        .iter()
        .find(|(d, _, _)| *d == dialect)
        .map_or("", |(_, label, _)| crate::i18n::t(label))
}

/// Short inline message for a connection string that could not be read (pt-BR source text,
/// translated by `i18n`).
#[must_use]
pub fn url_error_text(code: UrlErrorCode) -> &'static str {
    crate::i18n::t(match code {
        UrlErrorCode::Empty => "Informe a connection string.",
        UrlErrorCode::UnknownScheme => {
            "Esquema desconhecido. Use postgres://, mysql://, sqlserver:// ou um arquivo SQLite."
        }
        UrlErrorCode::UnsupportedEngine => "Este banco ainda não é suportado.",
        UrlErrorCode::Malformed => {
            "Connection string malformada. Formato: esquema://usuário:senha@host:porta/banco."
        }
        UrlErrorCode::MissingHost => "Informe o host na connection string.",
        UrlErrorCode::InvalidPort => "Porta inválida. Use um número de 1 a 65535.",
    })
}

/// URL of `params`; without a user (`to_url` requires one) it still shows scheme, host, port,
/// database and TLS so the string follows the form from the first keystroke.
fn compose(params: &ConnectionParams) -> Option<String> {
    if params.dialect == Dialect::Sqlite || !params.user.trim().is_empty() {
        return params.to_url().ok();
    }
    let mut stub = params.clone();
    crate::constants::CONN_USER_STUB.clone_into(&mut stub.user);
    let url = stub.to_url().ok()?;
    let (scheme, rest) = url.split_once(crate::constants::CONN_SCHEME_SEP)?;
    let rest = rest.strip_prefix(crate::constants::CONN_USER_STUB)?;
    let rest = rest.strip_prefix('@').unwrap_or(rest);
    Some(format!(
        "{scheme}{}{rest}",
        crate::constants::CONN_SCHEME_SEP
    ))
}

/// State shared between the modal and the background task. The password lives only in its input
/// widget: methods that need it take it as an argument, and nothing here stores or prints it.
#[derive(Debug, Clone)]
pub struct ConnectModel {
    pub dialect: Dialect,
    pub trust_cert: bool,
    pub tls: TlsMode,
    pub status: Status,
    pub dbml: String,
    pub warnings: Vec<String>,
    pub tables: usize,
    pub confirm_replace: bool,
    /// Aberto por "Comparar com banco": compara em vez de importar.
    pub compare: bool,
    /// Last valid values of the fields that make up the connection string.
    pub fields: FormFields,
    /// Connection string of `fields`, always with the password masked (safe to keep and log).
    pub url: String,
    /// Whether the password field is non-empty (decides where the `***` marker goes).
    pub has_password: bool,
    pub origin: EditOrigin,
    /// Why the text of the string field could not be read; the fields keep their last values.
    pub url_error: Option<UrlErrorCode>,
    /// Password shown in the field and in the string. Never persisted; hidden on every open.
    pub revealed: bool,
    /// Engine dropdown open (controlled so the arrow key can open it).
    pub engine_menu_open: bool,
    /// Bumped on every keystroke in the string field; a debounced parse runs only if it is
    /// still the latest one.
    pub string_edit_seq: u64,
    /// Technical driver error details expanded in the dialog.
    pub show_error_details: bool,
    /// When editing an existing saved connection, its identifier.
    pub editing_id: Option<ConnectionId>,
    /// Optimistic-concurrency revision of the saved connection being edited.
    pub editing_rev: u64,
    /// User-typed display name (empty falls back to live `suggest_name`).
    pub name: String,
    /// Selected group id (`None` = Ungrouped / "Sem grupo").
    pub group_id: Option<GroupId>,
    /// Whether the user opted in to store the password in the OS keychain (unchecked by default).
    pub save_password: bool,
    /// Cached availability of the OS keychain in this session.
    pub keychain_available: bool,
    /// Group dropdown open state.
    pub group_menu_open: bool,
    /// Inline "New group…" input visible inside the dialog.
    pub creating_group: bool,
    /// Inline confirmation shown after saving (`Salvo em {grupo}`).
    pub saved_notice: Option<String>,
    /// D5: `password_saved` was true, but the vault had no entry for this connection.
    pub password_missing_notice: bool,
    /// Ticket 12: destination changed after password was saved, so the old secret was invalidated.
    pub target_changed_notice: bool,
    /// Authentication failed on a saved connection: offer "Atualizar senha salva".
    pub password_rejected: bool,
    /// Checkbox "Atualizar senha salva" checked (only writes to vault after connect succeeds).
    pub update_saved_password: bool,
    /// Selected schemas (chips), in the order the user picked them; empty = every schema.
    pub schemas: Vec<String>,
    /// Schemas returned by the last successful Test/Connect; discarded when the target changes.
    pub available_schemas: Vec<String>,
    /// Schemas dropdown open (only with a loaded list).
    pub schema_menu_open: bool,
    /// Highlighted option of the Schemas dropdown, as an index into [`Self::schema_options`].
    pub schema_highlight: Option<usize>,
}

impl ConnectModel {
    #[must_use]
    pub const fn new(dialect: Dialect) -> Self {
        Self {
            dialect,
            trust_cert: false,
            tls: TlsMode::Auto,
            status: Status::Idle,
            dbml: String::new(),
            warnings: Vec::new(),
            tables: 0,
            confirm_replace: false,
            compare: false,
            fields: FormFields {
                host: String::new(),
                port: String::new(),
                database: String::new(),
                user: String::new(),
                path: String::new(),
            },
            url: String::new(),
            has_password: false,
            origin: EditOrigin::Fields,
            url_error: None,
            revealed: false,
            engine_menu_open: false,
            string_edit_seq: 0,
            show_error_details: false,
            editing_id: None,
            editing_rev: 0,
            name: String::new(),
            group_id: None,
            save_password: false,
            keychain_available: true,
            group_menu_open: false,
            creating_group: false,
            saved_notice: None,
            password_missing_notice: false,
            target_changed_notice: false,
            password_rejected: false,
            update_saved_password: false,
            schemas: Vec::new(),
            available_schemas: Vec::new(),
            schema_menu_open: false,
            schema_highlight: None,
        }
    }

    /// Initializes a dialog model in edit mode from a [`SavedConnection`].
    #[must_use]
    pub fn from_saved(conn: &SavedConnection, compare: bool, keychain_available: bool) -> Self {
        let mut m = Self::new(conn.dialect);
        m.compare = compare;
        m.editing_id = Some(conn.id.clone());
        m.editing_rev = conn.rev;
        m.name.clone_from(&conn.name);
        m.group_id.clone_from(&conn.group);
        m.save_password = conn.password_saved && keychain_available;
        m.keychain_available = keychain_available;
        m.trust_cert = conn.trust_server_certificate;
        m.tls = conn.tls;
        m.fields = FormFields {
            host: conn.host.clone(),
            port: conn.port.map_or_else(String::new, |p| p.to_string()),
            database: conn.database.clone(),
            user: conn.user.clone(),
            path: conn.path.clone(),
        };
        m.schemas.clone_from(&conn.schemas);
        let _ = m.refresh_url("");
        m
    }

    /// Initializes a dialog model prefilled from an unsaved [`ConnectionParams`] (e.g. post-connect
    /// toast or "Salvar conexão atual").
    #[must_use]
    pub fn from_unsaved_params(params: &ConnectionParams, keychain_available: bool) -> Self {
        let mut m = Self::new(params.dialect);
        m.keychain_available = keychain_available;
        m.trust_cert = params.trust_server_certificate;
        m.tls = params.tls;
        m.fields = FormFields {
            host: params.host.clone(),
            port: params.port.map_or_else(String::new, |p| p.to_string()),
            database: params.database.clone(),
            user: params.user.clone(),
            path: params.path.clone(),
        };
        let _ = m.refresh_url("");
        m
    }

    /// Returns `true` when the dialog is editing an existing saved connection.
    #[must_use]
    pub const fn is_edit_mode(&self) -> bool {
        self.editing_id.is_some()
    }

    /// Live suggested name computed from current form fields (`user@host/db` or SQLite file name).
    #[must_use]
    pub fn suggested_name(&self) -> String {
        suggest_name(&self.params(""))
    }

    /// Effective name to persist: user-entered name if non-empty, otherwise [`Self::suggested_name`].
    #[must_use]
    pub fn resolved_name(&self) -> String {
        let trimmed = self.name.trim();
        if trimmed.is_empty() {
            let suggested = self.suggested_name();
            if suggested.trim().is_empty() {
                engine_label(self.dialect).to_owned()
            } else {
                suggested
            }
        } else {
            trimmed.to_owned()
        }
    }

    /// Dialog title respecting edit mode vs compare vs connect (D9/D10).
    #[must_use]
    pub fn dialog_title(&self) -> String {
        if self.is_edit_mode() {
            crate::i18n::t("Editar conexão · {}").replace("{}", &self.resolved_name())
        } else if self.compare {
            crate::i18n::t("Comparar com banco de dados").to_owned()
        } else {
            crate::i18n::t("Conectar ao banco").to_owned()
        }
    }

    /// Builds a [`SavedConnection`] snapshot from the current form fields (never stores password).
    ///
    /// # Errors
    ///
    /// Returns [`db_introspect::saved::SavedError`] if the selected dialect cannot be saved (Oracle).
    pub fn to_saved_connection(
        &self,
        id: ConnectionId,
        schemas: Vec<String>,
        password_saved: bool,
    ) -> Result<SavedConnection, db_introspect::saved::SavedError> {
        let mut conn = SavedConnection::from_params(
            &self.params(""),
            id,
            self.resolved_name(),
            self.group_id.clone(),
        )?;
        conn.schemas = schemas;
        conn.password_saved = password_saved && self.dialect != Dialect::Sqlite;
        conn.rev = self.editing_rev;
        Ok(conn)
    }

    /// Transitions the dialog into edit mode after a successful Save / Save as new (D9).
    pub fn mark_saved(&mut self, id: ConnectionId, rev: u64, group_label: &str) {
        self.editing_id = Some(id);
        self.editing_rev = rev;
        self.saved_notice = Some(crate::i18n::t("Salvo em {}").replace("{}", group_label));
    }

    /// Non-blocking duplicate detection against `saved` (excluding the connection being edited).
    #[must_use]
    pub fn duplicate_in<'a>(&self, saved: &'a SavedConnections) -> Option<&'a SavedConnection> {
        find_duplicate(saved, &self.params(""), self.editing_id.as_ref())
    }

    /// Non-blocking name repeat warning inside the currently chosen group.
    #[must_use]
    pub fn has_name_clash_in(&self, saved: &SavedConnections) -> bool {
        let trimmed = self.name.trim();
        if trimmed.is_empty() {
            return false;
        }
        has_name_clash(
            saved,
            trimmed,
            self.group_id.as_ref(),
            self.editing_id.as_ref(),
        )
    }

    /// Returns `true` when the current form points to a remote host with weak TLS (ticket 14).
    #[must_use]
    pub fn needs_weak_tls_warning(&self) -> bool {
        let Ok(candidate) =
            self.to_saved_connection(ConnectionId::new("preview"), Vec::new(), self.save_password)
        else {
            return false;
        };
        needs_weak_tls_warning(&candidate)
    }

    /// Detects whether an error message represents an authentication/password rejection.
    #[must_use]
    pub fn is_auth_rejection(message: &str) -> bool {
        let lower = message.to_ascii_lowercase();
        [
            "authenticat",
            "login failed",
            "access denied for user",
            "password",
            "28p01",
            "18456",
        ]
        .iter()
        .any(|needle| lower.contains(needle))
    }

    /// Engine picked in the dropdown: keeps every typed value and hides the password again.
    pub fn set_dialect(&mut self, dialect: Dialect) {
        self.dialect = dialect;
        self.revealed = false;
        self.engine_menu_open = false;
        self.origin = EditOrigin::Fields;
        self.reset_result();
        self.discard_schema_list();
    }

    /// The loaded schema list no longer describes the target: drop it (the chips stay).
    pub fn discard_schema_list(&mut self) {
        self.available_schemas.clear();
        self.close_schema_menu();
    }

    /// Whether Test/Connect already returned the server's schemas.
    #[must_use]
    pub fn has_schema_list(&self) -> bool {
        !self.available_schemas.is_empty()
    }

    /// Selects `name` if it is not a chip yet, otherwise removes it.
    pub fn toggle_schema(&mut self, name: &str) {
        if self.schemas.iter().any(|s| s == name) {
            self.remove_schema(name);
        } else {
            self.schemas.push(name.to_owned());
        }
    }

    pub fn remove_schema(&mut self, name: &str) {
        self.schemas.retain(|s| s != name);
    }

    /// Backspace on the empty input: removes (and returns) the last chip.
    pub fn remove_last_schema(&mut self) -> Option<String> {
        self.schemas.pop()
    }

    /// Typed or pasted text becomes chips (split on commas, trimmed, without repeats).
    /// Returns whether the text had any name, so the caller knows to clear the input.
    pub fn add_schema_text(&mut self, text: &str) -> bool {
        let parsed = parse_schemas(text);
        let any = !parsed.is_empty();
        for name in parsed {
            if !self.schemas.contains(&name) {
                self.schemas.push(name);
            }
        }
        any
    }

    /// Loaded schemas containing `query` (case-insensitive), with their selection state.
    #[must_use]
    pub fn schema_options(&self, query: &str) -> Vec<SchemaOption> {
        let needle = query.trim().to_lowercase();
        self.available_schemas
            .iter()
            .filter(|s| needle.is_empty() || s.to_lowercase().contains(&needle))
            .map(|s| SchemaOption {
                name: s.clone(),
                selected: self.schemas.contains(s),
            })
            .collect()
    }

    /// A chip the loaded list does not have (shown muted); never flagged without a list.
    #[must_use]
    pub fn schema_not_found(&self, name: &str) -> bool {
        self.has_schema_list() && !self.available_schemas.iter().any(|s| s == name)
    }

    /// Focus/click on the field: opens the dropdown when there is a list to show.
    pub fn open_schema_menu(&mut self) {
        if self.has_schema_list() && !self.schema_menu_open {
            self.schema_menu_open = true;
            self.schema_highlight = None;
        }
    }

    pub fn close_schema_menu(&mut self) {
        self.schema_menu_open = false;
        self.schema_highlight = None;
    }

    /// The typed text changed: the highlight no longer points at the same option.
    pub fn schema_query_changed(&mut self) {
        self.schema_highlight = None;
        self.open_schema_menu();
    }

    /// `↑`/`↓` in the field: moves the highlight through the filtered options, wrapping around.
    pub fn move_schema_highlight(&mut self, delta: isize, query: &str) {
        self.open_schema_menu();
        let n = self.schema_options(query).len();
        if n == 0 {
            self.schema_highlight = None;
            return;
        }
        let next = match self.schema_highlight {
            None if delta < 0 => n - 1,
            None => 0,
            Some(i) => {
                let n = n.cast_signed();
                (i.cast_signed() + delta).rem_euclid(n).cast_unsigned()
            }
        };
        self.schema_highlight = Some(next);
    }

    /// `Enter` in the field: toggles the highlighted option, or turns the typed text into chips.
    /// Returns whether the input should be cleared.
    pub fn commit_schema_input(&mut self, query: &str) -> bool {
        let highlighted = self
            .schema_menu_open
            .then_some(self.schema_highlight)
            .flatten()
            .and_then(|i| self.schema_options(query).into_iter().nth(i));
        if let Some(option) = highlighted {
            self.toggle_schema(&option.name);
            return true;
        }
        self.add_schema_text(query)
    }

    /// Dialog closed: nothing of the reveal state survives.
    pub fn close(&mut self) {
        self.revealed = false;
        self.engine_menu_open = false;
        self.show_error_details = false;
    }

    pub fn toggle_error_details(&mut self) {
        self.show_error_details = !self.show_error_details;
    }

    pub fn toggle_reveal(&mut self) {
        self.revealed = !self.revealed;
    }

    /// Form fields plus `password` (read from its widget at the moment of use).
    #[must_use]
    pub fn params(&self, password: &str) -> ConnectionParams {
        let mut p = ConnectionParams::new(self.dialect);
        p.host.clone_from(&self.fields.host);
        p.port = self.fields.port.trim().parse().ok();
        p.database.clone_from(&self.fields.database);
        p.user.clone_from(&self.fields.user);
        p.password = Secret::new(password);
        p.path.clone_from(&self.fields.path);
        p.trust_server_certificate = self.trust_cert;
        p.tls = self.tls;
        p
    }

    /// Default port of the engine, shown as the port placeholder.
    #[must_use]
    pub fn port_placeholder(&self) -> String {
        ConnectionParams::default_port(self.dialect).map_or_else(String::new, |p| p.to_string())
    }

    /// The connection string as the string field shows it: masked unless the password is
    /// revealed (or empty).
    #[must_use]
    pub fn display_url(&self, password: &str) -> String {
        let url = compose(&self.params(password)).unwrap_or_default();
        if self.revealed || password.is_empty() || url.is_empty() {
            url
        } else {
            mask_url(&url)
        }
    }

    /// What "Copiar" puts on the clipboard: the same masked text unless the password is revealed.
    #[must_use]
    pub fn copy_text(&self, password: &str) -> String {
        self.display_url(password)
    }

    /// A field changed: keep its values and return the string to show.
    pub fn edit_fields(&mut self, fields: FormFields, password: &str) -> String {
        // alvo mudou depois de conectar: o DBML lido não vale mais (volta o botão Conectar)
        if fields != self.fields {
            if self.status == Status::Ready {
                self.reset_result();
            }
            if targets_differ(&fields, &self.fields) {
                self.discard_schema_list();
            }
        }
        self.fields = fields;
        self.refresh_url(password)
    }

    /// Engine, TLS or certificate changed: rewrite the string from the current fields.
    pub fn refresh_url(&mut self, password: &str) -> String {
        self.origin = EditOrigin::Fields;
        self.url_error = None;
        self.has_password = !password.is_empty();
        self.url = self.masked_url();
        self.display_url(password)
    }

    fn masked_url(&self) -> String {
        let stub = if self.has_password {
            crate::constants::CONN_PASSWORD_STUB
        } else {
            ""
        };
        let url = compose(&self.params(stub)).unwrap_or_default();
        if self.has_password && !url.is_empty() {
            mask_url(&url)
        } else {
            url
        }
    }

    /// The string field changed: fill the fields (engine and TLS included) or, if the text cannot
    /// be read, keep the last valid fields and remember the error.
    ///
    /// # Errors
    ///
    /// Returns the code of the problem, also kept in `url_error`.
    pub fn edit_string(&mut self, text: &str) -> Result<StringApplied, UrlErrorCode> {
        self.origin = EditOrigin::String;
        let parsed = match ConnectionParams::from_url(text) {
            Ok(parsed) => parsed,
            Err(e) => {
                self.url_error = Some(e.code());
                return Err(e.code());
            }
        };
        self.url_error = None;
        let p = parsed.params;
        let before = self.fields.clone();
        if p.dialect != self.dialect {
            self.dialect = p.dialect;
            self.reset_result();
            self.discard_schema_list();
        }
        let password = if p.dialect == Dialect::Sqlite {
            // only the file comes from a path: the network fields stay for a later switch back
            self.fields.path = p.path;
            None
        } else {
            self.fields.host = p.host;
            self.fields.port = p.port.map_or_else(String::new, |n| n.to_string());
            self.fields.database = p.database;
            self.fields.user = p.user;
            self.tls = p.tls;
            self.trust_cert = p.trust_server_certificate;
            if parsed.password_masked {
                None
            } else {
                self.has_password = !p.password.is_empty();
                Some(p.password)
            }
        };
        if targets_differ(&before, &self.fields) {
            self.discard_schema_list();
        }
        self.url = self.masked_url();
        Ok(StringApplied { password })
    }

    pub fn reset_result(&mut self) {
        self.status = Status::Idle;
        self.dbml.clear();
        self.warnings.clear();
        self.tables = 0;
        self.confirm_replace = false;
        self.show_error_details = false;
    }

    /// Result of "Testar conexão": no DBML is produced, so nothing can be applied; the schemas
    /// returned feed the Schemas dropdown.
    pub fn finish_test(&mut self, result: Result<db_introspect::TestOutcome, String>) {
        self.dbml.clear();
        self.warnings.clear();
        self.tables = 0;
        self.confirm_replace = false;
        self.show_error_details = false;
        self.status = match result {
            Ok(out) => {
                let msg = summarize_test(&out.server, &out.schemas);
                self.available_schemas = out.schemas;
                Status::Tested(msg)
            }
            Err(msg) => Status::Failed(msg),
        };
    }

    pub fn finish(&mut self, result: Result<Generated, String>) {
        self.confirm_replace = false;
        self.show_error_details = false;
        match result {
            Ok(g) => {
                self.revealed = false;
                self.dbml = g.dbml;
                self.warnings = g.warnings;
                self.tables = g.tables;
                self.available_schemas = g.available_schemas;
                self.status = Status::Ready;
            }
            Err(msg) => {
                self.dbml.clear();
                self.warnings.clear();
                self.tables = 0;
                self.status = Status::Failed(msg);
            }
        }
    }

    /// Inline message for the string field, if its text could not be read.
    #[must_use]
    pub fn url_error_text(&self) -> Option<&'static str> {
        self.url_error.map(url_error_text)
    }

    #[must_use]
    pub fn can_apply(&self) -> bool {
        self.status == Status::Ready && !self.dbml.trim().is_empty()
    }

    /// Replace the document or append the generated tables after the existing text.
    #[must_use]
    pub fn build_merged_source(&self, existing: &str, replace: bool) -> String {
        if replace || existing.trim().is_empty() {
            return self.dbml.clone();
        }
        format!("{}\n\n{}", existing.trim_end(), self.dbml)
    }
}

/// Whether two field sets point at different servers/databases (the schema list depends on it).
fn targets_differ(a: &FormFields, b: &FormFields) -> bool {
    a.host != b.host || a.port != b.port || a.database != b.database || a.user != b.user
}

/// Successful introspection.
#[derive(Debug, Clone)]
pub struct Generated {
    pub dbml: String,
    pub warnings: Vec<String>,
    pub tables: usize,
    /// Every user schema of the server (feeds the Schemas dropdown).
    pub available_schemas: Vec<String>,
}

/// Builds the URL, reads the catalog on a private tokio runtime (sqlx needs one; GPUI's executor
/// is not tokio) and returns DBML. Blocking: call from a background thread.
pub fn introspect_blocking(
    params: &ConnectionParams,
    schemas: Vec<String>,
    constraint_names: bool,
) -> Result<Generated, String> {
    let url = params.to_url().map_err(|e| e.to_string())?;
    let rt = introspect_runtime()?;
    let options = Options {
        schemas,
        timeout_secs: Duration::from_secs(crate::constants::INTROSPECT_TIMEOUT_SECS).as_secs(),
        constraint_names,
    };
    let outcome = rt
        .block_on(Box::pin(db_introspect::introspect_with(&url, &options)))
        .map_err(|e| e.to_string())?;
    let tables = dbml_analysis::analyze(&outcome.dbml).tables.len();
    if tables == 0 {
        return Err(crate::i18n::t(
            "Conectado, mas nenhuma tabela foi encontrada. Verifique o banco e o schema.",
        )
        .into());
    }
    Ok(Generated {
        dbml: outcome.dbml,
        warnings: outcome.warnings,
        tables,
        available_schemas: outcome.available_schemas,
    })
}

/// Connects and runs a trivial query (no catalog read); returns the server and its schemas.
/// Blocking: call from a background thread.
pub fn test_blocking(
    params: &ConnectionParams,
    schemas: Vec<String>,
) -> Result<db_introspect::TestOutcome, String> {
    let url = params.to_url().map_err(|e| e.to_string())?;
    let rt = introspect_runtime()?;
    let options = Options {
        schemas,
        ..Options::default()
    };
    rt.block_on(Box::pin(db_introspect::test_connection(&url, &options)))
        .map_err(|e| e.to_string())
}

/// `Conectado a X · 3 schemas` (names go to the Schemas dropdown); `Conectado a X.` without any.
#[must_use]
pub fn summarize_test(server: &str, schemas: &[String]) -> String {
    if schemas.is_empty() {
        return crate::i18n::t("Conectado a {}.").replace("{}", server);
    }
    if let [_] = schemas {
        return crate::i18n::t("Conectado a {} · 1 schema").replace("{}", server);
    }
    crate::i18n::t("Conectado a {} · {} schemas")
        .replacen("{}", server, 1)
        .replacen("{}", &schemas.len().to_string(), 1)
}

/// `"a, b ,,c"` -> `["a", "b", "c"]`.
#[must_use]
pub fn parse_schemas(input: &str) -> Vec<String> {
    input
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests;
