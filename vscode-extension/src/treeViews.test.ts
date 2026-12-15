import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { beforeEach, describe, expect, it } from 'vitest';
import { DIAGRAM_EVENT, ELEMENT_KIND, type DiagramOutline, type HostToDiagram } from '../shared/protocol.js';
import type { SavedConnection } from '../shared/saved-types.js';
import {
  ACTION_ID,
  BUILTIN_COMMAND,
  COMMAND_ID,
  CONNECTION_SECRET_KEY_PREFIX,
  CONTEXT_KEY,
  DEFAULT_TEXT_EDITOR_ID,
  PROBLEM_ICON,
  SAVED_CONNECTION_COMMAND,
  SAVED_CONN_TEXT_EN,
  SAVED_PICK_CHOICE,
  TREE_COMMAND,
  TREE_CONTEXT_VALUE,
  TREE_ICON,
  TREE_NODE_KIND,
  TREE_TEXT,
  VIEW_ID,
} from './constants.js';
import { createSavedConnectionsApi } from './dbmlCore.js';
import { DiagramEditorStore, STORE_CHANGE } from './diagramStore.js';
import { SavedConnectionsService } from './savedConnections.js';
import {
  DataTransfer,
  Diagnostic,
  DiagnosticSeverity,
  fireWindowFocus,
  languages,
  mockState,
  Range,
  resetMock,
  ThemeIcon,
  TreeItemCollapsibleState,
  Uri,
  type MockTreeView,
} from './test/vscode-mock.js';
import type { TreeNode } from './treeModel.js';
import { registerTreeViews } from './treeViews.js';

const WASM_PATH = fileURLToPath(new URL('../../packages/canvas-web/src/wasm/dbml_wasm_bg.wasm', import.meta.url));
const HAS_WASM = existsSync(WASM_PATH);

const outline: DiagramOutline = {
  groups: [{ name: 'billing', tables: ['orders'] }],
  tables: [
    { name: 'users', columns: [{ name: 'id', type: 'int' }] },
    { name: 'orders', group: 'billing', columns: [{ name: 'id', type: 'int' }, { name: 'user_id', type: 'int' }] },
  ],
  enums: [{ name: 'status', values: ['a'] }],
  refs: [{ from: { table: 'orders', columns: ['user_id'] }, to: { table: 'users', columns: ['id'] }, relation: '>' }],
};
const otherOutline: DiagramOutline = { groups: [], tables: [{ name: 'solo', columns: [] }], enums: [], refs: [] };

interface Setup {
  store: DiagramEditorStore;
  posts: Array<{ editorId: string; message: HostToDiagram }>;
  schema: MockTreeView;
  relationships: MockTreeView;
  problems: MockTreeView;
  connections: MockTreeView;
  diagnostics: ReturnType<typeof languages.createDiagnosticCollection>;
  secrets: Map<string, string>;
  globalState: Map<string, unknown>;
  service: SavedConnectionsService;
  fireSecretsChange(): void;
}

function fakeContext(
  secrets: Map<string, string>,
  globalState: Map<string, unknown>,
  changeListeners: Array<() => void>
) {
  return {
    extensionUri: Uri.file('/ext'),
    subscriptions: [] as Array<{ dispose(): void }>,
    globalState: {
      get: (k: string, d?: unknown) => (globalState.has(k) ? globalState.get(k) : d),
      update: async (k: string, v: unknown) => void (v === undefined ? globalState.delete(k) : globalState.set(k, v)),
      keys: () => [...globalState.keys()],
    },
    secrets: {
      get: async (k: string) => secrets.get(k),
      store: async (k: string, v: string) => void secrets.set(k, v),
      delete: async (k: string) => void secrets.delete(k),
      onDidChange: (l: () => void) => {
        changeListeners.push(l);
        return { dispose() {} };
      },
    },
  } as any;
}

