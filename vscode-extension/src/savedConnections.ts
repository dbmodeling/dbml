import * as vscode from 'vscode';
import type {
  ApplySavedOpResult,
  ConnectionCandidate,
  ConnectionGroup,
  ConnectionId,
  GroupId,
  LegacyMigrationResult,
  SavedApplied,
  SavedConnection,
  SavedConnections,
  SavedOp,
  SortedConnectionsView,
} from '../shared/saved-types.js';
import {
  CONNECTION_SECRET_KEY_PREFIX,
  REDACTED,
  SAVEABLE_DIALECTS,
  SAVED_CONNECTIONS_STORAGE,
  SQL_DIALECT,
  TLS_MODE,
} from './constants.js';
import { buildUrl } from './connectionString.js';
import type { IntrospectRequest } from './introspect.js';
import { WeakTlsAckTracker } from './weakTls.js';

/** Subconjunto de `DbmlCore` usado pela camada de persistência e consultas de conexões salvas. */
export interface SavedConnectionsApi {
  parse_saved_connections(json: string): SavedConnections;
  apply_saved_op(state_json: string, op: SavedOp): ApplySavedOpResult;
  suggest_connection_name(conn: ConnectionCandidate): string;
  search_saved_connections(state: SavedConnections, query: string): SavedConnection[];
  sorted_saved_connections_view(state: SavedConnections): SortedConnectionsView;
  find_duplicate_connection(state: SavedConnections, candidate: ConnectionCandidate): SavedConnection | null;
  has_connection_name_clash(
    state: SavedConnections,
    name: string,
    group_id?: GroupId | null,
    exclude_id?: ConnectionId | null
  ): boolean;
  migrate_legacy_connection(
    dialect: string,
    connection_string: string,
    id: ConnectionId,
    name?: string | null
  ): LegacyMigrationResult;
}

/** Envelope JSON gravado no `SecretStorage` vinculando a senha ao destino (`{ pw, bind }`). */
export interface BoundSecretEnvelope {
  readonly pw: string;
  readonly bind: string;
}

export type BoundPasswordLookup =
  | { readonly status: 'ok'; readonly password: string }
  | { readonly status: 'missing' }
  | { readonly status: 'target_changed' };

/** Origem de sessão de um documento DBML aberto (nunca gravada em disco/sidecar). */
export interface DocumentConnectionOrigin {
  readonly connectionId: ConnectionId;
  readonly rev: number;
}

/** Origem não salva de um documento recém-importado (mantida apenas em memória para "Salvar conexão atual"). */
export interface UnsavedConnectionOrigin {
  readonly candidate: ConnectionCandidate;
  readonly suggestedName: string;
}

interface SavedIndexRecord {
  readonly version: number;
  readonly groups: GroupId[];
  readonly connections: ConnectionId[];
}

interface UndoEntry {
  readonly inverse: SavedOp;
  readonly password?: string;
}

export interface DeleteConnectionResult {
  readonly applied: SavedApplied;
  readonly removed?: SavedConnection;
}

export interface DeleteGroupResult {
  readonly applied: SavedApplied;
  readonly group?: ConnectionGroup;
  readonly movedCount: number;
}

/** Chave do `SecretStorage` de uma conexão (por `id` novo ou `dialect` legado). */
export const connectionSecretKey = (idOrDialect: string): string => CONNECTION_SECRET_KEY_PREFIX + idOrDialect;

const connStateKey = (id: ConnectionId): string => SAVED_CONNECTIONS_STORAGE.CONN_KEY_PREFIX + id;
const groupStateKey = (id: GroupId): string => SAVED_CONNECTIONS_STORAGE.GROUP_KEY_PREFIX + id;

/** Remove qualquer propriedade inesperada antes de gravar `SavedConnection` no `globalState`. */
function sanitizeConnectionForState(conn: SavedConnection): SavedConnection {
  return {
    id: conn.id,
    name: conn.name,
    group: conn.group ?? null,
    dialect: conn.dialect,
    host: conn.host,
    port: conn.port ?? null,
    database: conn.database,
    user: conn.user,
    path: conn.path,
    schemas: [...(conn.schemas ?? [])],
    tls: conn.tls,
    trust_server_certificate: Boolean(conn.trust_server_certificate),
    password_saved: Boolean(conn.password_saved),
    rev: conn.rev,
  };
}

