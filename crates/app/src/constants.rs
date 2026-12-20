//! Constantes compartilhadas do aplicativo Desktop (limites de sessão, geometria padrão e IDs de UI).

/// Limite máximo de viewports por arquivo mantidos em `session.json`.
pub const MAX_VIEWPORTS: usize = 64;

/// Posição padrão de fallback quando uma tabela não está no mapa de posições do canvas.
pub const DEFAULT_CARD_POS: (f32, f32) = (0.0, 0.0);

/// Rótulo e IDs dos controles de SSL / TLS no modal "Conectar ao banco".
pub const TLS_FIELD_LABEL: &str = "SSL / TLS";
pub const ID_TLS_TOGGLE: &str = "db-tls-toggle";
pub const ID_TLS_VERIFY_CERT: &str = "db-tls-verify-cert";

/// Dimensões do controle de SSL / TLS no formulário de conexão (em pixels).
pub const TLS_ROW_GAP_PX: f32 = 12.0;
pub const TLS_CTRL_GAP_PX: f32 = 14.0;
pub const TLS_BTN_HEIGHT_PX: f32 = 28.0;
pub const TLS_LABEL_WIDTH_PX: f32 = 96.0;
pub const TLS_LABEL_FONT_PX: f32 = 12.5;
pub const TLS_SWITCH_W_PX: f32 = 34.0;
pub const TLS_SWITCH_H_PX: f32 = 18.0;
pub const TLS_SWITCH_THUMB_PX: f32 = 14.0;
pub const TLS_SWITCH_PAD_PX: f32 = 2.0;
pub const TLS_SWITCH_RADIUS_PX: f32 = 9.0;

/// Connection string do modal "Conectar ao banco": separador do esquema e usuário/senha
/// provisórios usados só para montar a string sem usuário ou sem expor a senha (nunca enviados).
pub const CONN_SCHEME_SEP: &str = "://";
pub const CONN_USER_STUB: &str = "u";
pub const CONN_PASSWORD_STUB: &str = "p";
/// Espera após a última tecla na connection string antes de lê-la (ms).
pub const CONN_STRING_DEBOUNCE_MS: u64 = 150;

/// IDs dos controles do modal "Conectar ao banco".
pub const ID_DB_ENGINE: &str = "db-engine";
pub const ID_DB_ENGINE_MENU: &str = "db-engine-menu";
pub const ID_DB_CONN_COPY: &str = "db-conn-copy";
pub const ID_DB_PASSWORD_REVEAL: &str = "db-password-reveal";
pub const ID_DB_PICK_FILE: &str = "db-pick-file";
pub const ID_DB_STATUS: &str = "db-status";
pub const ID_DB_ERROR_DETAILS_TOGGLE: &str = "db-error-details-toggle";
pub const ID_DB_ERROR_DETAILS: &str = "db-error-details";
pub const ID_DB_USE_TLS_REQUIRE: &str = "db-use-tls-require";
pub const ID_DB_WARNINGS: &str = "db-warn";
pub const ID_DB_TEST: &str = "db-test";
pub const ID_DB_CONNECT: &str = "db-connect";
pub const ID_DB_CANCEL: &str = "db-cancel";
pub const ID_DB_REPLACE: &str = "db-replace";
pub const ID_DB_INSERT: &str = "db-insert";

/// Tecla que também abre o dropdown de banco (além de Enter/Espaço do botão).
pub const KEY_ARROW_DOWN: &str = "down";

/// Geometria do modal "Conectar ao banco" (em pixels).
pub const DB_DIALOG_W_PX: f32 = 600.0;
pub const DB_DIALOG_TOP_PX: f32 = 64.0;
pub const DB_FORM_PAD_X_PX: f32 = 18.0;
pub const DB_FORM_PAD_Y_PX: f32 = 10.0;
pub const DB_FORM_GAP_PX: f32 = 8.0;
pub const DB_FIELD_GAP_PX: f32 = 12.0;
pub const DB_FIELD_LABEL_W_PX: f32 = 96.0;
/// Rótulo da segunda coluna (Porta, Senha) nas linhas duplas.
pub const DB_FIELD_LABEL2_W_PX: f32 = 62.0;
pub const DB_FIELD_LABEL_FONT_PX: f32 = 12.5;
pub const DB_FIELD_H_PX: f32 = 32.0;
pub const DB_FIELD_PAD_X_PX: f32 = 10.0;
pub const DB_FIELD_RADIUS_PX: f32 = 7.0;
pub const DB_PORT_FIELD_W_PX: f32 = 88.0;
pub const DB_CONN_FONT_PX: f32 = 12.0;
pub const DB_ERROR_FONT_PX: f32 = 12.0;
pub const DB_ENGINE_TRIGGER_W_PX: f32 = 200.0;
pub const DB_ENGINE_MENU_W_PX: f32 = 200.0;
pub const DB_STATUS_MAX_H_PX: f32 = 96.0;
pub const DB_STATUS_MARGIN_TOP_PX: f32 = 4.0;
pub const DB_STATUS_PAD_X_PX: f32 = 12.0;
pub const DB_STATUS_PAD_Y_PX: f32 = 10.0;
pub const DB_STATUS_RADIUS_PX: f32 = 8.0;
pub const DB_STATUS_ICON_PX: f32 = 14.0;
pub const DB_ERROR_DETAILS_MAX_H_PX: f32 = 88.0;
pub const DB_ERROR_DETAILS_PAD_X_PX: f32 = 10.0;
pub const DB_ERROR_DETAILS_PAD_Y_PX: f32 = 8.0;
pub const DB_ERROR_DETAILS_FONT_PX: f32 = 11.5;
pub const DB_WARNINGS_MAX_H_PX: f32 = 64.0;
pub const DB_FOOTER_PAD_Y_PX: f32 = 16.0;

/// Campo Schemas em chips e o dropdown inline com a lista do Testar/Conectar (em pixels).
pub const ID_DB_SCHEMAS_FIELD: &str = "db-schemas-field";
pub const ID_DB_SCHEMA_MENU: &str = "db-schema-menu";
pub const ID_DB_SCHEMA_OPTION: &str = "db-schema-option";
pub const ID_DB_SCHEMA_CHIP_REMOVE: &str = "db-schema-chip-remove";
pub const DB_SCHEMA_FIELD_PAD_Y_PX: f32 = 4.0;
pub const DB_SCHEMA_CHIP_H_PX: f32 = 22.0;
pub const DB_SCHEMA_CHIP_PAD_X_PX: f32 = 8.0;
pub const DB_SCHEMA_CHIP_PAD_R_PX: f32 = 4.0;
pub const DB_SCHEMA_CHIP_RADIUS_PX: f32 = 5.0;
pub const DB_SCHEMA_CHIP_GAP_PX: f32 = 6.0;
pub const DB_SCHEMA_CHIP_FONT_PX: f32 = 12.0;
pub const DB_SCHEMA_CHIP_ICON_PX: f32 = 12.0;
/// Largura mínima do input depois dos chips (abaixo disso ele quebra para a linha seguinte).
pub const DB_SCHEMA_INPUT_MIN_W_PX: f32 = 120.0;
pub const DB_SCHEMA_MENU_GAP_PX: f32 = 4.0;
pub const DB_SCHEMA_MENU_PAD_PX: f32 = 4.0;
pub const DB_SCHEMA_MENU_MAX_H_PX: f32 = 168.0;
pub const DB_SCHEMA_OPTION_H_PX: f32 = 26.0;
pub const DB_SCHEMA_OPTION_PAD_X_PX: f32 = 8.0;
pub const DB_SCHEMA_CHECK_PX: f32 = 12.0;

/// Configuração do runtime tokio reutilizado pela introspecção de banco.
pub const INTROSPECT_WORKER_THREADS: usize = 1;
pub const INTROSPECT_TIMEOUT_SECS: u64 = 10;

/// Configuração do log rotativo estruturado do app Desktop (#98).
pub const LOGS_DIR_NAME: &str = "logs";
pub const LOG_FILE_NAME: &str = "db-modeling.log";
pub const LOG_ROTATED_FILE_NAME: &str = "db-modeling.log.1";
pub const MAX_LOG_FILE_BYTES: u64 = 1024 * 1024;
pub const MAX_LOG_LINE_BYTES: usize = 8 * 1024;
/// Nível mais verboso gravado no arquivo de log (`TRACE` fica de fora).
pub const MAX_LOG_LEVEL: tracing::Level = tracing::Level::DEBUG;
pub const LOG_TRUNCATED_SUFFIX: &str = "...[truncated]";

/// Chaves de persistência e limites do tour guiado / modal de novidades em `settings.txt`.
pub const SETTING_ONBOARDING_DONE: &str = "onboarding_done";
pub const SETTING_SAMPLE_SHOWN: &str = "sample_shown";
pub const SETTING_LAST_SEEN_VERSION: &str = "last_seen_version";
pub const MAX_VERSION_LEN: usize = 32;
/// Nome da aba virtual usada ao abrir o esquema de exemplo (`sample.dbml`, #227).
pub const SAMPLE_DOC_NAME: &str = "example.dbml";
/// ID do botão "Ver exemplo" no cabeçalho do painel de arquivos.
pub const ID_PANE_OPEN_SAMPLE: &str = "pane-open-sample";
/// A partir de quantas tabelas o minimapa abre sozinho enquanto o usuário não escolheu (#251;
/// espelha `VIEW_DEFAULTS.MINIMAP_AUTO_MIN_TABLES` do canvas-web).
pub const MINIMAP_AUTO_MIN_TABLES: usize = 12;

/// Variáveis de harness que suprimem o disparo automático do tour/novidades.
pub const ENV_NO_GUIDE: &str = "DBM_NO_GUIDE";
pub const ENV_PRESELECT: &str = "DBM_SELECT";

/// Nomes canônicos das ações rápidas referenciadas em `assets/product-guide.json`.
pub const GUIDE_ACTION_TOGGLE_MINIMAP: &str = "ToggleMinimap";
pub const GUIDE_ACTION_QUICK_SEARCH: &str = "QuickSearch";
pub const GUIDE_ACTION_SHOW_TOUR: &str = "ShowTour";
pub const GUIDE_ACTION_CHECK_FOR_UPDATES: &str = "check-for-updates";

