/**
 * Regras puras do modelo de conexões salvas (`db-introspect::saved`) e ponte Wasm com fallback TS.
 * Mantém paridade 1:1 com `crates/db-introspect/src/saved/` (`query.rs`, `ops.rs`, `weak_tls.rs`).
 * Nenhuma função armazena ou expõe senhas.
 */

import { buildDisplayUrl } from './connect-db';
import { CONNECTIONS_LIMITS, PASSWORD_MASK, SAVED_MODEL, TLS_MODE } from './constants';
import type {
  ApplySavedOpResult,
  ConnectionCandidate,
  ConnectionGroup,
  ConnectionId,
  GroupId,
  GroupMemberRef,
  SavedConnection,
  SavedConnectionDialect,
  SavedConnections,
  SavedOp,
  SavedTlsMode,
  SortedConnectionsView,
  SortedGroup,
} from './saved-types';
import type { WasmApi } from './types';

function defaultPortFor(dialect: SavedConnectionDialect): number | null {
  switch (dialect) {
    case 'postgres':
      return SAVED_MODEL.DEFAULT_PORT_POSTGRES;
    case 'mysql':
      return SAVED_MODEL.DEFAULT_PORT_MYSQL;
    case 'sqlserver':
      return SAVED_MODEL.DEFAULT_PORT_SQLSERVER;
    case 'sqlite':
      return null;
  }
}

function normalizedHost(host: string | undefined): string {
  const trimmed = (host ?? '').trim();
  return trimmed === '' ? SAVED_MODEL.DEFAULT_HOST : trimmed;
}

function effectivePort(dialect: SavedConnectionDialect, port: number | null | undefined): number | null {
  return port ?? defaultPortFor(dialect);
}

/** Retorna `true` se `host` for um endereço de loopback (localhost, 127.0.0.0/8, ::1 ou vazio). */
export function isLoopbackHost(host: string): boolean {
  const trimmed = host.trim();
  const stripped = trimmed.startsWith('[') && trimmed.endsWith(']')
    ? trimmed.slice(1, -1)
    : trimmed;
  if (stripped === '' || stripped.toLowerCase() === SAVED_MODEL.LOOPBACK_HOST_LOCAL) {
    return true;
  }
  if (stripped === SAVED_MODEL.LOOPBACK_V6_SHORT || stripped === SAVED_MODEL.LOOPBACK_V6_FULL) {
    return true;
  }
  if (stripped.startsWith(SAVED_MODEL.LOOPBACK_V4_PREFIX)) {
    const octets = stripped.split('.');
    if (
      octets.length === SAVED_MODEL.OCTET_COUNT_V4 &&
      octets.every((o) => /^\d{1,3}$/.test(o) && Number(o) >= 0 && Number(o) <= SAVED_MODEL.OCTET_MAX)
    ) {
      return Number(octets[0]) === 127;
    }
  }
  return false;
}

/**
 * Retorna `true` quando `(dialect, host)` atinge um host remoto pela rede
 * (exclui SQLite, sockets Unix `/...`, host vazio e loopback).
 */
export function isRemoteConnection(dialect: SavedConnectionDialect, host: string): boolean {
  if (dialect === 'sqlite') return false;
  const trimmed = host.trim();
  if (trimmed.startsWith(SAVED_MODEL.UNIX_SOCKET_PREFIX)) return false;
  return !isLoopbackHost(trimmed);
}

/**
 * Retorna `true` quando a configuração TLS permite texto plano (`disable`) ou pula verificação de
 * certificado (`require`, ou SQL Server com `trust_server_certificate = true`).
 */
export function isWeakTls(
  dialect: SavedConnectionDialect,
  tls: SavedTlsMode,
  trustServerCertificate: boolean
): boolean {
  if (dialect === 'sqlite') return false;
  return (
    tls === TLS_MODE.DISABLE ||
    tls === TLS_MODE.REQUIRE ||
    (dialect === 'sqlserver' && trustServerCertificate)
  );
}

/** Retorna `true` quando a conexão salva atinge host remoto com TLS fraco (ticket 14). */
export function needsWeakTlsWarning(conn: Pick<SavedConnection, 'dialect' | 'host' | 'tls' | 'trust_server_certificate'>): boolean {
  return (
    isRemoteConnection(conn.dialect, conn.host) &&
    isWeakTls(conn.dialect, conn.tls, conn.trust_server_certificate)
  );
}

