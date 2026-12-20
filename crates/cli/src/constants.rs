//! Constantes compartilhadas da CLI (cabeçalhos de segurança HTTP, CSP e modos TLS).

/// Nome (sem `--`) da flag de `dbml import` que informa o documento DBML base (modo Insert).
pub const IMPORT_INTO_FLAG: &str = "into";

/// Caminho padrão do documento HTML principal no bundle embutido.
pub const INDEX_HTML_PATH: &str = "index.html";
/// Página servida quando `crates/cli/web/` não tem o bundle (ele não é versionado: o CI e a release
/// o geram). Tem `<head>` para receber o shim do token, como o `index.html` real.
pub const MISSING_BUNDLE_HTML: &[u8] = b"<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>DB Modeling</title></head><body><h1>Web bundle not built</h1><p>Run <code>./scripts/build-web-assets.sh</code> (or <code>./scripts/sync-build.sh</code>) and rebuild the CLI.</p></body></html>";
/// Content-Type do documento HTML da SPA.
pub const CONTENT_TYPE_HTML: &str = "text/html; charset=utf-8";
/// Tag de abertura `<head>` onde o shim de token é inserido.
pub const HEAD_OPEN_TAG: &str = "<head>";
/// Meta que marca o `index.html` da demo pública (`--public-demo`); o canvas lê `dbml-mode=demo`.
pub const DEMO_META_TAG: &str = r#"<meta name="dbml-mode" content="demo">"#;

/// Valor do cabeçalho `X-Content-Type-Options`.
pub const HEADER_NOSNIFF: &str = "nosniff";
/// Valor do cabeçalho `X-Frame-Options`.
pub const HEADER_FRAME_DENY: &str = "DENY";
/// Valor do cabeçalho `Referrer-Policy`.
pub const HEADER_REFERRER_NO_REFERRER: &str = "no-referrer";

/// Prefixo da diretiva `Content-Security-Policy` antes do nonce.
pub const CSP_PREFIX: &str = "default-src 'self'; script-src 'self' 'nonce-";
/// Sufixo da diretiva `Content-Security-Policy` após o nonce.
pub const CSP_SUFFIX: &str = "' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' ws: wss:; frame-ancestors 'none'; base-uri 'self'; object-src 'none'";

/// Capacidade em bytes de um cabeçalho `ETag` SHA-256 com aspas (`"` + 64 hex + `"`).
pub const ETAG_HEADER_CAPACITY: usize = 66;

/// Prefixo de ativos com hash de conteúdo no nome (imutáveis em cache).
pub const IMMUTABLE_ASSETS_PREFIX: &str = "assets/";
/// Política de cache para ativos versionados por hash.
pub const CACHE_CONTROL_IMMUTABLE: &str = "public, max-age=31536000, immutable";
/// Política de cache para `index.html` e ativos não versionados.
pub const CACHE_CONTROL_NO_CACHE: &str = "no-cache";

/// Valores aceitos para o campo `tls` em `/api/introspect`.
pub const TLS_MODE_AUTO: &str = "auto";
pub const TLS_MODE_VERIFY: &str = "verify";
pub const TLS_MODE_REQUIRE: &str = "require";
pub const TLS_MODE_DISABLE: &str = "disable";

/// Rota pública de verificação de integridade (Docker `HEALTHCHECK` / probes).
pub const HEALTH_ROUTE: &str = "/health";
/// Content-Type para respostas JSON simples.
pub const CONTENT_TYPE_JSON: &str = "application/json";
/// Corpo JSON retornado por `GET /health`.
pub const HEALTH_BODY_OK: &str = r#"{"status":"ok"}"#;

/// Executável chamado pelo modo Comparar para ler a versão do arquivo no `HEAD`.
pub const GIT_PROGRAM: &str = "git";
/// Variáveis herdadas (ex.: de hooks do git) que redirecionariam o `git` para outro repositório.
pub const GIT_REPO_ENV_VARS: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_COMMON_DIR",
];

/// Resposta do servidor ao pedido `git_base` do cliente (versão base no git `HEAD`): `source` (sucesso) ou `error` + `error_code`.
pub const WS_MSG_GIT_BASE_RESULT: &str = "git_base_result";

