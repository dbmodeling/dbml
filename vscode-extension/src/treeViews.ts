import * as vscode from 'vscode';
import {
  DIAGRAM_EVENT,
  ELEMENT_KIND,
  type DiagramOutline,
  type DiagramSelection,
  type HostToDiagram,
} from '../shared/protocol.js';
import {
  ACTION_ID,
  BUILTIN_COMMAND,
  CONTEXT_KEY,
  TREE_COMMAND,
  TREE_ICON,
  VIEW_ID,
} from './constants.js';
import { STORE_CHANGE, type DiagramEditorStore, type StoreChange } from './diagramStore.js';
import { buildRelationshipsModel, buildSchemaModel, emptyOutline, type TreeModel, type TreeNode } from './treeModel.js';

/** O que as views precisam do editor customizado: enviar mensagens ao diagrama de um editor. */
export interface DiagramPoster {
  postToEditor(editorId: string, message: HostToDiagram): Thenable<boolean>;
}

/** Árvore de leitura do `outline` do editor ativo (Schema e Relationships). */
class OutlineTreeProvider implements vscode.TreeDataProvider<TreeNode> {
  private readonly emitter = new vscode.EventEmitter<void>();
  public readonly onDidChangeTreeData = this.emitter.event;
  private current: TreeModel;

  constructor(
    private readonly store: DiagramEditorStore,
    private readonly build: (outline: DiagramOutline) => TreeModel
  ) {
    this.current = this.rebuild();
  }

  get model(): TreeModel {
    return this.current;
  }

  refresh(): void {
    this.current = this.rebuild();
    this.emitter.fire();
  }

  private rebuild(): TreeModel {
    return this.build(this.store.active?.outline ?? emptyOutline());
  }

  getTreeItem(node: TreeNode): vscode.TreeItem {
    const state = node.children.length > 0 ? vscode.TreeItemCollapsibleState.Expanded : vscode.TreeItemCollapsibleState.None;
    const item = new vscode.TreeItem(node.label, state);
    item.id = node.id;
    item.description = node.description;
    item.iconPath = new vscode.ThemeIcon(TREE_ICON[node.kind]);
    return item;
  }

  getChildren(node?: TreeNode): TreeNode[] {
    return [...(node ? node.children : this.current.roots)];
  }

  getParent(node: TreeNode): TreeNode | undefined {
    return node.parent;
  }
}

const sameElement = (a: DiagramSelection | null | undefined, b: DiagramSelection | undefined): boolean =>
  a != null && b !== undefined && a.kind === b.kind && a.name === b.name;

/**
 * Views `Schema` e `Relationships` do container DB Modeling: leem o `outline` do editor ativo do
 * `store` e mantêm a seleção sincronizada com o diagrama (clique na árvore → `reveal`;
 * `selection_changed` → `TreeView.reveal`). A view `Files` é registrada em `activation.ts`.
 */
export function registerTreeViews(
  context: vscode.ExtensionContext,
  store: DiagramEditorStore,
  poster: DiagramPoster
): void {
  const schema = new OutlineTreeProvider(store, buildSchemaModel);
  const relationships = new OutlineTreeProvider(store, buildRelationshipsModel);
  const schemaView = vscode.window.createTreeView(VIEW_ID.SCHEMA, { treeDataProvider: schema, showCollapseAll: true });
  const relationshipsView = vscode.window.createTreeView(VIEW_ID.RELATIONSHIPS, {
    treeDataProvider: relationships,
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
    schemaView.onDidChangeSelection((e) => revealInDiagram(e.selection)),
    relationshipsView.onDidChangeSelection((e) => revealInDiagram(e.selection)),
    store.onDidChange(onStoreChange),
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
