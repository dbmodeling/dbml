/**
 * Workbench completo do DB Modeling na Web: reproduz o shell (`crates/app/src/shell/mod.rs` + `panels.rs`)
 * e o canvas (`crates/app/src/canvas.rs`) do app desktop. Toda a geometria (layout, rotas,
 * grupos) vem do núcleo Rust/Wasm (`compute_scene`); aqui só há DOM, eventos e estado de UI.
 *
 * `Workbench` é só a fachada: monta o DOM, conecta o transporte e delega para as partes
 * (`WorkbenchParts`), que compartilham o `WorkbenchState` pelo `WorkbenchContext`.
 */

import { ACP_PANEL_ID, TOUR_ATTR, TOUR_TARGET } from '../constants';
import type { ActionId } from '../actions';
import { AgentPanelController } from '../agent-panel';
import { setLanguage, t } from '../i18n';
import type { HostTransport, WasmApi } from '../types';
import { WORKBENCH_CSS } from '../workbench-css';
import { ActionController } from './action-controller';
import { BarsController } from './bars-controller';
import { ContextMenuController } from './context-menu';
import { TableEditController } from './table-edit-controller';
import { CanvasController } from './canvas-controller';
import { ChromeView } from './chrome-view';
import { CollabController } from './collab-controller';
import { ConnectionsController } from './connections-controller';
import { ConnectDbDialog } from './connect-dialog';
import type { WorkbenchContext } from './context';
import { DiffController } from './diff-controller';
import { DraftController } from './draft-controller';
import { DocumentController, HistoryStack } from './document-controller';
import { EditorView } from './editor-view';
import { GroupCollapseController } from './group-collapse-controller';
import { GuideController } from './guide-controller';
import { ImportSqlDialog } from './import-dialog';
import { InputController } from './input-controller';
import { InspectorView } from './inspector-view';
import { NarrowMode } from './narrow-mode';
import { OverlayController } from './overlay-controller';
import { PrefsStore, SessionStore } from './prefs-store';
import { RenderLoop } from './render-loop';
import { ICON } from './shared';
import { SidebarView } from './sidebar-view';
import { WorkbenchState, type Drag, type Pt, type Snapshot } from './state';
import { WorldView } from './world-view';

export { Dirty, diagnosticLabels, isFatalWasmError } from './shared';

/** Instancia todas as partes sobre um mesmo estado (os construtores só guardam o contexto). */
export class WorkbenchParts implements WorkbenchContext {
  readonly prefsStore: PrefsStore = new PrefsStore(this);
  readonly sessions: SessionStore = new SessionStore(this);
  readonly doc: DocumentController = new DocumentController(this);
  readonly history: HistoryStack = new HistoryStack(this);
  readonly bars: BarsController = new BarsController(this);
  readonly canvas: CanvasController = new CanvasController(this);
  readonly groups: GroupCollapseController = new GroupCollapseController(this);
  readonly render: RenderLoop = new RenderLoop(this);
  readonly world: WorldView = new WorldView(this);
  readonly chrome: ChromeView = new ChromeView(this);
  readonly sidebar: SidebarView = new SidebarView(this);
  readonly editor: EditorView = new EditorView(this);
  readonly inspector: InspectorView = new InspectorView(this);
  readonly overlays: OverlayController = new OverlayController(this);
  readonly connectDb: ConnectDbDialog = new ConnectDbDialog(this);
  readonly importSql: ImportSqlDialog = new ImportSqlDialog(this);
  readonly guide: GuideController = new GuideController(this);
  readonly diffs: DiffController = new DiffController(this);
  readonly drafts: DraftController = new DraftController(this);
  readonly collab: CollabController = new CollabController(this);
  readonly connections: ConnectionsController = new ConnectionsController(this);
  readonly actions: ActionController = new ActionController(this);
  readonly input: InputController = new InputController(this);
  readonly edit: TableEditController = new TableEditController(this);
  readonly contextMenu: ContextMenuController = new ContextMenuController(this);
  readonly narrow: NarrowMode = new NarrowMode(this);

  constructor(readonly state: WorkbenchState) {}
}

export class Workbench {
  private readonly ctx: WorkbenchParts;