/// Códigos de erro estáveis de `git_base_result` (o cliente traduz a mensagem a partir deles).
pub const GIT_BASE_ERR_GIT_UNAVAILABLE: &str = "git_unavailable";
pub const GIT_BASE_ERR_NOT_A_REPO: &str = "not_a_repo";
pub const GIT_BASE_ERR_NO_COMMITS: &str = "no_commits";
pub const GIT_BASE_ERR_UNTRACKED: &str = "untracked";
pub const GIT_BASE_ERR_NOT_UTF8: &str = "not_utf8";
/// Qualquer outra falha (arquivo ativo mudou, tarefa interrompida).
pub const GIT_BASE_ERR_OTHER: &str = "other";

/// Tipo de mensagem WebSocket enviada pelo servidor para eventos do agente ACP.
pub const WS_MSG_ACP_EVENT: &str = "acp_event";
/// Mensagem de erro quando ACP é bloqueado em modo `--public-demo`.
pub const ACP_PUBLIC_DEMO_DISABLED: &str =
    "ACP agents are disabled in --public-demo mode for security.";

// ---- `dbml acp-bridge` (agente ACP da extensão VS Code, ADR-0015) ----

/// Nome do subcomando que a extensão inicia para falar com o agente por JSON de uma linha no stdio.
pub const ACP_BRIDGE_SUBCOMMAND: &str = "acp-bridge";
/// Teto, em bytes, de uma linha JSON lida do stdin (cobre um arquivo de `MAX_FS_FILE_BYTES` escapado).
pub const ACP_BRIDGE_LINE_MAX_BYTES: usize = 32 * 1024 * 1024;
/// Tempo máximo, em ms, que o agente espera a extensão ler ou gravar um arquivo.
pub const ACP_BRIDGE_FS_TIMEOUT_MS: u64 = 30_000;
/// Tempo máximo, em ms, para o agente encerrar depois do fim do stdin.
pub const ACP_BRIDGE_SHUTDOWN_MS: u64 = 5_000;
/// Mensagem do evento `error` quando uma linha do stdin não é um comando nem uma resposta de arquivo.
pub const ACP_BRIDGE_BAD_LINE: &str = "linha inválida no canal do agente";
/// Mensagem quando a extensão não responde a um pedido de arquivo a tempo ou o canal fechou.
pub const ACP_BRIDGE_FS_UNANSWERED: &str = "a extensão não respondeu ao pedido de arquivo";

// ---- Live Collaborative Room & Stateless Relay ----