/// Dimensões da geometria do Spotlight Tour e do Modal de Novidades (em pixels).
pub const TOUR_HOLE_PAD_PX: f32 = 6.0;
pub const TOUR_CARD_GAP_PX: f32 = 14.0;
pub const TOUR_CARD_W_PX: f32 = 340.0;
pub const TOUR_CARD_H_PX: f32 = 190.0;
pub const TOUR_VIEWPORT_MARGIN_PX: f32 = 12.0;
pub const TOUR_ARROW_MIN_OFFSET_PX: f32 = 24.0;
pub const TOUR_ARROW_BADGE_SIZE_PX: f32 = 18.0;
pub const TOUR_ARROW_HALF_PX: f32 = 8.0;
pub const TOUR_ARROW_OVERHANG_PX: f32 = 12.0;
pub const TOUR_ARROW_INSET_PX: f32 = 4.0;
pub const TOUR_MIN_VIEWPORT_W_PX: f32 = 320.0;
pub const TOUR_MIN_VIEWPORT_H_PX: f32 = 240.0;
pub const TOUR_BOUNDS_EPSILON_PX: f32 = 0.5;
pub const WHATS_NEW_DIALOG_W_PX: f32 = 560.0;
pub const WHATS_NEW_DIALOG_MAX_H_PX: f32 = 560.0;

/// IDs de UI para criação de tabela associativa (relacionamentos N:N).
pub const ID_CREATE_JUNCTION_BTN: &str = "insp-create-junction";
pub const ID_JUNCTION_CONFIRM_BTN: &str = "insp-junction-confirm";
pub const ID_JUNCTION_CANCEL_BTN: &str = "insp-junction-cancel";
pub const JUNCTION_BTN_HEIGHT_PX: f32 = 30.0;

/// Base do modo Comparar (#18): `git show HEAD:./<arquivo>`.
pub const GIT_BIN: &str = "git";
pub const GIT_HEAD_SPEC_PREFIX: &str = "HEAD:./";
/// Variáveis herdadas (ex.: de hooks do git) que redirecionariam o `git` para outro repositório.
pub const GIT_REPO_ENV_VARS: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_COMMON_DIR",
];
/// `CREATE_NO_WINDOW`: o `git` não abre console no Windows.
#[cfg(windows)]
pub const WIN_CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Geometria do modo Comparar (unidades de mundo do canvas, salvo indicação `_PX`).
/// Espaço entre a linha do cabeçalho e a primeira coluna do cartão (`pt` das linhas).
pub const CARD_ROWS_TOP_PAD: f32 = 4.0;
/// Folga entre cartões fantasma (removidos) e o diagrama atual.
pub const DIFF_GHOST_GAP: f32 = 40.0;
/// Quantos cartões fantasma por fileira, no máximo, abaixo do diagrama.
pub const DIFF_GHOST_PER_ROW: f32 = 4.0;
/// Opacidade dos cartões/linhas fantasma (contexto do que foi removido).
pub const DIFF_GHOST_OPACITY: f32 = 0.55;
/// Opacidade das tabelas, enums e relações inalteradas (o que mudou fica em evidência).
pub const DIFF_UNCHANGED_OPACITY: f32 = 0.5;
/// Fundo das linhas alteradas (alfa sobre a cor do status).
pub const DIFF_ROW_TINT: f32 = 0.14;
/// Halo do cartão alterado (alfa e espessura em px de tela).
pub const DIFF_HALO_ALPHA: f32 = 0.22;
pub const DIFF_HALO_SPREAD_PX: f32 = 3.0;
/// Traço tracejado das relações removidas (px de tela).
pub const DIFF_DASH_PX: f32 = 5.0;
pub const DIFF_DASH_GAP_PX: f32 = 4.0;
pub const DIFF_EDGE_W_PX: f32 = 1.6;
/// Painel de resumo do modo Comparar (px de tela).
pub const DIFF_PANEL_W_PX: f32 = 320.0;
pub const DIFF_PANEL_MAX_H_PX: f32 = 420.0;
pub const DIFF_PANEL_MARGIN_PX: f32 = 12.0;
pub const DIFF_PANEL_PAD_PX: f32 = 10.0;
pub const DIFF_ITEM_H_PX: f32 = 26.0;
pub const DIFF_MARK_W_PX: f32 = 14.0;
/// Zoom mínimo ao centralizar um item do resumo (abaixo disso, vai a 100%).
pub const DIFF_FOCUS_MIN_ZOOM: f32 = 0.85;
/// IDs de UI do modo Comparar.
pub const ID_DIFF_PANEL: &str = "canvas-diff-panel";
pub const ID_DIFF_LIST: &str = "canvas-diff-list";
pub const ID_DIFF_EXIT: &str = "canvas-diff-exit";
pub const ID_DIFF_ITEM_PREFIX: &str = "canvas-diff-item";
pub const ID_DIFF_BRING_PREFIX: &str = "canvas-diff-bring";
pub const ID_DIFF_COMPARE_ACTION_PREFIX: &str = "canvas-diff-action";
pub const ID_MIGRATION_BACK: &str = "canvas-migration-back";
pub const ID_MIGRATION_COPY: &str = "canvas-migration-copy";
pub const ID_MIGRATION_SAVE: &str = "canvas-migration-save";
pub const ID_MIGRATION_SQL: &str = "canvas-migration-sql";
pub const ID_MIGRATION_WARNINGS: &str = "canvas-migration-warnings";
pub const ID_MIGRATION_DIALECT_PREFIX: &str = "canvas-migration-dialect";
pub const ID_MIGRATION_DIRECTION_PREFIX: &str = "canvas-migration-direction";
pub const ID_MIGRATION_RENAME_PREFIX: &str = "canvas-migration-rename";
/// Painel do modo Comparar com o preview da migração aberto (px): cabe uma linha de SQL.
pub const MIGRATION_PANEL_W_PX: f32 = 460.0;
/// Altura dos botões do painel do modo Comparar (px).
pub const MIGRATION_BTN_H_PX: f32 = 24.0;
/// Altura máxima da lista de avisos da migração (px).
pub const MIGRATION_WARNINGS_MAX_H_PX: f32 = 140.0;
pub const ID_DIFF_GHOST_PREFIX: &str = "canvas-diff-ghost";
/// Botão do modo Comparar na ilha de ferramentas do canvas.
pub const ID_TOOL_DIFF: &str = "tool-diff";
/// Opacidade dos cartões fantasma no minimapa.
pub const DIFF_MINIMAP_GHOST_ALPHA: f32 = 0.5;

// ---------------------------------------------------------------------------------------------
// Auto-update (ticket 04 do spec `.scratch/auto-update-desktop`; só o App Desktop).
// ---------------------------------------------------------------------------------------------

/// Chave da preferência `auto_update` em `settings.txt` (booleana, padrão ligada).
pub const SETTING_AUTO_UPDATE: &str = "auto_update";

/// Página das Releases (link mostrado quando o auto-update está desativado ou falhou).
pub const RELEASES_URL: &str = "https://github.com/dbmodeling/dbml/releases/latest";

/// "Reportar problema": formulário de nova issue (`.github/ISSUE_TEMPLATE/relatar-problema.yml`) e
/// os ids dos campos que o link preenche (versão, sistema, modalidade; nunca dados do schema).
pub const REPORT_ISSUE_BASE_URL: &str =
    "https://github.com/dbmodeling/dbml/issues/new?template=relatar-problema.yml";
pub const REPORT_ISSUE_KEY_VERSION: &str = "versao";
pub const REPORT_ISSUE_KEY_SYSTEM: &str = "sistema";
pub const REPORT_ISSUE_KEY_MODALITY: &str = "modalidade";
pub const REPORT_ISSUE_MODALITY_DESKTOP: &str = "Desktop";

/// Argumento interno: `db-modeling --relaunch-after <pid>` espera o PID terminar e reabre o app.
pub const ARG_RELAUNCH_AFTER: &str = "--relaunch-after";
/// Intervalo entre as conferências de "o PID antigo ainda existe?" no processo de relançamento.
#[cfg(unix)]
pub const RELAUNCH_POLL_INTERVAL_MS: u64 = 100;
/// Tempo de espera curto após iniciar o helper `--relaunch-after` para detectar morte imediata
/// (ex.: `SIGKILL` por assinatura inválida/Gatekeeper no macOS) antes de fechar o app atual.
#[cfg(unix)]
pub const RELAUNCH_HELPER_GRACE_MS: u64 = 150;
/// Quanto o processo de relançamento espera o app antigo sair antes de desistir (o app antigo
/// travado não deve ganhar uma segunda janela).
#[cfg(unix)]
pub const RELAUNCH_WAIT_TIMEOUT_SECS: u64 = 30;
/// Sufixo que o Linux acrescenta a `current_exe()` quando o binário foi substituído (rsync).
#[cfg(any(unix, test))]
pub const DELETED_EXE_SUFFIX: &str = " (deleted)";