  constructor(root: HTMLElement, transport: HostTransport, wasm?: WasmApi, options?: { autoGuide?: boolean }) {
    const isJsdom = typeof navigator !== 'undefined' && /jsdom/i.test(navigator.userAgent);
    const resolvedWasm = wasm || (window as unknown as { DbModelingParser?: WasmApi }).DbModelingParser;
    this.ctx = new WorkbenchParts(new WorkbenchState(root, transport, resolvedWasm, options?.autoGuide ?? !isJsdom));
    setLanguage(this.s.prefs.lang);
    this.s.guideState = this.ctx.guide.loadLocalGuideState();
    this.s.acpPanel = new AgentPanelController({
      sendCommand: (cmd) => this.s.transport.sendAcpCommand?.(cmd),
      getSchemaContext: () => ({
        // caminho absoluto (o `documentId` da CLI): o título é só o nome e o agente criaria `./schema.dbml`
        dbmlPath: this.s.virtualSample ? undefined : this.s.documentId,
        selectedTable: this.s.selection[0] || undefined,
        diagnostics: this.s.diags.map((d) => ({
          severity: d.severity,
          message: d.message,
          line: d.line,
        })),
      }),
      onClose: () => this.ctx.chrome.renderRails(),
    });
    this.build();
    this.ctx.narrow.bind();
    this.ctx.input.bind();
    if (this.s.els[ACP_PANEL_ID]) {
      this.s.acpPanel.mount(this.s.els[ACP_PANEL_ID]);
    }
    this.subscribe(transport);
    this.ctx.collab.tryAutoJoinFromLocationHash();
  }

  private get s(): WorkbenchState {
    return this.ctx.state;
  }

  /** Assina os eventos do host; nada é tratado depois do `destroy()`. */
  private subscribe(transport: HostTransport): void {
    transport.onAcpEvent?.((ev) => {
      if (!this.s.destroyed) this.s.acpPanel.handleEvent(ev);
    });
    transport.onDocumentUpdated((src, layout, meta) => {
      if (this.s.destroyed) return;
      this.ctx.doc.setDocument(src, layout, meta);
      // `dbml run --share`: com o documento carregado, a aba do dono entra na sala já aberta (uma vez).
      void this.ctx.collab.adoptSharedRoom();
    });
    // edição fora do app (outro editor, git checkout): a CLI avisa via `external_change`
    transport.onFileChangedExternally?.((src, documentId) => {
      if (this.s.destroyed) return;
      if (documentId && documentId !== this.s.documentId) return;
      // Em sala ao vivo o CRDT é a fonte: a edição externa já chega pela sala (via actor do Host) e
      // aplicar o texto do disco aqui sobrescreveria edições locais ainda não publicadas.
      if (this.ctx.collab.isActive()) return;
      // a escrita do agente (ou de outro editor) entra no desfazer: a foto é a de antes da troca
      const before = this.ctx.history.captureSnapshot();
      this.ctx.doc.setDocument(src, undefined, { saved: true, documentId });
      if (this.s.source !== before.source) this.ctx.history.pushHistory(before);
    });
    transport.onConnectionChange?.((state) => {
      if (this.s.destroyed) return;
      this.s.connection = state;
      this.ctx.chrome.renderStatus();
    });
    transport.onWorkspaceFilesUpdated?.((files, title) => {
      if (this.s.destroyed) return;
      this.s.files = files;
      if (title) this.s.title = title;
      this.ctx.render.renderChrome();
    });
    transport.onConnectionsChanged?.(() => {
      if (this.s.destroyed) return;
      void this.ctx.connections.reload('ws');
    });
  }

  // ───────────────────────── construção do DOM ─────────────────────────