/// WebSocket route for joining a live collaborative room (first-message `ClientHello` auth).
pub const ROUTE_WS_ROOM: &str = "/ws/room/{room_id}";
/// Host-only endpoint to start a live collaborative room for the active document.
pub const ROUTE_API_ROOM_START: &str = "/api/room/start";
/// Host-only endpoint to stop the active live collaborative room.
pub const ROUTE_API_ROOM_STOP: &str = "/api/room/stop";
/// Host-only endpoint to query the active live collaborative room status.
pub const ROUTE_API_ROOM_STATUS: &str = "/api/room/status";
/// Host-only endpoint to start a direct P2P room (no relay, no WebSocket for guests).
pub const ROUTE_API_ROOM_DIRECT_START: &str = "/api/room/direct/start";
/// Host-only endpoint to issue a single-use direct-room invite (`#o=`/`#os=`).
pub const ROUTE_API_ROOM_DIRECT_INVITE: &str = "/api/room/direct/invite";
/// Host-only endpoint to consume a guest `dbml-answer:` code.
pub const ROUTE_API_ROOM_DIRECT_ACCEPT: &str = "/api/room/direct/accept";
/// JSON `code` for an invite already consumed by an accepted answer.
pub const DIRECT_ERR_INVITE_USED: &str = "invite_used";
/// JSON `code` for an invite past `DIRECT_INVITE_TTL_MS`.
pub const DIRECT_ERR_INVITE_EXPIRED: &str = "invite_expired";
/// JSON `code` for an unknown, malformed or tampered invite/answer.
pub const DIRECT_ERR_INVITE_INVALID: &str = "invite_invalid";
/// JSON `code` when the pending-invite limit (`MAX_PENDING_DIRECT_INVITES`) is reached.
pub const DIRECT_ERR_INVITE_LIMIT: &str = "invite_limit";
/// JSON `code` when no direct room is active or the room already stopped.
pub const DIRECT_ERR_NO_ROOM: &str = "no_direct_room";
/// Nome do arquivo do documento em memória de uma pasta sem nenhum `.dbml`: só vai ao disco na
/// primeira gravação (edição ou salvar).
pub const DEFAULT_WORKSPACE_FILE: &str = "schema.dbml";
/// Default role of a direct-room invite when the request omits `role`.
pub const DIRECT_INVITE_DEFAULT_ROLE: &str = "editor";
/// Viewer role name accepted by the direct-room invite endpoint.
pub const DIRECT_INVITE_VIEWER_ROLE: &str = "viewer";
/// Reason sent to peers when a direct room is replaced or stopped.
pub const DIRECT_ROOM_CLOSED_REASON: &str = "Host stopped the room";
/// Stateless relay endpoint to register a new zero-knowledge room.
pub const ROUTE_API_RELAY_ROOMS: &str = "/api/relay/rooms";
/// Default port for `dbml relay`.
pub const DEFAULT_RELAY_PORT: u16 = 8080;
/// Default maximum concurrent rooms hosted by `dbml relay`.
pub const DEFAULT_RELAY_MAX_ROOMS: usize = 256;
/// Environment variable for optional Bearer secret protecting `POST /api/relay/rooms`.
pub const ENV_RELAY_SECRET: &str = "DBML_RELAY_SECRET";
/// Máximo de salas que um mesmo IP pode registrar por janela em `POST /api/relay/rooms`
/// quando o relay roda sem `--secret` (com secret o chamador já é autenticado).
pub const RELAY_MAX_ROOM_CREATES_PER_IP_PER_MIN: u32 = 10;
/// Duração da janela fixa do limite de criação de salas por IP, em segundos.
pub const RELAY_ROOM_CREATE_WINDOW_SECS: u64 = 60;
/// Acima desta quantidade de IPs rastreados, janelas expiradas são podadas (evita crescer sem limite).
pub const RELAY_ROOM_CREATE_LIMITER_PRUNE_THRESHOLD: usize = 1024;
/// Resposta `429` quando o IP excede o limite de criação de salas.
pub const RELAY_ROOM_CREATE_RATE_LIMITED_MSG: &str = "Too many room registrations from this IP";
/// Tempo máximo, em ms, para entregar o `Close(4008)` a um consumidor lento cuja fila está cheia.
pub const SLOW_CONSUMER_CLOSE_TIMEOUT_MS: u64 = 5_000;
/// Rota para encerrar uma sala hospedada no relay (`DELETE`, `Authorization: Bearer <host_token>`).
pub const ROUTE_API_RELAY_ROOM: &str = "/api/relay/rooms/{room_id}";
/// Tempo máximo, em ms, das chamadas HTTP do Host ao relay externo (registro e encerramento).
pub const RELAY_HTTP_TIMEOUT_MS: u64 = 10_000;
/// Status HTTP com que o relay confirma o registro da sala.
pub const HTTP_STATUS_CREATED: u16 = 201;
/// Cabeçalho `Content-Type` das chamadas ao relay.
pub const HEADER_CONTENT_TYPE: &str = "Content-Type";
/// Cabeçalho `Authorization` das chamadas ao relay.
pub const HEADER_AUTHORIZATION: &str = "Authorization";
/// Esquemas de URL de relay (`ws`/`wss` viram `http`/`https` nas chamadas REST).
pub const SCHEME_WS: &str = "ws://";
pub const SCHEME_WSS: &str = "wss://";
pub const SCHEME_HTTP: &str = "http://";
pub const SCHEME_HTTPS: &str = "https://";
/// Sufixo do WebSocket da sala numa URL de relay colada pelo usuário.
pub const RELAY_WS_ROOM_SUFFIX: &str = "/ws/room";
/// Motivo da sala local desfeita quando o relay externo recusa o registro.
pub const RELAY_REGISTER_FAILED_REASON: &str = "Relay registration failed";
/// Prefixo do aviso do `--share` quando a sala não pôde ser registrada no relay.
pub const SHARE_RELAY_REGISTER_FAILED: &str = "Live room not started, relay registration failed:";
/// Rota do WebSocket clássico do documento (`dbml run`); o relay não a serve.
pub const ROUTE_WS_CLASSIC: &str = "/ws";
/// Prefixo do esquema `Bearer` no cabeçalho `Authorization`.
pub const AUTH_BEARER_PREFIX: &str = "Bearer ";
/// Cabeçalho HTTP alternativo para enviar o token de sessão da CLI em rotas `/api/*`.
pub const HEADER_X_DBML_TOKEN: &str = "x-dbml-token";
/// Corpo HTTP `401` quando o token de sessão está ausente ou inválido.
pub const AUTH_MISSING_OR_INVALID_MSG: &str = "missing or invalid session token";
/// Corpo HTTP `403` quando `Host` ou `Origin` não pertencem à allowlist.
pub const AUTH_FORBIDDEN_HOST_OR_ORIGIN_MSG: &str = "forbidden host or origin";
/// Tipo da mensagem inicial de autenticação enviada pelo cliente no `/ws`.
pub const WS_MSG_AUTH: &str = "auth";
/// Tempo máximo, em ms, para o cliente enviar a primeira mensagem `auth` válida no `/ws`.
pub const WS_AUTH_TIMEOUT_MS: u64 = 5_000;
/// Código de fechamento WebSocket para autenticação ausente, inválida ou expirada no `/ws`.
pub const WS_CLOSE_UNAUTHORIZED: u16 = 4401;
/// Motivo de fechamento WebSocket para autenticação ausente, inválida ou expirada no `/ws`.
pub const WS_REASON_UNAUTHORIZED: &str = "Unauthorized";
/// Motivo enviado aos peers quando o Host encerra a sala no relay.
pub const RELAY_ROOM_CLOSED_BY_HOST_REASON: &str = "Host closed the room";
/// Resposta `401` quando o token do Host não confere no encerramento da sala.
pub const RELAY_ROOM_CLOSE_UNAUTHORIZED_MSG: &str = "Invalid host token";
/// Resposta `404` quando a sala não existe no relay.
pub const RELAY_ROOM_NOT_FOUND_MSG: &str = "Room not found";
/// Tempo máximo, em ms, para enfileirar `CloseRoom` quando o mailbox do actor está cheio.
pub const ROOM_CLOSE_SEND_TIMEOUT_MS: u64 = 5_000;
/// Tempo máximo, em ms, que o watcher espera para entregar uma edição externa ao actor da sala.
pub const WATCHER_ROOM_SEND_TIMEOUT_MS: u64 = 2_000;
/// Espera, em ms, antes de o watcher reentregar à sala uma edição externa cujo envio estourou o prazo.
pub const WATCHER_ROOM_RETRY_DELAY_MS: u64 = 500;
/// Variável de ambiente que liga `--trust-proxy` no `dbml relay`.
pub const ENV_RELAY_TRUST_PROXY: &str = "DBML_RELAY_TRUST_PROXY";
/// Cabeçalho com a cadeia de IPs de clientes preenchido por proxies reversos.
pub const HEADER_X_FORWARDED_FOR: &str = "x-forwarded-for";
/// Motivo enviado aos peers quando o Host troca de arquivo ativo (a sala fica presa ao arquivo).
pub const ROOM_CLOSED_FILE_SWITCH_REASON: &str = "Host switched the active file";
/// Janela, em ms, que o watcher espera após um evento para agrupar rajadas de notificações.
pub const WATCHER_DEBOUNCE_MS: u64 = 60;
/// Tipo da mensagem WebSocket que avisa os clientes de uma alteração externa no documento.
pub const WS_MSG_EXTERNAL_CHANGE: &str = "external_change";
/// Nome padrão exibido para o Host da CLI em `Welcome.peers` quando `--p2p` está ativo.
pub const DEFAULT_HOST_DISPLAY_NAME: &str = "Host";
/// `host:porta` usado para montar a URL base do convite quando a requisição não traz `Host`.
pub const DIRECT_FALLBACK_HOST_PORT: &str = "127.0.0.1:3000";
/// Folga em ms somada a `RTC_SHUTDOWN_GRACE_MS` ao aguardar o encerramento da task `RtcHostAcceptor`.
pub const RTC_SHUTDOWN_JOIN_SLACK_MS: u64 = 200;
/// Aviso exibido no terminal quando o Host sobe uma sala com `--p2p` (exposição de IP, D15).
pub const P2P_IP_EXPOSURE_NOTICE: &str = "Direct connection enabled (participants see your IP)";