/// Linux (ticket 07): pasta do app dentro do tarball e do prefixo do usuário (`db-modeling.app`).
#[cfg(target_os = "linux")]
pub const LINUX_APP_DIR_NAME: &str = "db-modeling.app";
/// Linux: subpasta do executável dentro da pasta do app.
#[cfg(target_os = "linux")]
pub const LINUX_BIN_DIR_NAME: &str = "bin";
/// Linux: nome do executável dentro de `bin/`.
#[cfg(target_os = "linux")]
pub const LINUX_EXE_NAME: &str = "db-modeling";
/// Linux: nome da CLI `dbml` (entregue ao lado do app, dentro de `bin/`, e ligada em
/// `<prefixo>/bin/dbml` para entrar no `PATH`).
#[cfg(target_os = "linux")]
pub const LINUX_CLI_EXE_NAME: &str = "dbml";
/// Linux: subpasta (dentro do diretório privado de updates) onde o tarball é extraído.
#[cfg(target_os = "linux")]
pub const LINUX_EXTRACT_DIR_NAME: &str = "linux-extract";
/// Linux: programas externos do tarball (resolvidos pelo `PATH`; o tarball nunca usa root).
#[cfg(target_os = "linux")]
pub const LINUX_TAR_BIN: &str = "tar";
#[cfg(target_os = "linux")]
pub const LINUX_RSYNC_BIN: &str = "rsync";
/// Linux: argumentos do `tar` (`-xzf <tarball> -C <destino> --no-same-owner`).
#[cfg(target_os = "linux")]
pub const LINUX_TAR_EXTRACT_FLAGS: &str = "-xzf";
#[cfg(target_os = "linux")]
pub const LINUX_TAR_DEST_FLAG: &str = "-C";
#[cfg(target_os = "linux")]
pub const LINUX_TAR_NO_SAME_OWNER_FLAG: &str = "--no-same-owner";
/// Linux: argumentos do `rsync` (`-av --no-links --delete <app> <prefixo>/`).
#[cfg(target_os = "linux")]
pub const LINUX_RSYNC_ARCHIVE_FLAGS: &str = "-av";
#[cfg(target_os = "linux")]
pub const LINUX_RSYNC_NO_LINKS_FLAG: &str = "--no-links";
#[cfg(target_os = "linux")]
pub const LINUX_RSYNC_DELETE_FLAG: &str = "--delete";
/// Linux: prefixos de sistema onde o updater nunca instala (só o gerenciador de pacotes).
#[cfg(target_os = "linux")]
pub const LINUX_SYSTEM_PREFIXES: &[&str] = &[
    "/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/var", "/boot", "/snap",
];
/// Linux: máximo de caracteres do `stderr` do `tar`/`rsync` copiados para o log.
#[cfg(target_os = "linux")]
pub const LINUX_STDERR_MAX_CHARS: usize = 400;
/// Linux: dica quando o `rsync`/`tar` não existe (só texto; o app nunca instala ferramentas).
#[cfg(target_os = "linux")]
pub const LINUX_MISSING_TOOL_HINT: &str =
    "instale com o gerenciador de pacotes (ex.: sudo apt install rsync, sudo dnf install rsync)";
/// Linux: chaves `i18n` do motivo de não atualizar quando o executável não está no layout do
/// tarball (nem é de um pacote `.deb`/`.rpm`), está num prefixo de sistema ou falta o `pkexec`.
#[cfg(any(target_os = "linux", test))]
pub const KEY_LINUX_NOT_TARBALL: &str = "Só instalações pelo install.sh ou pelos pacotes .deb/.rpm se atualizam sozinhas; atualize manualmente";
#[cfg(target_os = "linux")]
pub const KEY_LINUX_SYSTEM_PREFIX: &str =
    "Instalado numa pasta do sistema; atualize pelo gerenciador de pacotes ou pelo install.sh";
#[cfg(target_os = "linux")]
pub const KEY_LINUX_NO_PKEXEC: &str =
    "Sem pkexec neste sistema; baixe o pacote na página de Releases e instale manualmente";
/// Linux: nome do pacote `.deb`/`.rpm` do app (dono do executável em `/usr/bin`).
#[cfg(target_os = "linux")]
pub const LINUX_PACKAGE_NAME: &str = "db-modeling";
/// Linux: consulta de dono do arquivo no `.deb` (`dpkg -S <exe>`; saída `pacote[:arq]: caminho`).
#[cfg(target_os = "linux")]
pub const LINUX_DPKG_BIN: &str = "dpkg";
#[cfg(target_os = "linux")]
pub const LINUX_DPKG_OWNER_FLAG: &str = "-S";
/// Linux: separador entre os pacotes donos e o caminho na saída do `dpkg -S`.
#[cfg(target_os = "linux")]
pub const LINUX_DPKG_OWNER_SEPARATOR: &str = ": ";
/// Linux: separador entre vários pacotes donos do mesmo arquivo na saída do `dpkg -S`.
#[cfg(target_os = "linux")]
pub const LINUX_DPKG_OWNERS_SEPARATOR: &str = ", ";
/// Linux: separador do nome do pacote e da arquitetura (`db-modeling:amd64`) no `dpkg -S`.
#[cfg(target_os = "linux")]
pub const LINUX_DPKG_ARCH_SEPARATOR: char = ':';
/// Linux: consulta de dono do arquivo no `.rpm` (`rpm -qf --queryformat %{NAME} <exe>`).
#[cfg(target_os = "linux")]
pub const LINUX_RPM_BIN: &str = "rpm";
#[cfg(target_os = "linux")]
pub const LINUX_RPM_OWNER_FLAG: &str = "-qf";
#[cfg(target_os = "linux")]
pub const LINUX_RPM_QUERYFORMAT_FLAG: &str = "--queryformat";
#[cfg(target_os = "linux")]
pub const LINUX_RPM_NAME_FORMAT: &str = "%{NAME}";
/// Linux: instalação de pacote com privilégio (`pkexec`: o polkit pede a senha; o app nunca a vê).
#[cfg(target_os = "linux")]
pub const LINUX_PKEXEC_BIN: &str = "pkexec";
/// Linux: `pkexec dpkg -i <arquivo.deb>`.
#[cfg(target_os = "linux")]
pub const LINUX_DPKG_INSTALL_FLAG: &str = "-i";
/// Linux: `pkexec dnf install -y <arquivo.rpm>`.
#[cfg(target_os = "linux")]
pub const LINUX_DNF_BIN: &str = "dnf";
#[cfg(target_os = "linux")]
pub const LINUX_DNF_INSTALL_ARG: &str = "install";
#[cfg(target_os = "linux")]
pub const LINUX_DNF_ASSUME_YES_FLAG: &str = "-y";
/// Linux: variável com os diretórios de busca de programas.
#[cfg(target_os = "linux")]
pub const ENV_PATH: &str = "PATH";
/// Linux: bits de execução (dono, grupo, outros) de um arquivo.
#[cfg(target_os = "linux")]
pub const UNIX_EXEC_BITS: u32 = 0o111;
/// Diretório de processos do Linux (existência de `/proc/<pid>` = processo vivo).
#[cfg(target_os = "linux")]
pub const PROC_DIR: &str = "/proc";
/// Arquivo de estado de um processo em `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
pub const PROC_STAT_FILE: &str = "stat";
/// Marcador de processo zumbi em `/proc/<pid>/stat`.
#[cfg(any(target_os = "linux", test))]
pub const PROC_STATE_ZOMBIE: &str = "Z";
/// Comando que testa se um PID existe (`/bin/kill -0 <pid>`), usado no macOS (sem `/proc`).
/// Caminho absoluto para não depender do `PATH` mínimo do `LaunchServices`.
#[cfg(target_os = "macos")]
pub const KILL_BIN: &str = "/bin/kill";
/// Argumento de `kill` que só testa a existência do processo.
#[cfg(target_os = "macos")]
pub const KILL_PROBE_SIGNAL: &str = "-0";
/// Comando do macOS para reabrir um bundle `.app` via `LaunchServices` (`/usr/bin/open -n <bundle>`).
#[cfg(any(target_os = "macos", test))]
pub const MACOS_OPEN_BIN: &str = "/usr/bin/open";
/// Flag de `open` que força uma nova instância do bundle `.app` após o encerramento do processo antigo.
#[cfg(any(target_os = "macos", test))]
pub const MACOS_OPEN_NEW_INSTANCE_FLAG: &str = "-n";
/// Instalador do macOS (`install_macos/`, ticket 06): comandos, argumentos e marcadores da saída
/// de `hdiutil`/`codesign`. Compilado no macOS e nos testes (a lógica é pura e roda no Linux).
#[cfg(any(target_os = "macos", test))]
pub mod macos_update {
    /// `hdiutil attach -nobrowse -readonly -plist -mountroot <tmp> <dmg>`.
    pub const HDIUTIL_BIN: &str = "hdiutil";
    pub const HDIUTIL_ATTACH: &str = "attach";
    pub const HDIUTIL_DETACH: &str = "detach";
    pub const ARG_NOBROWSE: &str = "-nobrowse";
    pub const ARG_READONLY: &str = "-readonly";
    pub const ARG_PLIST: &str = "-plist";
    pub const ARG_MOUNTROOT: &str = "-mountroot";
    pub const ARG_FORCE: &str = "-force";
    /// `codesign --verify --deep --strict <app>` e `codesign -d --verbose=4 <app>`.
    pub const CODESIGN_BIN: &str = "codesign";
    pub const CODESIGN_VERIFY_ARGS: [&str; 3] = ["--verify", "--deep", "--strict"];
    pub const CODESIGN_IDENTITY_ARGS: [&str; 2] = ["-d", "--verbose=4"];
    /// Linha da saída de `codesign -d` com o Team ID, e o valor de um build sem Team ID.
    pub const TEAM_ID_PREFIX: &str = "TeamIdentifier=";
    pub const TEAM_ID_NOT_SET: &str = "not set";
    /// `rsync -av --delete --exclude "Icon?" <origem>/ <destino>/`.
    pub const RSYNC_BIN: &str = "rsync";
    pub const RSYNC_ARGS: [&str; 3] = ["-av", "--delete", "--exclude"];
    pub const RSYNC_EXCLUDE_ICON: &str = "Icon?";
    /// A barra final faz o `rsync` copiar o conteúdo do bundle, não o bundle dentro do bundle.
    pub const DIR_TRAILING_SLASH: &str = "/";
    /// Nome do bundle dentro do `.dmg` (`scripts/build-macos.sh`) e volume padrão do `.dmg`.
    pub const BUNDLE_NAME: &str = "DB Modeling.app";
    pub const VOLUME_NAME: &str = "DB Modeling";
    /// Pasta privada de montagem em `std::env::temp_dir()` (sufixo: PID do app).
    pub const MOUNT_ROOT_PREFIX: &str = "db-modeling-update-";
    /// Chaves e marcadores do plist XML devolvido por `hdiutil attach -plist`.
    pub const PLIST_KEY_MOUNT_POINT: &str = "mount-point";
    pub const PLIST_KEY_DEV_ENTRY: &str = "dev-entry";
    pub const PLIST_STRING_OPEN: &str = "<string>";
    pub const PLIST_STRING_CLOSE: &str = "</string>";
    /// Tamanho máximo do texto de `stderr` copiado para a mensagem de erro (caracteres).
    pub const STDERR_MAX_CHARS: usize = 400;
    /// Padrões (minúsculos) no `stderr` do `rsync` que indicam recusa de permissão (dono `root`
    /// não previsto ou TCC "App Management" no macOS 13+).
    pub const RSYNC_PERMISSION_PATTERNS: [&str; 2] =
        ["permission denied", "operation not permitted"];

