import type { ConnectionId, SavedConnection, SavedConnectionDialect, SavedTlsMode } from '../shared/saved-types.js';
import { SQL_DIALECT, TLS_MODE, WEAK_TLS_RULES } from './constants.js';

/** Verifica se `host` aponta apenas para a própria máquina (`localhost`, `127.0.0.0/8`, `::1` ou vazio). */
export function isLoopbackHost(host: string): boolean {
  const normalized = host.trim().replace(/^\[/, '').replace(/\]$/, '');
  if (!normalized || normalized.toLowerCase() === WEAK_TLS_RULES.LOCALHOST) return true;
  if (WEAK_TLS_RULES.IPV4_LOOPBACK_RE.test(normalized)) return true;
  const lower = normalized.toLowerCase();
  return lower === WEAK_TLS_RULES.IPV6_LOOPBACK_SHORT || lower === WEAK_TLS_RULES.IPV6_LOOPBACK_FULL;
}

/** Retorna `true` quando `(dialect, host)` alcança um host remoto pela rede. */
export function isRemoteConnection(dialect: SavedConnectionDialect, host: string): boolean {
  if (dialect === SQL_DIALECT.SQLITE) return false;
  const trimmed = host.trim();
  if (trimmed.startsWith(WEAK_TLS_RULES.UNIX_SOCKET_PREFIX)) return false;
  return !isLoopbackHost(trimmed);
}

/**
 * Retorna `true` quando as configurações de TLS permitem tráfego em texto claro ou pulam a
 * verificação do certificado do servidor.
 */
export function isWeakTls(
  dialect: SavedConnectionDialect,
  tls: SavedTlsMode,
  trustServerCertificate: boolean
): boolean {
  if (dialect === SQL_DIALECT.SQLITE) return false;
  return (
    tls === TLS_MODE.DISABLE ||
    tls === TLS_MODE.REQUIRE ||
    (dialect === SQL_DIALECT.SQLSERVER && trustServerCertificate)
  );
}

/** Retorna `true` quando a conexão alcança host remoto com TLS fraco e exige aviso/confirmação. */
export function needsWeakTlsWarning(
  conn: Pick<SavedConnection, 'dialect' | 'host' | 'tls' | 'trust_server_certificate'>
): boolean {
  return (
    isRemoteConnection(conn.dialect, conn.host) &&
    isWeakTls(conn.dialect, conn.tls, conn.trust_server_certificate)
  );
}

/**
 * Rastreador em memória de confirmações de TLS fraco por `(id, rev)` (ticket 14).
 * Qualquer edição que altere o `rev` invalida automaticamente a confirmação anterior.
 */
export class WeakTlsAckTracker {
  private readonly ackedRevs = new Map<ConnectionId, number>();

  acknowledge(id: ConnectionId, rev: number): void {
    this.ackedRevs.set(id, rev);
  }

  isAcknowledged(id: ConnectionId, rev: number): boolean {
    return this.ackedRevs.get(id) === rev;
  }

  needsConfirmation(conn: SavedConnection): boolean {
    return needsWeakTlsWarning(conn) && !this.isAcknowledged(conn.id, conn.rev);
  }

  revoke(id: ConnectionId): void {
    this.ackedRevs.delete(id);
  }

  retainConnections(connections: readonly SavedConnection[]): void {
    for (const [id, ackRev] of this.ackedRevs.entries()) {
      if (!connections.some((c) => c.id === id && c.rev === ackRev)) {
        this.ackedRevs.delete(id);
      }
    }
  }

  clear(): void {
    this.ackedRevs.clear();
  }
}