// ---- `dbml rtc-edge` (sidecar WebRTC do VS Code, ADR-0014 §10.1) ----

/// Parâmetro de query do WebSocket local que carrega o token efêmero do edge.
pub const RTC_EDGE_TOKEN_QUERY_PARAM: &str = "edge_token";
/// Tamanho mínimo, em caracteres, do token efêmero do edge (entropia suficiente contra adivinhação).
pub const RTC_EDGE_MIN_TOKEN_LEN: usize = 16;
/// Teto, em bytes, de uma linha JSON lida do stdin (configuração ou comando).
pub const RTC_EDGE_STDIN_LINE_MAX_BYTES: usize = 64 * 1024;
/// Tempo máximo, em ms, para a extensão enviar a linha de configuração depois de subir o processo.
pub const RTC_EDGE_CONFIG_TIMEOUT_MS: u64 = 10_000;
/// Tempo máximo, em ms, para abrir o WebSocket remoto (relay ou Host) de um convidado/Host.
pub const RTC_EDGE_UPSTREAM_CONNECT_TIMEOUT_MS: u64 = 10_000;
/// Quadros que o edge guarda do cliente local enquanto o link RTC da sala direta ainda abre.
pub const RTC_EDGE_PENDING_LOCAL_FRAMES: usize = 256;
/// Capacidade da fila de saída (edge -> extensão) de cada sessão local.
pub const RTC_EDGE_LOCAL_QUEUE_CAPACITY: usize = 512;
/// Código de fechamento enviado ao cliente local quando o upstream cai (não terminal: o cliente reconecta).
pub const RTC_EDGE_CLOSE_UPSTREAM_LOST: u16 = 1011;
/// Código de fechamento enviado ao cliente local quando ele viola o protocolo do edge.
pub const RTC_EDGE_CLOSE_PROTOCOL: u16 = 1002;
/// Código de fechamento da sala direta: o link RTC terminou e o convite não pode ser reusado.
pub const RTC_EDGE_CLOSE_DIRECT_LOST: u16 = 4410;
/// Endereço de loopback em que o edge escuta (porta efêmera, nunca outra interface).
pub const RTC_EDGE_BIND_IP: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
/// Papel do convidado quando o comando `create_direct_invite` não informa nenhum.
pub const RTC_EDGE_DEFAULT_INVITE_ROLE: collab::PeerRole = collab::PeerRole::Editor;
/// Códigos estáveis do evento `error` (a extensão escolhe a mensagem a partir deles).
pub const RTC_EDGE_ERR_BAD_CONFIG: &str = "bad_config";
pub const RTC_EDGE_ERR_BAD_COMMAND: &str = "bad_command";
pub const RTC_EDGE_ERR_INVALID_INVITE: &str = "invalid_invite";
pub const RTC_EDGE_ERR_DIRECT_FAILED: &str = "direct_failed";
/// Convidado recusado na admissão (evento sem pedido: não responde a nenhum comando).
pub const RTC_EDGE_ERR_DIRECT_REFUSED: &str = "direct_refused";
pub const RTC_EDGE_ERR_UPSTREAM: &str = "upstream";
pub const RTC_EDGE_ERR_P2P_UNAVAILABLE: &str = "p2p_unavailable";
pub const RTC_EDGE_ERR_INVITE_EXPIRED: &str = "invite_expired";
/// Motivo informado no evento `direct_closed` quando o ator da sala direta parou sem motivo próprio.
pub const RTC_EDGE_DIRECT_STOPPED_REASON: &str = "stopped";
/// Motivo do fechamento do WS local quando já existe uma sessão ativa nesse papel.
pub const RTC_EDGE_REASON_BUSY: &str = "session already active";
/// Motivo do fechamento do WS local quando o limite de conexões do hub local estourou.
pub const RTC_EDGE_REASON_TOO_MANY: &str = "too many connections";
/// Motivo do fechamento do WS local quando o convite direto já foi ligado a outra sessão.
pub const RTC_EDGE_REASON_USED: &str = "session already used";

