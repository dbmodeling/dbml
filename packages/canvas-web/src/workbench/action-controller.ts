/**
 * Despacho das ações do catálogo (`ActionId`) e exportações.
 */

import { CONNECTIONS_PANE_ID } from '../constants';
import { edgeKey } from '../types';
import { ARRANGE_ACTIONS, ActionId, railButtonOfAction } from '../actions';
import { RAIL_SIDE, TOOLS_DOCK } from '../constants';
import { isPublicDemo } from '../demo-mode';
import { diagnosticMessage, setLanguage, t, t as translate } from '../i18n';
import { exportToMermaid, exportToSvg, exportSvgStringToRasterBlob } from '../export';
import { WorkbenchPart } from './part';
import { APP_VERSION } from '../guide';
import { openReportIssue } from '../report-issue';

/** `done`: a ação já cuidou de tudo; `persist`: salva as preferências e redesenha. */
type Outcome = 'done' | 'persist';

export class ActionController extends WorkbenchPart {
  runAction(id: ActionId): void {
    this.ctx.render.fxStart(`[data-act="${id}"]`, 'fx-press');
    const outcome =
      this.runFileAction(id) ?? this.runEditAction(id) ?? this.runPanelAction(id) ?? this.runCanvasAction(id) ?? 'persist';
    if (outcome === 'done') return;
    this.ctx.prefsStore.savePrefs();
    this.ctx.render.scheduleRender();
  }

  /** Arquivo, importação/conexão e exportações. */
  private runFileAction(id: ActionId): Outcome | null {
    switch (id) {
      case 'NewFile': this.s.transport.createNewFile?.(); return 'done';
      case 'SaveFile': this.saveFile(); return 'done';
      case 'ExportDbml':
        void this.s.transport.exportFile?.(this.s.title || 'schema.dbml', this.s.source, false);
        return 'done';
      case 'RestoreDraft': this.ctx.drafts.restore(); return 'done';
      case 'DiscardDraft': this.ctx.drafts.discard(); return 'done';
      case 'ExportSvg': this.doExport('svg'); return 'done';
      case 'ExportPng': this.doExport('png'); return 'done';
      case 'ExportJpeg': this.doExport('jpeg'); return 'done';
      case 'ExportMermaid': this.doExport('mermaid'); return 'done';
      case 'ExportDocsHtml': this.doExportDocs('html'); return 'done';
      case 'ExportDocsMarkdown': this.doExportDocs('md'); return 'done';
      case 'ExportSqlPostgres': this.doExportSql('postgres'); return 'done';
      case 'ExportSqlMysql': this.doExportSql('mysql'); return 'done';
      case 'ExportSqlSqlite': this.doExportSql('sqlite'); return 'done';
      case 'ExportSqlSqlServer': this.doExportSql('sqlserver'); return 'done';
      case 'ExportSqlOracle': this.doExportSql('oracle'); return 'done';
      case 'ImportSqlDdl': this.ctx.importSql.openImportSqlModal(); return 'done';
      case 'ConnectDatabase': this.ctx.connectDb.openConnectDbModal(); return 'done';
      case 'ConnectToConnection': this.ctx.overlays.openConnectToPalette(); return 'done';
      case 'SaveCurrentConnection': this.ctx.connections.saveCurrentOrigin(); return 'done';
      case 'NewConnection': this.ctx.connectDb.openConnectDbModal(false, { focusField: 'name' }); return 'done';
      case 'NewConnectionGroup':
        if (this.ctx.render.leftPane() !== CONNECTIONS_PANE_ID) this.ctx.sidebar.showPane(CONNECTIONS_PANE_ID);
        this.s.connectionsNewGroupOpen = true;
        this.ctx.sidebar.renderSidebar();
        return 'done';
      case 'ReimportFromOrigin': void this.ctx.connections.reimportFromOrigin(); return 'done';
      case 'CompareWithOrigin': void this.ctx.connections.compareWithOrigin(); return 'done';
      case 'CompareDatabase': this.ctx.connectDb.openConnectDbModal(true); return 'done';
      case 'ToggleConnectPassword': this.ctx.connectDb.connectDialogOpen()?.togglePassword(); return 'done';
      default: return null;
    }
  }

