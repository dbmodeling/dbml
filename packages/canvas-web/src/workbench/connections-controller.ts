/**
 * Controlador de conexões salvas: fila serial, undo (50), supressão de eco por hash,
 * confirmação inline de TLS fraco (ticket 14) e origem do documento (D8).
 */

import { copyText } from '../clipboard';
import { databaseLabel, IntrospectGuard } from '../connect-db';
import {
  CONNECTIONS_HTTP,
  CONNECTIONS_LIMITS,
  CONNECTIONS_PANE_ID,
} from '../constants';
import { connectionHint, t } from '../i18n';
import {
  applySavedOp,
  buildMaskedConnectionString,
  computeConnectionsHash,
  WeakTlsAckTracker,
} from '../saved-model';
import type {
  ConnectionGroup,
  ConnectionId,
  GroupId,
  SavedConnection,
  SavedConnections,
} from '../saved-types';
import type {
  ConnectionsApiError,
  ConnectionsSnapshot,
  CreateSavedConnectionRequest,
  IntrospectByIdRequest,
  IntrospectRequest,
  UpdateSavedConnectionRequest,
} from '../types';
import { OwnWriteHashTracker, SerialMutationQueue } from './connections-queue';
import { WorkbenchPart } from './part';

export type PanelUndoEntry =
  | { kind: 'restore_connection'; id: ConnectionId; fallback: SavedConnection }
  | { kind: 'delete_connection'; id: ConnectionId }
  | { kind: 'update_connection'; id: ConnectionId; patch: UpdateSavedConnectionRequest }
  | { kind: 'restore_group'; group: ConnectionGroup; memberIds: ConnectionId[] }
  | { kind: 'delete_group'; id: GroupId }
  | { kind: 'update_group'; id: GroupId; patch: { name?: string; collapsed?: boolean } };

export class ConnectionsController extends WorkbenchPart {
  readonly queue = new SerialMutationQueue();
  readonly ownHashes = new OwnWriteHashTracker();
  readonly weakTlsAck = new WeakTlsAckTracker();
  readonly undoStack: PanelUndoEntry[] = [];
  private connectGuard: IntrospectGuard | null = null;
  private connectingId: ConnectionId | null = null;

  /** Indica se a API `/api/connections` está disponível neste transporte. */
  isSupported(): boolean {
    return typeof this.s.transport.listConnections === 'function';
  }

  /** Carrega a lista inicial se ainda não carregou. */
  ensureLoaded(): void {
    if (!this.isSupported() || this.s.connectionsLoaded || this.s.connectionsLoading) return;
    void this.reload('init');
  }

  /** Recarrega `connections.json` na fila serial, suprimindo ecos da própria gravação por hash. */
  reload(reason: 'init' | 'ws' | 'focus' = 'ws'): Promise<void> {
    if (!this.isSupported()) return Promise.resolve();
    this.s.connectionsLoading = true;
    return this.queue.enqueue(async (_gen, isLatest) => {
      try {
        const snapshot = await this.s.transport.listConnections!();
        if (!isLatest() || this.s.destroyed) return;
        const hash = computeConnectionsHash(snapshot);
        this.s.connectionsLoaded = true;
        this.s.connectionsLoading = false;
        this.s.connectionsError = null;
        this.s.keychainAvailable = snapshot.keychain_available;
        if ((reason === 'ws' || reason === 'focus') && this.ownHashes.has(hash)) {
          return;
        }
        this.applySnapshotPreservingUi(snapshot);
      } catch (err) {
        if (!isLatest() || this.s.destroyed) return;
        this.s.connectionsLoaded = true;
        this.s.connectionsLoading = false;
        const apiErr = err as Partial<ConnectionsApiError> | null;
        this.s.connectionsError = {
          message: err instanceof Error ? err.message : t('Não foi possível ler connections.json'),
          code: typeof apiErr?.code === 'string' ? apiErr.code : undefined,
        };
        this.ctx.render.renderChrome();
      }
    });
  }

  private pushUndo(entry: PanelUndoEntry): void {
    this.undoStack.push(entry);
    if (this.undoStack.length > CONNECTIONS_LIMITS.UNDO_STACK_MAX) {
      this.undoStack.shift();
    }
  }