    // ---- Instalação elevada do `.pkg` (tipo `Package`; design D2/D4 da change
    // `auto-update-macos-pkg-com-senha`) ----

    /// `osascript` por caminho absoluto: `osascript -e <fonte> <script> <pkg> <sha> <team> <prompt>`.
    pub const OSASCRIPT_BIN: &str = "/usr/bin/osascript";
    pub const OSASCRIPT_ARG_EXPRESSION: &str = "-e";
    /// Fonte `AppleScript` fixa. Nenhum dado do app entra no texto: tudo chega em `argv` (`1` script
    /// shell, `2` caminho do `.pkg`, `3` SHA-256, `4` Team ID ou vazio, `5` texto do prompt) e passa
    /// por `quoted form of`, então nada é executado como comando. `env -i` + `PATH` fixo cortam o
    /// ambiente herdado do app (que pode vir do Terminal: `PATH`, `PERL5OPT`, `DYLD_*`).
    /// A saída é sempre um número em stdout: `0` ok, `-128` cancelado, outro = falha.
    pub const APPLESCRIPT_ELEVATED_INSTALL: &str = r#"on run argv
  try
    do shell script "/usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/sh -c " & quoted form of item 1 of argv & " dbm " & quoted form of item 2 of argv & " " & quoted form of item 3 of argv & " " & quoted form of item 4 of argv with prompt (item 5 of argv) with administrator privileges without altering line endings
    return "0"
  on error m number n
    return (n as text)
  end try
end run"#;
    /// Script shell executado como `root` (`$1` pacote, `$2` SHA-256 do manifesto, `$3` Team ID ou
    /// vazio). Copia o `.pkg` para uma pasta `0700` do root **antes** de conferir, para que o
    /// usuário não troque o arquivo entre a conferência e o `installer` (TOCTOU). Só programas do
    /// sistema, por caminho absoluto. Saídas: `10` SHA-256 divergente, `11` Team ID divergente,
    /// `12` falha do `installer`.
    pub const SHELL_ELEVATED_INSTALL: &str = r#"set -eu
d=$(/usr/bin/mktemp -d /private/var/tmp/dbm-update.XXXXXX)
trap '/bin/rm -rf "$d"' EXIT
/bin/cp "$1" "$d/u.pkg"
[ "$(/usr/bin/shasum -a 256 "$d/u.pkg" | /usr/bin/cut -d' ' -f1)" = "$2" ] || exit 10
if [ -n "$3" ]; then
  out=$(/usr/sbin/pkgutil --check-signature "$d/u.pkg") || exit 11
  case "$out" in
    *"Developer ID Installer: "*"($3)"*) ;;
    *) exit 11 ;;
  esac
fi
/usr/sbin/installer -pkg "$d/u.pkg" -target / || exit 12
"#;
    /// Saídas do protocolo (stdout do `osascript`, já sem espaços nas pontas).
    pub const ELEVATED_EXIT_OK: &str = "0";
    pub const ELEVATED_EXIT_CANCELLED: &str = "-128";
    pub const ELEVATED_EXIT_SHA_MISMATCH: &str = "10";
    pub const ELEVATED_EXIT_TEAM_MISMATCH: &str = "11";
    pub const ELEVATED_EXIT_INSTALLER_FAILED: &str = "12";
    /// Argumento vazio no lugar do Team ID (build sem assinatura: o script pula `pkgutil`).
    pub const NO_TEAM_ID_ARG: &str = "";
    /// `open -a Installer <pkg>`: fallback quando a elevação falha (abre o instalador do sistema).
    pub const OPEN_BIN: &str = "/usr/bin/open";
    pub const OPEN_ARG_APP: &str = "-a";
    pub const SYSTEM_INSTALLER_APP: &str = "Installer";
    /// Versão do app instalado: `plutil -extract CFBundleShortVersionString raw -o - <Info.plist>`.
    pub const PLUTIL_BIN: &str = "/usr/bin/plutil";
    pub const PLUTIL_EXTRACT_ARGS: [&str; 5] =
        ["-extract", "CFBundleShortVersionString", "raw", "-o", "-"];
    /// `Info.plist` relativo ao bundle.
    pub const INFO_PLIST_RELATIVE: &str = "Contents/Info.plist";
    /// `pkgutil --pkg-info <id>` e a linha `version: <v>` da saída.
    pub const PKGUTIL_PKG_INFO_ARG: &str = "--pkg-info";
    pub const PKG_INFO_VERSION_PREFIX: &str = "version:";
    /// Tamanho máximo (bytes) lido de cada saída do `osascript`: o protocolo só imprime um número.
    #[cfg(target_os = "macos")]
    pub const ELEVATED_OUTPUT_MAX_BYTES: u64 = 4096;
}
/// Uso correto do argumento interno (mensagem de `--relaunch-after` sem PID válido).
pub const RELAUNCH_USAGE: &str = "Uso interno: db-modeling --relaunch-after <pid>";
/// Códigos de saída do processo curto de relançamento.
pub const EXIT_CODE_RELAUNCH_FAILED: i32 = 1;
pub const EXIT_CODE_USAGE: i32 = 2;
/// Caminho manual quando o relançamento falha: a versão nova já está instalada (log e doc).
pub const RELAUNCH_MANUAL_HINT: &str =
    "A versão nova já está instalada. Abra o DB Modeling novamente pelo menu de aplicativos.";

/// Cache do usuário onde o updater baixa (`<cache>/db-modeling/updates/`).
pub const ENV_LOCALAPPDATA: &str = "LOCALAPPDATA";
pub const ENV_XDG_CACHE_HOME: &str = "XDG_CACHE_HOME";
pub const ENV_HOME: &str = "HOME";
pub const MACOS_CACHES_SUBDIR: &str = "Library/Caches";
pub const LINUX_CACHE_SUBDIR: &str = ".cache";

/// Arquivo (na pasta de configuração) que liga a instalação ao aviso "Atualizado para X" do
/// primeiro start depois do reinício: `versão\nurl-das-notas\n`.
pub const UPDATE_NOTICE_FILE: &str = "update-notice.txt";
/// Limite de tamanho do arquivo de aviso (arquivo editado à mão/corrompido é ignorado).
pub const UPDATE_NOTICE_MAX_BYTES: u64 = 2048;

/// Nome da thread do updater (aparece em depuradores e em `ps -L`).
pub const UPDATER_THREAD_NAME: &str = "dbm-updater";
/// Cadência do ticker que avisa a UI das mudanças de estado durante uma rodada (ms). Só roda
/// enquanto há rodada em andamento; fora dela a UI só acorda por evento.
pub const UPDATE_TICK_MS: u64 = 200;
/// Salto entre relógio de parede e relógio monotônico que indica suspensão do sistema (s).
pub const SUSPEND_GAP_SECS: u64 = 30;

/// IDs de UI do controle de atualização (title bar) e da seção em Aparência.
pub const ID_UPDATE_CONTROL: &str = "update-control";
pub const ID_PREF_AUTO_UPDATE: &str = "pref-auto-update";
pub const ID_PREF_UPDATE_RELEASES: &str = "pref-update-releases";
/// Geometria do controle de atualização na title bar (px).
pub const UPDATE_CONTROL_H_PX: f32 = 28.0;
pub const UPDATE_CONTROL_PAD_X_PX: f32 = 10.0;
pub const UPDATE_CONTROL_GAP_PX: f32 = 6.0;
pub const UPDATE_CONTROL_RADIUS_PX: f32 = 8.0;
pub const UPDATE_CONTROL_MAX_W_PX: f32 = 340.0;
pub const UPDATE_CONTROL_FONT_PX: f32 = 12.0;
pub const UPDATE_CONTROL_ICON_PX: f32 = 13.0;
/// Texto de desativação / link da seção "Atualizações" do popover Aparência (px).
pub const UPDATE_PREF_SECTION_GAP_PX: f32 = 2.0;
pub const UPDATE_PREF_SECTION_PT_PX: f32 = 10.0;
pub const UPDATE_PREF_SECTION_PB_PX: f32 = 4.0;
pub const UPDATE_PREF_HEADER_PAD_X_PX: f32 = 8.0;
pub const UPDATE_PREF_HEADER_PB_PX: f32 = 4.0;
pub const UPDATE_PREF_NOTE_FONT_PX: f32 = 11.5;
pub const UPDATE_PREF_NOTE_PAD_X_PX: f32 = 8.0;
pub const UPDATE_PREF_NOTE_GAP_PX: f32 = 4.0;

/// Chaves de persistência e limites do agente ACP em `settings.txt`.
pub const SETTING_ACP_COMMAND: &str = "acp_command";
pub const SETTING_ACP_ARGS: &str = "acp_args";
pub const SETTING_ACP_LABEL: &str = "acp_label";
pub const ACP_MAX_SETTING_LEN: usize = 512;

/// Runtime, cadência de poll e geometria do painel ACP no app Desktop.
pub const ACP_RUNTIME_WORKER_THREADS: usize = 1;
pub const ACP_POLL_MS: u64 = 50;
pub const ACP_PANEL_W_PX: f32 = 340.0;
/// Folga (px) para o transcript ainda contar como "no fim" e seguir a resposta.
pub const ACP_SCROLL_BOTTOM_THRESHOLD_PX: f32 = 24.0;
pub const ACP_MAX_MESSAGES: usize = 200;
/// Erro devolvido ao agente (não é texto de UI) ao gravar num documento aberto só para leitura.
pub const ACP_READ_ONLY_DOC_ERROR: &str = "document is open read-only";
pub const ACP_HEADER_H_PX: f32 = 38.0;
pub const ACP_PAD_PX: f32 = 10.0;
pub const ACP_GAP_PX: f32 = 8.0;
pub const ACP_CARD_RADIUS_PX: f32 = 8.0;
pub const ACP_PICKER_LIST_MAX_H_PX: f32 = 210.0;
/// Altura máxima da lista de agentes (o restante rola).
pub const ACP_AGENT_LIST_MAX_H_PX: f32 = 260.0;
pub const ACP_PICKER_MODE_KEY: &str = "__mode__";