  private saveFile(): void {
    void this.ctx.doc.saveDocument().then(async (saved) => {
      if (!saved) return;
      try {
        await this.ctx.doc.saveLayout();
        this.ctx.chrome.toast(translate('Salvo {}', this.s.title));
      } catch (error) {
        this.ctx.doc.layoutFailed(error, true);
      }
    });
  }

  /** Edição do modelo: histórico, tabelas/enums, seleção, formatação e estilo de arestas. */
  private runEditAction(id: ActionId): Outcome | null {
    switch (id) {
      case 'Undo':
        if (this.ctx.connections.isPanelFocused()) {
          void this.ctx.connections.undo();
          return 'done';
        }
        this.ctx.history.undo();
        return 'done';
      case 'Redo': this.ctx.history.redo(); return 'done';
      case 'GroupSelection':
        if (this.s.selection.length) this.ctx.doc.dispatch({ action: 'group_tables', payload: { tables: [...this.s.selection] } });
        return 'done';
      case 'UngroupSelection':
        if (this.s.selection.length) this.ctx.doc.dispatch({ action: 'ungroup_tables', payload: { tables: [...this.s.selection] } });
        return 'done';
      case 'NewTable': this.ctx.doc.dispatch({ action: 'add_table', payload: {} }); return 'done';
      case 'NewEnum': this.ctx.doc.dispatch({ action: 'add_enum', payload: {} }); return 'done';
      case 'DeleteSelection': this.deleteSelection(); return 'persist';
      case 'RenameSelected': this.renameSelected(); return 'done';
      case 'CopyTables': void this.ctx.edit.copyToClipboard(); return 'done';
      case 'CutTables': void this.ctx.edit.cutToClipboard(); return 'done';
      case 'PasteTables': void this.ctx.edit.pasteFromClipboard(); return 'done';
      case 'DuplicateTables': this.ctx.edit.duplicate(); return 'done';
      case 'SelectAllTables': this.ctx.edit.selectAll(); return 'done';
      case 'CycleCardDetail': this.ctx.edit.cycleDetail(false); return 'done';
      case 'CycleAllCardDetail': this.ctx.edit.cycleDetail(true); return 'done';
      case 'ToggleGridSnap': this.s.gridSnap = !this.s.gridSnap; this.ctx.render.scheduleRender(); return 'done';
      case 'RevealInDbml': this.ctx.edit.revealInDbml(); return 'done';
      case 'OpenContextMenu': this.ctx.contextMenu.openAtSelection(); return 'done';
      case 'AlignLeft': case 'AlignCenterX': case 'AlignRight': case 'AlignTop': case 'AlignCenterY': case 'AlignBottom':
      case 'DistributeX': case 'DistributeY':
        this.ctx.edit.arrange(ARRANGE_ACTIONS[id]!);
        return 'done';
      case 'FormatDocument': this.formatDocument(); return 'persist';
      case 'MoveLineUp': this.ctx.editor.moveLine(true); return 'done';
      case 'MoveLineDown': this.ctx.editor.moveLine(false); return 'done';
      case 'ToggleEdgeStraight': case 'ResetEdgeCurve': this.styleSelectedEdge(id); return 'done';
      case 'AddPresetUuidPk': case 'AddPresetBigIntPk': case 'AddPresetTimestamps': case 'AddPresetSoftDelete':
        this.ctx.doc.applyColumnPreset(id);
        return 'done';
      default: return null;
    }
  }

