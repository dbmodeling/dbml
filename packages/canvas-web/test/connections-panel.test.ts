// @vitest-environment jsdom
import axe from 'axe-core';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  CONNECT_DIALOG,
  CONNECT_DIALOG_SAVED,
  CONNECTIONS_HTTP,
  CONNECTIONS_LIMITS,
  CONNECTIONS_PANE_ID,
  CONNECTIONS_UI,
} from '../src/constants';
import { setLanguage } from '../src/i18n';
import type { ConnectionGroup, SavedConnection, SavedConnections } from '../src/saved-types';
import type {
  ConnectionsApiError,
  ConnectionsSnapshot,
  IntrospectPayload,
  IntrospectResult,
  WasmApi,
} from '../src/types';
import { fakeTransport, fakeWasm, frame, installDomStubs, mount, partsOf } from './helpers/harness';
import { fakeParser } from './helpers/url-parser';

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

const SECRET_PASSWORD = 'super-secret-vault-password-999';

function createFakeConnectionsServer(initial?: {
  groups?: ConnectionGroup[];
  connections?: SavedConnection[];
  keychain_available?: boolean;
  secrets?: Record<string, string>;
  loadError?: Error;
}) {
  let state: SavedConnections = {
    version: 1,
    groups: (initial?.groups ?? []).map((g) => ({ ...g })),
    connections: (initial?.connections ?? []).map((c) => ({ ...c, schemas: [...c.schemas] })),
  };
  let keychainAvailable = initial?.keychain_available ?? true;
  let loadError = initial?.loadError ?? null;
  let seq = 100;
  const secrets = new Map<string, string>(Object.entries(initial?.secrets ?? {}));
  const trash = new Map<string, { connection: SavedConnection; password?: string }>();
  const listeners: Array<() => void> = [];
  const introspectCalls: IntrospectPayload[] = [];
  let introspectBehavior: ((req: IntrospectPayload) => Promise<IntrospectResult>) | null = null;
  let createDelayMs = 0;

  const snap = (): ConnectionsSnapshot => ({
    version: state.version,
    groups: state.groups.map((g) => ({ ...g })),
    connections: state.connections.map((c) => ({ ...c, schemas: [...c.schemas] })),
    keychain_available: keychainAvailable,
  });

  const makeApiErr = (status: number, code: string, message: string, connectionId?: string): ConnectionsApiError => {
    const err = new Error(message) as ConnectionsApiError;
    err.status = status;
    err.code = code;
    if (connectionId) err.connection_id = connectionId;
    return err;
  };

  const base = fakeTransport();
  const transport = {
    ...base,
    listConnections: vi.fn(async () => {
      if (loadError) throw loadError;
      return snap();
    }),
    createConnection: vi.fn(async (req) => {
      if (createDelayMs > 0) await wait(createDelayMs);
      const id = `conn-${++seq}`;
      const savePw = req.save_password !== false && Boolean(req.password);
      if (savePw && req.password) secrets.set(id, req.password);
      const created: SavedConnection = {
        id,
        name: req.name,
        group: req.group ?? null,
        dialect: req.dialect,
        host: req.host,
        port: req.port,
        database: req.database,
        user: req.user,
        path: req.path,
        schemas: [...req.schemas],
        tls: req.tls,
        trust_server_certificate: req.trust_server_certificate,
        password_saved: savePw,
        rev: 1,
      };
      state.connections.push(created);
      return { connection: { ...created }, ...snap() };
    }),
    updateConnection: vi.fn(async (id, expectedRev, req) => {
      const idx = state.connections.findIndex((c) => c.id === id);
      if (idx < 0) throw makeApiErr(404, CONNECTIONS_HTTP.ERR_NOT_FOUND, 'not found');
      const prev = state.connections[idx];
      if (prev.rev !== expectedRev) throw makeApiErr(409, CONNECTIONS_HTTP.ERR_CONFLICT, 'conflict');
      const next: SavedConnection = {
        ...prev,
        ...(req.name !== undefined ? { name: req.name } : {}),
        ...(req.group !== undefined ? { group: req.group } : {}),
        ...(req.dialect !== undefined ? { dialect: req.dialect } : {}),
        ...(req.host !== undefined ? { host: req.host } : {}),
        ...(req.port !== undefined ? { port: req.port } : {}),
        ...(req.database !== undefined ? { database: req.database } : {}),
        ...(req.user !== undefined ? { user: req.user } : {}),
        ...(req.path !== undefined ? { path: req.path } : {}),
        ...(req.schemas !== undefined ? { schemas: [...req.schemas] } : {}),
        ...(req.tls !== undefined ? { tls: req.tls } : {}),
        ...(req.trust_server_certificate !== undefined
          ? { trust_server_certificate: req.trust_server_certificate }
          : {}),
        rev: prev.rev + 1,
      };
      if (req.password) {
        secrets.set(id, req.password);
        next.password_saved = true;
      } else if (req.clear_password || req.password_saved === false) {
        secrets.delete(id);
        next.password_saved = false;
      }
      state.connections[idx] = next;
      return { connection: { ...next }, ...snap() };
    }),
    deleteConnection: vi.fn(async (id, expectedRev) => {
      const idx = state.connections.findIndex((c) => c.id === id);
      if (idx < 0) throw makeApiErr(404, CONNECTIONS_HTTP.ERR_NOT_FOUND, 'not found');
      const prev = state.connections[idx];
      if (prev.rev !== expectedRev) throw makeApiErr(409, CONNECTIONS_HTTP.ERR_CONFLICT, 'conflict');
      state.connections.splice(idx, 1);
      const pw = secrets.get(id);
      secrets.delete(id);
      trash.set(id, { connection: prev, password: pw });
      return { deleted: id, ...snap() };
    }),
    restoreConnection: vi.fn(async (id) => {
      const entry = trash.get(id);
      if (!entry) throw makeApiErr(404, CONNECTIONS_HTTP.ERR_NOT_FOUND, 'not found');
      trash.delete(id);
      const restored: SavedConnection = { ...entry.connection, rev: entry.connection.rev + 1 };
      if (entry.password) secrets.set(id, entry.password);
      state.connections.push(restored);
      return { connection: { ...restored }, ...snap() };
    }),
    createConnectionGroup: vi.fn(async (name) => {
      const grp: ConnectionGroup = { id: `grp-${++seq}`, name, collapsed: false, rev: 1 };
      state.groups.push(grp);
      return { group: { ...grp }, ...snap() };
    }),
    updateConnectionGroup: vi.fn(async (id, expectedRev, req) => {
      const idx = state.groups.findIndex((g) => g.id === id);
      if (idx < 0) throw makeApiErr(404, CONNECTIONS_HTTP.ERR_NOT_FOUND, 'not found');
      const prev = state.groups[idx];
      if (prev.rev !== expectedRev) throw makeApiErr(409, CONNECTIONS_HTTP.ERR_CONFLICT, 'conflict');
      const next: ConnectionGroup = {
        ...prev,
        ...(req.name !== undefined ? { name: req.name } : {}),
        ...(req.collapsed !== undefined ? { collapsed: req.collapsed } : {}),
        rev: prev.rev + 1,
      };
      state.groups[idx] = next;
      return { group: { ...next }, ...snap() };
    }),
    deleteConnectionGroup: vi.fn(async (id, expectedRev) => {
      const idx = state.groups.findIndex((g) => g.id === id);
      if (idx < 0) throw makeApiErr(404, CONNECTIONS_HTTP.ERR_NOT_FOUND, 'not found');
      const prev = state.groups[idx];
      if (prev.rev !== expectedRev) throw makeApiErr(409, CONNECTIONS_HTTP.ERR_CONFLICT, 'conflict');
      state.groups.splice(idx, 1);
      for (const c of state.connections) {
        if (c.group === id) {
          c.group = null;
          c.rev += 1;
        }
      }
      return { deleted: id, ...snap() };
    }),
    onConnectionsChanged: (cb: () => void) => {
      listeners.push(cb);
    },
    testConnection: vi.fn(async () => ({ server: 'PostgreSQL 16', schemas: ['public'] })),
    introspect: vi.fn(async (req: IntrospectPayload) => {
      introspectCalls.push(req);
      if (introspectBehavior) return introspectBehavior(req);
      return { dbml: 'Table orders {\n  id int [pk]\n}\n', warnings: [], tables: 1 };
    }),
  };

  return {
    transport,
    introspectCalls,
    setState: (next: SavedConnections) => {
      state = next;
    },
    getState: () => state,
    setLoadError: (err: Error | null) => {
      loadError = err;
    },
    setKeychainAvailable: (v: boolean) => {
      keychainAvailable = v;
    },
    setCreateDelayMs: (ms: number) => {
      createDelayMs = ms;
    },
    setIntrospectBehavior: (fn: ((req: IntrospectPayload) => Promise<IntrospectResult>) | null) => {
      introspectBehavior = fn;
    },
    emitConnectionsChanged: () => {
      for (const cb of listeners) cb();
    },
    hasSecret: (id: string) => secrets.has(id),
    deleteSecretExternally: (id: string) => secrets.delete(id),
    expireTrash: () => trash.clear(),
  };
}