function sanitizeGroupForState(group: ConnectionGroup): ConnectionGroup {
  return {
    id: group.id,
    name: group.name,
    collapsed: Boolean(group.collapsed),
    rev: group.rev,
  };
}

/**
 * Calcula o hash SHA-256 em hex minúsculo do destino de rede da conexão
 * (`dialect|host|port|user|database|tls|trust_server_certificate`), em paridade 1:1 com
 * `db_introspect::saved::target_bind_hash`.
 */
export async function targetBindHash(
  conn: Pick<SavedConnection, 'dialect' | 'host' | 'port' | 'user' | 'database' | 'tls' | 'trust_server_certificate'>
): Promise<string> {
  const port = conn.port === null || conn.port === undefined ? '' : String(conn.port);
  const trust = conn.trust_server_certificate ? 'true' : 'false';
  const preimage = [conn.dialect, conn.host, port, conn.user, conn.database, conn.tls, trust].join(
    SAVED_CONNECTIONS_STORAGE.BIND_FIELD_SEPARATOR
  );
  const digest = await globalThis.crypto.subtle.digest(
    SAVED_CONNECTIONS_STORAGE.SHA256_ALGORITHM,
    new TextEncoder().encode(preimage)
  );
  return [...new Uint8Array(digest)]
    .map((b) => b.toString(SAVED_CONNECTIONS_STORAGE.HASH_HEX_RADIX).padStart(SAVED_CONNECTIONS_STORAGE.HASH_HEX_PAD_LEN, SAVED_CONNECTIONS_STORAGE.HASH_HEX_PAD_CHAR))
    .join('');
}

/** Retorna `true` quando algum campo de destino difere entre `a` e `b` (ticket 12). */
export function targetChanged(
  a: Pick<SavedConnection, 'dialect' | 'host' | 'port' | 'user' | 'database' | 'tls' | 'trust_server_certificate' | 'path'>,
  b: Pick<SavedConnection, 'dialect' | 'host' | 'port' | 'user' | 'database' | 'tls' | 'trust_server_certificate' | 'path'>
): boolean {
  return (
    a.dialect !== b.dialect ||
    a.host !== b.host ||
    (a.port ?? null) !== (b.port ?? null) ||
    a.user !== b.user ||
    a.database !== b.database ||
    a.tls !== b.tls ||
    a.trust_server_certificate !== b.trust_server_certificate ||
    a.path !== b.path
  );
}

/** Grava `{ pw, bind }` no `SecretStorage` sob `CONNECTION_SECRET_KEY_PREFIX + conn.id`. */
export async function storeBoundPassword(
  secrets: Pick<vscode.SecretStorage, 'store'>,
  conn: SavedConnection,
  password: string
): Promise<void> {
  const bind = await targetBindHash(conn);
  const envelope: BoundSecretEnvelope = { pw: password, bind };
  await secrets.store(connectionSecretKey(conn.id), JSON.stringify(envelope));
}

/**
 * Lê e verifica o envelope `{ pw, bind }` do `SecretStorage`.
 * Se o destino mudou ou o formato é inválido/legado, remove o segredo obsoleto e devolve `target_changed`.
 */
export async function readBoundPassword(
  secrets: Pick<vscode.SecretStorage, 'get' | 'delete'>,
  conn: SavedConnection
): Promise<BoundPasswordLookup> {
  const key = connectionSecretKey(conn.id);
  const raw = await secrets.get(key);
  if (raw === undefined || raw === '') return { status: 'missing' };

  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    await secrets.delete(key);
    return { status: 'target_changed' };
  }

  if (
    typeof parsed !== 'object' ||
    parsed === null ||
    typeof (parsed as { pw?: unknown }).pw !== 'string' ||
    typeof (parsed as { bind?: unknown }).bind !== 'string'
  ) {
    await secrets.delete(key);
    return { status: 'target_changed' };
  }

  const expectedBind = await targetBindHash(conn);
  if ((parsed as BoundSecretEnvelope).bind !== expectedBind) {
    await secrets.delete(key);
    return { status: 'target_changed' };
  }

  return { status: 'ok', password: (parsed as BoundSecretEnvelope).pw };
}