/**
 * Rastreador em memória de confirmações de TLS fraco por `(ConnectionId, rev)` (ticket 14).
 * Qualquer alteração em destino/TLS incrementa `rev` e invalida a confirmação anterior.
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
    const byId = new Map(connections.map((c) => [c.id, c.rev]));
    for (const [id, rev] of this.ackedRevs) {
      if (byId.get(id) !== rev) {
        this.ackedRevs.delete(id);
      }
    }
  }

  clear(): void {
    this.ackedRevs.clear();
  }

  get size(): number {
    return this.ackedRevs.size;
  }
}

/** Comparador alfabético natural (case-insensitive com ordem numérica para sequências de dígitos). */
export function naturalCompare(a: string, b: string): number {
  const cmpCase = (x: string, y: string, caseSensitive: boolean): number => {
    let xi = 0;
    let yi = 0;
    while (xi < x.length && yi < y.length) {
      const xd = x.charCodeAt(xi) >= 48 && x.charCodeAt(xi) <= 57;
      const yd = y.charCodeAt(yi) >= 48 && y.charCodeAt(yi) <= 57;
      if (xd && yd) {
        let xe = xi;
        while (xe < x.length && x.charCodeAt(xe) >= 48 && x.charCodeAt(xe) <= 57) xe++;
        let ye = yi;
        while (ye < y.length && y.charCodeAt(ye) >= 48 && y.charCodeAt(ye) <= 57) ye++;
        const dx = x.slice(xi, xe);
        const dy = y.slice(yi, ye);
        const tx = dx.replace(/^0+/, '');
        const ty = dy.replace(/^0+/, '');
        if (tx.length !== ty.length) return tx.length - ty.length;
        if (tx !== ty) return tx < ty ? -1 : 1;
        if (dx.length !== dy.length) return dx.length - dy.length;
        xi = xe;
        yi = ye;
        continue;
      }
      const xc = x.codePointAt(xi)!;
      const yc = y.codePointAt(yi)!;
      const xs = String.fromCodePoint(xc);
      const ys = String.fromCodePoint(yc);
      const xl = caseSensitive ? xs : xs.toLowerCase();
      const yl = caseSensitive ? ys : ys.toLowerCase();
      if (xl !== yl) return xl < yl ? -1 : 1;
      xi += xs.length;
      yi += ys.length;
    }
    return x.length - xi - (y.length - yi);
  };
  return cmpCase(a, b, false) || cmpCase(a, b, true);
}

/** Sugere um nome amigável (`user@host/db` ou nome do arquivo SQLite). */
export function suggestConnectionName(wasm: WasmApi | undefined, candidate: ConnectionCandidate): string {
  if (wasm?.suggest_connection_name) {
    try {
      return wasm.suggest_connection_name(candidate);
    } catch {
      // Fallback TS se o Wasm não tiver a função ou estiver indisponível
    }
  }
  if (candidate.dialect === 'sqlite') {
    const trimmed = (candidate.path ?? '').trim();
    const parts = trimmed.split(/[\\/]/).filter((s) => s.length > 0);
    return parts.length > 0 ? parts[parts.length - 1] : SAVED_MODEL.SUGGEST_SQLITE_FALLBACK;
  }
  const user = (candidate.user ?? '').trim();
  const host = normalizedHost(candidate.host);
  const db = (candidate.database ?? '').trim();
  if (user && db) return `${user}@${host}/${db}`;
  if (user) return `${user}@${host}`;
  if (db) return `${host}/${db}`;
  return host;
}

/** Visão em árvore ordenada naturalmente, com conexões sem grupo ao final. */
export function sortedSavedConnectionsView(
  wasm: WasmApi | undefined,
  state: SavedConnections
): SortedConnectionsView {
  if (wasm?.sorted_saved_connections_view) {
    try {
      return wasm.sorted_saved_connections_view(state);
    } catch {
      // Fallback TS
    }
  }
  const sortedGroups = [...state.groups].sort(
    (a, b) => naturalCompare(a.name, b.name) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)
  );
  const byGroup = new Map<GroupId, SavedConnection[]>();
  for (const g of sortedGroups) byGroup.set(g.id, []);
  const ungrouped: SavedConnection[] = [];
  for (const conn of state.connections) {
    const bucket = conn.group ? byGroup.get(conn.group) : undefined;
    if (bucket) bucket.push(conn);
    else ungrouped.push(conn);
  }
  const cmpConns = (a: SavedConnection, b: SavedConnection) =>
    naturalCompare(a.name, b.name) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
  ungrouped.sort(cmpConns);
  const groups: SortedGroup[] = sortedGroups.map((group) => {
    const connections = byGroup.get(group.id) ?? [];
    connections.sort(cmpConns);
    return { group, connections };
  });
  return { groups, ungrouped };
}