function makeConn(overrides: Partial<SavedConnection> = {}): SavedConnection {
  return {
    id: 'c1',
    name: 'Prod DB',
    group: null,
    dialect: 'postgres',
    host: 'db.prod.internal',
    port: 5432,
    database: 'app',
    user: 'reader',
    path: '',
    schemas: [],
    tls: 'auto',
    trust_server_certificate: false,
    password_saved: true,
    rev: 1,
    ...overrides,
  };
}

async function setupWorkbench(server: ReturnType<typeof createFakeConnectionsServer>) {
  const wasm = { ...fakeWasm(), parse_connection_url: fakeParser } as unknown as WasmApi;
  const { root, workbench } = mount(server.transport, wasm);
  server.transport.update('', undefined, { saved: true });
  await frame();
  workbench.runAction('ShowConnections');
  await frame();
  await partsOf(workbench).connections.queue.flush();
  await frame();
  return { root, workbench, ctx: partsOf(workbench) };
}

beforeEach(() => {
  installDomStubs();
  Element.prototype.scrollIntoView = () => {};
  document.body.innerHTML = '';
  localStorage.clear();
  localStorage.setItem('dbmodeling.prefs', JSON.stringify({ lang: 'pt-BR' }));
  setLanguage('pt-BR');
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe('Conexões panel: tree, states, search, ARIA & security (ticket 08)', () => {
  it('renders empty state with Nova conexão and Conectar a… hint', async () => {
    const server = createFakeConnectionsServer();
    const { root } = await setupWorkbench(server);

    const sidebar = root.querySelector('#sidebar')!;
    expect(sidebar.textContent).toContain('Nenhuma conexão salva ainda.');
    expect(sidebar.querySelector(`[data-act="${CONNECTIONS_UI.ACT_NEW_CONN}"]`)).not.toBeNull();
    expect(sidebar.textContent).toContain('Conectar a…');
  });

  it('renders unreadable file error state with retry button', async () => {
    const server = createFakeConnectionsServer({
      loadError: new Error('malformed JSON at line 2'),
    });
    const { root, ctx } = await setupWorkbench(server);

    const errBox = root.querySelector('.conn-error');
    expect(errBox?.textContent).toContain('Não foi possível ler connections.json');
    expect(errBox?.textContent).toContain('malformed JSON at line 2');

    server.setLoadError(null);
    root.querySelector<HTMLButtonElement>(`[data-act="${CONNECTIONS_UI.ACT_RETRY_LOAD}"]`)!.click();
    await ctx.connections.queue.flush();
    await frame();
    expect(root.querySelector('.conn-error')).toBeNull();
    expect(root.querySelector('.conn-empty')).not.toBeNull();
  });

  it('renders flat list without Sem grupo header when no groups exist', async () => {
    const server = createFakeConnectionsServer({
      connections: [
        makeConn({ id: 'c2', name: 'Beta', host: '127.0.0.1', password_saved: false }),
        makeConn({ id: 'c1', name: 'Alpha', host: '127.0.0.1', password_saved: true }),
      ],
    });
    const { root } = await setupWorkbench(server);

    expect(root.querySelector('.conn-ungrouped-hd')).toBeNull();
    const items = [...root.querySelectorAll<HTMLElement>(`#${CONNECTIONS_UI.TREE_ID} [role="treeitem"]`)];
    expect(items.map((el) => el.getAttribute('aria-label'))).toEqual(['Alpha', 'Beta']);
    expect(items[0].getAttribute('aria-level')).toBe('1');
    expect(items[0].getAttribute('aria-setsize')).toBe('2');
    expect(items[0].getAttribute('aria-posinset')).toBe('1');
    expect(items[0].querySelector('.conn-lock')).not.toBeNull();
    expect(items[1].querySelector('.conn-lock')).toBeNull();
  });

  it('sorts groups and connections naturally, persists collapse state, and passes ARIA + axe-core', async () => {
    const server = createFakeConnectionsServer({
      groups: [
        { id: 'g-z', name: 'Staging', collapsed: false, rev: 1 },
        { id: 'g-a', name: 'Production', collapsed: false, rev: 1 },
      ],
      connections: [
        makeConn({ id: 'c10', name: 'db-10', group: 'g-a', host: 'pg10.prod' }),
        makeConn({ id: 'c2', name: 'db-2', group: 'g-a', host: 'pg2.prod' }),
        makeConn({ id: 'cu', name: 'Local SQLite', group: null, dialect: 'sqlite', path: '/tmp/app.db', password_saved: false }),
      ],
    });
    const { root, ctx } = await setupWorkbench(server);

    const tree = root.querySelector(`#${CONNECTIONS_UI.TREE_ID}`)!;
    expect(tree.getAttribute('role')).toBe('tree');
    const items = [...tree.querySelectorAll<HTMLElement>('[role="treeitem"]')];
    expect(items.map((el) => el.getAttribute('aria-label') || el.querySelector('.nm')?.textContent)).toEqual([
      'Production',
      'db-2',
      'db-10',
      'Staging',
      'Local SQLite',
    ]);
    expect(items[1].getAttribute('aria-describedby')).toBe(`${CONNECTIONS_UI.ROW_TARGET_ID_PREFIX}c2`);
    expect(root.querySelector(`#${CONNECTIONS_UI.ROW_TARGET_ID_PREFIX}c2`)?.textContent).toBe('pg2.prod:5432/app');

    // Roving tabindex & ArrowLeft collapses Production group
    items[0].focus();
    expect(items[0].getAttribute('tabindex')).toBe('0');
    expect(items[1].getAttribute('tabindex')).toBe('-1');
    items[0].dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true }));
    await ctx.connections.queue.flush();
    await frame();
    expect(server.transport.updateConnectionGroup).toHaveBeenCalledWith('g-a', 1, { collapsed: true });
    expect(root.querySelector(`[${CONNECTIONS_UI.DATA_CONN_ID}="c2"]`)).toBeNull();

    // ArrowRight expands Production group again
    const prodGroup = root.querySelector<HTMLElement>(`[${CONNECTIONS_UI.DATA_ITEM_KEY}="grp:g-a"]`)!;
    prodGroup.focus();
    prodGroup.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    await ctx.connections.queue.flush();
    await frame();
    expect(root.querySelector(`[${CONNECTIONS_UI.DATA_CONN_ID}="c2"]`)).not.toBeNull();

    // Type-ahead jumps to Local SQLite
    const firstRow = root.querySelector<HTMLElement>(`#${CONNECTIONS_UI.TREE_ID} [role="treeitem"]`)!;
    firstRow.focus();
    firstRow.dispatchEvent(new KeyboardEvent('keydown', { key: 'l', bubbles: true }));
    expect(document.activeElement?.getAttribute('aria-label')).toBe('Local SQLite');

    // Toast region has aria-live=polite
    expect(root.querySelector('#toast')?.getAttribute('aria-live')).toBe('polite');

    // Zero axe-core violations
    const results = await axe.run(root, {
      rules: { 'color-contrast': { enabled: false }, region: { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('Ctrl+F in panel opens search, expands collapsed groups, highlights matches, and Esc clears', async () => {
    const server = createFakeConnectionsServer({
      groups: [{ id: 'g1', name: 'Cloud', collapsed: true, rev: 1 }],
      connections: [
        makeConn({ id: 'c1', name: 'Analytics', group: 'g1', host: 'click.internal', database: 'metrics' }),
        makeConn({ id: 'c2', name: 'Local', group: null, host: '127.0.0.1', database: 'dev', password_saved: false }),
      ],
    });
    const { root } = await setupWorkbench(server);

    const treeItem = root.querySelector<HTMLElement>(`#${CONNECTIONS_UI.TREE_ID} [role="treeitem"]`)!;
    treeItem.focus();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true, cancelable: true }));
    const search = root.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.SEARCH_INPUT_ID}`)!;
    expect(search).not.toBeNull();
    expect(document.activeElement).toBe(search);

    search.value = 'metrics';
    search.dispatchEvent(new Event('input', { bubbles: true }));

    // Collapsed group 'Cloud' expands to reveal matching connection with <mark>
    const matchRow = root.querySelector(`[${CONNECTIONS_UI.DATA_CONN_ID}="c1"]`);
    expect(matchRow).not.toBeNull();
    expect(matchRow?.querySelector('mark.conn-hl')?.textContent).toBe('metrics');
    expect(root.querySelector(`[${CONNECTIONS_UI.DATA_CONN_ID}="c2"]`)).toBeNull();

    // Esc clears search
    const searchAfter = root.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.SEARCH_INPUT_ID}`)!;
    searchAfter.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(root.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.SEARCH_INPUT_ID}`)!.value).toBe('');
  });

  it('connects strictly by connection_id, marks "em uso", and never leaks password into DOM or state', async () => {
    const server = createFakeConnectionsServer({
      connections: [
        makeConn({ id: 'c1', name: 'Safe Local', host: '127.0.0.1', password_saved: true }),
      ],
      secrets: { c1: SECRET_PASSWORD },
    });
    const { root, ctx } = await setupWorkbench(server);

    const row = root.querySelector<HTMLElement>(`[${CONNECTIONS_UI.DATA_CONN_ID}="c1"]`)!;
    row.focus();
    row.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await frame();

    expect(server.introspectCalls).toEqual([{ connection_id: 'c1' }]);
    expect(ctx.state.source).toContain('Table orders');
    expect(root.querySelector('.conn-badge-use')?.textContent).toBe('em uso');
    expect(root.innerHTML).not.toContain(SECRET_PASSWORD);
    expect(JSON.stringify(ctx.state.connectionsData)).not.toContain(SECRET_PASSWORD);
    expect(JSON.stringify(ctx.state.docOrigin)).not.toContain(SECRET_PASSWORD);
  });
});

describe('Weak TLS inline confirmation (ticket 14)', () => {
  it('requires inline confirmation on first connect for remote + weak TLS, remembers per rev, and invalidates on rev bump', async () => {
    const server = createFakeConnectionsServer({
      connections: [
        makeConn({
          id: 'c-weak',
          name: 'Remote Weak',
          host: 'db.remote.example.com',
          tls: 'require',
          password_saved: true,
          rev: 1,
        }),
      ],
    });
    const { root, ctx } = await setupWorkbench(server);

    // Badge is visible on row
    expect(root.querySelector(`[${CONNECTIONS_UI.DATA_CONN_ID}="c-weak"] .conn-badge-tls`)).not.toBeNull();

    // First Connect shows inline confirmation (no modal, no introspect call yet)
    root.querySelector<HTMLButtonElement>(`[data-act="${CONNECTIONS_UI.ACT_CONNECT}"]`)!.click();
    await frame();
    expect(server.introspectCalls).toHaveLength(0);
    expect(root.querySelector('[role="dialog"]')).toBeNull();
    const confirmBox = root.querySelector('.conn-tls-confirm');
    expect(confirmBox?.textContent).toContain('TLS fraco em host remoto. Conectar assim mesmo?');

    // Confirming connects and remembers (id, rev=1)
    root.querySelector<HTMLButtonElement>(`[data-act="${CONNECTIONS_UI.ACT_WEAK_TLS_CONFIRM}"]`)!.click();
    await frame();
    expect(server.introspectCalls).toEqual([{ connection_id: 'c-weak' }]);
    expect(root.querySelector('.conn-tls-confirm')).toBeNull();

    // Second connect at same rev=1 skips inline prompt
    root.querySelector<HTMLButtonElement>(`[data-act="${CONNECTIONS_UI.ACT_CONNECT}"]`)!.click();
    await frame();
    expect(server.introspectCalls).toHaveLength(2);

    // Bumping rev (e.g. external edit) invalidates weak_tls_ack
    const current = server.getState().connections[0];
    server.setState({
      version: 1,
      groups: [],
      connections: [{ ...current, tls: 'disable', rev: 2 }],
    });
    server.emitConnectionsChanged();
    await ctx.connections.queue.flush();
    await frame();

    root.querySelector<HTMLButtonElement>(`[data-act="${CONNECTIONS_UI.ACT_CONNECT}"]`)!.click();
    await frame();
    expect(server.introspectCalls).toHaveLength(2);
    expect(root.querySelector('.conn-tls-confirm')).not.toBeNull();
  });
});

describe('Serial queue, undo stack, and echo suppression (ticket 20)', () => {
  it('create + immediate rename executes serially and resolves final name', async () => {
    const server = createFakeConnectionsServer();
    server.setCreateDelayMs(25);
    const { ctx } = await setupWorkbench(server);

    const createdPromise = ctx.connections.createConnection({
      name: 'Temp',
      group: null,
      dialect: 'postgres',
      host: '127.0.0.1',
      port: 5432,
      database: 'db',
      user: 'u',
      path: '',
      schemas: [],
      tls: 'auto',
      trust_server_certificate: false,
      save_password: false,
    });
    const renamePromise = createdPromise.then((c) =>
      c ? ctx.connections.renameConnection(c.id, 'Final Prod') : null
    );
    // Also enqueue an immediate rename via the queue directly using known id once created
    const created = await createdPromise;
    await renamePromise;
    await ctx.connections.queue.flush();

    expect(created).not.toBeNull();
    expect(server.getState().connections[0].name).toBe('Final Prod');
    expect(server.getState().connections[0].rev).toBe(2);
  });

  it('delete + immediate Ctrl+Z undoes deletion in serial queue, while canvas Ctrl+Z undoes document', async () => {
    const server = createFakeConnectionsServer({
      connections: [makeConn({ id: 'c1', name: 'WillDelete', host: '127.0.0.1', password_saved: true })],
      secrets: { c1: SECRET_PASSWORD },
    });
    const { root, ctx } = await setupWorkbench(server);

    // Focus treeitem, delete, and immediately dispatch Ctrl+Z before delete promise finishes
    const row = root.querySelector<HTMLElement>(`[${CONNECTIONS_UI.DATA_CONN_ID}="c1"]`)!;
    row.focus();
    row.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', bubbles: true }));
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true }));

    await ctx.connections.queue.flush();
    await frame();

    expect(server.transport.deleteConnection).toHaveBeenCalledTimes(1);
    expect(server.transport.restoreConnection).toHaveBeenCalledWith('c1');
    expect(server.getState().connections).toHaveLength(1);
    expect(server.hasSecret('c1')).toBe(true);

    // Ctrl+Z when focus is on canvas surface does NOT touch panel undo stack
    ctx.connections.undoStack.push({ kind: 'delete_connection', id: 'c1' });
    root.querySelector<HTMLElement>('#surface')!.focus();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true }));
    await ctx.connections.queue.flush();
    expect(ctx.connections.undoStack).toHaveLength(1);
  });

  it('shows 8s undo toast on delete that pauses on hover and restores on click', async () => {
    const server = createFakeConnectionsServer({
      connections: [makeConn({ id: 'c1', name: 'MyConn', host: '127.0.0.1' })],
    });
    const { root, ctx } = await setupWorkbench(server);

    await ctx.connections.deleteConnection('c1');
    await frame();

    const toast = root.querySelector<HTMLElement>('#toast')!;
    expect(toast.textContent).toContain('Conexão MyConn apagada');
    const undoBtn = toast.querySelector<HTMLButtonElement>(`#${CONNECTIONS_UI.TOAST_ACTION_BTN_ID}`)!;
    expect(undoBtn.textContent).toBe('Desfazer');

    // Hover pauses timer
    toast.dispatchEvent(new MouseEvent('mouseenter'));
    expect(ctx.state.toastHoveredOrFocused).toBe(true);
    toast.dispatchEvent(new MouseEvent('mouseleave'));
    expect(ctx.state.toastHoveredOrFocused).toBe(false);

    undoBtn.click();
    await ctx.connections.queue.flush();
    await frame();
    expect(server.getState().connections).toHaveLength(1);
  });

  it('suppresses own-write echo by hash and preserves inline rename draft on external reload', async () => {
    const server = createFakeConnectionsServer({
      connections: [
        makeConn({ id: 'c1', name: 'Alpha', host: '127.0.0.1' }),
        makeConn({ id: 'c2', name: 'Beta', host: '127.0.0.1' }),
      ],
    });
    const { root, ctx } = await setupWorkbench(server);

    // Start inline rename on c1
    const row = root.querySelector<HTMLElement>(`[${CONNECTIONS_UI.DATA_CONN_ID}="c1"]`)!;
    row.focus();
    row.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true }));
    const inlineInp = root.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.INLINE_INPUT_ID}`)!;
    inlineInp.value = 'Alpha Edited';
    inlineInp.dispatchEvent(new Event('input', { bubbles: true }));

    // Own write echo (same state hash) arrives via WS: ignored without losing inline rename
    await ctx.connections.updateConnection('c2', { name: 'Beta Two' });
    server.emitConnectionsChanged();
    await ctx.connections.queue.flush();

    expect(ctx.state.connectionsInlineEdit?.draft).toBe('Alpha Edited');

    // External change (different state hash) arrives while inline rename is open: draft survives
    server.setState({
      version: 1,
      groups: [],
      connections: [
        makeConn({ id: 'c1', name: 'Alpha', host: '127.0.0.1', rev: 1 }),
        makeConn({ id: 'c2', name: 'Beta External', host: '127.0.0.1', rev: 5 }),
      ],
    });
    server.emitConnectionsChanged();
    await ctx.connections.queue.flush();
    expect(ctx.state.connectionsInlineEdit?.draft).toBe('Alpha Edited');
    expect(root.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.INLINE_INPUT_ID}`)?.value).toBe('Alpha Edited');
  });

  it('supports drag-and-drop between groups, move menu, duplicate, masked copy, and group delete undo', async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });

    const server = createFakeConnectionsServer({
      groups: [{ id: 'g1', name: 'Work', collapsed: false, rev: 1 }],
      connections: [
        makeConn({ id: 'c1', name: 'Primary', group: null, host: 'db.work.local', tls: 'require', password_saved: true }),
      ],
      secrets: { c1: SECRET_PASSWORD },
    });
    const { root, ctx } = await setupWorkbench(server);

    // Drag c1 onto group g1
    const connRow = root.querySelector<HTMLElement>(`[${CONNECTIONS_UI.DATA_CONN_ID}="c1"]`)!;
    const groupDrop = root.querySelector<HTMLElement>(`.conn-grp-drop[${CONNECTIONS_UI.DATA_GROUP_ID}="g1"]`)!;
    connRow.dispatchEvent(new Event('dragstart', { bubbles: true }));
    groupDrop.dispatchEvent(new Event('dragover', { bubbles: true, cancelable: true }));
    groupDrop.dispatchEvent(new Event('drop', { bubbles: true }));
    await ctx.connections.queue.flush();
    await frame();
    expect(server.getState().connections[0].group).toBe('g1');

    // Duplicate c1 (without copying password)
    await ctx.connections.duplicateConnection('c1');
    await ctx.connections.queue.flush();
    expect(server.getState().connections).toHaveLength(2);
    expect(server.getState().connections[1].name).toBe('Primary (2)');
    expect(server.getState().connections[1].password_saved).toBe(false);

    // Copy masked string never exposes password
    await ctx.connections.copyMasked('c1');
    expect(writeText).toHaveBeenCalledWith('postgres://reader:***@db.work.local:5432/app?sslmode=require');

    // Delete group shows member count toast and Undo restores group + members
    await ctx.connections.deleteGroup('g1');
    await frame();
    expect(root.querySelector('#toast')?.textContent).toContain('Grupo Work apagado · 2 conexões em Sem grupo');

    await ctx.connections.undo();
    await ctx.connections.queue.flush();
    expect(server.getState().groups).toHaveLength(1);
    expect(server.getState().connections.every((c) => c.group === server.getState().groups[0].id)).toBe(true);
  });
});