/** Converte uma `SavedConnection` em `IntrospectRequest` combinando com a senha em memória. */
export function savedConnectionToRequest(
  conn: SavedConnection,
  password = '',
  constraintNames = false
): IntrospectRequest {
  return {
    dialect: conn.dialect,
    host: conn.host,
    port: conn.port ?? null,
    database: conn.database,
    user: conn.user,
    password,
    path: conn.path,
    trust_server_certificate: conn.trust_server_certificate,
    tls: conn.tls,
    schemas: [...conn.schemas],
    ...(constraintNames ? { constraint_names: true } : {}),
  };
}

/** Constrói `SavedConnection` (sem senha) a partir de um `IntrospectRequest`. */
export function requestToSavedConnection(
  req: IntrospectRequest,
  id: ConnectionId,
  name: string,
  group: GroupId | null,
  passwordSaved = false,
  rev = 0
): SavedConnection {
  return {
    id,
    name,
    group,
    dialect: req.dialect,
    host: req.host,
    port: req.port ?? null,
    database: req.database,
    user: req.user,
    path: req.path,
    schemas: [...req.schemas],
    tls: req.tls ?? TLS_MODE.AUTO,
    trust_server_certificate: req.trust_server_certificate,
    password_saved: passwordSaved,
    rev,
  };
}

/** Monta a string de conexão mascarada (sem nunca expor senha; M14). */
export function maskedConnectionString(conn: SavedConnection): string {
  if (conn.dialect === SQL_DIALECT.SQLITE) return conn.path;
  const req = savedConnectionToRequest(conn, '');
  const baseUrl = buildUrl(req);
  if (!conn.password_saved) return baseUrl;
  const atIndex = baseUrl.indexOf('@');
  const schemeEnd = baseUrl.indexOf('://');
  if (schemeEnd < 0 || atIndex < 0) return baseUrl;
  return `${baseUrl.slice(0, atIndex)}:${REDACTED}${baseUrl.slice(atIndex)}`;
}

/** Gera identificador único para conexões e grupos. */
export function newSavedId(): string {
  return globalThis.crypto.randomUUID();
}

/**
 * Rastreia em memória (apenas na sessão) qual conexão salva originou cada documento DBML aberto (D8).
 * Nunca grava o `id` de origem no `.dbml` nem no `.layout.json`.
 */
export class DocumentOriginTracker {
  private readonly origins = new Map<string, DocumentConnectionOrigin>();
  private readonly unsaved = new Map<string, UnsavedConnectionOrigin>();

  get(documentId: string): DocumentConnectionOrigin | undefined {
    return this.origins.get(documentId);
  }

  set(documentId: string, origin: DocumentConnectionOrigin | undefined): void {
    if (!origin) {
      this.origins.delete(documentId);
      return;
    }
    this.origins.set(documentId, origin);
    this.unsaved.delete(documentId);
  }

  getUnsaved(documentId: string): UnsavedConnectionOrigin | undefined {
    return this.unsaved.get(documentId);
  }

  setUnsaved(documentId: string, origin: UnsavedConnectionOrigin | undefined): void {
    if (!origin) {
      this.unsaved.delete(documentId);
      return;
    }
    this.unsaved.set(documentId, origin);
    this.origins.delete(documentId);
  }

  isConnectionInUse(activeDocumentId: string | undefined, connectionId: ConnectionId): boolean {
    if (!activeDocumentId) return false;
    return this.origins.get(activeDocumentId)?.connectionId === connectionId;
  }

  clearDocument(documentId: string): void {
    this.origins.delete(documentId);
    this.unsaved.delete(documentId);
  }
}