  private build(): void {
    const style = document.createElement('style');
    style.textContent = WORKBENCH_CSS;
    document.head.appendChild(style);
    this.s.styleEl = style;
    this.s.root.innerHTML = '';
    this.s.wb = document.createElement('div');
    this.s.wb.className = 'wb';
    this.s.wb.innerHTML = `
      <div class="titlebar ui" id="titlebar" role="toolbar" aria-label="${t('Barra de título')}"></div>
      <div class="main">
        <div class="rail left ui" id="rail-left" ${TOUR_ATTR}="${TOUR_TARGET.RAIL}" role="toolbar" aria-orientation="vertical" aria-label="${t('Painéis')}"></div>
        <div class="sidebar ui" id="sidebar" ${TOUR_ATTR}="${TOUR_TARGET.SIDEBAR}" role="region" aria-label="${t('Painel lateral')}"></div>
        <div class="editor ui" id="editor" role="region" aria-label="${t('Editor DBML')}">
          <div class="eh" id="ed-head"></div>
          <div class="ebody"><div class="ebd" id="ebd"><div class="ebd-in" id="ebd-in"></div></div><textarea class="code" id="code" aria-label="DBML" spellcheck="false" wrap="off"></textarea></div>
        </div>
        <button type="button" class="panel-resize" data-resize="left"></button>
        <div class="surface" id="surface" ${TOUR_ATTR}="${TOUR_TARGET.CANVAS}" tabindex="0" role="region" aria-label="${t('Diagrama')}">
          <div class="world" id="world"></div>
          <div class="marquee" id="marquee"></div>
          <div class="empty" id="empty">
            <div class="in">
              <div class="etext">
                <h3><span data-i18n="Nenhuma tabela ainda">${t('Nenhuma tabela ainda')}</span></h3>
                <p><span data-i18n="Escreva seu esquema DBML no editor ou crie uma nova tabela.">${t('Escreva seu esquema DBML no editor ou crie uma nova tabela.')}</span></p>
              </div>
              <div class="acts">
                <button class="eact" data-act="ToggleEditor"><span style="color:var(--accent);display:flex">${ICON('Braces', 16)}</span><span data-i18n="Abrir editor DBML">${t('Abrir editor DBML')}</span><span class="k">Ctrl E</span></button>
                <button class="eact" data-act="NewTable"><span style="color:var(--accent);display:flex">${ICON('SquarePlus', 16)}</span><span data-i18n="Nova tabela">${t('Nova tabela')}</span><span class="k">T</span></button>
                <button class="eact" data-act="ImportSqlDdl"><span style="color:var(--accent);display:flex">${ICON('FileInput', 16)}</span><span data-i18n="Importar SQL DDL">${t('Importar SQL DDL')}</span></button>
                <button class="eact" data-act="ConnectDatabase"><span style="color:var(--accent);display:flex">${ICON('Database', 16)}</span><span data-i18n="Conectar ao banco">${t('Conectar ao banco')}</span></button>
                <button class="eact" data-act="OpenSample"><span style="color:var(--accent);display:flex">${ICON('FileCode', 16)}</span><span data-i18n="Ver exemplo">${t('Ver exemplo')}</span></button>
              </div>
            </div>
          </div>
          <div class="island tools ui" id="tools" ${TOUR_ATTR}="${TOUR_TARGET.TOOLS_ISLAND}" role="toolbar" aria-label="${t('Ferramentas')}"></div>
          <div class="island zoomi ui" id="zoomi" ${TOUR_ATTR}="${TOUR_TARGET.ZOOM}"></div>
          <div class="minimap ui" id="minimap" ${TOUR_ATTR}="${TOUR_TARGET.MINIMAP}" role="region" aria-label="${t('Minimapa')}"></div>
          <div class="legend ui" id="legend"></div>
        </div>
        <button type="button" class="panel-resize" data-resize="right"></button>
        <div class="inspector ui" id="inspector" ${TOUR_ATTR}="${TOUR_TARGET.INSPECTOR}" role="region" aria-label="${t('Inspetor')}"></div>
        <div class="ui" id="${ACP_PANEL_ID}" role="region" aria-label="ACP Agent" style="display:none"></div>
      </div>
      <div class="status ui" id="status"></div>
      <div class="toast" id="toast" role="status" aria-live="polite"></div>
      <div class="sr-only" id="live" role="status" aria-live="polite" aria-atomic="true"></div>`;
    this.s.root.appendChild(this.s.wb);
    for (const id of [
      'titlebar', 'rail-left', 'sidebar', 'editor', 'surface', 'world', 'marquee', 'empty', 'tools', 'zoomi',
      'minimap', 'legend', 'inspector', ACP_PANEL_ID, 'status', 'toast', 'live', 'code', 'ed-head', 'ebd', 'ebd-in',
    ]) {
      this.s.els[id] = this.s.wb.querySelector('#' + id) as HTMLElement;
    }
    this.ctx.chrome.applyTheme();
    this.ctx.bars.applyLayout();
  }