  private applySnapshotFromMutation(snapshot: ConnectionsSnapshot): void {
    const state: SavedConnections = {
      version: snapshot.version,
      groups: snapshot.groups,
      connections: snapshot.connections,
    };
    this.ownHashes.record(computeConnectionsHash(state));
    this.s.keychainAvailable = snapshot.keychain_available;
    this.s.connectionsLoaded = true;
    this.s.connectionsLoading = false;
    this.s.connectionsError = null;
    this.applySnapshotPreservingUi(snapshot);
  }

  private applySnapshotPreservingUi(snapshot: ConnectionsSnapshot): void {
    const state: SavedConnections = {
      version: snapshot.version,
      groups: snapshot.groups,
      connections: snapshot.connections,
    };
    this.s.connectionsData = state;
    this.weakTlsAck.retainConnections(state.connections);

    if (this.s.connectionsSelectedKey) {
      const sel = this.s.connectionsSelectedKey;
      const exists = sel.startsWith('conn:')
        ? state.connections.some((c) => c.id === sel.slice(5))
        : sel.startsWith('grp:')
          ? state.groups.some((g) => g.id === sel.slice(4))
          : false;
      if (!exists) this.s.connectionsSelectedKey = null;
    }

    if (this.s.connectionsInlineEdit) {
      const edit = this.s.connectionsInlineEdit;
      const stillExists = edit.kind === 'connection'
        ? state.connections.some((c) => c.id === edit.id)
        : state.groups.some((g) => g.id === edit.id);
      if (!stillExists) this.s.connectionsInlineEdit = null;
    }

    if (
      this.s.connectionsWeakTlsConfirmId &&
      !state.connections.some((c) => c.id === this.s.connectionsWeakTlsConfirmId)
    ) {
      this.s.connectionsWeakTlsConfirmId = null;
    }

    this.ctx.sidebar.renderConnectionsIfActive();
  }

  private async handleMutationError(err: unknown): Promise<void> {
    const apiErr = err as Partial<ConnectionsApiError> | null;
    if (apiErr?.status === CONNECTIONS_HTTP.HTTP_CONFLICT || apiErr?.code === CONNECTIONS_HTTP.ERR_CONFLICT) {
      try {
        const fresh = await this.s.transport.listConnections!();
        this.applySnapshotPreservingUi(fresh);
      } catch {
        // Ignora erro secundário ao recarregar após conflito
      }
      this.ctx.chrome.toast(t('Conflito ao salvar: a lista foi recarregada'));
      return;
    }
    this.ctx.chrome.toast(err instanceof Error ? err.message : t('Não foi possível salvar a conexão.'));
  }

  /** Cria uma conexão salva na fila serial. */
  createConnection(req: CreateSavedConnectionRequest): Promise<SavedConnection | null> {
    if (!this.s.transport.createConnection) return Promise.resolve(null);
    return this.queue.enqueue(async (_gen, isLatest) => {
      try {
        const res = await this.s.transport.createConnection!(req);
        if (!isLatest() || this.s.destroyed) return res.connection;
        this.applySnapshotFromMutation(res);
        this.pushUndo({ kind: 'delete_connection', id: res.connection.id });
        return res.connection;
      } catch (err) {
        await this.handleMutationError(err);
        return null;
      }
    });
  }