  private deleteSelection(): void {
    if (this.s.selectedEnum) {
      this.ctx.doc.dispatch({ action: 'delete_enum', payload: { name: this.s.selectedEnum } });
      this.s.selectedEnum = null;
    } else if (this.s.selectedRef) {
      this.ctx.doc.dispatch({ action: 'delete_ref', payload: { ...this.s.selectedRef } });
      this.s.selectedRef = null;
    } else if (this.s.selection.length) {
      this.ctx.doc.dispatch({ action: 'delete_tables', payload: { names: [...this.s.selection] } });
      this.s.selection = [];
    }
  }

  private renameSelected(): void {
    if (this.s.selection.length !== 1 && !this.s.selectedEnum) return;
    this.s.prefs.inspector = true;
    this.ctx.render.renderChrome();
    const i = this.s.els['inspector'].querySelector('#insp-name') as HTMLInputElement | null;
    i?.focus(); i?.select();
  }

  private formatDocument(): void {
    const f = this.s.wasm!.format_dbml(this.s.source);
    if (f !== this.s.source) {
      this.ctx.history.pushHistory();
      this.ctx.doc.applyPatch(this.ctx.doc.fullReplace(f));
    }
  }

  /** Alterna reta/curva ou restaura a curva automática da relação selecionada. */
  private styleSelectedEdge(id: 'ToggleEdgeStraight' | 'ResetEdgeCurve'): void {
    if (!this.s.selectedRef) return;
    const key = edgeKey(this.s.selectedRef);
    if (id === 'ResetEdgeCurve' && !this.s.edges[key]) return;
    this.ctx.history.pushHistory();
    if (id === 'ResetEdgeCurve') delete this.s.edges[key];
    else if (this.s.edges[key]?.straight) {
      const { straight: _, ...curve } = this.s.edges[key];
      if (Object.keys(curve).length) this.s.edges[key] = curve;
      else delete this.s.edges[key];
    } else this.s.edges[key] = { ...this.s.edges[key], straight: true };
    this.ctx.doc.queueSaveLayout();
    this.ctx.render.scheduleRender();
  }