function setup(initialSecrets?: Record<string, string>): Setup {
  const store = new DiagramEditorStore();
  const posts: Setup['posts'] = [];
  const secrets = new Map<string, string>(Object.entries(initialSecrets ?? {}));
  const globalState = new Map<string, unknown>();
  const changeListeners: Array<() => void> = [];
  const diagnostics = languages.createDiagnosticCollection('dbmodeling');
  const ctx = fakeContext(secrets, globalState, changeListeners);
  const service = new SavedConnectionsService(ctx.globalState, ctx.secrets, async () =>
    createSavedConnectionsApi(readFileSync(WASM_PATH))
  );
  registerTreeViews(
    ctx,
    store,
    {
      diagnostics,
      postToEditor: async (editorId: string, message: HostToDiagram) => {
        posts.push({ editorId, message });
        return true;
      },
    } as any,
    service
  );
  const view = (id: string) => mockState.treeViews.find((v) => v.id === id)!;
  return {
    store,
    posts,
    schema: view(VIEW_ID.SCHEMA),
    relationships: view(VIEW_ID.RELATIONSHIPS),
    problems: view(VIEW_ID.PROBLEMS),
    connections: view(VIEW_ID.CONNECTIONS),
    diagnostics,
    secrets,
    globalState,
    service,
    fireSecretsChange: () => changeListeners.forEach((l) => l()),
  };
}

const provider = (v: MockTreeView) => v.options.treeDataProvider as {
  getChildren(n?: TreeNode): TreeNode[];
  getTreeItem(n: TreeNode): any;
  getParent(n: TreeNode): TreeNode | undefined;
  onDidChangeTreeData: (l: () => void) => unknown;
};
const labels = (v: MockTreeView, node?: TreeNode) => provider(v).getChildren(node).map((n) => n.label);

function openActive(s: Setup, uri = 'file:///a.dbml', data: DiagramOutline = outline): string {
  const id = s.store.register(uri);
  s.store.setOutline(id, data);
  s.store.setActive(id);
  return id;
}

beforeEach(() => resetMock());

