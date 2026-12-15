import {
  CONNECTION_URL_SCHEMES,
  DEFAULT_DB_PORT,
  REDACTED,
  SQL_DIALECT,
  TLS_MODE,
  TLS_QUERY_PARAM,
} from './constants.js';
import type { IntrospectRequest, TlsMode } from './introspect.js';

type DbDialect = IntrospectRequest['dialect'];

/** URL sem a senha: ela vai pelo stdin (`--password-stdin`) ou serve de base ao mascaramento. */
export function buildUrl(req: IntrospectRequest): string {
  if (req.dialect === SQL_DIALECT.SQLITE) {
    if (!req.path.trim()) throw new Error('Choose a SQLite database file.');
    return req.path.trim();
  }
  if (!req.user.trim()) throw new Error('user is required');
  const host = req.host.trim() || 'localhost';
  const hostPart = host.includes(':') && !host.startsWith('[') ? `[${host}]` : host;
  const port = req.port ?? DEFAULT_DB_PORT[req.dialect];
  const scheme = req.dialect;
  let url = `${scheme}://${encodeURIComponent(req.user.trim())}@${hostPart}:${port}`;
  if (req.database.trim()) url += `/${encodeURIComponent(req.database.trim())}`;
  const tls = req.tls ?? TLS_MODE.AUTO;
  const tlsQuery =
    req.dialect === SQL_DIALECT.POSTGRES
      ? tls === TLS_MODE.VERIFY
        ? TLS_QUERY_PARAM.PG_VERIFY
        : tls === TLS_MODE.REQUIRE
          ? TLS_QUERY_PARAM.PG_REQUIRE
          : tls === TLS_MODE.DISABLE
            ? TLS_QUERY_PARAM.PG_DISABLE
            : ''
      : req.dialect === SQL_DIALECT.MYSQL
        ? tls === TLS_MODE.VERIFY
          ? TLS_QUERY_PARAM.MYSQL_VERIFY
          : tls === TLS_MODE.REQUIRE
            ? TLS_QUERY_PARAM.MYSQL_REQUIRE
            : tls === TLS_MODE.DISABLE
              ? TLS_QUERY_PARAM.MYSQL_DISABLE
              : ''
        : req.dialect === SQL_DIALECT.SQLSERVER
          ? tls === TLS_MODE.VERIFY
            ? TLS_QUERY_PARAM.SQLSERVER_VERIFY
            : tls === TLS_MODE.REQUIRE
              ? TLS_QUERY_PARAM.SQLSERVER_REQUIRE
              : tls === TLS_MODE.DISABLE
                ? TLS_QUERY_PARAM.SQLSERVER_DISABLE
                : req.trust_server_certificate
                  ? TLS_QUERY_PARAM.SQLSERVER_TRUST_CERT
                  : ''
          : '';
  if (tlsQuery) url += `?${tlsQuery}`;
  return url;
}

/** Consulta TLS reconhecida, por banco (o que `buildUrl` gera, ao contrário). */
const TLS_BY_QUERY: Readonly<Record<DbDialect, ReadonlyArray<readonly [string, TlsMode]>>> = {
  [SQL_DIALECT.POSTGRES]: [
    [TLS_QUERY_PARAM.PG_VERIFY, TLS_MODE.VERIFY],
    [TLS_QUERY_PARAM.PG_REQUIRE, TLS_MODE.REQUIRE],
    [TLS_QUERY_PARAM.PG_DISABLE, TLS_MODE.DISABLE],
  ],
  [SQL_DIALECT.MYSQL]: [
    [TLS_QUERY_PARAM.MYSQL_VERIFY, TLS_MODE.VERIFY],
    [TLS_QUERY_PARAM.MYSQL_REQUIRE, TLS_MODE.REQUIRE],
    [TLS_QUERY_PARAM.MYSQL_DISABLE, TLS_MODE.DISABLE],
  ],
  [SQL_DIALECT.SQLSERVER]: [
    [TLS_QUERY_PARAM.SQLSERVER_VERIFY, TLS_MODE.VERIFY],
    [TLS_QUERY_PARAM.SQLSERVER_REQUIRE, TLS_MODE.REQUIRE],
    [TLS_QUERY_PARAM.SQLSERVER_DISABLE, TLS_MODE.DISABLE],
  ],
  [SQL_DIALECT.SQLITE]: [],
};

const decode = (part: string): string => decodeURIComponent(part);

/** Pedido de introspecção de um arquivo SQLite (sem rede nem senha). */
export function sqliteRequest(path: string): IntrospectRequest {
  return {
    dialect: SQL_DIALECT.SQLITE,
    host: '',
    port: null,
    database: '',
    user: '',
    password: '',
    path,
    trust_server_certificate: false,
    schemas: [],
  };
}

/**
 * Converte `esquema://usuario:senha@host:porta/banco?opções` no pedido que a CLI usa (a senha
 * continua separada da URL, para seguir pelo stdin). Lança `Error` com mensagem curta, sem
 * repetir o texto digitado.
 */
export function parseConnectionString(dialect: DbDialect, text: string): IntrospectRequest {
  const trimmed = text.trim();
  let url: URL;
  try {
    url = new URL(trimmed);
  } catch {
    throw new Error('invalid connection string');
  }
  if (!CONNECTION_URL_SCHEMES[dialect].includes(url.protocol)) throw new Error(`expected a ${dialect} connection string`);
  const query = url.search.replace(/^\?/, '');
  const tls = TLS_BY_QUERY[dialect].find(([q]) => q === query)?.[1];
  return {
    dialect,
    host: url.hostname,
    port: url.port === '' ? null : Number(url.port),
    database: decode(url.pathname.replace(/^\//, '')),
    user: decode(url.username),
    password: decode(url.password),
    path: '',
    trust_server_certificate: dialect === SQL_DIALECT.SQLSERVER && query.includes(TLS_QUERY_PARAM.SQLSERVER_TRUST_CERT),
    ...(tls ? { tls } : {}),
    schemas: [],
  };
}

/** Troca por `***` cada segredo que aparecer em `text` (mensagens de erro, log). */
export function redactSecrets(text: string, secrets: readonly string[]): string {
  let out = text;
  for (const secret of secrets) if (secret) out = out.split(secret).join(REDACTED);
  return out;
}