  /** Painéis, tema, idioma, escala da UI e overlays. */
  private runPanelAction(id: ActionId): Outcome | null {
    switch (id) {
      case 'ShowFiles': this.ctx.sidebar.showPane('files'); return 'done';
      case 'ShowSchema': this.ctx.sidebar.showPane('schema'); return 'done';
      case 'ShowConnections': this.ctx.sidebar.showPane(CONNECTIONS_PANE_ID); return 'done';
      case 'ShowProblems': this.ctx.sidebar.showPane('problems'); return 'done';
      case 'ThemeLight': case 'ThemeDark': this.s.prefs.mode = id === 'ThemeLight' ? 'light' : 'dark'; return 'persist';
      case 'LanguagePortuguese': case 'LanguageEnglish':
        this.s.prefs.lang = id === 'LanguagePortuguese' ? 'pt-BR' : 'en';
        setLanguage(this.s.prefs.lang);
        return 'persist';
      case 'ToggleTheme': this.s.prefs.mode = this.s.prefs.mode === 'dark' ? 'light' : 'dark'; return 'persist';
      case 'ShowDiagramView':
        if (this.s.editorOpen) { this.s.editorOpen = false; this.ctx.sessions.saveDocSession(); }
        return 'persist';
      case 'ShowSplitView':
        if (!this.s.editorOpen) { this.ctx.editor.openEditor(); this.ctx.sessions.saveDocSession(); setTimeout(() => this.s.els['code'].focus(), 0); }
        return 'persist';
      case 'FilterExplorer': this.toggleSchemaFilter(); return 'done';
      case 'ToggleEditor': this.toggleEditor(); return 'persist';
      case 'ToggleSidebar':
        if (this.ctx.render.leftPane()) {
          this.s.prefs.sidebar = false;
          this.s.editorOpen = false;
        } else this.s.prefs.sidebar = true;
        return 'persist';
      case 'ToggleInspector': this.s.prefs.inspector = !this.s.prefs.inspector; return 'persist';
      case 'ToggleAgentPanel':
        if (isPublicDemo()) return 'done';
        this.s.acpPanel.toggle();
        this.ctx.chrome.renderRails();
        return 'done';
      case 'AuthenticateAcpAgent': this.s.acpPanel.authenticate(); return 'done';
      case 'StopAcpAgent': this.s.acpPanel.disconnect(); return 'done';
      case 'ToggleCollabPopover':
        this.ctx.collab.togglePopover();
        return 'done';
      case 'CollabHostP2pRoom': this.ctx.collab.openHostP2pRoom(); return 'done';
      case 'CollabToggleP2p': this.ctx.collab.toggleP2p(); return 'done';
      case 'CollabForceRelay': this.ctx.collab.forceRelay(); return 'done';
      case 'CollabInviteDirect': this.ctx.collab.openInviteDirect(); return 'done';
      case 'CollabAcceptDirectAnswer': this.ctx.collab.openAcceptAnswer(); return 'done';
      case 'CollabJoinRoom': this.ctx.collab.openJoinRoom(); return 'done';
      case 'ToggleLegend': this.s.prefs.legend = !this.s.prefs.legend; return 'persist';
      case 'ToggleMinimap': this.s.prefs.minimapOpen = !this.ctx.world.minimapShown(); return 'persist';
      case 'ToggleLineage': {
        const { show_lineage: visible = true, ...layout } = this.s.extraLayout;
        this.s.extraLayout = visible ? { ...layout, show_lineage: false } : layout;
        this.ctx.doc.queueSaveLayout();
        return 'persist';
      }
      case 'ToggleSqlRecords':
        this.s.prefs.sqlRecords = !this.s.prefs.sqlRecords;
        this.ctx.chrome.toast(t(this.s.prefs.sqlRecords ? 'Export SQL: dados de exemplo incluídos' : 'Export SQL: só a estrutura'));
        return 'persist';
      case 'ZoomInUi': this.ctx.prefsStore.stepUi(1); return 'persist';
      case 'ZoomOutUi': this.ctx.prefsStore.stepUi(-1); return 'persist';
      case 'ResetUiZoom': this.s.prefs.uiScale = 1; return 'persist';
      case 'ToggleAutoCollapseInspector': this.s.prefs.autoHide = !this.s.prefs.autoHide; return 'persist';
      default: return this.runBarsAction(id) ?? this.runOverlayAction(id);
    }
  }

  /** Layout das barras: preferências globais (fora do undo do documento); o `BarsController` salva e redesenha. */
  private runBarsAction(id: ActionId): Outcome | null {
    const railButton = railButtonOfAction(id);
    if (railButton) {
      this.ctx.bars.toggleRailButton(railButton);
      return 'done';
    }
    switch (id) {
      case 'RailMoveLeft': this.ctx.bars.setRailSide(RAIL_SIDE.LEFT); return 'done';
      case 'RailMoveRight': this.ctx.bars.setRailSide(RAIL_SIDE.RIGHT); return 'done';
      case 'ToolsDockLeft': this.ctx.bars.setToolsDock(TOOLS_DOCK.LEFT); return 'done';
      case 'ToolsDockRight': this.ctx.bars.setToolsDock(TOOLS_DOCK.RIGHT); return 'done';
      case 'ToolsDockTop': this.ctx.bars.setToolsDock(TOOLS_DOCK.TOP); return 'done';
      case 'ToolsDockBottom': this.ctx.bars.setToolsDock(TOOLS_DOCK.BOTTOM); return 'done';
      case 'ToolsToggleCollapsed': this.ctx.bars.toggleToolsCollapsed(); return 'done';
      case 'RestoreBarsLayout': this.ctx.bars.restoreDefaults(); return 'done';
      default: return null;
    }
  }