  // ───────────────────────── API pública ─────────────────────────

  public invalidate(mask: number): void {
    this.ctx.render.invalidate(mask);
  }

  public openTour(): void {
    this.ctx.guide.openTour();
  }

  public openWhatsNew(): void {
    this.ctx.guide.openWhatsNew();
  }

  // rastreia posição do mouse para soltar relações sobre colunas
  public attachMouseTracking(): void {
    this.ctx.canvas.attachMouseTracking();
  }

  /**
   * Desmonta o workbench: remove os listeners globais, cancela timers e
   * animações, solta o ResizeObserver, tira o `<style>` e esvazia o `root`.
   * O transporte não é fechado aqui (quem o criou chama `transport.close()`).
   */
  public destroy(): void {
    if (this.s.destroyed) return;
    this.s.destroyed = true;
    this.s.tour?.destroy();
    this.s.tour = null;
    this.s.abort.abort();
    this.ctx.collab.destroy();
    this.ctx.drafts.destroy();
    this.s.resizeObserver?.disconnect();
    this.s.resizeObserver = null;
    this.ctx.render.stopTween();
    if (this.s.raf !== null) cancelAnimationFrame(this.s.raf);
    this.s.raf = null;
    for (const timer of [this.s.autosaveTimer, this.s.saveTimer, this.s.sessionTimer, this.s.toastTimer]) {
      if (timer) window.clearTimeout(timer);
    }
    this.s.autosaveTimer = undefined;
    this.s.saveTimer = this.s.sessionTimer = null;
    this.s.toastTimer = 0;
    this.s.styleEl?.remove();
    this.s.styleEl = null;
    this.s.session?.free();
    this.s.session = null;
    this.s.root.innerHTML = '';
  }

  // ─────────── acesso interno (diagnóstico e testes de integração) ───────────

  /** @internal */
  get source(): string { return this.s.source; }
  /** @internal */
  get undoStack(): Snapshot[] { return this.s.undoStack; }
  /** @internal */
  get selection(): string[] { return this.s.selection; }
  /** @internal */
  get edges(): WorkbenchState['edges'] { return this.s.edges; }
  /** @internal */
  get pan(): Pt { return this.s.pan; }
  set pan(p: Pt) { this.s.pan = p; }
  /** @internal */
  get drag(): Drag | null { return this.s.drag; }
  set drag(d: Drag | null) { this.s.drag = d; }
  /** @internal */
  captureSnapshot(): Snapshot { return this.ctx.history.captureSnapshot(); }
  /** @internal */
  undo(): void { this.ctx.history.undo(); }
  /** @internal */
  redo(): void { this.ctx.history.redo(); }
  /** @internal */
  runAction(id: ActionId): void { this.ctx.actions.runAction(id); }
  /** @internal */
  paletteItems(): ReturnType<OverlayController['paletteItems']> { return this.ctx.overlays.paletteItems(); }
  /** @internal */
  fit(): void { this.ctx.canvas.fit(); }
  /** @internal */
  diffGhostRects(): ReturnType<DiffController['diffGhostRects']> { return this.ctx.diffs.diffGhostRects(); }
  /** @internal */
  onMove(e: MouseEvent): void { this.ctx.canvas.onMove(e); }
  /** @internal */
  onUp(): void { this.ctx.canvas.onUp(); }
  /** @internal */
  scheduleRender(): void { this.ctx.render.scheduleRender(); }
}

/** Monta o Workbench em `root` e inicia o rastreamento de mouse. */
export function mountWorkbench(root: HTMLElement, transport: HostTransport, wasm?: WasmApi): Workbench {
  const wb = new Workbench(root, transport, wasm);
  wb.attachMouseTracking();
  return wb;
}