/**
 * Serviço de conexões salvas da extensão VS Code (tickets 09, 12, 14, 17):
 * - Uma chave por entrada (`conn:<id>`, `group:<id>`) + índice em `globalState` (sem `setKeysForSync`).
 * - Relê o `globalState` antes de cada operação (evita perda entre múltiplas janelas).
 * - Senhas apenas no `SecretStorage` como `{ pw, bind }` com hash SHA-256 do destino.
 * - Migração idempotente das chaves legadas `dbmodeling.connection.<dialect>` com id `legacy-<dialect>`.
 */
export class SavedConnectionsService {
  private readonly emitter = new vscode.EventEmitter<void>();
  public readonly onDidChange = this.emitter.event;

  public readonly weakTlsAck = new WeakTlsAckTracker();
  public readonly origins = new DocumentOriginTracker();

  private readonly undoStack: UndoEntry[] = [];
  private opQueue: Promise<void> = Promise.resolve();
  private migrationPromise: Promise<void> | undefined;

  constructor(
    private readonly globalState: Pick<vscode.Memento, 'get' | 'update' | 'keys'>,
    private readonly secrets: Pick<vscode.SecretStorage, 'get' | 'store' | 'delete'>,
    private readonly loadApi: () => Promise<SavedConnectionsApi>
  ) {}

  get canUndo(): boolean {
    return this.undoStack.length > 0;
  }

  fireDidChange(): void {
    this.emitter.fire();
  }

  /** Relê todas as entradas do `globalState` (nunca confia em cache em memória para escrita). */
  readState(): SavedConnections {
    const index = this.globalState.get<SavedIndexRecord>(SAVED_CONNECTIONS_STORAGE.INDEX_KEY);
    if (index && typeof index.version === 'number' && index.version > SAVED_CONNECTIONS_STORAGE.VERSION) {
      throw new Error(`saved connections version ${index.version} is newer than supported version ${SAVED_CONNECTIONS_STORAGE.VERSION}`);
    }

    const keys = this.globalState.keys();
    const groupIds = new Set<GroupId>(index?.groups ?? []);
    const connIds = new Set<ConnectionId>(index?.connections ?? []);

    for (const key of keys) {
      if (key.startsWith(SAVED_CONNECTIONS_STORAGE.GROUP_KEY_PREFIX)) {
        groupIds.add(key.slice(SAVED_CONNECTIONS_STORAGE.GROUP_KEY_PREFIX.length));
      } else if (key.startsWith(SAVED_CONNECTIONS_STORAGE.CONN_KEY_PREFIX)) {
        connIds.add(key.slice(SAVED_CONNECTIONS_STORAGE.CONN_KEY_PREFIX.length));
      }
    }

    const groups: ConnectionGroup[] = [];
    for (const id of groupIds) {
      const group = this.globalState.get<ConnectionGroup>(groupStateKey(id));
      if (group && group.id === id) groups.push(sanitizeGroupForState(group));
    }

    const connections: SavedConnection[] = [];
    for (const id of connIds) {
      const conn = this.globalState.get<SavedConnection>(connStateKey(id));
      if (conn && conn.id === id) connections.push(sanitizeConnectionForState(conn));
    }

    const state: SavedConnections = {
      version: index?.version ?? SAVED_CONNECTIONS_STORAGE.VERSION,
      groups,
      connections,
    };
    this.weakTlsAck.retainConnections(state.connections);
    return state;
  }

  async getSortedView(): Promise<SortedConnectionsView> {
    await this.ensureMigrated();
    const state = this.readState();
    const api = await this.loadApi();
    return api.sorted_saved_connections_view(state);
  }

  async listConnections(): Promise<SavedConnection[]> {
    await this.ensureMigrated();
    const view = await this.getSortedView();
    return [...view.groups.flatMap((g) => g.connections), ...view.ungrouped];
  }

  async listGroups(): Promise<ConnectionGroup[]> {
    await this.ensureMigrated();
    const view = await this.getSortedView();
    return view.groups.map((g) => g.group);
  }

  async getConnection(id: ConnectionId): Promise<SavedConnection | undefined> {
    await this.ensureMigrated();
    return this.readState().connections.find((c) => c.id === id);
  }