  private runOverlayAction(id: ActionId): Outcome | null {
    switch (id) {
      case 'OpenPalette': this.ctx.overlays.openPalette(); return 'done';
      case 'QuickSearch': this.ctx.overlays.openQuickSearch(); return 'done';
      case 'ShowShortcuts': this.ctx.overlays.openShortcuts(); return 'done';
      case 'ShowTour': this.ctx.guide.openTour(); return 'done';
      case 'ShowWhatsNew': this.ctx.guide.openWhatsNew(); return 'done';
      case 'OpenSample': this.ctx.doc.openSample(); return 'done';
      case 'ReportIssue': openReportIssue(APP_VERSION); return 'done';
      default: return null;
    }
  }

  private toggleSchemaFilter(): void {
    if (this.ctx.render.leftPane() !== 'schema') { this.ctx.sidebar.showPane('schema'); this.s.schemaFilterOpen = true; }
    else this.s.schemaFilterOpen = !this.s.schemaFilterOpen;
    if (!this.s.schemaFilterOpen) this.s.schemaFilter = '';
    this.ctx.sidebar.renderSidebar();
    if (this.s.schemaFilterOpen) (this.s.els['sidebar'].querySelector('#schema-filter') as HTMLInputElement | null)?.focus();
  }

  private toggleEditor(): void {
    if (this.s.editorOpen) this.s.editorOpen = false;
    else {
      this.ctx.editor.openEditor();
      setTimeout(() => this.s.els['code'].focus(), 0);
    }
    this.ctx.sessions.saveDocSession();
  }

  /** Câmera, ferramentas, seleção/foco e modo Comparar. */
  private runCanvasAction(id: ActionId): Outcome | null {
    switch (id) {
      case 'FitView': this.ctx.render.glide(() => this.ctx.canvas.fit()); return 'done';
      case 'Relayout': this.ctx.doc.relayout(true); return 'done';
      case 'ZoomIn': case 'ZoomOut': {
        const r = this.s.els['surface'].getBoundingClientRect();
        this.ctx.render.glide(() => this.ctx.canvas.zoomAt(r.width / 2, r.height / 2, id === 'ZoomIn' ? 1.2 : 1 / 1.2));
        return 'done';
      }
      case 'ToolSelect': this.s.tool = 'select'; return 'persist';
      case 'ToolHand': this.s.tool = 'hand'; return 'persist';
      case 'Deselect':
        if (this.s.diff.status !== 'off' && this.s.selection.length === 0 && !this.s.selectedRef && !this.s.selectedEnum) {
          if (this.s.migration) this.ctx.diffs.closeMigration();
          else this.ctx.diffs.exitDiff();
          return 'done';
        }
        this.s.selection = []; this.s.selectedBlocks = []; this.s.selectedRef = null; this.s.selectedEnum = null; this.s.focusMode = false; this.s.highlightedColumn = null;
        return 'persist';
      case 'ToggleFocusMode':
        if (this.s.focusMode) this.s.focusMode = false;
        else if (this.s.selection.length > 0) this.s.focusMode = true;
        return 'persist';
      case 'ToggleDiff': this.ctx.diffs.toggleDiff(); return 'done';
      case 'ToggleGroupCollapse': this.ctx.groups.toggleSelectedGroups(); return 'done';
      case 'CollapseAllGroups': this.ctx.groups.setAllCollapsed(true); return 'done';
      case 'ExpandAllGroups': this.ctx.groups.setAllCollapsed(false); return 'done';
      case 'GenerateMigration': this.ctx.diffs.openMigration(); return 'done';
      case 'CycleFocusDepth':
        this.s.focusDepth = this.s.focusDepth === 1 ? 2 : 1;
        if (this.s.selection.length > 0) this.s.focusMode = true;
        return 'persist';
      default: return null;
    }
  }