/// IDs de UI do painel ACP.
pub const ID_ACP_PANEL: &str = "acp-panel";
pub const ID_ACP_RAIL_BTN: &str = "rail-acp-agent";
pub const ID_ACP_NEW_THREAD: &str = "acp-new-thread";
pub const ID_ACP_CLOSE: &str = "acp-close";
pub const ID_ACP_DISCONNECT: &str = "acp-disconnect";
pub const ID_ACP_SEND: &str = "acp-send";
pub const ID_ACP_CANCEL: &str = "acp-cancel";
pub const ID_ACP_SAVE_CONFIG: &str = "acp-save-config";
pub const ID_ACP_ADD_CUSTOM: &str = "acp-add-custom";
pub const ID_ACP_AGENT_LIST: &str = "acp-agent-picker";
pub const ID_ACP_AGENT_PICKER_CLOSE: &str = "acp-agent-picker-close";
pub const ID_ACP_AGENT_REFRESH: &str = "acp-agent-refresh";
pub const ID_ACP_AGENT_EXPLORE: &str = "acp-agent-explore";
pub const ID_ACP_ERR_RETRY: &str = "acp-err-retry";
pub const ID_ACP_AGENT_ITEM_PREFIX: &str = "acp-agent-item-";
pub const ID_ACP_MODE_BTN: &str = "acp-mode-btn";
pub const ID_ACP_CFG_PREFIX: &str = "acp-cfg-";
pub const ID_ACP_PICKER_CLOSE: &str = "acp-picker-close";
pub const ID_ACP_PICKER_LIST: &str = "acp-picker-list";
pub const ID_ACP_PICKER_OPT_PREFIX: &str = "acp-picker-opt-";
pub const ID_ACP_SESSIONS_BTN: &str = "acp-sessions-btn";
pub const ID_ACP_SESSION_ITEM_PREFIX: &str = "acp-session-item-";
pub const ID_ACP_SESSION_DEL_PREFIX: &str = "acp-session-del-";
pub const ID_ACP_QUICK_PROMPT_PREFIX: &str = "acp-quick-prompt-";
pub const ID_ACP_PERM_OPT_PREFIX: &str = "acp-perm-opt-";
pub const ID_ACP_PERM_DENY_PREFIX: &str = "acp-perm-deny-";
pub const ID_ACP_AUTH_PREFIX: &str = "acp-auth-";

/// Textos da lista de agentes e do cartão de erro do painel ACP.
pub const ACP_TEXT_AGENT: &str = "Agent";
pub const ACP_TEXT_SEARCH_AGENTS: &str = "Search agents…";
pub const ACP_TEXT_REFRESH: &str = "Refresh";
pub const ACP_TEXT_REFRESHING: &str = "Refreshing…";
pub const ACP_TEXT_NO_AGENTS: &str = "No matching agents";
pub const ACP_TEXT_EXPLORE: &str = "Explore More Agents";
pub const ACP_TEXT_SHOW_INSTALLED: &str = "Show Installed Only";
pub const ACP_TEXT_ADD_CUSTOM: &str = "Add Custom Agent";
pub const ACP_TEXT_SET_UP: &str = "Set up";
pub const ACP_TEXT_DOWNLOAD: &str = "Download";
pub const ACP_TEXT_NOT_FOUND: &str = "Not found";
pub const ACP_TEXT_START_FAILED: &str = "Could not start agent";
pub const ACP_TEXT_INSTALL_REQUIRED: &str = "Installation required";
pub const ACP_TEXT_RETRY: &str = "Try again";

/// Sugestões rápidas exibidas no estado vazio do painel ACP.
pub const ACP_QUICK_PROMPTS: [&str; 3] = [
    "Review this schema for missing indexes and foreign keys",
    "Add created_at and updated_at timestamps to all tables",
    "Suggest normalization improvements for this schema",
];

// ---- Live Collaborative Room (`live-collab-room`) ----

/// Chaves de persistência de colaboração em `settings.txt`.
pub const SETTING_COLLAB_DISPLAY_NAME: &str = "collab_display_name";
pub const SETTING_COLLAB_RELAY_URL: &str = "collab_relay_url";
/// Segredo opcional do relay (`dbml relay --secret`), enviado como `Bearer` no registro da sala.
pub const SETTING_COLLAB_RELAY_SECRET: &str = "collab_relay_secret";
pub const COLLAB_MAX_RELAY_SECRET_LEN: usize = 256;
pub const COLLAB_MAX_RELAY_URL_LEN: usize = 512;

/// IDs de UI e dimensões do Modo Ao Vivo no Desktop GPUI.
pub const ID_TOOL_COLLAB: &str = "tool-collab";
pub const ID_COLLAB_POPOVER: &str = "collab-popover";
pub const ID_COLLAB_BAR: &str = "collab-live-bar";
pub const ID_COLLAB_CLOSE: &str = "collab-close";
pub const ID_COLLAB_START: &str = "collab-start";
pub const ID_COLLAB_STOP: &str = "collab-stop";
pub const ID_COLLAB_LEAVE: &str = "collab-leave";
pub const ID_COLLAB_COPY_EDITOR: &str = "collab-copy-editor";
pub const ID_COLLAB_COPY_VIEWER: &str = "collab-copy-viewer";
pub const ID_COLLAB_JOIN: &str = "collab-join";
pub const ID_COLLAB_MODE_LOCAL: &str = "collab-mode-local";
pub const ID_COLLAB_MODE_RELAY: &str = "collab-mode-relay";
pub const COLLAB_POPOVER_W_PX: f32 = 288.0;
pub const COLLAB_POLL_MS: u64 = 50;
pub const COLLAB_MAX_VISIBLE_AVATARS: usize = 4;
/// Nomes padrão quando o usuário não definiu um nome de exibição (Host ao criar, convidado ao entrar).
pub const COLLAB_DEFAULT_HOST_NAME: &str = "Host";
pub const COLLAB_DEFAULT_GUEST_NAME: &str = "Guest";
pub const ID_COLLAB_MODE_LOCALHOST: &str = "collab-mode-localhost";

/// Geometria do popover do Modo Ao Vivo (px lógicos).
pub const COLLAB_POPOVER_LEFT_PX: f32 = 64.0;
pub const COLLAB_POPOVER_BOTTOM_PX: f32 = 28.0;
pub const COLLAB_POPOVER_PAD_PX: f32 = 12.0;
pub const COLLAB_POPOVER_RADIUS_PX: f32 = 12.0;
pub const COLLAB_POPOVER_GAP_PX: f32 = 10.0;
pub const COLLAB_POPOVER_TITLE_TEXT_PX: f32 = 12.5;
pub const COLLAB_SECTION_GAP_PX: f32 = 8.0;
pub const COLLAB_MODE_GAP_PX: f32 = 6.0;
pub const COLLAB_PEER_TEXT_PX: f32 = 12.0;
pub const COLLAB_DIVIDER_H_PX: f32 = 1.0;

/// Placeholders técnicos dos campos do popover (formatos, não texto traduzível).
pub const COLLAB_JOIN_PLACEHOLDER: &str = "#room=...&t=...&k=...";
pub const COLLAB_RELAY_PLACEHOLDER: &str = "wss://relay.example.com";

/// Filas da ponte Tokio ↔ GPUI: comandos da UI e eventos discretos (estados viram "último valor").
pub const COLLAB_CMD_QUEUE_CAP: usize = 128;
pub const COLLAB_EVENT_QUEUE_CAP: usize = 256;
/// Fator da fila do ator do Host embutido em relação a `MAX_ROOM_PEERS`.
pub const COLLAB_ACTOR_QUEUE_PER_PEER: usize = 8;

/// Reconexão do cliente (espelha `RECONNECT_BASE_MS`/`RECONNECT_MAX_MS` do TS) e limite de tentativas.
pub const COLLAB_RECONNECT_BASE_MS: u64 = 800;
pub const COLLAB_RECONNECT_MAX_MS: u64 = 15_000;
pub const COLLAB_RECONNECT_MAX_ATTEMPTS: u32 = 8;

/// Orçamento do diff de caracteres usado para rebasear um patch local sobre o texto remoto.
pub const COLLAB_REBASE_DIFF_TIMEOUT_MS: u64 = 200;

/// Endereços do Host embutido: LAN escuta em todas as interfaces; "só esta máquina" no loopback.
pub const COLLAB_BIND_ANY: &str = "0.0.0.0:0";
pub const COLLAB_BIND_LOOPBACK: &str = "127.0.0.1:0";
pub const COLLAB_LOOPBACK_HOST: &str = "127.0.0.1";
/// Destino UDP só para descobrir a interface de saída (TEST-NET-1; nenhum pacote é enviado).
pub const COLLAB_LAN_PROBE_ADDR: &str = "192.0.2.1:9";
/// Origem usada quando o convite não traz `base_url` nem `relay`.
pub const COLLAB_DEFAULT_WS_ORIGIN: &str = "ws://127.0.0.1:3000";

/// Esquemas e rotas do protocolo de sala (espelham `COLLAB_ROUTES` do TS e `crates/cli`).
pub const COLLAB_SCHEME_HTTP: &str = "http://";
pub const COLLAB_SCHEME_HTTPS: &str = "https://";
pub const COLLAB_SCHEME_WS: &str = "ws://";
pub const COLLAB_SCHEME_WSS: &str = "wss://";
pub const COLLAB_ROUTE_WS_ROOM: &str = "/ws/room/{room_id}";
pub const COLLAB_WS_ROOM_PREFIX: &str = "/ws/room/";
pub const COLLAB_WS_ROOM_SUFFIX: &str = "/ws/room";
pub const COLLAB_API_RELAY_ROOMS: &str = "/api/relay/rooms";

/// HTTP do registro/encerramento de sala no relay.
pub const COLLAB_HTTP_CONTENT_TYPE: &str = "Content-Type";
pub const COLLAB_HTTP_JSON: &str = "application/json";
pub const COLLAB_HTTP_AUTHORIZATION: &str = "Authorization";
pub const COLLAB_HTTP_BEARER_PREFIX: &str = "Bearer ";
pub const COLLAB_HTTP_STATUS_CREATED: u16 = 201;
pub const COLLAB_RELAY_HTTP_TIMEOUT_MS: u64 = 10_000;