  async suggestName(candidate: ConnectionCandidate): Promise<string> {
    const api = await this.loadApi();
    return api.suggest_connection_name(candidate);
  }

  async findDuplicate(candidate: ConnectionCandidate): Promise<SavedConnection | null> {
    await this.ensureMigrated();
    const state = this.readState();
    const api = await this.loadApi();
    return api.find_duplicate_connection(state, candidate);
  }

  async hasNameClash(name: string, groupId?: GroupId | null, excludeId?: ConnectionId | null): Promise<boolean> {
    await this.ensureMigrated();
    const state = this.readState();
    const api = await this.loadApi();
    return api.has_connection_name_clash(state, name, groupId ?? null, excludeId ?? null);
  }

  /** Serializa operações na mesma janela; cada op relê o `globalState` antes de aplicar. */
  private enqueue<T>(task: () => Promise<T>): Promise<T> {
    const run = this.opQueue.then(task, task);
    this.opQueue = run.then(
      () => undefined,
      () => undefined
    );
    return run;
  }

  private async applyAndPersistOp(op: SavedOp): Promise<ApplySavedOpResult> {
    const api = await this.loadApi();
    const current = this.readState();
    const result = api.apply_saved_op(JSON.stringify(current), op);
    if (result.applied.status !== 'applied') return result;

    await this.commitDelta(current, result.state);
    this.weakTlsAck.retainConnections(result.state.connections);
    this.emitter.fire();
    return result;
  }

  private async commitDelta(prev: SavedConnections, next: SavedConnections): Promise<void> {
    const prevGroups = new Map(prev.groups.map((g) => [g.id, g]));
    const nextGroups = new Map(next.groups.map((g) => [g.id, g]));
    for (const [id, group] of nextGroups) {
      const before = prevGroups.get(id);
      if (!before || JSON.stringify(before) !== JSON.stringify(group)) {
        await this.globalState.update(groupStateKey(id), sanitizeGroupForState(group));
      }
    }
    for (const id of prevGroups.keys()) {
      if (!nextGroups.has(id)) await this.globalState.update(groupStateKey(id), undefined);
    }

    const prevConns = new Map(prev.connections.map((c) => [c.id, c]));
    const nextConns = new Map(next.connections.map((c) => [c.id, c]));
    for (const [id, conn] of nextConns) {
      const before = prevConns.get(id);
      if (!before || JSON.stringify(before) !== JSON.stringify(conn)) {
        await this.globalState.update(connStateKey(id), sanitizeConnectionForState(conn));
      }
    }
    for (const id of prevConns.keys()) {
      if (!nextConns.has(id)) await this.globalState.update(connStateKey(id), undefined);
    }

    // Releitura das chaves vivas garante que entradas criadas por outra janela não sumam do índice.
    const liveKeys = this.globalState.keys();
    const groupIds = new Set<GroupId>(next.groups.map((g) => g.id));
    const connIds = new Set<ConnectionId>(next.connections.map((c) => c.id));
    for (const key of liveKeys) {
      if (key.startsWith(SAVED_CONNECTIONS_STORAGE.GROUP_KEY_PREFIX)) {
        const id = key.slice(SAVED_CONNECTIONS_STORAGE.GROUP_KEY_PREFIX.length);
        if (this.globalState.get(key) !== undefined) groupIds.add(id);
      } else if (key.startsWith(SAVED_CONNECTIONS_STORAGE.CONN_KEY_PREFIX)) {
        const id = key.slice(SAVED_CONNECTIONS_STORAGE.CONN_KEY_PREFIX.length);
        if (this.globalState.get(key) !== undefined) connIds.add(id);
      }
    }
    const indexRecord: SavedIndexRecord = {
      version: next.version,
      groups: [...groupIds],
      connections: [...connIds],
    };
    await this.globalState.update(SAVED_CONNECTIONS_STORAGE.INDEX_KEY, indexRecord);
  }

