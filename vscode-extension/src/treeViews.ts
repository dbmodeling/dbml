import * as vscode from 'vscode';
import type { ConnectionGroup, SavedConnection } from '../shared/saved-types.js';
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
  HOST_WASM_FILE,
  PROBLEM_ICON,
  PROBLEM_SEVERITY,
  SAVED_CONNECTION_COMMAND,
  SAVED_CONNECTIONS_STORAGE,
  SAVED_PICK_CHOICE,
  savedConnectionsText,
  TREE_COMMAND,
  TREE_CONTEXT_VALUE,
  TREE_ICON,
  TREE_NODE_KIND,
  VIEW_ID,
  WEBVIEW_DIST_DIR,
} from './constants.js';
import { createSavedConnectionsApi } from './dbmlCore.js';
import { STORE_CHANGE, type DiagramEditorStore, type StoreChange } from './diagramStore.js';
import {
  maskedConnectionString,
  newSavedId,
  SavedConnectionsService,
  type SavedConnectionsApi,
} from './savedConnections.js';
import {
  buildProblemsModel,
  buildRelationshipsModel,
  buildSavedConnectionsModel,
  buildSchemaModel,
  emptyOutline,
  formatConnectionHostDb,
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
  item.tooltip = node.tooltip;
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

/**
 * Conexões salvas com grupos, colapso persistido, cadeado, "em uso", aviso de TLS fraco e
 * drag-and-drop entre grupos (tickets 09, 14 e 17).
 */
class ConnectionsTreeProvider
  implements vscode.TreeDataProvider<TreeNode>, vscode.TreeDragAndDropController<TreeNode>
{
  public readonly dropMimeTypes = [SAVED_CONNECTIONS_STORAGE.CONNECTIONS_TREE_MIME_TYPE];
  public readonly dragMimeTypes = [SAVED_CONNECTIONS_STORAGE.CONNECTIONS_TREE_MIME_TYPE];

  private readonly emitter = new vscode.EventEmitter<void>();
  public readonly onDidChangeTreeData = this.emitter.event;

  constructor(
    private readonly service: SavedConnectionsService,
    private readonly store: DiagramEditorStore
  ) {}

  refresh(): void {
    this.emitter.fire();
  }

  getTreeItem(node: TreeNode): vscode.TreeItem {
    if (node.kind === TREE_NODE_KIND.CONNECTION && node.savedConnection) {
      const item = new vscode.TreeItem(node.label, vscode.TreeItemCollapsibleState.None);
      item.id = node.id;
      item.description = node.description;
      item.tooltip = node.tooltip;
      item.contextValue = TREE_CONTEXT_VALUE.CONNECTION;
      item.iconPath = new vscode.ThemeIcon(
        node.savedConnection.password_saved ? TREE_ICON.CONNECTION_LOCKED : TREE_ICON[TREE_NODE_KIND.CONNECTION]
      );
      return item;
    }

    if (node.kind === TREE_NODE_KIND.CONNECTION_GROUP && node.savedGroup) {
      const collapsible = node.savedGroup.collapsed
        ? vscode.TreeItemCollapsibleState.Collapsed
        : vscode.TreeItemCollapsibleState.Expanded;
      const item = new vscode.TreeItem(node.label, collapsible);
      item.id = node.id;
      item.description = node.description;
      item.iconPath = new vscode.ThemeIcon(TREE_ICON[TREE_NODE_KIND.CONNECTION_GROUP]);
      item.contextValue = TREE_CONTEXT_VALUE.CONNECTION_GROUP;
      return item;
    }

    const item = baseTreeItem(node);
    if (node.kind === TREE_NODE_KIND.UNGROUPED) {
      item.contextValue = TREE_CONTEXT_VALUE.UNGROUPED;
    }
    return item;
  }

  async getChildren(node?: TreeNode): Promise<TreeNode[]> {
    if (node) return [...node.children];
    const view = await this.service.getSortedView();
    const activeDoc = this.store.active?.documentId;
    const inUseConnectionId = activeDoc ? this.service.origins.get(activeDoc)?.connectionId : undefined;
    return [
      ...buildSavedConnectionsModel(view, {
        inUseConnectionId,
        text: savedConnectionsText(vscode.env.language),
      }).roots,
    ];
  }

  getParent(node: TreeNode): TreeNode | undefined {
    return node.parent;
  }

  handleDrag(
    source: readonly TreeNode[],
    dataTransfer: vscode.DataTransfer,
    _token: vscode.CancellationToken
  ): void {
    const ids = source.filter((n) => n.savedConnection !== undefined).map((n) => n.savedConnection!.id);
    if (ids.length === 0) return;
    dataTransfer.set(
      SAVED_CONNECTIONS_STORAGE.CONNECTIONS_TREE_MIME_TYPE,
      new vscode.DataTransferItem(JSON.stringify(ids))
    );
  }

  async handleDrop(
    target: TreeNode | undefined,
    dataTransfer: vscode.DataTransfer,
    _token: vscode.CancellationToken
  ): Promise<void> {
    const item = dataTransfer.get(SAVED_CONNECTIONS_STORAGE.CONNECTIONS_TREE_MIME_TYPE);
    const raw = item ? await item.asString() : '';
    if (!raw) return;

    let ids: unknown;
    try {
      ids = JSON.parse(raw);
    } catch {
      return;
    }
    if (!Array.isArray(ids)) return;

    let targetGroupId: string | null;
    if (!target || target.kind === TREE_NODE_KIND.UNGROUPED) {
      targetGroupId = null;
    } else if (target.kind === TREE_NODE_KIND.CONNECTION_GROUP && target.savedGroup) {
      targetGroupId = target.savedGroup.id;
    } else if (target.kind === TREE_NODE_KIND.CONNECTION && target.savedConnection) {
      targetGroupId = target.savedConnection.group ?? null;
    } else {
      return;
    }

    for (const id of ids) {
      if (typeof id === 'string' && id) {
        await this.service.moveToGroup(id, targetGroupId);
      }
    }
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

async function defaultLoadSavedApi(context: vscode.ExtensionContext): Promise<SavedConnectionsApi> {
  const wasm = vscode.Uri.joinPath(context.extensionUri, WEBVIEW_DIST_DIR, HOST_WASM_FILE);
  return createSavedConnectionsApi(await vscode.workspace.fs.readFile(wasm));
}

async function resolveTargetConnection(
  service: SavedConnectionsService,
  arg: unknown
): Promise<SavedConnection | undefined> {
  const fromNode = (arg as TreeNode | undefined)?.savedConnection;
  if (fromNode) {
    return (await service.getConnection(fromNode.id)) ?? fromNode;
  }
  const text = savedConnectionsText(vscode.env.language);
  const view = await service.getSortedView();
  const groupNames = new Map(view.groups.map((g) => [g.group.id, g.group.name]));
  const all = [...view.groups.flatMap((g) => g.connections), ...view.ungrouped];
  if (all.length === 0) {
    void vscode.window.showInformationMessage(text.panelEmpty);
    return undefined;
  }
  const picked = await vscode.window.showQuickPick(
    all.map((conn) => ({
      label: conn.name,
      description: conn.group ? groupNames.get(conn.group) ?? text.groupNone : text.groupNone,
      detail: formatConnectionHostDb(conn),
      connection: conn,
    })),
    { placeHolder: text.pickConnectionPlaceholder, matchOnDescription: true, matchOnDetail: true }
  );
  return picked?.connection;
}

async function resolveTargetGroup(
  service: SavedConnectionsService,
  arg: unknown
): Promise<ConnectionGroup | undefined> {
  const fromNode = (arg as TreeNode | undefined)?.savedGroup;
  if (fromNode) {
    const groups = await service.listGroups();
    return groups.find((g) => g.id === fromNode.id) ?? fromNode;
  }
  const text = savedConnectionsText(vscode.env.language);
  const groups = await service.listGroups();
  if (groups.length === 0) return undefined;
  const picked = await vscode.window.showQuickPick(
    groups.map((group) => ({ label: group.name, group })),
    { placeHolder: text.pickGroupPlaceholder }
  );
  return picked?.group;
}

/**
 * Views do container DB Modeling, na ordem Schema, Relationships, Problems e Connections.
 * - `Schema` e `Relationships` leem o `outline` do editor ativo do `store` e mantêm a seleção
 *   sincronizada com o diagrama (clique na árvore → `reveal`; `selection_changed` → `TreeView.reveal`);
 * - `Problems` lista os diagnósticos do documento ativo; clicar abre a linha no texto;
 * - `Connections` lista conexões salvas em grupos com suporte a migração, TLS fraco e undo.
 */
export function registerTreeViews(
  context: vscode.ExtensionContext,
  store: DiagramEditorStore,
  poster: TreeViewsHost,
  savedService?: SavedConnectionsService
): void {
  const service =
    savedService ??
    new SavedConnectionsService(context.globalState, context.secrets, () => defaultLoadSavedApi(context));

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
  const connections = new ConnectionsTreeProvider(service, store);
  const schemaView = vscode.window.createTreeView(VIEW_ID.SCHEMA, { treeDataProvider: schema, showCollapseAll: true });
  const relationshipsView = vscode.window.createTreeView(VIEW_ID.RELATIONSHIPS, {
    treeDataProvider: relationships,
    showCollapseAll: true,
  });
  const problemsView = vscode.window.createTreeView(VIEW_ID.PROBLEMS, { treeDataProvider: problems });
  const connectionsView = vscode.window.createTreeView(VIEW_ID.CONNECTIONS, {
    treeDataProvider: connections,
    dragAndDropController: connections,
    showCollapseAll: true,
  });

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
        connections.refresh();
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

  const offerUndoToast = async (message: string): Promise<void> => {
    const text = savedConnectionsText(vscode.env.language);
    const chosen = await vscode.window.showInformationMessage(message, text.toastUndo);
    if (chosen !== text.toastUndo) return;
    const undone = await service.undo();
    if (undone?.applied.status === 'conflict') {
      void vscode.window.showWarningMessage(text.undoConflict);
    }
  };

  // Migração idempotente das chaves legadas ao registrar a árvore.
  void service.ensureMigrated().then(() => connections.refresh()).catch(() => undefined);

  context.subscriptions.push(
    schemaView,
    relationshipsView,
    problemsView,
    connectionsView,
    schemaView.onDidChangeSelection((e) => revealInDiagram(e.selection)),
    relationshipsView.onDidChangeSelection((e) => revealInDiagram(e.selection)),
    connectionsView.onDidExpandElement((e) => {
      if (e.element.savedGroup) void service.setGroupCollapsed(e.element.savedGroup.id, false);
    }),
    connectionsView.onDidCollapseElement((e) => {
      if (e.element.savedGroup) void service.setGroupCollapsed(e.element.savedGroup.id, true);
    }),
    store.onDidChange(onStoreChange),
    vscode.languages.onDidChangeDiagnostics(() => problems.refresh()),
    service.onDidChange(() => connections.refresh()),
    context.secrets.onDidChange(() => connections.refresh()),
    vscode.window.onDidChangeWindowState((state) => {
      if (state.focused) connections.refresh();
    }),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.RENAME_CONNECTION, async (arg?: unknown) => {
      const conn = await resolveTargetConnection(service, arg);
      if (!conn) return;
      const text = savedConnectionsText(vscode.env.language);
      const nextName = await vscode.window.showInputBox({
        prompt: text.promptRenameConnection,
        value: conn.name,
        ignoreFocusOut: true,
      });
      if (nextName === undefined || !nextName.trim()) return;
      await service.renameConnection(conn.id, nextName.trim());
    }),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.MOVE_TO_GROUP, async (arg?: unknown) => {
      const conn = await resolveTargetConnection(service, arg);
      if (!conn) return;
      const text = savedConnectionsText(vscode.env.language);
      const groups = await service.listGroups();
      const picks = [
        { id: SAVED_PICK_CHOICE.UNGROUPED, label: text.groupNone, groupId: null as string | null },
        ...groups.map((g) => ({ id: g.id, label: g.name, groupId: g.id as string | null })),
        { id: SAVED_PICK_CHOICE.NEW_GROUP, label: text.groupNew, groupId: null as string | null },
      ];
      const chosen = await vscode.window.showQuickPick(picks, { placeHolder: text.actMoveTo });
      if (!chosen) return;
      if (chosen.id === SAVED_PICK_CHOICE.NEW_GROUP) {
        const groupName = await vscode.window.showInputBox({
          prompt: text.promptNewGroup,
          ignoreFocusOut: true,
        });
        if (!groupName?.trim()) return;
        const newGroupId = newSavedId();
        const created = await service.addGroup(groupName.trim(), newGroupId);
        if (created.applied.status === 'applied') await service.moveToGroup(conn.id, newGroupId);
        return;
      }
      await service.moveToGroup(conn.id, chosen.groupId);
    }),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.DUPLICATE_CONNECTION, async (arg?: unknown) => {
      const conn = await resolveTargetConnection(service, arg);
      if (!conn) return;
      await service.duplicateConnection(conn.id);
    }),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.COPY_CONNECTION_STRING, async (arg?: unknown) => {
      const conn = await resolveTargetConnection(service, arg);
      if (!conn) return;
      await vscode.env.clipboard.writeText(maskedConnectionString(conn));
      const text = savedConnectionsText(vscode.env.language);
      void vscode.window.showInformationMessage(text.copiedMasked);
    }),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.DELETE_CONNECTION, async (arg?: unknown) => {
      const conn = await resolveTargetConnection(service, arg);
      if (!conn) return;
      const res = await service.deleteConnection(conn.id);
      if (res.applied.status !== 'applied') return;
      const text = savedConnectionsText(vscode.env.language);
      await offerUndoToast(text.toastDeleted(conn.name));
    }),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.NEW_GROUP, async () => {
      const text = savedConnectionsText(vscode.env.language);
      const name = await vscode.window.showInputBox({
        prompt: text.promptNewGroup,
        ignoreFocusOut: true,
      });
      if (!name?.trim()) return;
      await service.addGroup(name.trim());
    }),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.RENAME_GROUP, async (arg?: unknown) => {
      const group = await resolveTargetGroup(service, arg);
      if (!group) return;
      const text = savedConnectionsText(vscode.env.language);
      const name = await vscode.window.showInputBox({
        prompt: text.promptRenameGroup,
        value: group.name,
        ignoreFocusOut: true,
      });
      if (name === undefined || !name.trim()) return;
      await service.renameGroup(group.id, name.trim());
    }),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.DELETE_GROUP, async (arg?: unknown) => {
      const group = await resolveTargetGroup(service, arg);
      if (!group) return;
      const res = await service.deleteGroup(group.id);
      if (res.applied.status !== 'applied') return;
      const text = savedConnectionsText(vscode.env.language);
      await offerUndoToast(text.toastGroupDeleted(group.name, res.movedCount));
    }),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.UNDO_CONNECTIONS, async () => {
      const text = savedConnectionsText(vscode.env.language);
      const undone = await service.undo();
      if (!undone) {
        void vscode.window.showInformationMessage(text.undoNothing);
        return;
      }
      if (undone.applied.status === 'conflict') {
        void vscode.window.showWarningMessage(text.undoConflict);
      }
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