/// Motivos (protocolo, em inglês) enviados nos frames de fechamento do Host embutido.
pub const COLLAB_REASON_HOST_STOPPED: &str = "Host stopped the room";
/// `peer_id` do Host embutido do Desktop (anunciado no `Welcome`, origem da presença dele).
#[cfg(test)]
pub use collab::constants::HOST_PEER_ID as COLLAB_HOST_PEER_ID;
pub use collab::constants::{
    REASON_ROOM_FULL as COLLAB_REASON_ROOM_FULL,
    REASON_ROOM_NOT_FOUND as COLLAB_REASON_ROOM_NOT_FOUND,
    REASON_UNAUTHORIZED as COLLAB_REASON_UNAUTHORIZED,
};
/// Rótulos dos papéis na lista de participantes (nomes do protocolo, iguais em todos os idiomas).
pub const COLLAB_ROLE_HOST: &str = "Host";
pub const COLLAB_ROLE_EDITOR: &str = "Editor";
pub const COLLAB_ROLE_VIEWER: &str = "Viewer";
/// Prazo para o aviso `RoomClosed` + Close sair da fila de cada peer quando o Host encerra.
pub const COLLAB_STOP_FLUSH_MS: u64 = 1_000;
/// Capacidade do canal leitor→escritor que sinaliza `Pong` recebido.
pub const COLLAB_PONG_SIGNAL_CAP: usize = 4;
/// Prazo aguardando o ator WebRTC (`collab-rtc`) drenar `close_notify` no encerramento da sala.
pub const COLLAB_RTC_SHUTDOWN_WAIT_MS: u64 = collab::constants::RTC_SHUTDOWN_GRACE_MS + 200;

/// Multiplicador dos orçamentos de taxa de um convidado RTC do Host via relay (`1` = orçamento de
/// um convidado comum do hub).
pub const COLLAB_PEER_LIMITS_SCALE: u32 = 1;
/// P2P é opt-in no Host (D15: modos LAN/túnel/relay existentes ficam intactos por padrão).
pub const COLLAB_DEFAULT_ENABLE_P2P: bool = false;
/// Preferência padrão ao entrar como convidado (`collab.p2p.allowAsGuest`).
pub const COLLAB_DEFAULT_ALLOW_P2P: bool = true;

// ---- P2P / sala direta nas Salas ao Vivo (`collab-p2p-webrtc`, fase 7.2/7.4) ----

/// Chaves de `settings.txt` das preferências de P2P (mesmos nomes de `collab.p2p.*` no Web/VS Code).
pub const SETTING_COLLAB_P2P_ALLOW_AS_GUEST: &str = "collab.p2p.allowAsGuest";
/// Lista de STUN separada por vírgula; valor vazio ou `[]` desliga o STUN (só candidatos locais).
pub const SETTING_COLLAB_P2P_STUN: &str = "collab.p2p.stunServers";
/// Teto de servidores STUN lidos do arquivo (o padrão traz 2).
pub const COLLAB_MAX_STUN_SERVERS: usize = 4;
pub const COLLAB_STUN_URI_PREFIX: &str = "stun:";
pub const COLLAB_STUN_LIST_SEPARATOR: char = ',';
pub const COLLAB_STUN_DISABLED_LITERAL: &str = "[]";
/// Candidatos de loopback entram no convite direto (permite testar Host e convidado na mesma máquina).
pub const COLLAB_DIRECT_INCLUDE_LOOPBACK: bool = true;

/// IDs de UI do P2P no popover da sala, na statusbar e na lista de participantes.
pub const ID_COLLAB_MODE_P2P_RELAY: &str = "collab-mode-p2p-relay";
pub const ID_COLLAB_MODE_P2P_DIRECT: &str = "collab-mode-p2p-direct";
pub const ID_COLLAB_FORCE_RELAY: &str = "collab-force-relay";
pub const ID_COLLAB_TOGGLE_P2P: &str = "collab-toggle-p2p";
pub const ID_COLLAB_INVITE_EDITOR: &str = "collab-invite-editor";
pub const ID_COLLAB_INVITE_VIEWER: &str = "collab-invite-viewer";
pub const ID_COLLAB_COPY_INVITE: &str = "collab-copy-invite";
pub const ID_COLLAB_COPY_ANSWER: &str = "collab-copy-answer";
pub const ID_COLLAB_ACCEPT_ANSWER: &str = "collab-accept-answer";
pub const ID_COLLAB_PEER_LINK: &str = "collab-peer-link";
pub const ID_STATUS_COLLAB_TRANSPORT: &str = "status-collab-transport";

/// Seletor de hospedagem: variantes P2P (modos LAN/túnel/relay não ganham texto novo).
pub const COLLAB_MODE_P2P_RELAY_LABEL: &str = "Sala P2P (com relay de sinalização)";
pub const COLLAB_MODE_P2P_DIRECT_LABEL: &str = "Sala P2P direta (sem servidor)";
/// Aviso inline de privacidade ao escolher/entrar numa Sala P2P (sem modal).
pub const COLLAB_P2P_IP_NOTICE: &str = "Conexão direta: os participantes veem seu IP.";

/// Status do transporte (painel da sala e statusbar).
pub const COLLAB_TRANSPORT_RTC_LABEL: &str = "Direto (P2P)";
pub const COLLAB_TRANSPORT_CONNECTING_LABEL: &str = "Conectando direto…";
pub const COLLAB_TRANSPORT_WS_LABEL: &str = "Via relay";
pub const COLLAB_PEER_LINK_TOOLTIP: &str = "Link direto (P2P)";
pub const COLLAB_FORCE_RELAY_LABEL: &str = "Forçar via relay";
pub const COLLAB_ENABLE_P2P_LABEL: &str = "Reativar conexão direta (P2P)";

/// Sala direta: botões, dicas e campos inline.
pub const COLLAB_INVITE_EDITOR_LABEL: &str = "Convidar Editor (sem servidor)";
pub const COLLAB_INVITE_VIEWER_LABEL: &str = "Convidar Viewer (sem servidor)";
pub const COLLAB_COPY_INVITE_LABEL: &str = "Copiar convite";
pub const COLLAB_COPY_ANSWER_LABEL: &str = "Copiar código de resposta";
pub const COLLAB_ACCEPT_ANSWER_LABEL: &str = "Aceitar resposta";
pub const COLLAB_ANSWER_PLACEHOLDER: &str = "Colar código de resposta";
pub const COLLAB_DIRECT_HOST_HINT: &str =
    "Envie o convite (texto ou QR) a quem vai entrar e cole aqui o código de resposta.";
pub const COLLAB_DIRECT_GUEST_HINT: &str =
    "Devolva este código de resposta ao Host (texto ou QR) e aguarde a conexão.";
pub const COLLAB_DIRECT_ACCEPTED_NOTICE: &str = "Resposta aceita: conectando…";
pub const COLLAB_DIRECT_INVITE_VALIDITY: &str = "válido por {} min";
pub const MS_PER_MINUTE: u64 = 60_000;
pub const COLLAB_DIRECT_INVITE_ROLE_EDITOR: &str = "Convite de Editor (uso único)";
pub const COLLAB_DIRECT_INVITE_ROLE_VIEWER: &str = "Convite de Viewer (uso único)";
pub const COLLAB_DIRECT_ONLY_NOTICE: &str = "Disponível só em Sala P2P direta (sem servidor)";
pub const COLLAB_P2P_PREF_ON_NOTICE: &str =
    "Conexão direta (P2P) ligada para salas em que você entra";
pub const COLLAB_P2P_PREF_OFF_NOTICE: &str =
    "Conexão direta (P2P) desligada: as salas em que você entra usam só o relay";
pub const COLLAB_FORCE_RELAY_DONE_NOTICE: &str = "Tráfego forçado via relay";
pub const COLLAB_NO_ROOM_NOTICE: &str = "Nenhuma sala ativa";
pub const COLLAB_DIRECT_NO_TOGGLE_NOTICE: &str =
    "Sala P2P direta não tem relay: não há para onde voltar";
pub const COLLAB_NOT_P2P_NOTICE: &str = "Esta sala não usa conexão direta (P2P)";
pub const COLLAB_LEAVE_FIRST_NOTICE: &str = "Saia da sala atual antes de entrar em outra";
pub const COLLAB_P2P_ENABLED_NOTICE: &str = "Conexão direta (P2P) ligada";
pub const COLLAB_P2P_DISABLED_NOTICE: &str = "Conexão direta (P2P) desligada";

/// Erros da sala direta (texto exato do contrato de UX, iguais nas 3 modalidades).
pub const COLLAB_ERR_INVITE_USED: &str = "Convite já usado";
pub const COLLAB_ERR_INVITE_EXPIRED: &str = "Convite expirado — gere um novo";
pub const COLLAB_ERR_INVITE_INVALID: &str = "Convite inválido ou adulterado";
pub const COLLAB_ERR_CONNECTION_LOST: &str = "Conexão perdida — peça um novo convite";
pub const COLLAB_ERR_DIRECT_RECONNECT_EXHAUSTED: &str =
    "Não foi possível conectar. Gere um convite novo.";
/// Sala direta: o link está sendo recriado sozinho (tentativa `{}` de `{}`).
pub const COLLAB_DIRECT_RETRYING_LABEL: &str = "Tentando de novo ({}/{})…";
pub const COLLAB_ERR_DIRECT_ROOM_FULL: &str = "A sala está cheia";
pub const COLLAB_ERR_DIRECT_OTHER: &str = "Falha na sala direta: {}";

/// Command palette: grupo e comandos de colaboração P2P (um por ação, todos sem atalho próprio).
pub const GROUP_COLLAB: &str = "Colaboração";
pub const CMD_COLLAB_HOST_P2P: &str = "Colaboração: hospedar sala P2P";
pub const CMD_COLLAB_TOGGLE_P2P: &str = "Colaboração: alternar conexão direta (P2P)";
pub const CMD_COLLAB_FORCE_RELAY: &str = "Colaboração: forçar via relay";
pub const CMD_COLLAB_INVITE_DIRECT: &str = "Colaboração: convidar sem servidor";
pub const CMD_COLLAB_ACCEPT_ANSWER: &str = "Colaboração: aceitar resposta de convidado";
pub const CMD_COLLAB_JOIN_ROOM: &str = "Colaboração: entrar em sala";