  /** Atualiza uma conexão existente (usa o `rev` mais recente observado na fila). */
  updateConnection(
    id: ConnectionId,
    req: UpdateSavedConnectionRequest,
    recordUndo = true
  ): Promise<SavedConnection | null> {
    if (!this.s.transport.updateConnection) return Promise.resolve(null);
    return this.queue.enqueue(async (_gen, isLatest) => {
      const prev = this.s.connectionsData.connections.find((c) => c.id === id);
      if (!prev) return null;
      try {
        const res = await this.s.transport.updateConnection!(id, prev.rev, req);
        if (!isLatest() || this.s.destroyed) return res.connection;
        this.applySnapshotFromMutation(res);
        if (recordUndo) {
          const inversePatch: UpdateSavedConnectionRequest = {};
          if (req.name !== undefined) inversePatch.name = prev.name;
          if (req.group !== undefined) inversePatch.group = prev.group;
          if (req.dialect !== undefined) inversePatch.dialect = prev.dialect;
          if (req.host !== undefined) inversePatch.host = prev.host;
          if (req.port !== undefined) inversePatch.port = prev.port;
          if (req.database !== undefined) inversePatch.database = prev.database;
          if (req.user !== undefined) inversePatch.user = prev.user;
          if (req.path !== undefined) inversePatch.path = prev.path;
          if (req.schemas !== undefined) inversePatch.schemas = [...prev.schemas];
          if (req.tls !== undefined) inversePatch.tls = prev.tls;
          if (req.trust_server_certificate !== undefined) {
            inversePatch.trust_server_certificate = prev.trust_server_certificate;
          }
          if (Object.keys(inversePatch).length > 0) {
            this.pushUndo({ kind: 'update_connection', id, patch: inversePatch });
          }
        }
        return res.connection;
      } catch (err) {
        await this.handleMutationError(err);
        return null;
      }
    });
  }

  renameConnection(id: ConnectionId, name: string): Promise<SavedConnection | null> {
    const trimmed = name.trim();
    if (!trimmed) return Promise.resolve(null);
    return this.updateConnection(id, { name: trimmed });
  }

  moveConnectionToGroup(id: ConnectionId, group: GroupId | null): Promise<SavedConnection | null> {
    return this.updateConnection(id, { group });
  }

  /** Duplica uma conexão (sem copiar senha salva, gerando sufixo `(2)` etc.). */
  duplicateConnection(id: ConnectionId): Promise<SavedConnection | null> {
    if (!this.s.transport.createConnection) return Promise.resolve(null);
    return this.queue.enqueue(async (_gen, isLatest) => {
      const src = this.s.connectionsData.connections.find((c) => c.id === id);
      if (!src) return null;
      const tempId = typeof crypto !== 'undefined' && crypto.randomUUID
        ? crypto.randomUUID()
        : `dup-${Date.now()}`;
      const { state: preview } = applySavedOp(this.s.wasm, this.s.connectionsData, {
        op: 'duplicate',
        id,
        new_id: tempId,
      });
      const dupPreview = preview.connections.find((c) => c.id === tempId);
      const dupName = dupPreview?.name ?? `${src.name} (2)`;
      try {
        const res = await this.s.transport.createConnection!({
          name: dupName,
          group: src.group,
          dialect: src.dialect,
          host: src.host,
          port: src.port,
          database: src.database,
          user: src.user,
          path: src.path,
          schemas: [...src.schemas],
          tls: src.tls,
          trust_server_certificate: src.trust_server_certificate,
          save_password: false,
        });
        if (!isLatest() || this.s.destroyed) return res.connection;
        this.applySnapshotFromMutation(res);
        this.pushUndo({ kind: 'delete_connection', id: res.connection.id });
        return res.connection;
      } catch (err) {
        await this.handleMutationError(err);
        return null;
      }
    });
  }

  /** Apaga sem confirmação, registra undo e exibe toast de 8 s com Desfazer. */
  deleteConnection(id: ConnectionId): Promise<boolean> {
    if (!this.s.transport.deleteConnection) return Promise.resolve(false);
    return this.queue.enqueue(async (_gen, isLatest) => {
      const target = this.s.connectionsData.connections.find((c) => c.id === id);
      if (!target) return false;
      try {
        const res = await this.s.transport.deleteConnection!(id, target.rev);
        if (!isLatest() || this.s.destroyed) return true;
        this.weakTlsAck.revoke(id);
        this.applySnapshotFromMutation(res);
        this.pushUndo({ kind: 'restore_connection', id, fallback: target });
        this.ctx.chrome.toast(t('Conexão {} apagada', target.name), {
          durationMs: CONNECTIONS_LIMITS.UNDO_TOAST_MS,
          actionLabel: t('Desfazer'),
          onAction: () => {
            void this.undo();
          },
        });
        return true;
      } catch (err) {
        await this.handleMutationError(err);
        return false;
      }
    });
  }