  private pushUndo(entry: UndoEntry): void {
    this.undoStack.push(entry);
    if (this.undoStack.length > SAVED_CONNECTIONS_STORAGE.MAX_UNDO_STACK) {
      this.undoStack.shift();
    }
  }

  /** Adiciona conexão nova, gravando a senha vinculada no cofre antes e revertendo se o commit falhar. */
  async addConnection(
    connection: SavedConnection,
    password?: string,
    recordUndo = true
  ): Promise<ApplySavedOpResult> {
    await this.ensureMigrated();
    return this.enqueue(async () => {
      const hasPassword = password !== undefined && password !== '' && connection.dialect !== SQL_DIALECT.SQLITE;
      const toSave = sanitizeConnectionForState({ ...connection, password_saved: hasPassword });
      if (hasPassword) {
        await storeBoundPassword(this.secrets, toSave, password);
      }
      try {
        const result = await this.applyAndPersistOp({ op: 'add_connection', connection: toSave });
        if (result.applied.status !== 'applied') {
          if (hasPassword) await this.secrets.delete(connectionSecretKey(toSave.id));
        } else if (recordUndo) {
          this.pushUndo({ inverse: result.applied.inverse });
        }
        return result;
      } catch (error) {
        if (hasPassword) await this.secrets.delete(connectionSecretKey(toSave.id));
        throw error;
      }
    });
  }

  /**
   * Atualiza conexão existente respeitando a política do ticket 12 (editar destino sem senha nova
   * limpa a senha salva) e a ordem cofre ↔ arquivo do ticket 22.
   */
  async updateConnection(
    previous: SavedConnection,
    updated: SavedConnection,
    options: { newPassword?: string; clearPassword?: boolean; recordUndo?: boolean } = {}
  ): Promise<ApplySavedOpResult> {
    await this.ensureMigrated();
    return this.enqueue(async () => {
      const recordUndo = options.recordUndo ?? true;
      const hasNewPassword =
        options.newPassword !== undefined && options.newPassword !== '' && updated.dialect !== SQL_DIALECT.SQLITE;
      const destChanged = targetChanged(previous, updated);
      const shouldClearSecret = !hasNewPassword && (destChanged || Boolean(options.clearPassword));

      if (hasNewPassword) {
        const toSave = sanitizeConnectionForState({ ...updated, password_saved: true });
        await storeBoundPassword(this.secrets, toSave, options.newPassword!);
        try {
          const result = await this.applyAndPersistOp({
            op: 'update_connection',
            connection: toSave,
            expected_rev: previous.rev,
          });
          if (result.applied.status !== 'applied') {
            await this.secrets.delete(connectionSecretKey(toSave.id));
          } else if (recordUndo) {
            this.pushUndo({ inverse: result.applied.inverse });
          }
          return result;
        } catch (error) {
          await this.secrets.delete(connectionSecretKey(toSave.id));
          throw error;
        }
      }

      const nextPasswordSaved = shouldClearSecret ? false : previous.password_saved && updated.password_saved;
      const toSave = sanitizeConnectionForState({ ...updated, password_saved: nextPasswordSaved });
      const result = await this.applyAndPersistOp({
        op: 'update_connection',
        connection: toSave,
        expected_rev: previous.rev,
      });
      if (result.applied.status === 'applied') {
        if (shouldClearSecret && previous.password_saved) {
          await this.secrets.delete(connectionSecretKey(toSave.id));
        }
        if (recordUndo) this.pushUndo({ inverse: result.applied.inverse });
      }
      return result;
    });
  }

  /** Marca `password_saved = false` quando a senha está ausente ou o destino divergiu. */
  async clearPasswordSavedFlag(conn: SavedConnection): Promise<ApplySavedOpResult> {
    return this.updateConnection(conn, { ...conn, password_saved: false }, { clearPassword: true, recordUndo: false });
  }

