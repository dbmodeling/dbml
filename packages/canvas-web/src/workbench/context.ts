/**
 * Contrato entre as partes do workbench. Só tipos: as partes importam este arquivo
 * com `import type`, então não há ciclos de import em tempo de execução.
 */

import type { ActionController } from './action-controller';
import type { BarsController } from './bars-controller';
import type { CanvasController } from './canvas-controller';
import type { ChromeView } from './chrome-view';
import type { CollabController } from './collab-controller';
import type { ConnectionsController } from './connections-controller';
import type { ConnectDbDialog } from './connect-dialog';
import type { DiffController } from './diff-controller';
import type { DraftController } from './draft-controller';
import type { DocumentController, HistoryStack } from './document-controller';
import type { EditorView } from './editor-view';
import type { GroupCollapseController } from './group-collapse-controller';
import type { GuideController } from './guide-controller';
import type { ImportSqlDialog } from './import-dialog';
import type { InputController } from './input-controller';
import type { InspectorView } from './inspector-view';
import type { NarrowMode } from './narrow-mode';
import type { OverlayController } from './overlay-controller';
import type { PrefsStore, SessionStore } from './prefs-store';
import type { RenderLoop } from './render-loop';
import type { SidebarView } from './sidebar-view';
import type { TableEditController } from './table-edit-controller';
import type { ContextMenuController } from './context-menu';
import type { WorkbenchState } from './state';
import type { WorldView } from './world-view';

export interface WorkbenchContext {
  readonly state: WorkbenchState;
  readonly prefsStore: PrefsStore;
  readonly sessions: SessionStore;
  readonly doc: DocumentController;
  readonly history: HistoryStack;
  readonly bars: BarsController;
  readonly canvas: CanvasController;
  readonly groups: GroupCollapseController;
  readonly render: RenderLoop;
  readonly world: WorldView;
  readonly chrome: ChromeView;
  readonly sidebar: SidebarView;
  readonly editor: EditorView;
  readonly inspector: InspectorView;
  readonly overlays: OverlayController;
  readonly connectDb: ConnectDbDialog;
  readonly importSql: ImportSqlDialog;
  readonly guide: GuideController;
  readonly diffs: DiffController;
  readonly drafts: DraftController;
  readonly collab: CollabController;
  readonly connections: ConnectionsController;
  readonly actions: ActionController;
  readonly input: InputController;
  readonly edit: TableEditController;
  readonly contextMenu: ContextMenuController;
  readonly narrow: NarrowMode;
}
