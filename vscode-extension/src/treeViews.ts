import * as vscode from 'vscode';
import {
  DIAGRAM_EVENT,
  ELEMENT_KIND,
  type DiagnosticMessage,
  type DiagramOutline,
  type DiagramSelection,
  type HostToDiagram,
} from '../shared/protocol.js';
import {
  ACTION_ID,
  BUILTIN_COMMAND,
  COMMAND_ID,
  CONTEXT_KEY,
  DEFAULT_TEXT_EDITOR_ID,
  PROBLEM_ICON,
  PROBLEM_SEVERITY,
  SQL_DIALECT_LABEL,
  TREE_COMMAND,
  TREE_CONTEXT_VALUE,
  TREE_ICON,
  TREE_TEXT,
  VIEW_ID,
} from './constants.js';
import { STORE_CHANGE, type DiagramEditorStore, type StoreChange } from './diagramStore.js';
import { connectionSecretKey, listSavedConnections } from './savedConnections.js';
import {
  buildConnectionsModel,
  buildProblemsModel,
  buildRelationshipsModel,
  buildSchemaModel,
  emptyOutline,
  type TreeModel,
  type TreeNode,
} from './treeModel.js';

/** O que as views precisam do editor customizado: enviar mensagens ao diagrama de um editor. */
export interface DiagramPoster {
  postToEditor(editorId: string, message: HostToDiagram): Thenable<boolean>;
}

/** Além de falar com o diagrama, o editor customizado expõe a coleção de diagnósticos (view Problems). */
export interface TreeViewsHost extends DiagramPoster {
  readonly diagnostics?: Pick<vscode.DiagnosticCollection, 'get'>;
}

/** Item de árvore comum: rótulo, descrição, ícone do tipo e expansão pelos filhos. */
function baseTreeItem(node: TreeNode): vscode.TreeItem {
  const state = node.children.length > 0 ? vscode.TreeItemCollapsibleState.Expanded : vscode.TreeItemCollapsibleState.None;
  const item = new vscode.TreeItem(node.label, state);
  item.id = node.id;
  item.description = node.description;
  item.iconPath = new vscode.ThemeIcon(TREE_ICON[node.kind]);
  return item;
}

/** Árvore síncrona montada a partir do estado do editor ativo (Schema, Relationships e Problems). */
class ModelTreeProvider implements vscode.TreeDataProvider<TreeNode> {
  private readonly emitter = new vscode.EventEmitter<void>();
  public readonly onDidChangeTreeData = this.emitter.event;
  private current: TreeModel;

  constructor(
    private readonly build: () => TreeModel,
    private readonly decorate?: (item: vscode.TreeItem, node: TreeNode) => void
  ) {
    this.current = this.build();
  }

  get model(): TreeModel {
    return this.current;
  }

  refresh(): void {
    this.current = this.build();
    this.emitter.fire();
  }

  getTreeItem(node: TreeNode): vscode.TreeItem {
    const item = baseTreeItem(node);
    this.decorate?.(item, node);
    return item;
  }

  getChildren(node?: TreeNode): TreeNode[] {
    return [...(node ? node.children : this.current.roots)];
  }

  getParent(node: TreeNode): TreeNode | undefined {
    return node.parent;
  }
}

/** Conexões guardadas: lidas do `SecretStorage` a cada atualização (a lista nunca é mantida em memória). */
class ConnectionsTreeProvider implements vscode.TreeDataProvider<TreeNode> {
  private readonly emitter = new vscode.EventEmitter<void>();
  public readonly onDidChangeTreeData = this.emitter.event;

  constructor(private readonly secrets: vscode.SecretStorage) {}

  refresh(): void {
    this.emitter.fire();
  }

  getTreeItem(node: TreeNode): vscode.TreeItem {
    const item = baseTreeItem(node);
    item.contextValue = TREE_CONTEXT_VALUE.CONNECTION;
    return item;
  }

  async getChildren(node?: TreeNode): Promise<TreeNode[]> {
    if (node) return [...node.children];
    return [...buildConnectionsModel(await listSavedConnections(this.secrets)).roots];
  }
}

function problemSeverity(severity: vscode.DiagnosticSeverity | undefined): string {
  switch (severity) {
    case vscode.DiagnosticSeverity.Error:
      return PROBLEM_SEVERITY.ERROR;
    case vscode.DiagnosticSeverity.Warning:
      return PROBLEM_SEVERITY.WARNING;
    default:
      return PROBLEM_SEVERITY.INFO;
  }
}

/** Diagnósticos do documento do editor ativo, no formato que o diagrama usa. */
function activeProblems(store: DiagramEditorStore, host: TreeViewsHost): DiagnosticMessage[] {
  const active = store.active;
  if (!active) return [];
  const list = host.diagnostics?.get(vscode.Uri.parse(active.documentId)) ?? [];
  return list.map((d) => ({
    severity: problemSeverity(d.severity),
    message: d.message,
    range: {
      start: { line: d.range.start.line, character: d.range.start.character },
      end: { line: d.range.end.line, character: d.range.end.character },
    },
  }));
}

const sameElement = (a: DiagramSelection | null | undefined, b: DiagramSelection | undefined): boolean =>
  a != null && b !== undefined && a.kind === b.kind && a.name === b.name;

/**
 * Views do container DB Modeling, na ordem Schema, Relationships, Problems e Connections.
 * - `Schema` e `Relationships` leem o `outline` do editor ativo do `store` e mantêm a seleção
 *   sincronizada com o diagrama (clique na árvore → `reveal`; `selection_changed` → `TreeView.reveal`);
 * - `Problems` lista os diagnósticos do documento ativo; clicar abre a linha no texto;
 * - `Connections` lista as conexões guardadas pelo fluxo "Conectar ao banco" (`SecretStorage`).
 */