  /** Cria um grupo novo na fila serial. */
  createGroup(name: string): Promise<ConnectionGroup | null> {
    const trimmed = name.trim();
    if (!trimmed || !this.s.transport.createConnectionGroup) return Promise.resolve(null);
    return this.queue.enqueue(async (_gen, isLatest) => {
      try {
        const res = await this.s.transport.createConnectionGroup!(trimmed);
        if (!isLatest() || this.s.destroyed) return res.group;
        this.applySnapshotFromMutation(res);
        this.pushUndo({ kind: 'delete_group', id: res.group.id });
        return res.group;
      } catch (err) {
        await this.handleMutationError(err);
        return null;
      }
    });
  }

  /** Cria um grupo novo e move uma conexão para ele dentro da mesma fila serial. */
  createGroupAndMove(name: string, connId: ConnectionId): Promise<ConnectionGroup | null> {
    const trimmed = name.trim();
    if (!trimmed || !this.s.transport.createConnectionGroup || !this.s.transport.updateConnection) {
      return Promise.resolve(null);
    }
    return this.queue.enqueue(async (_gen, isLatest) => {
      try {
        const grpRes = await this.s.transport.createConnectionGroup!(trimmed);
        if (!isLatest() || this.s.destroyed) return grpRes.group;
        this.applySnapshotFromMutation(grpRes);
        const conn = this.s.connectionsData.connections.find((c) => c.id === connId);
        if (!conn) {
          this.pushUndo({ kind: 'delete_group', id: grpRes.group.id });
          return grpRes.group;
        }
        const prevGroup = conn.group;
        const moveRes = await this.s.transport.updateConnection!(connId, conn.rev, {
          group: grpRes.group.id,
        });
        if (!isLatest() || this.s.destroyed) return grpRes.group;
        this.applySnapshotFromMutation(moveRes);
        this.pushUndo({ kind: 'update_connection', id: connId, patch: { group: prevGroup } });
        return grpRes.group;
      } catch (err) {
        await this.handleMutationError(err);
        return null;
      }
    });
  }

  renameGroup(id: GroupId, name: string): Promise<ConnectionGroup | null> {
    const trimmed = name.trim();
    if (!trimmed || !this.s.transport.updateConnectionGroup) return Promise.resolve(null);
    return this.queue.enqueue(async (_gen, isLatest) => {
      const prev = this.s.connectionsData.groups.find((g) => g.id === id);
      if (!prev) return null;
      try {
        const res = await this.s.transport.updateConnectionGroup!(id, prev.rev, { name: trimmed });
        if (!isLatest() || this.s.destroyed) return res.group;
        this.applySnapshotFromMutation(res);
        this.pushUndo({ kind: 'update_group', id, patch: { name: prev.name } });
        return res.group;
      } catch (err) {
        await this.handleMutationError(err);
        return null;
      }
    });
  }

  setGroupCollapsed(id: GroupId, collapsed: boolean): Promise<ConnectionGroup | null> {
    if (!this.s.transport.updateConnectionGroup) return Promise.resolve(null);
    return this.queue.enqueue(async (_gen, isLatest) => {
      const prev = this.s.connectionsData.groups.find((g) => g.id === id);
      if (!prev || prev.collapsed === collapsed) return prev ?? null;
      try {
        const res = await this.s.transport.updateConnectionGroup!(id, prev.rev, { collapsed });
        if (!isLatest() || this.s.destroyed) return res.group;
        this.applySnapshotFromMutation(res);
        return res.group;
      } catch (err) {
        await this.handleMutationError(err);
        return null;
      }
    });
  }

  deleteGroup(id: GroupId): Promise<boolean> {
    if (!this.s.transport.deleteConnectionGroup) return Promise.resolve(false);
    return this.queue.enqueue(async (_gen, isLatest) => {
      const prev = this.s.connectionsData.groups.find((g) => g.id === id);
      if (!prev) return false;
      const memberIds = this.s.connectionsData.connections
        .filter((c) => c.group === id)
        .map((c) => c.id);
      try {
        const res = await this.s.transport.deleteConnectionGroup!(id, prev.rev);
        if (!isLatest() || this.s.destroyed) return true;
        this.applySnapshotFromMutation(res);
        this.pushUndo({ kind: 'restore_group', group: prev, memberIds });
        const msg = memberIds.length > 0
          ? t('Grupo {} apagado · {} conexões em Sem grupo', prev.name, memberIds.length)
          : t('Grupo {} apagado', prev.name);
        this.ctx.chrome.toast(msg, {
          durationMs: CONNECTIONS_LIMITS.UNDO_TOAST_MS,
          actionLabel: t('Desfazer'),
          onAction: () => {
            void this.undo();
          },
        });
        return true;
      } catch (err) {
        await this.handleMutationError(err);
        return false;
      }
    });
  }