/// QR do convite/resposta: lado mínimo/máximo de cada módulo e margem (quiet zone) em módulos.
pub const COLLAB_QR_MIN_MODULE_PX: f32 = 2.0;
pub const COLLAB_QR_MAX_MODULE_PX: f32 = 6.0;
pub const COLLAB_QR_QUIET_MODULES: usize = 2;
/// Largura útil do QR dentro do popover (largura do popover menos o padding dos dois lados).
pub const COLLAB_QR_BOX_PX: f32 = COLLAB_POPOVER_W_PX - 2.0 * COLLAB_POPOVER_PAD_PX;
/// Ícone e tamanho do indicador de transporte na statusbar.
pub const COLLAB_STATUS_ICON_PX: f32 = 12.0;
pub const COLLAB_STATUS_GAP_PX: f32 = 5.0;

/// Paginação da grade de `Records` no inspector (D9).
pub const RECORDS_PAGE_SIZE: usize = 50;
/// Largura do nome da coluna ao lado de cada célula editável de `Records`.
pub const RECORD_CELL_LABEL_W_PX: f32 = 84.0;
/// Passo das setas no canvas, em unidades de mundo, e o passo fino com Shift.
pub const NUDGE_STEP: f32 = 8.0;
pub const NUDGE_FINE_STEP: f32 = 1.0;
/// Linha das setas no diálogo de atalhos: grupo do catálogo, rótulo e tecla exibida.
pub const NUDGE_SHORTCUT_GROUP: &str = "Canvas";
pub const NUDGE_SHORTCUT_LABEL: &str = "Mover tabelas com as setas (Shift: passo fino)";
pub const NUDGE_SHORTCUT_KEY: &str = "right";
/// Tabelas necessárias para alinhar (distribuir usa `layout::DISTRIBUTE_MIN`).
pub const ALIGN_MIN: usize = 2;
/// Tecla de menu de contexto dos teclados de PC.
pub const KEY_MENU: &str = "menu";
/// Tecla `Enter` (expande o bloco selecionado no canvas).
pub const KEY_ENTER: &str = "enter";
/// Distância do canto do cartão até o menu de contexto aberto pelo teclado.
pub const KEYBOARD_MENU_OFFSET_PX: f32 = 24.0;
/// Chave do sidecar com o nível de detalhe por tabela (mesma do Web e do VS Code).
pub const SIDECAR_DETAIL: &str = "detail";
/// Chave do sidecar com os metadados por grupo (`groups.<nome>.{color,collapsed}`; mesma do Web e do VS Code).
pub const SIDECAR_GROUPS: &str = "groups";
/// Campo `collapsed` de cada grupo no sidecar: o grupo abre recolhido em bloco.
pub const SIDECAR_GROUP_COLLAPSED: &str = "collapsed";

// ---- grupos recolhidos (#196) ----

/// Zoom abaixo do qual navegar até um nó aproxima a vista para 100%.
pub const FOCUS_MIN_ZOOM: f32 = 0.85;
/// Command palette (categoria Canvas): alterna os grupos da seleção (`Shift+K`).
pub const CMD_GROUP_TOGGLE_COLLAPSE: &str = "Grupo: recolher/expandir";
/// Command palette: recolhe todos os grupos do diagrama.
pub const CMD_GROUPS_COLLAPSE_ALL: &str = "Grupos: recolher todos";
/// Command palette: expande todos os grupos do diagrama.
pub const CMD_GROUPS_EXPAND_ALL: &str = "Grupos: expandir todos";
/// Atalho exibido no menu de contexto para alternar o grupo.
pub const GROUP_TOGGLE_KEYS: &str = "Shift+K";
/// Contagem do bloco: uma tabela / `{}` tabelas.
pub const GROUP_BLOCK_ONE_TABLE: &str = "1 tabela";
pub const GROUP_BLOCK_N_TABLES: &str = "{} tabelas";
/// Rótulo acessível do bloco: nome, contagem e estado.
pub const GROUP_BLOCK_ARIA: &str = "Grupo {} recolhido, {}";
/// Rótulos acessíveis dos botões de recolher (etiqueta da moldura) e expandir (bloco).
pub const GROUP_COLLAPSE_BUTTON_ARIA: &str = "Recolher grupo {}";
pub const GROUP_EXPAND_BUTTON_ARIA: &str = "Expandir grupo {}";
/// Rótulo acessível do contador de uma ligação agrupada.
pub const GROUP_LINK_COUNT_ARIA: &str = "{} relações agrupadas";
/// Dica com um bloco selecionado.
pub const GROUP_BLOCK_HINT: &str =
    "Grupo {} recolhido · Enter ou duplo clique expande · Shift+K alterna · arraste para mover";
/// Dica ao arrastar uma relação sobre um bloco: não dá para soltar nele.
pub const GROUP_LINK_DROP_HINT: &str =
    "Grupo {} recolhido: expanda-o para ligar a uma de suas tabelas";
/// Aviso quando a relação solta no cartão não acha a PK única do destino (#307).
pub const LINK_NEEDS_COLUMN_NOTICE: &str =
    "{} não tem PK de uma coluna só: solte a relação numa coluna";
/// Aviso genérico quando o núcleo recusa a relação por arraste; `{}` é o motivo.
pub const LINK_REFUSED_NOTICE: &str = "Não foi possível criar a relação: {}";
/// Prefixos dos IDs de elemento do bloco, do botão de expandir e do botão de recolher.
pub const ID_GROUP_BLOCK_PREFIX: &str = "group-block";
pub const ID_GROUP_EXPAND_PREFIX: &str = "group-expand";
pub const ID_GROUP_COLLAPSE_PREFIX: &str = "group-collapse";
pub const ID_GROUP_LINK_COUNT_PREFIX: &str = "group-link-count";
/// Bloco: raio da borda, espaçamento interno, tamanho do título, da contagem e dos ícones (mundo).
pub const GROUP_BLOCK_RADIUS: f32 = 14.0;
pub const GROUP_BLOCK_PAD: f32 = 14.0;
pub const GROUP_BLOCK_GAP: f32 = 8.0;
pub const GROUP_BLOCK_TITLE_PX: f32 = 14.0;
pub const GROUP_BLOCK_COUNT_PX: f32 = 12.0;
pub const GROUP_BLOCK_ICON_PX: f32 = 15.0;
/// Bloco: opacidade do fundo e da borda na cor do grupo (escuro, claro).
pub const GROUP_BLOCK_BG_ALPHA: (f32, f32) = (0.16, 0.14);
pub const GROUP_BLOCK_BORDER_ALPHA: (f32, f32) = (0.55, 0.6);
/// Botão de recolher/expandir (etiqueta e bloco): lado e raio (mundo).
pub const GROUP_TOGGLE_BUTTON: f32 = 18.0;
pub const GROUP_TOGGLE_RADIUS: f32 = 5.0;
/// Presença da sala no bloco: diâmetro do ponto do participante e espaço entre eles (mundo).
pub const GROUP_PRESENCE_DOT: f32 = 16.0;
pub const GROUP_PRESENCE_GAP: f32 = 4.0;
/// Presença da sala no bloco: largura do anel na cor do participante (px de tela).
pub const GROUP_PRESENCE_RING_PX: f32 = 2.0;
/// Contador da ligação agrupada: altura, padding horizontal e tamanho do texto (mundo).
pub const GROUP_LINK_COUNT_H: f32 = 18.0;
pub const GROUP_LINK_COUNT_PAD: f32 = 6.0;
pub const GROUP_LINK_COUNT_PX: f32 = 10.5;
/// Largura do contador por dígito (mundo), para centralizar o selo no meio da ligação.
pub const GROUP_LINK_COUNT_DIGIT_W: f32 = 7.0;
/// Chave do sidecar com a visibilidade da linhagem (mesma do Web e do VS Code).
pub const SIDECAR_SHOW_LINEAGE: &str = "show_lineage";
/// Preferência "Incluir dados de exemplo" do export SQL.
pub const SETTING_EXPORT_SQL_RECORDS: &str = "export_sql_records";
/// Estilo das arestas de linhagem (`Dep`) no canvas (D10).
pub const LINEAGE_DASH_PX: f32 = 6.0;
pub const LINEAGE_DASH_GAP_PX: f32 = 4.0;
pub const LINEAGE_EDGE_W_PX: f32 = 1.6;
pub const LINEAGE_ARROW_PX: f32 = 6.0;
pub const LINEAGE_ROUTE_GAP_PX: f32 = 18.0;

// ---------------------------------------------------------------------------------------------
// Barras configuráveis (rail e ilha de ferramentas): `openspec/changes/barras-configuraveis`.

/// Chaves de `settings.txt` da disposição das barras.
pub const SETTING_RAIL_SIDE: &str = "rail_side";
pub const SETTING_TOOLS_DOCK: &str = "tools_dock";
pub const SETTING_TOOLS_COLLAPSED: &str = "tools_collapsed";
pub const SETTING_RAIL_HIDDEN: &str = "rail_hidden";
/// Separador da lista `rail_hidden` no arquivo.
pub const RAIL_HIDDEN_SEPARATOR: char = ',';

/// Valores de borda/lado (os mesmos da Web).
pub const SIDE_LEFT: &str = "left";
pub const SIDE_RIGHT: &str = "right";
pub const SIDE_TOP: &str = "top";
pub const SIDE_BOTTOM: &str = "bottom";

/// IDs estáveis dos botões do rail (os mesmos da Web). `palette` e `appearance` nunca ocultam.
pub const RAIL_ID_FILES: &str = "files";
pub const RAIL_ID_SCHEMA: &str = "schema";
pub const RAIL_ID_PROBLEMS: &str = "problems";
pub const RAIL_ID_EDITOR: &str = "editor";
pub const RAIL_ID_CONNECT: &str = "connect";
pub const RAIL_ID_IMPORT: &str = "import";
pub const RAIL_ID_EXPORT_DBML: &str = "export-dbml";
pub const RAIL_ID_EXPORT_CODE: &str = "export-code";
pub const RAIL_ID_EXPORT_IMAGE: &str = "export-image";
pub const RAIL_ID_AGENT: &str = "agent";
pub const RAIL_ID_THEME: &str = "theme";
pub const RAIL_ID_SHORTCUTS: &str = "shortcuts";
pub const RAIL_ID_PALETTE: &str = "palette";
pub const RAIL_ID_APPEARANCE: &str = "appearance";