  async renameConnection(id: ConnectionId, name: string): Promise<ApplySavedOpResult> {
    await this.ensureMigrated();
    return this.enqueue(async () => {
      const current = this.readState().connections.find((c) => c.id === id);
      if (!current) return { state: this.readState(), applied: { status: 'noop' } };
      const result = await this.applyAndPersistOp({
        op: 'rename',
        id,
        name,
        expected_rev: current.rev,
      });
      if (result.applied.status === 'applied') this.pushUndo({ inverse: result.applied.inverse });
      return result;
    });
  }

  async moveToGroup(id: ConnectionId, groupId: GroupId | null): Promise<ApplySavedOpResult> {
    await this.ensureMigrated();
    return this.enqueue(async () => {
      const current = this.readState().connections.find((c) => c.id === id);
      if (!current) return { state: this.readState(), applied: { status: 'noop' } };
      const result = await this.applyAndPersistOp({
        op: 'move_to_group',
        id,
        group: groupId,
        expected_rev: current.rev,
      });
      if (result.applied.status === 'applied') this.pushUndo({ inverse: result.applied.inverse });
      return result;
    });
  }

  async duplicateConnection(id: ConnectionId, newId = newSavedId(), newName?: string): Promise<ApplySavedOpResult> {
    await this.ensureMigrated();
    return this.enqueue(async () => {
      const result = await this.applyAndPersistOp({
        op: 'duplicate',
        id,
        new_id: newId,
        new_name: newName ?? null,
      });
      if (result.applied.status === 'applied') this.pushUndo({ inverse: result.applied.inverse });
      return result;
    });
  }

  /**
   * Apaga a conexão do `globalState` primeiro, recupera eventual senha salva em RAM para o Desfazer
   * e remove imediatamente a entrada do `SecretStorage` (sem segredo órfão).
   */
  async deleteConnection(id: ConnectionId): Promise<DeleteConnectionResult> {
    await this.ensureMigrated();
    return this.enqueue(async () => {
      const current = this.readState().connections.find((c) => c.id === id);
      if (!current) return { applied: { status: 'noop' } };
      const result = await this.applyAndPersistOp({
        op: 'remove_connection',
        id,
        expected_rev: current.rev,
      });
      if (result.applied.status !== 'applied') return { applied: result.applied };

      let previousPassword: string | undefined;
      if (current.password_saved) {
        const lookup = await readBoundPassword(this.secrets, current);
        if (lookup.status === 'ok') previousPassword = lookup.password;
        await this.secrets.delete(connectionSecretKey(current.id));
      }
      this.pushUndo({ inverse: result.applied.inverse, password: previousPassword });
      return { applied: result.applied, removed: current };
    });
  }

  async addGroup(name: string, id = newSavedId()): Promise<ApplySavedOpResult> {
    await this.ensureMigrated();
    return this.enqueue(async () => {
      const trimmed = name.trim();
      if (!trimmed) return { state: this.readState(), applied: { status: 'noop' } };
      const group: ConnectionGroup = { id, name: trimmed, collapsed: false, rev: 0 };
      const result = await this.applyAndPersistOp({ op: 'add_group', group });
      if (result.applied.status === 'applied') this.pushUndo({ inverse: result.applied.inverse });
      return result;
    });
  }

  async renameGroup(id: GroupId, name: string): Promise<ApplySavedOpResult> {
    await this.ensureMigrated();
    return this.enqueue(async () => {
      const current = this.readState().groups.find((g) => g.id === id);
      if (!current) return { state: this.readState(), applied: { status: 'noop' } };
      const result = await this.applyAndPersistOp({
        op: 'rename_group',
        id,
        name,
        expected_rev: current.rev,
      });
      if (result.applied.status === 'applied') this.pushUndo({ inverse: result.applied.inverse });
      return result;
    });
  }

  async deleteGroup(id: GroupId): Promise<DeleteGroupResult> {
    await this.ensureMigrated();
    return this.enqueue(async () => {
      const current = this.readState().groups.find((g) => g.id === id);
      if (!current) return { applied: { status: 'noop' }, movedCount: 0 };
      const result = await this.applyAndPersistOp({
        op: 'remove_group',
        id,
        expected_rev: current.rev,
      });
      if (result.applied.status !== 'applied') {
        return { applied: result.applied, movedCount: 0 };
      }
      const inverse = result.applied.inverse;
      const movedCount = inverse.op === 'add_group' ? (inverse.members?.length ?? 0) : 0;
      this.pushUndo({ inverse });
      return { applied: result.applied, group: current, movedCount };
    });
  }