  /**
   * Desfaz a última operação do painel dentro da mesma fila serial;
   * só consome o topo da pilha quando executa (ticket 20).
   */
  undo(): Promise<boolean> {
    return this.queue.enqueue(async (_gen, isLatest) => {
      const entry = this.undoStack.pop();
      if (!entry) return false;
      try {
        switch (entry.kind) {
          case 'restore_connection': {
            if (this.s.transport.restoreConnection) {
              try {
                const res = await this.s.transport.restoreConnection(entry.id);
                if (!isLatest() || this.s.destroyed) return true;
                this.applySnapshotFromMutation(res);
                return true;
              } catch (err) {
                const apiErr = err as Partial<ConnectionsApiError> | null;
                if (
                  apiErr?.status !== CONNECTIONS_HTTP.HTTP_NOT_FOUND &&
                  apiErr?.code !== CONNECTIONS_HTTP.ERR_NOT_FOUND
                ) {
                  throw err;
                }
              }
            }
            if (this.s.transport.createConnection) {
              const fb = entry.fallback;
              const res = await this.s.transport.createConnection({
                name: fb.name,
                group: fb.group,
                dialect: fb.dialect,
                host: fb.host,
                port: fb.port,
                database: fb.database,
                user: fb.user,
                path: fb.path,
                schemas: [...fb.schemas],
                tls: fb.tls,
                trust_server_certificate: fb.trust_server_certificate,
                save_password: false,
              });
              if (!isLatest() || this.s.destroyed) return true;
              this.applySnapshotFromMutation(res);
              if (fb.password_saved) {
                this.ctx.chrome.toast(t('Conexão restaurada sem senha (a lixeira expirou)'));
              }
              return true;
            }
            return false;
          }
          case 'delete_connection': {
            const target = this.s.connectionsData.connections.find((c) => c.id === entry.id);
            if (!target || !this.s.transport.deleteConnection) return false;
            const res = await this.s.transport.deleteConnection(target.id, target.rev);
            if (!isLatest() || this.s.destroyed) return true;
            this.applySnapshotFromMutation(res);
            return true;
          }
          case 'update_connection': {
            const target = this.s.connectionsData.connections.find((c) => c.id === entry.id);
            if (!target || !this.s.transport.updateConnection) return false;
            const res = await this.s.transport.updateConnection(target.id, target.rev, entry.patch);
            if (!isLatest() || this.s.destroyed) return true;
            this.applySnapshotFromMutation(res);
            return true;
          }
          case 'restore_group': {
            if (!this.s.transport.createConnectionGroup) return false;
            const grpRes = await this.s.transport.createConnectionGroup(entry.group.name);
            if (!isLatest() || this.s.destroyed) return true;
            this.applySnapshotFromMutation(grpRes);
            if (entry.group.collapsed && this.s.transport.updateConnectionGroup) {
              const colRes = await this.s.transport.updateConnectionGroup(grpRes.group.id, grpRes.group.rev, {
                collapsed: true,
              });
              if (!isLatest() || this.s.destroyed) return true;
              this.applySnapshotFromMutation(colRes);
            }
            if (this.s.transport.updateConnection) {
              for (const cid of entry.memberIds) {
                const c = this.s.connectionsData.connections.find((x) => x.id === cid);
                if (!c) continue;
                const moveRes = await this.s.transport.updateConnection(c.id, c.rev, { group: grpRes.group.id });
                if (!isLatest() || this.s.destroyed) return true;
                this.applySnapshotFromMutation(moveRes);
              }
            }
            return true;
          }
          case 'delete_group': {
            const target = this.s.connectionsData.groups.find((g) => g.id === entry.id);
            if (!target || !this.s.transport.deleteConnectionGroup) return false;
            const res = await this.s.transport.deleteConnectionGroup(target.id, target.rev);
            if (!isLatest() || this.s.destroyed) return true;
            this.applySnapshotFromMutation(res);
            return true;
          }
          case 'update_group': {
            const target = this.s.connectionsData.groups.find((g) => g.id === entry.id);
            if (!target || !this.s.transport.updateConnectionGroup) return false;
            const res = await this.s.transport.updateConnectionGroup(target.id, target.rev, entry.patch);
            if (!isLatest() || this.s.destroyed) return true;
            this.applySnapshotFromMutation(res);
            return true;
          }
        }
      } catch (err) {
        await this.handleMutationError(err);
        return false;
      }
    });
  }