export function registerTreeViews(
  context: vscode.ExtensionContext,
  store: DiagramEditorStore,
  poster: TreeViewsHost
): void {
  const activeOutline = (): DiagramOutline => store.active?.outline ?? emptyOutline();
  const schema = new ModelTreeProvider(() => buildSchemaModel(activeOutline()));
  const relationships = new ModelTreeProvider(() => buildRelationshipsModel(activeOutline()));
  const problems = new ModelTreeProvider(
    () => buildProblemsModel(activeProblems(store, poster)),
    (item, node) => {
      if (!node.problem) return;
      item.iconPath = new vscode.ThemeIcon(PROBLEM_ICON[node.problem.severity]);
      const active = store.active;
      if (!active) return;
      const { start, end } = node.problem.range;
      item.command = {
        command: COMMAND_ID.OPEN_WITH,
        title: node.label,
        arguments: [
          vscode.Uri.parse(active.documentId),
          DEFAULT_TEXT_EDITOR_ID,
          { selection: new vscode.Range(start.line, start.character, end.line, end.character) },
        ],
      };
    }
  );
  const connections = new ConnectionsTreeProvider(context.secrets);
  const schemaView = vscode.window.createTreeView(VIEW_ID.SCHEMA, { treeDataProvider: schema, showCollapseAll: true });
  const relationshipsView = vscode.window.createTreeView(VIEW_ID.RELATIONSHIPS, {
    treeDataProvider: relationships,
    showCollapseAll: true,
  });
  const problemsView = vscode.window.createTreeView(VIEW_ID.PROBLEMS, { treeDataProvider: problems });
  const connectionsView = vscode.window.createTreeView(VIEW_ID.CONNECTIONS, { treeDataProvider: connections });

  const setDiagramActive = (): void =>
    void vscode.commands.executeCommand(BUILTIN_COMMAND.SET_CONTEXT, CONTEXT_KEY.DIAGRAM_ACTIVE, store.active !== undefined);
  setDiagramActive();

  /** Árvore → diagrama. Seleção igual à do diagrama é eco do `reveal` anterior e não volta. */
  const revealInDiagram = (nodes: readonly TreeNode[]): void => {
    const active = store.active;
    const element = nodes[0]?.element;
    if (!active || !element || sameElement(active.selection, element)) return;
    // O diagrama devolve `selection_changed` para o `reveal`; o store marca esse retorno como eco do host.
    store.expectSelectionEcho(active.editorId, element);
    void poster.postToEditor(active.editorId, { type: DIAGRAM_EVENT.REVEAL, kind: element.kind, name: element.name });
  };

  /** Diagrama → árvore. */
  const revealInTree = (selection: DiagramSelection | null): void => {
    if (!selection) return;
    const isRef = selection.kind === ELEMENT_KIND.REF;
    const view = isRef ? relationshipsView : schemaView;
    const node = (isRef ? relationships : schema).model.find(selection);
    if (!node || !view.visible) return;
    void Promise.resolve(view.reveal(node, { select: true, focus: false })).catch(() => undefined);
  };

  const onStoreChange = (change: StoreChange): void => {
    const isActive = change.editorId === undefined || change.editorId === store.active?.editorId;
    switch (change.kind) {
      case STORE_CHANGE.ACTIVE:
        setDiagramActive();
        schema.refresh();
        relationships.refresh();
        problems.refresh();
        return;
      case STORE_CHANGE.OUTLINE:
        if (!isActive) return;
        schema.refresh();
        relationships.refresh();
        return;
      case STORE_CHANGE.SELECTION:
        if (isActive) revealInTree(change.state?.selection ?? null);
        return;
      default:
        return;
    }
  };

  context.subscriptions.push(
    schemaView,
    relationshipsView,
    problemsView,
    connectionsView,
    schemaView.onDidChangeSelection((e) => revealInDiagram(e.selection)),
    relationshipsView.onDidChangeSelection((e) => revealInDiagram(e.selection)),
    store.onDidChange(onStoreChange),
    vscode.languages.onDidChangeDiagnostics(() => problems.refresh()),
    context.secrets.onDidChange(() => connections.refresh()),
    vscode.commands.registerCommand(TREE_COMMAND.FORGET_CONNECTION, async (node?: TreeNode) => {
      const dialect = node?.connection?.dialect;
      if (!dialect) return;
      const answer = await vscode.window.showWarningMessage(
        TREE_TEXT.FORGET_CONFIRM(SQL_DIALECT_LABEL[dialect]),
        TREE_TEXT.FORGET_ACTION
      );
      if (answer !== TREE_TEXT.FORGET_ACTION) return;
      await context.secrets.delete(connectionSecretKey(dialect));
      connections.refresh();
    }),
    vscode.commands.registerCommand(TREE_COMMAND.NEW_TABLE, async () => {
      const active = store.active;
      if (!active) return;
      await poster.postToEditor(active.editorId, { type: DIAGRAM_EVENT.RUN_ACTION, id: ACTION_ID.NEW_TABLE });
    }),
    vscode.commands.registerCommand(TREE_COMMAND.FILTER_SCHEMA, async () => {
      await vscode.commands.executeCommand(BUILTIN_COMMAND.focusView(VIEW_ID.SCHEMA));
      await vscode.commands.executeCommand(BUILTIN_COMMAND.LIST_FIND);
    })
  );
}