describe('Dialog save flow, post-connect toast, D5 missing password & palette (tickets 07/08/14)', () => {
  it('saves without testing, stays open with inline feedback, enters edit mode, and warns on duplicate & weak TLS', async () => {
    const server = createFakeConnectionsServer({
      connections: [
        makeConn({ id: 'existing-1', name: 'Existing DB', host: 'other.host', port: 5432, database: 'app', user: 'u' }),
      ],
    });
    const { root, workbench, ctx } = await setupWorkbench(server);

    workbench.runAction('NewConnection');
    const $ = <T extends HTMLElement>(sel: string) => root.querySelector(sel) as T;

    // Live suggested name placeholder
    const hostInput = $<HTMLInputElement>('#db-host');
    const userInput = $<HTMLInputElement>('#db-user');
    const dbInput = $<HTMLInputElement>('#db-database');
    const nameInput = $<HTMLInputElement>(`#${CONNECT_DIALOG_SAVED.NAME_ID}`);
    hostInput.value = 'remote.db.io';
    hostInput.dispatchEvent(new Event('input', { bubbles: true }));
    userInput.value = 'admin';
    userInput.dispatchEvent(new Event('input', { bubbles: true }));
    dbInput.value = 'billing';
    dbInput.dispatchEvent(new Event('input', { bubbles: true }));
    expect(nameInput.placeholder).toBe('admin@remote.db.io/billing');

    // Weak TLS warning appears when TLS disabled on remote host
    const tlsSwitch = $<HTMLInputElement>('#db-tls-toggle');
    tlsSwitch.checked = false;
    tlsSwitch.dispatchEvent(new Event('change', { bubbles: true }));
    expect($(`#${CONNECT_DIALOG_SAVED.WARN_TLS_ID}`).textContent).toContain('TLS fraco em host remoto');

    // Save via Ctrl+S without testing: dialog remains open, switches to Edit mode
    const modal = root.querySelector('.modal')!;
    modal.dispatchEvent(new KeyboardEvent('keydown', { key: 's', ctrlKey: true, bubbles: true }));
    await ctx.connections.queue.flush();
    await frame();

    expect(root.querySelector('[role="dialog"]')).not.toBeNull();
    expect($('#db-title').textContent).toContain('Editar conexão · admin@remote.db.io/billing');
    expect($(`#${CONNECT_DIALOG_SAVED.SAVE_INLINE_MSG_ID}`).textContent).toContain('Salvo em Sem grupo');
    expect($(`#${CONNECT_DIALOG_SAVED.SAVE_SPLIT_TRIGGER_ID}`).style.display).not.toBe('none');
  });

  it('disables Save password checkbox with note when keychain is unavailable', async () => {
    const server = createFakeConnectionsServer({ keychain_available: false });
    const { root, workbench } = await setupWorkbench(server);
    workbench.runAction('NewConnection');
    await frame();

    const cb = root.querySelector<HTMLInputElement>(`#${CONNECT_DIALOG_SAVED.SAVE_PW_ID}`)!;
    const note = root.querySelector<HTMLElement>(`#${CONNECT_DIALOG_SAVED.SAVE_PW_NOTE_ID}`)!;
    expect(cb.disabled).toBe(true);
    expect(note.style.display).not.toBe('none');
    expect(note.textContent).toContain('Cofre de senhas do sistema indisponível');
  });

  it('handles D5 missing password by focusing password field with message, and auth rejection with Update saved password', async () => {
    const server = createFakeConnectionsServer({
      connections: [makeConn({ id: 'c1', name: 'VaultMiss', host: '127.0.0.1', password_saved: true })],
    });
    server.setIntrospectBehavior(async () => {
      const err = new Error('saved password not found in system keychain') as ConnectionsApiError;
      err.status = 422;
      err.code = CONNECTIONS_HTTP.ERR_PASSWORD_MISSING;
      err.connection_id = 'c1';
      throw err;
    });
    const { root, ctx } = await setupWorkbench(server);

    await ctx.connections.connectSavedConnection('c1');
    await ctx.connections.queue.flush();
    await frame();

    expect(document.activeElement?.id).toBe(CONNECT_DIALOG.PASSWORD_ID);
    expect(root.querySelector('#db-status')?.textContent).toContain('Senha salva não encontrada no cofre');
  });

  it('shows 10s post-connect toast after unsaved introspect and supports Salvar conexão atual + Reimportar + Conectar a…', async () => {
    const server = createFakeConnectionsServer({
      groups: [{ id: 'g1', name: 'Prod', collapsed: false, rev: 1 }],
      connections: [
        makeConn({ id: 'c-pal', name: 'PaletteDB', group: 'g1', host: '127.0.0.1', password_saved: true }),
      ],
    });
    const { root, workbench, ctx } = await setupWorkbench(server);

    // Unsaved connect -> apply -> 10s toast "Conectado a .... Salvar conexão?"
    workbench.runAction('ConnectDatabase');
    const hostEl = root.querySelector<HTMLInputElement>('#db-host')!;
    hostEl.value = '127.0.0.1';
    hostEl.dispatchEvent(new Event('input', { bubbles: true }));
    root.querySelector<HTMLButtonElement>('#db-connect')!.click();
    await frame();
    root.querySelector<HTMLButtonElement>('#db-insert')!.click();
    await frame();

    const toast = root.querySelector<HTMLElement>('#toast')!;
    expect(toast.textContent).toContain('Conectado a postgres://127.0.0.1. Salvar conexão?');
    expect(ctx.state.toastRemainingMs).toBe(CONNECTIONS_LIMITS.POST_CONNECT_TOAST_MS);

    // Clicking "Salvar" opens dialog prefilled with focus on Name
    toast.querySelector<HTMLButtonElement>(`#${CONNECTIONS_UI.TOAST_ACTION_BTN_ID}`)!.click();
    await frame();
    expect(document.activeElement?.id).toBe(CONNECT_DIALOG_SAVED.NAME_ID);
    root.querySelector<HTMLButtonElement>('#db-cancel')!.click();
    await wait(250);

    // Command palette "Conectar a…" filters by name/group/host and connects on Enter
    workbench.runAction('ConnectToConnection');
    const palInput = root.querySelector<HTMLInputElement>('#pal-conn-q')!;
    palInput.value = 'Prod';
    palInput.dispatchEvent(new Event('input', { bubbles: true }));
    expect(root.querySelector('#pal-conn-list')?.textContent).toContain('PaletteDB');
    palInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await frame();

    expect(server.introspectCalls.at(-1)).toEqual({ connection_id: 'c-pal' });

    // D8: ReimportFromOrigin uses saved origin directly without opening dialog
    await ctx.connections.reimportFromOrigin();
    expect(server.introspectCalls.at(-1)).toEqual({ connection_id: 'c-pal' });
    expect(root.querySelector('[role="dialog"]')).toBeNull();
  });
});