  /** Copia a connection string com senha mascarada (`***`). */
  async copyMasked(id: ConnectionId): Promise<void> {
    const conn = this.s.connectionsData.connections.find((c) => c.id === id);
    if (!conn) return;
    const ok = await copyText(buildMaskedConnectionString(conn));
    this.ctx.chrome.toast(t(ok ? 'Conexão copiada (mascarada)' : 'Não foi possível copiar a string.'));
  }

  /** Confirma TLS fraco inline para a conexão e segue para conectar (ticket 14). */
  confirmWeakTlsAndConnect(id: ConnectionId, compare = false): Promise<void> {
    const conn = this.s.connectionsData.connections.find((c) => c.id === id);
    if (!conn) return Promise.resolve();
    this.weakTlsAck.acknowledge(conn.id, conn.rev);
    if (this.s.connectionsWeakTlsConfirmId === id) {
      this.s.connectionsWeakTlsConfirmId = null;
    }
    this.ctx.sidebar.renderConnectionsIfActive();
    return this.connectSavedConnection(id, { compare, skipWeakTlsPrompt: true });
  }

  cancelWeakTlsPrompt(id?: ConnectionId): void {
    if (id && this.s.connectionsWeakTlsConfirmId !== id) return;
    this.s.connectionsWeakTlsConfirmId = null;
    this.ctx.sidebar.renderConnectionsIfActive();
  }

  /**
   * Conecta a uma conexão salva enviando **apenas** `connection_id` (+ schemas / constraint_names).
   * Pede confirmação inline se for host remoto com TLS fraco ainda não confirmado para este `rev`.
   */
  async connectSavedConnection(
    id: ConnectionId,
    options?: { compare?: boolean; skipWeakTlsPrompt?: boolean }
  ): Promise<void> {
    const conn = this.s.connectionsData.connections.find((c) => c.id === id);
    if (!conn) return;
    if (!options?.skipWeakTlsPrompt && this.weakTlsAck.needsConfirmation(conn)) {
      this.s.connectionsWeakTlsConfirmId = conn.id;
      this.ctx.sidebar.renderConnectionsIfActive();
      return;
    }
    this.s.connectionsWeakTlsConfirmId = null;

    if (!this.s.transport.introspect) {
      this.ctx.chrome.toast(t('Conectar ao banco precisa do servidor `dbml run` ou da CLI dbml no PATH.'));
      return;
    }

    if (conn.dialect !== 'sqlite' && !conn.password_saved) {
      this.ctx.connectDb.openSavedConnectionDialog(conn, { compare: options?.compare, focusField: 'password' });
      return;
    }

    if (this.connectingId) return;
    this.connectingId = id;
    const guard = (this.connectGuard = new IntrospectGuard());
    const req: IntrospectByIdRequest = {
      connection_id: conn.id,
      ...(conn.schemas.length ? { schemas: [...conn.schemas] } : {}),
      ...(options?.compare ? { constraint_names: true } : {}),
    };

    try {
      const result = await guard.race(this.s.transport.introspect(req, guard.signal));
      if (this.s.destroyed) return;
      if (result.tables === 0 || !result.dbml.trim()) {
        this.ctx.chrome.toast(t('Conectado, mas nenhuma tabela foi encontrada. Verifique o banco e o schema.'));
        return;
      }
      this.setSavedDocOrigin(conn);
      if (options?.compare) {
        this.ctx.diffs.startDatabaseDiff(result.dbml, {
          label: conn.name,
          dialect: conn.dialect,
          schemas: [...conn.schemas],
        });
      } else {
        this.ctx.history.pushHistory();
        this.ctx.doc.applyPatch(this.ctx.doc.fullReplace(result.dbml));
        this.ctx.doc.relayout(true, false);
        this.ctx.chrome.toast(t('Conectado a {}.', conn.name));
      }
      if (result.warnings.length) {
        this.ctx.chrome.toast(result.warnings.join(' '));
      }
      this.ctx.sidebar.renderConnectionsIfActive();
    } catch (err) {
      if (this.s.destroyed || guard.cancelled) return;
      const apiErr = err as Partial<ConnectionsApiError> | null;
      const raw = err instanceof Error ? err.message : String(err);
      if (apiErr?.code === CONNECTIONS_HTTP.ERR_PASSWORD_MISSING) {
        await this.reload('ws');
        const updated = this.s.connectionsData.connections.find((c) => c.id === id) ?? {
          ...conn,
          password_saved: false,
        };
        this.ctx.connectDb.openSavedConnectionDialog(updated, {
          compare: options?.compare,
          missingPassword: true,
        });
        return;
      }
      if (CONNECTIONS_HTTP.HTTP_UNAUTHORIZED_DB_RE.test(raw)) {
        this.ctx.connectDb.openSavedConnectionDialog(conn, {
          compare: options?.compare,
          authRejected: true,
        });
        return;
      }
      this.ctx.chrome.toast(connectionHint(raw, conn.dialect === 'sqlite'));
    } finally {
      guard.dispose();
      if (this.connectGuard === guard) this.connectGuard = null;
      this.connectingId = null;
    }
  }