/** Busca conexões por nome, host, banco, caminho SQLite ou nome do grupo (case-insensitive). */
export function searchSavedConnections(
  wasm: WasmApi | undefined,
  state: SavedConnections,
  query: string
): SavedConnection[] {
  if (wasm?.search_saved_connections) {
    try {
      return wasm.search_saved_connections(state, query);
    } catch {
      // Fallback TS
    }
  }
  const needle = query.trim().toLowerCase();
  const groupNames = new Map(state.groups.map((g) => [g.id, g.name.toLowerCase()]));
  const matches = state.connections.filter((conn) => {
    if (!needle) return true;
    const gname = conn.group ? groupNames.get(conn.group) : undefined;
    return (
      conn.name.toLowerCase().includes(needle) ||
      conn.host.toLowerCase().includes(needle) ||
      conn.database.toLowerCase().includes(needle) ||
      (conn.dialect === 'sqlite' && conn.path.toLowerCase().includes(needle)) ||
      (gname !== undefined && gname.includes(needle))
    );
  });
  return matches.sort(
    (a, b) => naturalCompare(a.name, b.name) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)
  );
}

/** Procura outra conexão com o mesmo dialeto, host, porta, banco e usuário (ou caminho SQLite). */
export function findDuplicateConnection(
  wasm: WasmApi | undefined,
  state: SavedConnections,
  candidate: ConnectionCandidate
): SavedConnection | null {
  if (wasm?.find_duplicate_connection) {
    try {
      return wasm.find_duplicate_connection(state, candidate);
    } catch {
      // Fallback TS
    }
  }
  const excludeId = candidate.exclude_id ?? candidate.id ?? null;
  return (
    state.connections.find((conn) => {
      if (excludeId && conn.id === excludeId) return false;
      if (conn.dialect !== candidate.dialect) return false;
      if (candidate.dialect === 'sqlite') {
        return conn.path.trim() === (candidate.path ?? '').trim();
      }
      return (
        normalizedHost(conn.host).toLowerCase() === normalizedHost(candidate.host).toLowerCase() &&
        effectivePort(conn.dialect, conn.port) === effectivePort(candidate.dialect, candidate.port ?? null) &&
        conn.database.trim() === (candidate.database ?? '').trim() &&
        conn.user.trim() === (candidate.user ?? '').trim()
      );
    }) ?? null
  );
}

/** Retorna `true` quando já existe outra conexão com o mesmo nome no mesmo grupo. */
export function hasConnectionNameClash(
  wasm: WasmApi | undefined,
  state: SavedConnections,
  name: string,
  groupId?: GroupId | null,
  excludeId?: ConnectionId | null
): boolean {
  if (wasm?.has_connection_name_clash) {
    try {
      return wasm.has_connection_name_clash(state, name, groupId ?? null, excludeId ?? null);
    } catch {
      // Fallback TS
    }
  }
  const needle = name.trim().toLowerCase();
  if (!needle) return false;
  const resolveGroup = (gid: GroupId | null | undefined): GroupId | null =>
    gid && state.groups.some((g) => g.id === gid) ? gid : null;
  const targetGroup = resolveGroup(groupId);
  return state.connections.some((conn) => {
    if (excludeId && conn.id === excludeId) return false;
    return resolveGroup(conn.group) === targetGroup && conn.name.trim().toLowerCase() === needle;
  });
}