/// IDs de elemento dos botões do rail (acessibilidade e harness).
pub const ID_RAIL_FILES: &str = "rail-files";
pub const ID_RAIL_SCHEMA: &str = "rail-schema";
pub const ID_RAIL_PROBLEMS: &str = "rail-problems";
pub const ID_RAIL_EDITOR: &str = "rail-editor";
pub const ID_RAIL_CONNECT: &str = "rail-connect";
pub const ID_RAIL_IMPORT: &str = "rail-import";
pub const ID_RAIL_EXPORT_DBML: &str = "rail-export-dbml";
pub const ID_RAIL_EXPORT_CODE: &str = "rail-export-code";
pub const ID_RAIL_EXPORT_IMAGE: &str = "rail-export-image";
pub const ID_RAIL_THEME: &str = "rail-theme";
pub const ID_RAIL_SHORTCUTS: &str = "rail-keys";
pub const ID_RAIL_PALETTE: &str = "rail-palette";

/// Botão do rail: lado, raio, ícone, barrinha de ativo e divisor do grupo de exportação.
pub const RAIL_BTN_PX: f32 = 34.0;
pub const RAIL_BTN_RADIUS_PX: f32 = 9.0;
pub const RAIL_ICON_PX: f32 = 17.0;
pub const RAIL_ACTIVE_BAR_TOP_PX: f32 = 9.0;
pub const RAIL_ACTIVE_BAR_W_PX: f32 = 2.0;
pub const RAIL_ACTIVE_BAR_H_PX: f32 = 16.0;
pub const RAIL_DIVIDER_W_PX: f32 = 20.0;
pub const RAIL_DIVIDER_MY_PX: f32 = 4.0;
pub const RAIL_DIVIDER_H_PX: f32 = 1.0;
/// Larguras mínimas dos submenus Exibir → Aparência e Botões da barra de atividades.
pub const APPEARANCE_MENU_W_PX: f32 = 260.0;
pub const RAIL_BUTTONS_MENU_W_PX: f32 = 240.0;

/// Ilha de ferramentas: distância até a borda do canvas.
pub const TOOLS_DOCK_MARGIN_PX: f32 = 12.0;
/// No topo, quanto a ilha desce para não cobrir a barra do Modo Foco / sala ao vivo.
pub const TOOLS_TOP_BAR_CLEARANCE_PX: f32 = 48.0;
/// Largura e altura reservadas para a ilha de zoom no canto inferior direito.
pub const TOOLS_ZOOM_ISLAND_W_PX: f32 = 216.0;
pub const TOOLS_ZOOM_ISLAND_H_PX: f32 = 40.0;
/// Espaço mínimo no eixo da borda para a ilha expandida; abaixo disso ela recolhe sozinha
/// (sem mudar a preferência salva).
pub const TOOLS_MIN_SPAN_PX: f32 = 400.0;
/// Lado dos botões da ilha de ferramentas.
pub const TOOLS_BTN_PX: f32 = 32.0;
/// Alça de arrasto da ilha (espessura e ícone).
pub const TOOLS_GRIP_PX: f32 = 20.0;
pub const TOOLS_GRIP_ICON_PX: f32 = 14.0;
/// Raio da alça e do botão recolhido.
pub const TOOLS_BTN_RADIUS_PX: f32 = 7.0;
/// Botão recolhido: ícone da ferramenta ativa e espaço até o chevron.
pub const TOOLS_COLLAPSED_ICON_PX: f32 = 16.0;
pub const TOOLS_COLLAPSED_GAP_PX: f32 = 2.0;
/// Prévia do arrasto: contorno que segue o ponteiro.
pub const TOOLS_PREVIEW_THICK_PX: f32 = 40.0;
pub const TOOLS_PREVIEW_LEN_PX: f32 = 160.0;
/// Zonas de encaixe destacadas durante o arrasto (espessura e opacidade).
pub const TOOLS_DROP_ZONE_PX: f32 = 56.0;
pub const TOOLS_DROP_ZONE_ALPHA: f32 = 0.10;
pub const TOOLS_DROP_ZONE_ACTIVE_ALPHA: f32 = 0.24;
/// Contexto de teclado da alça focada (Shift+Setas, Enter e Esc).
pub const TOOLS_GRIP_CTX: &str = "ToolsGrip";
/// IDs de UI da ilha de ferramentas.
pub const ID_TOOLS_ISLAND: &str = "canvas-tools";
pub const ID_TOOLS_GRIP: &str = "tools-grip";
pub const ID_TOOLS_COLLAPSED: &str = "tools-collapsed";
/// Grupo do catálogo dos comandos de disposição das barras.
pub const GROUP_VIEW: &str = "Exibir";

/// Limite máximo da pilha de desfazer do painel de conexões salvas (D6 / ticket 20).
pub const SAVED_CONNECTIONS_UNDO_LIMIT: usize = 50;
/// Nome da thread serial que executa operações de `connections.json` no processo Desktop.
pub const SAVED_CONNECTIONS_WORKER_NAME: &str = "saved-connections-worker";
/// Microcopy de conflito de revisão otimista (ticket 21; usado pelos painéis da Onda 4).
pub const SAVED_CONNECTIONS_CONFLICT_PT: &str = "Alterada em outro lugar";
#[allow(dead_code)]
pub const SAVED_CONNECTIONS_CONFLICT_EN: &str = "Changed elsewhere";
/// Microcopy de aviso e confirmação inline para TLS fraco em host remoto (ticket 14; Onda 4).
pub const SAVED_CONNECTIONS_WEAK_TLS_WARN_PT: &str =
    "Conexão remota sem verificação de certificado TLS";
#[allow(dead_code)]
pub const SAVED_CONNECTIONS_WEAK_TLS_WARN_EN: &str =
    "Remote connection without TLS certificate verification";
pub const SAVED_CONNECTIONS_WEAK_TLS_CONFIRM_PT: &str = "Conectar mesmo assim?";
#[allow(dead_code)]
pub const SAVED_CONNECTIONS_WEAK_TLS_CONFIRM_EN: &str = "Connect anyway?";

// ---------------------------------------------------------------------------
// Painel Conexões e Diálogo de Conexões Salvas (Onda 4: tickets 06, 07, 14)
// ---------------------------------------------------------------------------

/// Altura padrão de uma linha no painel Conexões (paridade com a sidebar de esquema).
pub const SAVED_CONN_ROW_H_PX: f32 = 24.0;
/// Duração do toast de desfazer no painel Conexões (D9: 8 s).
pub const SAVED_CONN_UNDO_TOAST_MS: u64 = 8_000;
/// Duração do toast pós-conexão "Salvar conexão?" (D9: 10 s).
pub const SAVED_CONN_POST_TOAST_MS: u64 = 10_000;
/// Intervalo de drenagem dos eventos da fila de conexões salvas na UI.
pub const SAVED_CONN_POLL_MS: u64 = 120;

/// IDs de elementos do painel Conexões e rail.
pub const ID_RAIL_CONNECTIONS: &str = "rail-connections";
pub const ID_CONNECTIONS_PANE: &str = "connections-pane";
pub const ID_CONNECTIONS_BODY: &str = "connections-body";
pub const ID_CONNECTIONS_SEARCH: &str = "connections-search";
pub const ID_CONNECTIONS_SEARCH_BTN: &str = "connections-search-btn";
pub const ID_CONNECTIONS_NEW_BTN: &str = "connections-new-btn";
pub const ID_CONNECTIONS_NEW_GROUP_BTN: &str = "connections-new-group-btn";
pub const ID_CONNECTIONS_CLOSE_BTN: &str = "connections-close-btn";
pub const ID_CONNECTIONS_EMPTY_NEW: &str = "connections-empty-new";
pub const ID_CONNECTIONS_REVEAL_FILE: &str = "connections-reveal-file";
pub const ID_CONNECTIONS_TOAST: &str = "connections-toast";
pub const ID_CONNECTIONS_TOAST_ACTION: &str = "connections-toast-action";
pub const ID_CONNECTIONS_TOAST_DISMISS: &str = "connections-toast-dismiss";
pub const ID_CONNECTIONS_NEW_GROUP_INPUT: &str = "connections-new-group-input";

/// IDs dos novos campos e botões do diálogo "Conectar ao banco".
pub const ID_DB_NAME: &str = "db-conn-name";
pub const ID_DB_GROUP: &str = "db-conn-group";
pub const ID_DB_GROUP_MENU: &str = "db-conn-group-menu";
pub const ID_DB_SAVE_PW: &str = "db-conn-save-pw";
pub const ID_DB_UPDATE_PW: &str = "db-conn-update-pw";
pub const ID_DB_SAVE: &str = "db-conn-save";
pub const ID_DB_SAVE_AS_NEW: &str = "db-conn-save-as-new";
pub const ID_DB_DUP_OPEN: &str = "db-conn-dup-open";
pub const ID_DB_WEAK_TLS_BANNER: &str = "db-conn-weak-tls";
pub const ID_DB_SAVED_NOTICE: &str = "db-conn-saved-notice";
pub const ID_DB_MISSING_PW_NOTICE: &str = "db-conn-missing-pw";

/// Prefixo de ação na área de transferência / contexto de teclado do painel Conexões.
pub const CTX_CONNECTIONS_PANEL: &str = "ConnectionsPanel";

/// Seletor de destino da FK no inspetor (#239): prefixos de ID dos botões e do cancelar.
pub const ID_FK_PICK_OPT_PREFIX: &str = "fk-pick-opt-";
pub const ID_FK_PICK_CANCEL_PREFIX: &str = "fk-pick-cancel-";

/// Plano do agente e comandos `/` do painel ACP.
pub const ACP_TEXT_PLAN: &str = "Plano";
/// Aviso quando o agente não retoma a conversa salva (histórico só visual).
pub const ACP_TEXT_CONTEXT_NOT_RESTORED: &str = "Este agente não retomou o contexto: a conversa acima é só o histórico salvo e ele não se lembra dela.";
pub const ACP_PLAN_MARK_PENDING: &str = "○";
pub const ACP_PLAN_MARK_IN_PROGRESS: &str = "◐";
pub const ACP_PLAN_MARK_COMPLETED: &str = "●";
pub const ACP_COMMAND_PREFIX: char = '/';
pub const ID_ACP_COMMAND_LIST: &str = "acp-command-list";
pub const ID_ACP_COMMAND_PREFIX: &str = "acp-command-";