describe('registerTreeViews', () => {
  it('cria as views Schema, Relationships, Problems e Connections (nessa ordem), as duas primeiras com recolher tudo nativo', () => {
    const s = setup();
    expect(mockState.treeViews.map((v) => v.id)).toEqual([
      VIEW_ID.SCHEMA,
      VIEW_ID.RELATIONSHIPS,
      VIEW_ID.PROBLEMS,
      VIEW_ID.CONNECTIONS,
    ]);
    expect(s.schema.options.showCollapseAll).toBe(true);
    expect(s.relationships.options.showCollapseAll).toBe(true);
  });

  it('sem editor ativo as árvores ficam vazias (welcome) e a context key é falsa', () => {
    const s = setup();
    expect(labels(s.schema)).toEqual([]);
    expect(labels(s.relationships)).toEqual([]);
    expect(mockState.executed).toContainEqual({ command: BUILTIN_COMMAND.SET_CONTEXT, args: [CONTEXT_KEY.DIAGRAM_ACTIVE, false] });
  });

  it('constrói a árvore a partir do outline do editor ativo', () => {
    const s = setup();
    openActive(s);
    expect(labels(s.schema)).toEqual(['billing', 'users', 'Enums']);
    const billing = provider(s.schema).getChildren()[0];
    expect(labels(s.schema, billing)).toEqual(['orders']);
    expect(labels(s.relationships)).toEqual(['orders.user_id → users.id']);
    expect(mockState.executed.at(-1)).toEqual({ command: BUILTIN_COMMAND.SET_CONTEXT, args: [CONTEXT_KEY.DIAGRAM_ACTIVE, true] });
  });

  it('os itens têm ícone codicon, descrição e estado de expansão', () => {
    const s = setup();
    openActive(s);
    const [group, table] = provider(s.schema).getChildren();
    const groupItem = provider(s.schema).getTreeItem(group);
    expect(groupItem.iconPath).toEqual(new ThemeIcon(TREE_ICON[TREE_NODE_KIND.GROUP]));
    expect(groupItem.collapsibleState).toBe(TreeItemCollapsibleState.Expanded);
    const tableItem = provider(s.schema).getTreeItem(table);
    expect(tableItem.iconPath).toEqual(new ThemeIcon(TREE_ICON[TREE_NODE_KIND.TABLE]));
    expect(tableItem.description).toBe('1 coluna');
    expect(groupItem.description).toBe('1 tabela');
    expect(tableItem.collapsibleState).toBe(TreeItemCollapsibleState.None);
    expect(tableItem.id).toBe(table.id);
    const refItem = provider(s.relationships).getTreeItem(provider(s.relationships).getChildren()[0]);
    expect(refItem.iconPath).toEqual(new ThemeIcon(TREE_ICON[TREE_NODE_KIND.REF]));
  });

  it('trocar o editor ativo atualiza a árvore e notifica o VS Code', () => {
    const s = setup();
    let fired = 0;
    provider(s.schema).onDidChangeTreeData(() => fired++);
    const a = openActive(s, 'file:///a.dbml');
    const b = openActive(s, 'file:///b.dbml', otherOutline);
    expect(labels(s.schema)).toEqual(['solo']);
    expect(fired).toBeGreaterThan(0);
    s.store.setActive(a);
    expect(labels(s.schema)).toEqual(['billing', 'users', 'Enums']);
    s.store.setActive(undefined);
    expect(labels(s.schema)).toEqual([]);
    expect(b).not.toBe(a);
  });

  it('um novo outline do editor ativo atualiza a árvore; o de editor inativo não', () => {
    const s = setup();
    const a = openActive(s);
    const b = s.store.register('file:///b.dbml');
    s.store.setOutline(b, otherOutline);
    expect(labels(s.schema)).toEqual(['billing', 'users', 'Enums']);
    s.store.setOutline(a, otherOutline);
    expect(labels(s.schema)).toEqual(['solo']);
  });

  it('o editor ativo sem outline ainda mostra a árvore vazia, mas a context key fica verdadeira', () => {
    const s = setup();
    const id = s.store.register('file:///a.dbml');
    s.store.setActive(id);
    expect(labels(s.schema)).toEqual([]);
    expect(mockState.executed.at(-1)).toEqual({ command: BUILTIN_COMMAND.SET_CONTEXT, args: [CONTEXT_KEY.DIAGRAM_ACTIVE, true] });
  });

  describe('seleção na árvore → diagrama', () => {
    it('clicar em uma tabela envia reveal {kind, name} ao editor ativo', () => {
      const s = setup();
      const id = openActive(s);
      const users = provider(s.schema).getChildren()[1];
      s.schema.select(users);
      expect(s.posts).toEqual([
        { editorId: id, message: { type: DIAGRAM_EVENT.REVEAL, kind: ELEMENT_KIND.TABLE, name: 'users' } },
      ]);
    });

    it('clicar em uma ref envia reveal kind ref', () => {
      const s = setup();
      openActive(s);
      s.relationships.select(provider(s.relationships).getChildren()[0]);
      expect(s.posts[0].message).toEqual({
        type: DIAGRAM_EVENT.REVEAL,
        kind: ELEMENT_KIND.REF,
        name: 'orders.user_id → users.id',
      });
    });

    it('grupos e a pasta Enums não enviam reveal', () => {
      const s = setup();
      openActive(s);
      const [group, , enums] = provider(s.schema).getChildren();
      s.schema.select(group);
      s.schema.select(enums);
      s.schema.select();
      expect(s.posts).toEqual([]);
    });

    it('sem editor ativo não envia nada', () => {
      const s = setup();
      const id = openActive(s);
      const users = provider(s.schema).getChildren()[1];
      s.store.setActive(undefined);
      s.schema.select(users);
      expect(s.posts).toEqual([]);
      expect(id).toBeTruthy();
    });

    it('a seleção que volta do diagrama depois do reveal é marcada como vinda do host (eco)', () => {
      const s = setup();
      const id = openActive(s);
      const changes: Array<boolean | undefined> = [];
      s.store.onDidChange((c) => c.kind === STORE_CHANGE.SELECTION && changes.push(c.fromHost));
      s.schema.select(provider(s.schema).getChildren()[1]);
      s.store.setSelection(id, { kind: ELEMENT_KIND.TABLE, name: 'users' });
      s.store.setSelection(id, { kind: ELEMENT_KIND.TABLE, name: 'orders' });
      expect(changes).toEqual([true, undefined]);
    });

    it('não devolve o eco quando a seleção já é a do diagrama', () => {
      const s = setup();
      const id = openActive(s);
      s.store.setSelection(id, { kind: ELEMENT_KIND.TABLE, name: 'users' });
      s.schema.select(provider(s.schema).getChildren()[1]);
      expect(s.posts).toEqual([]);
    });
  });

  describe('seleção no diagrama → árvore', () => {
    it('selection_changed revela e seleciona o item sem tirar o foco do diagrama', () => {
      const s = setup();
      const id = openActive(s);
      s.store.setSelection(id, { kind: ELEMENT_KIND.TABLE, name: 'orders' });
      expect(s.schema.revealed).toHaveLength(1);
      expect((s.schema.revealed[0].element as TreeNode).label).toBe('orders');
      expect(s.schema.revealed[0].options).toEqual({ select: true, focus: false });
      expect(s.relationships.revealed).toEqual([]);
    });

    it('ref selecionada é revelada na view Relationships', () => {
      const s = setup();
      const id = openActive(s);
      s.store.setSelection(id, { kind: ELEMENT_KIND.REF, name: 'orders.user_id → users.id' });
      expect(s.relationships.revealed).toHaveLength(1);
      expect(s.schema.revealed).toEqual([]);
    });

    it('o nó revelado tem pai (necessário para o reveal) e o pai da tabela agrupada é o grupo', () => {
      const s = setup();
      const id = openActive(s);
      s.store.setSelection(id, { kind: ELEMENT_KIND.TABLE, name: 'orders' });
      const node = s.schema.revealed[0].element as TreeNode;
      expect(provider(s.schema).getParent(node)?.label).toBe('billing');
    });

    it('ignora seleção de editor inativo, seleção nula, elemento inexistente e view oculta', () => {
      const s = setup();
      const a = openActive(s);
      const b = s.store.register('file:///b.dbml');
      s.store.setSelection(b, { kind: ELEMENT_KIND.TABLE, name: 'users' });
      s.store.setSelection(a, null);
      s.store.setSelection(a, { kind: ELEMENT_KIND.TABLE, name: 'ghost' });
      s.schema.visible = false;
      s.store.setSelection(a, { kind: ELEMENT_KIND.TABLE, name: 'users' });
      expect(s.schema.revealed).toEqual([]);
    });
  });

  describe('comandos', () => {
    it('Nova tabela envia run_action NewTable ao editor ativo', async () => {
      const s = setup();
      const id = openActive(s);
      await mockState.commandHandlers.get(TREE_COMMAND.NEW_TABLE)!();
      expect(s.posts).toEqual([{ editorId: id, message: { type: DIAGRAM_EVENT.RUN_ACTION, id: ACTION_ID.NEW_TABLE } }]);
    });

    it('Nova tabela sem editor ativo não faz nada', async () => {
      const s = setup();
      await mockState.commandHandlers.get(TREE_COMMAND.NEW_TABLE)!();
      expect(s.posts).toEqual([]);
    });

    it('Filtrar foca a view Schema e abre o filtro da árvore', async () => {
      setup();
      mockState.executed.length = 0;
      await mockState.commandHandlers.get(TREE_COMMAND.FILTER_SCHEMA)!();
      expect(mockState.executed.map((e) => e.command)).toEqual([
        BUILTIN_COMMAND.focusView(VIEW_ID.SCHEMA),
        BUILTIN_COMMAND.LIST_FIND,
      ]);
    });
  });

  it('dispose remove a assinatura do store', () => {
    const context = fakeContext(new Map(), new Map(), []);
    const store = new DiagramEditorStore();
    const service = new SavedConnectionsService(context.globalState, context.secrets, async () =>
      createSavedConnectionsApi(readFileSync(WASM_PATH))
    );
    registerTreeViews(context, store, { postToEditor: async () => true }, service);
    const before = mockState.treeViews.length;
    context.subscriptions.forEach((d: { dispose(): void }) => d.dispose());
    const id = store.register('file:///z.dbml');
    store.setOutline(id, outline);
    store.setActive(id);
    store.setSelection(id, { kind: ELEMENT_KIND.TABLE, name: 'users' });
    expect(mockState.treeViews.slice(0, before).every((v) => v.revealed.length === 0)).toBe(true);
  });

  describe('Problems', () => {
    const range = (line: number, character: number) => new Range(line, character, line, character + 3);
    const publish = (s: Setup, uri: string, list: Diagnostic[]) => s.diagnostics.set(Uri.parse(uri), list);

    it('mostra os diagnósticos do documento ativo, com ícone por severidade e linha 1-based', () => {
      const s = setup();
      publish(s, 'file:///a.dbml', [
        new Diagnostic(range(4, 2), 'unexpected token', DiagnosticSeverity.Error),
        new Diagnostic(range(0, 0), 'sem pk', DiagnosticSeverity.Warning),
      ]);
      publish(s, 'file:///b.dbml', [new Diagnostic(range(1, 0), 'de outro arquivo', DiagnosticSeverity.Error)]);
      openActive(s, 'file:///a.dbml');
      expect(labels(s.problems)).toEqual(['unexpected token', 'sem pk']);
      const items = provider(s.problems).getChildren().map((n) => provider(s.problems).getTreeItem(n));
      expect(items.map((i) => i.description)).toEqual([TREE_TEXT.problemLine(5), TREE_TEXT.problemLine(1)]);
      expect(items.map((i) => i.iconPath)).toEqual([
        new ThemeIcon(PROBLEM_ICON.error),
        new ThemeIcon(PROBLEM_ICON.warning),
      ]);
    });

    it('clicar abre a linha do problema no editor de texto (não no diagrama)', () => {
      const s = setup();
      publish(s, 'file:///a.dbml', [new Diagnostic(range(4, 2), 'unexpected token')]);
      openActive(s, 'file:///a.dbml');
      const item = provider(s.problems).getTreeItem(provider(s.problems).getChildren()[0]);
      expect(item.command.command).toBe(COMMAND_ID.OPEN_WITH);
      const [uri, editor, options] = item.command.arguments;
      expect(uri.toString()).toBe('file:///a.dbml');
      expect(editor).toBe(DEFAULT_TEXT_EDITOR_ID);
      expect(options.selection).toEqual(range(4, 2));
    });

    it('sem editor ativo a view fica vazia', () => {
      const s = setup();
      publish(s, 'file:///a.dbml', [new Diagnostic(range(0, 0), 'x')]);
      expect(labels(s.problems)).toEqual([]);
    });

    it('atualiza quando os diagnósticos mudam e quando o editor ativo troca', () => {
      const s = setup();
      let fired = 0;
      provider(s.problems).onDidChangeTreeData(() => fired++);
      const a = openActive(s, 'file:///a.dbml');
      expect(labels(s.problems)).toEqual([]);
      publish(s, 'file:///a.dbml', [new Diagnostic(range(0, 0), 'novo erro')]);
      expect(labels(s.problems)).toEqual(['novo erro']);
      expect(fired).toBeGreaterThan(1);
      openActive(s, 'file:///b.dbml');
      expect(labels(s.problems)).toEqual([]);
      s.store.setActive(a);
      expect(labels(s.problems)).toEqual(['novo erro']);
    });
  });

  describe.skipIf(!HAS_WASM)('Connections', () => {
    const POSTGRES = 'postgres://app:s3cret@db.local:5432/shop';
    const MYSQL = 'mysql://root:pw@127.0.0.1:3306/erp';
    const children = (s: Setup, node?: TreeNode) => Promise.resolve(provider(s.connections).getChildren(node));

    const makeSaved = (overrides: Partial<SavedConnection> = {}): SavedConnection => ({
      id: 'c1',
      name: 'Local',
      group: null,
      dialect: 'postgres',
      host: 'localhost',
      port: 5432,
      database: 'shop',
      user: 'app',
      path: '',
      schemas: [],
      tls: 'auto',
      trust_server_certificate: false,
      password_saved: false,
      rev: 0,
      ...overrides,
    });

    it('migra duas chaves legadas na ativação, preserva senhas vinculadas e não expõe senhas no globalState', async () => {
      const s = setup({
        [`${CONNECTION_SECRET_KEY_PREFIX}postgres`]: POSTGRES,
        [`${CONNECTION_SECRET_KEY_PREFIX}mysql`]: MYSQL,
      });
      const nodes = await children(s);
      expect(nodes.map((n) => n.label)).toEqual(['app@db.local/shop', 'root@127.0.0.1/erp']);
      expect(s.secrets.has(`${CONNECTION_SECRET_KEY_PREFIX}postgres`)).toBe(false);
      expect(s.secrets.has(`${CONNECTION_SECRET_KEY_PREFIX}mysql`)).toBe(false);
      expect(s.secrets.has(`${CONNECTION_SECRET_KEY_PREFIX}legacy-postgres`)).toBe(true);
      expect(s.secrets.has(`${CONNECTION_SECRET_KEY_PREFIX}legacy-mysql`)).toBe(true);

      // Senhas nunca vão para globalState nem para os TreeItems
      const serializedState = JSON.stringify([...s.globalState.entries()]);
      expect(serializedState).not.toContain('s3cret');
      expect(serializedState).not.toContain('pw');
      const item = provider(s.connections).getTreeItem(nodes[0]);
      expect(item.iconPath).toEqual(new ThemeIcon(TREE_ICON.CONNECTION_LOCKED));
      expect(item.contextValue).toBe(TREE_CONTEXT_VALUE.CONNECTION);
      expect(JSON.stringify(item)).not.toContain('s3cret');
    });

    it('sem conexões guardadas a árvore é vazia (a welcome oferece conectar)', async () => {
      const s = setup();
      expect(await children(s)).toEqual([]);
    });

    it('atualiza quando o SecretStorage muda ou a janela ganha foco', () => {
      const s = setup();
      let fired = 0;
      provider(s.connections).onDidChangeTreeData(() => fired++);
      s.fireSecretsChange();
      fireWindowFocus(false);
      fireWindowFocus(true);
      expect(fired).toBe(2);
    });

    it('mostra ordem alfabética natural, grupos colapsáveis persistidos, "em uso" e TLS fraco', async () => {
      const s = setup();
      await s.service.addGroup('Prod', 'g-prod');
      await s.service.addGroup('Dev', 'g-dev');
      await s.service.addConnection(makeSaved({ id: 'c-10', name: 'db-10', group: 'g-dev' }));
      await s.service.addConnection(makeSaved({ id: 'c-2', name: 'db-2', group: 'g-dev' }));
      await s.service.addConnection(
        makeSaved({ id: 'c-prod', name: 'Main', group: 'g-prod', host: 'db.prod.internal', tls: 'disable' }),
        'secret-prod'
      );
      await s.service.addConnection(makeSaved({ id: 'c-loose', name: 'Loose', group: null }));

      const editorId = s.store.register('file:///model.dbml');
      s.store.setActive(editorId);
      s.service.origins.set('file:///model.dbml', { connectionId: 'c-prod', rev: 1 });

      const roots = await children(s);
      expect(roots.map((r) => r.label)).toEqual(['Dev', 'Prod', SAVED_CONN_TEXT_EN.groupNone]);

      const devChildren = await children(s, roots[0]);
      expect(devChildren.map((c) => c.label)).toEqual(['db-2', 'db-10']);

      const prodChildren = await children(s, roots[1]);
      expect(prodChildren[0].inUse).toBe(true);
      expect(prodChildren[0].weakTls).toBe(true);
      expect(prodChildren[0].description).toContain(SAVED_CONN_TEXT_EN.itemInUse);
      expect(prodChildren[0].description).toContain(SAVED_CONN_TEXT_EN.itemWeakTls);
      expect(provider(s.connections).getTreeItem(prodChildren[0]).iconPath).toEqual(
        new ThemeIcon(TREE_ICON.CONNECTION_LOCKED)
      );

      // Colapso persistido
      s.connections.collapse(roots[0]);
      await new Promise((r) => setTimeout(r, 0));
      const updatedRoots = await children(s);
      expect(provider(s.connections).getTreeItem(updatedRoots[0]).collapsibleState).toBe(
        TreeItemCollapsibleState.Collapsed
      );
    });

    it('ações da árvore: Renomear, Mover para grupo (Novo grupo…), Duplicar, Copiar mascarada, Apagar + Desfazer com senha', async () => {
      const s = setup();
      await s.service.addConnection(
        makeSaved({ id: 'c1', name: 'Local', host: 'db.local', user: 'app', database: 'shop' }),
        's3cret'
      );
      const [node] = await children(s);

      // Renomear (vazio mantém anterior; não vazio renomeia)
      mockState.inputBoxAnswers.push('   ');
      await mockState.commandHandlers.get(SAVED_CONNECTION_COMMAND.RENAME_CONNECTION)!(node);
      expect((await children(s))[0].label).toBe('Local');

      mockState.inputBoxAnswers.push('Local (docker)');
      await mockState.commandHandlers.get(SAVED_CONNECTION_COMMAND.RENAME_CONNECTION)!(node);
      expect((await children(s))[0].label).toBe('Local (docker)');

      // Copiar string mascarada (nunca inclui a senha real)
      await mockState.commandHandlers.get(SAVED_CONNECTION_COMMAND.COPY_CONNECTION_STRING)!(node);
      expect(mockState.clipboardText).toBe('postgres://app:***@db.local:5432/shop');
      expect(mockState.clipboardText).not.toContain('s3cret');

      // Duplicar (sem senha salva na cópia)
      await mockState.commandHandlers.get(SAVED_CONNECTION_COMMAND.DUPLICATE_CONNECTION)!(node);
      expect((await children(s)).map((n) => n.label)).toEqual(['Local (docker)', 'Local (docker) (2)']);

      // Mover para grupo… criando Novo grupo…
      mockState.quickPickChoose = (items) => items.find((i) => i.id === SAVED_PICK_CHOICE.NEW_GROUP);
      mockState.inputBoxAnswers.push('Staging');
      await mockState.commandHandlers.get(SAVED_CONNECTION_COMMAND.MOVE_TO_GROUP)!(node);
      const rootsAfterMove = await children(s);
      expect(rootsAfterMove.map((r) => r.label)).toEqual(['Staging', SAVED_CONN_TEXT_EN.groupNone]);

      // Apagar sem confirmação modal, limpando SecretStorage e restaurando tudo (inclusive senha) no Desfazer
      const stagingNodes = await children(s, rootsAfterMove[0]);
      mockState.infoAnswers.push(SAVED_CONN_TEXT_EN.toastUndo);
      await mockState.commandHandlers.get(SAVED_CONNECTION_COMMAND.DELETE_CONNECTION)!(stagingNodes[0]);
      expect(mockState.messages.warnings).toEqual([]);
      expect(mockState.messages.infos.some((m) => m.includes('Local (docker)'))).toBe(true);
      expect(s.secrets.has(`${CONNECTION_SECRET_KEY_PREFIX}c1`)).toBe(true);
      const restored = await s.service.getConnection('c1');
      expect(restored?.password_saved).toBe(true);
    });

    it('Apagar grupo move conexões para Sem grupo e Desfazer restaura grupo e vínculos', async () => {
      const s = setup();
      await s.service.addGroup('Dev', 'g1');
      await s.service.addConnection(makeSaved({ id: 'c1', name: 'One', group: 'g1' }));
      await s.service.addConnection(makeSaved({ id: 'c2', name: 'Two', group: 'g1' }));
      const [groupNode] = await children(s);

      mockState.infoAnswers.push(SAVED_CONN_TEXT_EN.toastUndo);
      await mockState.commandHandlers.get(SAVED_CONNECTION_COMMAND.DELETE_GROUP)!(groupNode);
      expect(mockState.messages.infos.some((m) => m.includes('Dev') && m.includes('2'))).toBe(true);

      const roots = await children(s);
      expect(roots.map((r) => r.label)).toEqual(['Dev']);
      expect((await children(s, roots[0])).map((c) => c.label)).toEqual(['One', 'Two']);
    });

    it('drag-and-drop move conexões entre grupos', async () => {
      const s = setup();
      await s.service.addGroup('Alpha', 'g-a');
      await s.service.addGroup('Beta', 'g-b');
      await s.service.addConnection(makeSaved({ id: 'c1', name: 'One', group: 'g-a' }));

      const roots = await children(s);
      const alphaNodes = await children(s, roots[0]);
      const betaGroup = roots[1];

      const dnd = s.connections.options.dragAndDropController as {
        handleDrag(source: TreeNode[], dt: DataTransfer, token: unknown): void;
        handleDrop(target: TreeNode | undefined, dt: DataTransfer, token: unknown): Promise<void>;
      };
      const dt = new DataTransfer();
      dnd.handleDrag([alphaNodes[0]], dt, {});
      await dnd.handleDrop(betaGroup, dt, {});

      const moved = await s.service.getConnection('c1');
      expect(moved?.group).toBe('g-b');
    });
  });
});