/** Aplica uma `SavedOp` sobre `state` (via Wasm se disponível, com fallback puro em TS). */
export function applySavedOp(
  wasm: WasmApi | undefined,
  state: SavedConnections,
  op: SavedOp
): ApplySavedOpResult {
  if (wasm?.apply_saved_op) {
    try {
      return wasm.apply_saved_op(JSON.stringify(state), op);
    } catch {
      // Fallback TS
    }
  }
  const next: SavedConnections = {
    version: state.version,
    groups: state.groups.map((g) => ({ ...g })),
    connections: state.connections.map((c) => ({ ...c, schemas: [...c.schemas] })),
  };
  const nextRev = (rev: number) => Math.max(rev + 1, CONNECTIONS_LIMITS.INITIAL_REV);
  const normalizeGroup = (gid: GroupId | null | undefined): GroupId | null =>
    gid && next.groups.some((g) => g.id === gid) ? gid : null;

  switch (op.op) {
    case 'add_connection': {
      if (next.connections.some((c) => c.id === op.connection.id)) {
        return { state, applied: { status: 'noop' } };
      }
      const conn: SavedConnection = {
        ...op.connection,
        schemas: [...op.connection.schemas],
        group: normalizeGroup(op.connection.group),
        rev: nextRev(op.connection.rev),
      };
      next.connections.push(conn);
      return {
        state: next,
        applied: { status: 'applied', inverse: { op: 'remove_connection', id: conn.id, expected_rev: conn.rev } },
      };
    }
    case 'update_connection': {
      const idx = next.connections.findIndex((c) => c.id === op.connection.id);
      if (idx < 0) return { state, applied: { status: 'noop' } };
      const prev = next.connections[idx];
      if (prev.rev !== op.expected_rev) return { state, applied: { status: 'conflict' } };
      const updated: SavedConnection = {
        ...op.connection,
        schemas: [...op.connection.schemas],
        group: normalizeGroup(op.connection.group),
        rev: nextRev(prev.rev),
      };
      next.connections[idx] = updated;
      return {
        state: next,
        applied: { status: 'applied', inverse: { op: 'update_connection', connection: prev, expected_rev: updated.rev } },
      };
    }
    case 'rename': {
      const idx = next.connections.findIndex((c) => c.id === op.id);
      if (idx < 0) return { state, applied: { status: 'noop' } };
      const prev = next.connections[idx];
      if (prev.rev !== op.expected_rev) return { state, applied: { status: 'conflict' } };
      if (op.name.trim() === '') return { state, applied: { status: 'noop' } };
      const rev = nextRev(prev.rev);
      const oldName = prev.name;
      next.connections[idx] = { ...prev, name: op.name, rev };
      return {
        state: next,
        applied: { status: 'applied', inverse: { op: 'rename', id: op.id, name: oldName, expected_rev: rev } },
      };
    }
    case 'move_to_group': {
      const idx = next.connections.findIndex((c) => c.id === op.id);
      if (idx < 0) return { state, applied: { status: 'noop' } };
      const prev = next.connections[idx];
      if (prev.rev !== op.expected_rev) return { state, applied: { status: 'conflict' } };
      const targetGroup = normalizeGroup(op.group);
      if (prev.group === targetGroup) return { state, applied: { status: 'noop' } };
      const rev = nextRev(prev.rev);
      const oldGroup = prev.group;
      next.connections[idx] = { ...prev, group: targetGroup, rev };
      return {
        state: next,
        applied: { status: 'applied', inverse: { op: 'move_to_group', id: op.id, group: oldGroup, expected_rev: rev } },
      };
    }
    case 'duplicate': {
      const src = next.connections.find((c) => c.id === op.id);
      if (!src || next.connections.some((c) => c.id === op.new_id)) {
        return { state, applied: { status: 'noop' } };
      }
      const group = normalizeGroup(src.group);
      let newName = op.new_name?.trim() || '';
      if (!newName) {
        const base = src.name.trim();
        let idx = CONNECTIONS_LIMITS.DUPLICATE_FIRST_INDEX;
        while (true) {
          const candidate = base ? `${base} (${idx})` : `${idx}`;
          if (!hasConnectionNameClash(undefined, next, candidate, group, null)) {
            newName = candidate;
            break;
          }
          idx++;
        }
      }
      const dup: SavedConnection = {
        ...src,
        id: op.new_id,
        name: newName,
        group,
        schemas: [...src.schemas],
        password_saved: false,
        rev: CONNECTIONS_LIMITS.INITIAL_REV,
      };
      next.connections.push(dup);
      return {
        state: next,
        applied: { status: 'applied', inverse: { op: 'remove_connection', id: dup.id, expected_rev: dup.rev } },
      };
    }
    case 'remove_connection': {
      const idx = next.connections.findIndex((c) => c.id === op.id);
      if (idx < 0) return { state, applied: { status: 'noop' } };
      const prev = next.connections[idx];
      if (prev.rev !== op.expected_rev) return { state, applied: { status: 'conflict' } };
      next.connections.splice(idx, 1);
      return {
        state: next,
        applied: { status: 'applied', inverse: { op: 'add_connection', connection: prev } },
      };
    }
    case 'add_group': {
      if (next.groups.some((g) => g.id === op.group.id)) {
        return { state, applied: { status: 'noop' } };
      }
      const group: ConnectionGroup = { ...op.group, rev: nextRev(op.group.rev) };
      next.groups.push(group);
      if (op.members?.length) {
        for (const m of op.members) {
          const c = next.connections.find((x) => x.id === m.id);
          if (c && c.rev === m.expected_rev) {
            c.group = group.id;
            c.rev = nextRev(c.rev);
          }
        }
      }
      return {
        state: next,
        applied: { status: 'applied', inverse: { op: 'remove_group', id: group.id, expected_rev: group.rev } },
      };
    }
    case 'rename_group': {
      const idx = next.groups.findIndex((g) => g.id === op.id);
      if (idx < 0) return { state, applied: { status: 'noop' } };
      const prev = next.groups[idx];
      if (prev.rev !== op.expected_rev) return { state, applied: { status: 'conflict' } };
      if (op.name.trim() === '') return { state, applied: { status: 'noop' } };
      const rev = nextRev(prev.rev);
      const oldName = prev.name;
      next.groups[idx] = { ...prev, name: op.name, rev };
      return {
        state: next,
        applied: { status: 'applied', inverse: { op: 'rename_group', id: op.id, name: oldName, expected_rev: rev } },
      };
    }
    case 'remove_group': {
      const idx = next.groups.findIndex((g) => g.id === op.id);
      if (idx < 0) return { state, applied: { status: 'noop' } };
      const prev = next.groups[idx];
      if (prev.rev !== op.expected_rev) return { state, applied: { status: 'conflict' } };
      next.groups.splice(idx, 1);
      const members: GroupMemberRef[] = [];
      for (const c of next.connections) {
        if (c.group === op.id) {
          c.group = null;
          c.rev = nextRev(c.rev);
          members.push({ id: c.id, expected_rev: c.rev });
        }
      }
      return {
        state: next,
        applied: { status: 'applied', inverse: { op: 'add_group', group: prev, members } },
      };
    }
    case 'set_collapsed': {
      const idx = next.groups.findIndex((g) => g.id === op.id);
      if (idx < 0) return { state, applied: { status: 'noop' } };
      const prev = next.groups[idx];
      if (prev.rev !== op.expected_rev) return { state, applied: { status: 'conflict' } };
      if (prev.collapsed === op.collapsed) return { state, applied: { status: 'noop' } };
      const rev = nextRev(prev.rev);
      next.groups[idx] = { ...prev, collapsed: op.collapsed, rev };
      return {
        state: next,
        applied: { status: 'applied', inverse: { op: 'set_collapsed', id: op.id, collapsed: prev.collapsed, expected_rev: rev } },
      };
    }
  }
}