/// Multiplicador dos orçamentos de taxa de um convidado do Host-ponte (`1` = orçamento de um
/// convidado comum do hub).
pub const PEER_LIMITS_SCALE: u32 = 1;

// ---- Conexões salvas (`/api/connections`, `/api/introspect` com `connection_id`) ----

/// Prefixo de caminhos de API (sem barra inicial) que nunca devem cair no fallback SPA `index.html`.
pub const API_PATH_PREFIX: &str = "api/";
/// Caminho exato `api` (sem barra inicial) que também retorna `404` no fallback estático.
pub const API_PATH_ROOT: &str = "api";

/// Rota HTTP para listar e criar conexões salvas.
pub const ROUTE_API_CONNECTIONS: &str = "/api/connections";
/// Rota HTTP para atualizar ou apagar uma conexão salva pelo `id`.
pub const ROUTE_API_CONNECTION: &str = "/api/connections/{id}";
/// Rota HTTP para restaurar uma conexão recém-apagada a partir da lixeira em RAM.
pub const ROUTE_API_CONNECTION_RESTORE: &str = "/api/connections/{id}/restore";
/// Rota HTTP para criar grupos de conexões.
pub const ROUTE_API_CONNECTION_GROUPS: &str = "/api/connections/groups";
/// Rota HTTP para atualizar ou apagar um grupo de conexões pelo `id`.
pub const ROUTE_API_CONNECTION_GROUP: &str = "/api/connections/groups/{id}";
/// Rota HTTP de introspecção completa do catálogo de banco de dados.
pub const ROUTE_API_INTROSPECT: &str = "/api/introspect";
/// Rota HTTP de teste de credenciais e listagem de schemas do banco de dados.
pub const ROUTE_API_INTROSPECT_TEST: &str = "/api/introspect/test";