  private async doExport(kind: 'svg' | 'png' | 'jpeg' | 'mermaid'): Promise<void> {
    if (!this.s.transport.exportFile) return;
    let rasterizing = false;
    try {
      if (kind === 'mermaid') {
        await this.s.transport.exportFile('diagram.mmd', exportToMermaid(this.s.schema), false);
        return;
      }
      await document.fonts.ready;
      const svg = exportToSvg(this.s.schema, this.s.positions, this.s.scene, this.s.prefs.mode, this.s.edges, {
        zoom: this.s.zoom,
        selection: this.s.selection,
        selectedRef: this.s.selectedRef ? edgeKey(this.s.selectedRef) : undefined,
        selectedEnum: this.s.selectedEnum,
        top: this.s.top,
      });
      if (kind === 'svg') {
        await this.s.transport.exportFile('diagram.svg', svg, false);
        return;
      }
      rasterizing = true;
      const blob = await exportSvgStringToRasterBlob(svg, kind === 'png' ? 'image/png' : 'image/jpeg');
      const b64: string = await new Promise((res, rej) => {
        const fr = new FileReader();
        fr.onload = () => res(String(fr.result).split(',')[1] || '');
        fr.onerror = rej;
        fr.readAsDataURL(blob);
      });
      rasterizing = false;
      await this.s.transport.exportFile(kind === 'png' ? 'diagram.png' : 'diagram.jpg', b64, true);
    } catch (e) {
      console.error('Diagram export failed:', e);
      this.ctx.chrome.toast(t(rasterizing
        ? 'Não foi possível gerar {}. Tente exportar em SVG.'
        : 'Não foi possível exportar {}. Tente outro nome ou outra pasta.', kind.toUpperCase()));
    }
  }

  private async doExportDocs(format: 'html' | 'md'): Promise<void> {
    if (!this.s.transport.exportFile || !this.s.wasm) return;
    const stem = this.s.title.replace(/\.dbml$/i, '') || 'schema';
    try {
      if (format === 'md') {
        if (!this.s.wasm.export_docs_markdown) return;
        const md = this.s.wasm.export_docs_markdown(this.s.source, stem);
        await this.s.transport.exportFile(`${stem}.md`, md, false);
        return;
      }
      if (!this.s.wasm.export_docs_html) return;
      await document.fonts.ready;
      const svg = exportToSvg(this.s.schema, this.s.positions, this.s.scene, this.s.prefs.mode, this.s.edges, {
        zoom: this.s.zoom,
      });
      const html = this.s.wasm.export_docs_html(this.s.source, stem, svg);
      await this.s.transport.exportFile(`${stem}.html`, html, false);
    } catch (e) {
      console.error('Docs export failed:', e);
      this.ctx.chrome.toast(t('Não foi possível exportar {}. Tente outro nome ou outra pasta.', format.toUpperCase()));
    }
  }

  private async doExportSql(
    dialect: 'postgres' | 'mysql' | 'sqlite' | 'sqlserver' | 'oracle'
  ): Promise<void> {
    if (!this.s.transport.exportFile || !this.s.wasm?.export_sql_ddl) return;
    try {
      const { wasm, source, prefs } = this.s;
      const sql = prefs.sqlRecords && wasm.export_sql_with_records
        ? wasm.export_sql_with_records(source, dialect, true)
        : wasm.export_sql_ddl!(source, dialect);
      await this.s.transport.exportFile(`schema.${dialect}.sql`, sql, false);
    } catch (e) {
      console.error('SQL export failed:', e);
      const message = e instanceof Error ? e.message : String(e);
      const unsupported = /^SQLite export does not support schema `(.+)`$/.exec(message);
      if (message.startsWith('invalid DBML: ')) {
        this.ctx.chrome.toast(t('Revise o DBML antes de exportar SQL: {}', diagnosticMessage(message.slice('invalid DBML: '.length))));
      } else if (unsupported) {
        this.ctx.chrome.toast(t('O SQLite não aceita o schema {} nesta exportação. Escolha outro dialeto.', unsupported[1]));
      } else {
        this.ctx.chrome.toast(t('Não foi possível exportar {}. Tente outro nome ou outra pasta.', 'SQL'));
      }
    }
  }
}