  async setGroupCollapsed(id: GroupId, collapsed: boolean): Promise<ApplySavedOpResult> {
    await this.ensureMigrated();
    return this.enqueue(async () => {
      const current = this.readState().groups.find((g) => g.id === id);
      if (!current || current.collapsed === collapsed) {
        return { state: this.readState(), applied: { status: 'noop' } };
      }
      return this.applyAndPersistOp({
        op: 'set_collapsed',
        id,
        collapsed,
        expected_rev: current.rev,
      });
    });
  }

  async undo(): Promise<ApplySavedOpResult | undefined> {
    await this.ensureMigrated();
    return this.enqueue(async () => {
      const entry = this.undoStack.pop();
      if (!entry) return undefined;

      if (entry.inverse.op === 'add_connection' && entry.password !== undefined) {
        const restored = sanitizeConnectionForState({ ...entry.inverse.connection, password_saved: true });
        await storeBoundPassword(this.secrets, restored, entry.password);
        try {
          const result = await this.applyAndPersistOp({ op: 'add_connection', connection: restored });
          if (result.applied.status !== 'applied') {
            await this.secrets.delete(connectionSecretKey(restored.id));
          }
          return result;
        } catch (error) {
          await this.secrets.delete(connectionSecretKey(restored.id));
          throw error;
        }
      }

      const result = await this.applyAndPersistOp(entry.inverse);
      if (
        result.applied.status === 'applied' &&
        entry.inverse.op === 'remove_connection' &&
        entry.inverse.id
      ) {
        await this.secrets.delete(connectionSecretKey(entry.inverse.id));
      }
      return result;
    });
  }

  /**
   * Migração idempotente das chaves legadas `dbmodeling.connection.<dialect>` (tickets 09 e 17).
   * Usa ids determinísticos `legacy-<dialect>` e só remove a chave antiga depois de gravar
   * a nova entrada no `globalState` e (se houver senha) no `SecretStorage`.
   */
  ensureMigrated(): Promise<void> {
    this.migrationPromise ??= this.runMigration().catch((err) => {
      this.migrationPromise = undefined;
      throw err;
    });
    return this.migrationPromise;
  }

  async migrateLegacyConnections(): Promise<void> {
    this.migrationPromise = undefined;
    return this.ensureMigrated();
  }

  private async runMigration(): Promise<void> {
    const api = await this.loadApi();
    for (const dialect of SAVEABLE_DIALECTS) {
      const legacyKey = connectionSecretKey(dialect);
      const legacyString = await this.secrets.get(legacyKey);
      if (!legacyString) continue;

      let migrated: LegacyMigrationResult;
      try {
        const deterministicId = `${SAVED_CONNECTIONS_STORAGE.LEGACY_ID_PREFIX}${dialect}`;
        migrated = api.migrate_legacy_connection(dialect, legacyString, deterministicId, null);
      } catch {
        continue;
      }

      await this.enqueue(async () => {
        const existingState = this.readState();
        const alreadyExists = existingState.connections.some((c) => c.id === migrated.connection.id);
        if (!alreadyExists) {
          if (migrated.password !== null) {
            await storeBoundPassword(this.secrets, migrated.connection, migrated.password);
          }
          const result = await this.applyAndPersistOp({
            op: 'add_connection',
            connection: migrated.connection,
          });
          // Outra janela pode ter migrado entre a leitura e o apply; AddConnection vira Noop.
          if (result.applied.status === 'conflict') return;
        }

        const latest = this.readState();
        const persisted = latest.connections.find((c) => c.id === migrated.connection.id);
        if (!persisted) return;

        if (persisted.password_saved) {
          const newSecret = await this.secrets.get(connectionSecretKey(persisted.id));
          if (!newSecret) return;
        }
        await this.secrets.delete(legacyKey);
      });
    }
  }
}