  /** Reimporta diretamente da conexão salva de origem (D8) sem reabrir o diálogo. */
  async reimportFromOrigin(): Promise<void> {
    const origin = this.s.docOrigin;
    if (!origin?.connectionId) return;
    await this.connectSavedConnection(origin.connectionId, { compare: false });
  }

  /** Compara drift diretamente com a conexão salva de origem (D8) sem reabrir o diálogo. */
  async compareWithOrigin(): Promise<void> {
    const origin = this.s.docOrigin;
    if (!origin?.connectionId) return;
    await this.connectSavedConnection(origin.connectionId, { compare: true });
  }

  setSavedDocOrigin(conn: SavedConnection): void {
    this.s.docOrigin = {
      connectionId: conn.id,
      label: conn.name,
      dialect: conn.dialect,
      schemas: [...conn.schemas],
    };
  }

  /** Registra origem não salva (sem senha) e mostra toast de 10 s convidando a salvar (D9/D10). */
  recordUnsavedOriginAndPrompt(req: IntrospectRequest): void {
    const { password: _discarded, ...withoutPassword } = req;
    const label = databaseLabel(req);
    this.s.docOrigin = {
      label,
      dialect: req.dialect,
      schemas: [...req.schemas],
      unsavedParams: withoutPassword,
    };
    this.ctx.chrome.toast(t('Conectado a {}. Salvar conexão?', label), {
      durationMs: CONNECTIONS_LIMITS.POST_CONNECT_TOAST_MS,
      actionLabel: t('Salvar'),
      onAction: () => {
        this.saveCurrentOrigin();
      },
    });
  }

  /** Abre o diálogo pré-preenchido com a origem atual não salva (comando "Salvar conexão atual"). */
  saveCurrentOrigin(): void {
    const origin = this.s.docOrigin;
    if (!origin || origin.connectionId || !origin.unsavedParams) return;
    this.ctx.connectDb.openFromUnsavedOrigin(origin.unsavedParams);
  }

  /** Retorna `true` se o foco está atualmente dentro do painel Conexões (define alvo do Ctrl+Z). */
  isPanelFocused(): boolean {
    if (this.ctx.render.leftPane() !== CONNECTIONS_PANE_ID) return false;
    const ae = document.activeElement;
    return !!ae && this.s.els['sidebar'].contains(ae);
  }
}