/** Formata `host:porta/db` (ou caminho SQLite) para a linha secundária monoespaçada e tooltip. */
export function formatConnectionTarget(
  conn: Pick<SavedConnection, 'dialect' | 'host' | 'port' | 'database' | 'path'>
): string {
  if (conn.dialect === 'sqlite') {
    return conn.path.trim() || SAVED_MODEL.SUGGEST_SQLITE_FALLBACK;
  }
  const host = normalizedHost(conn.host);
  const port = conn.port !== null && conn.port !== undefined ? `:${conn.port}` : '';
  const db = conn.database.trim() ? `/${conn.database.trim()}` : '';
  return `${host}${port}${db}`;
}

/** Monta a connection string com senha mascarada (`***`) para cópia segura. Nunca lê senhas reais. */
export function buildMaskedConnectionString(conn: SavedConnection): string {
  return buildDisplayUrl(
    conn.dialect,
    {
      host: conn.host,
      port: conn.port !== null && conn.port !== undefined ? String(conn.port) : '',
      database: conn.database,
      user: conn.user,
      password: conn.password_saved ? PASSWORD_MASK : '',
      path: conn.path,
      schemas: conn.schemas.join(', '),
    },
    conn.tls,
    conn.trust_server_certificate,
    true
  );
}

/**
 * Hash determinístico FNV-1a 64 bits do conteúdo serializado de `SavedConnections` (sem `keychain_available`)
 * para suprimir ecos da própria gravação quando chegar o evento WebSocket `connections_changed`.
 */
export function computeConnectionsHash(state: SavedConnections): string {
  const canonical = JSON.stringify({
    version: state.version,
    groups: state.groups,
    connections: state.connections,
  });
  let hash: bigint = SAVED_MODEL.FNV_OFFSET_BASIS;
  for (let i = 0; i < canonical.length; i++) {
    hash ^= BigInt(canonical.charCodeAt(i));
    hash = (hash * SAVED_MODEL.FNV_PRIME) & SAVED_MODEL.FNV_MASK_64;
  }
  return hash.toString(16).padStart(16, '0');
}