/// Evento WebSocket emitido quando `connections.json` muda externamente no disco.
pub const WS_MSG_CONNECTIONS_CHANGED: &str = "connections_changed";

/// Tempo de vida em segundos da lixeira em RAM para desfazer exclusão de conexão (alinhado ao toast).
pub const UNDO_TOAST_TTL_SECS: u64 = 8;
/// Janela de debounce em ms do watcher de `connections.json`.
pub const CONNECTIONS_WATCHER_DEBOUNCE_MS: u64 = 80;
/// Máximo de requisições de introspecção/teste por `connection_id` dentro de uma janela.
pub const INTROSPECT_CONN_RATE_LIMIT_MAX: usize = 20;
/// Duração da janela de rate limit para introspecção por `connection_id`, em segundos.
pub const INTROSPECT_CONN_RATE_LIMIT_WINDOW_SECS: u64 = 60;
/// Número máximo de novas tentativas quando o check TOCTOU detecta mudança entre ler metadado e segredo.
pub const INTROSPECT_TOCTOU_MAX_RETRIES: usize = 1;

/// Códigos de erro estáveis da API de conexões e introspecção por `connection_id`.
pub const CONN_ERR_NOT_FOUND: &str = "not_found";
pub const CONN_ERR_CONFLICT: &str = "conflict";
pub const CONN_ERR_MISSING_IF_MATCH: &str = "missing_if_match";
pub const CONN_ERR_INVALID_IF_MATCH: &str = "invalid_if_match";
pub const CONN_ERR_CONFLICTING_FIELDS: &str = "conflicting_fields";
pub const CONN_ERR_RATE_LIMITED: &str = "rate_limited";
pub const CONN_ERR_TARGET_CHANGED: &str = "target_changed";
pub const CONN_ERR_PASSWORD_MISSING: &str = "password_missing";
pub const CONN_ERR_TOCTOU_CHANGED: &str = "connection_changed";
pub const CONN_ERR_KEYCHAIN_UNAVAILABLE: &str = "keychain_unavailable";
pub const CONN_ERR_STORE_CORRUPT: &str = "store_corrupt";
pub const CONN_ERR_UNSUPPORTED_DIALECT: &str = "unsupported_dialect";
pub const CONN_ERR_UNEXPECTED_BODY: &str = "unexpected_body";
pub const CONN_ERR_INVALID_INPUT: &str = "invalid_input";

/// Mensagens uniformes e seguras (nunca incluem senhas nem distinguem inexistente de sem senha).
pub const CONN_MSG_NOT_FOUND: &str = "connection not found";
pub const CONN_MSG_GROUP_NOT_FOUND: &str = "group not found";
pub const CONN_MSG_CONFLICT: &str = "revision conflict; reload and retry";
pub const CONN_MSG_MISSING_IF_MATCH: &str = "missing If-Match header with expected revision";
pub const CONN_MSG_INVALID_IF_MATCH: &str = "invalid If-Match revision header";
pub const CONN_MSG_CONFLICTING_FIELDS: &str =
    "connection_id cannot be combined with explicit connection fields";
pub const CONN_MSG_RATE_LIMITED: &str = "too many connection introspection requests";
pub const CONN_MSG_TARGET_CHANGED: &str = "connection target changed since the password was saved";
pub const CONN_MSG_PASSWORD_MISSING: &str = "saved password not found in system keychain";
pub const CONN_MSG_TOCTOU_CHANGED: &str = "connection changed while reading credentials; retry";
pub const CONN_MSG_UNEXPECTED_BODY: &str = "restore does not accept connection fields in body";
