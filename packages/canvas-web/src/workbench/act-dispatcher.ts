/**
 * Delegação de cliques `data-act`: cada grupo (menus, preferências, navegação, enum, relação,
 * coluna, índice) tem seu tratador; o que nenhum reconhece vira uma ação do catálogo (`ActionId`).
 */

import {
  BARS_ACT,
  COLUMN_MOVE_ACT,
  CONNECTIONS_UI,
  DBML_2026_UI,
  DETAIL_UI_ACT,
  DIFF_ACT,
  FK_PICK,
  FK_TARGET_KIND,
  JUNCTION_ACTION,
  GROUP_COLLAPSE_UI,
  JUNCTION_INPUT_ID,
  TOOLS_ISLAND,
  type BarsSub,
} from '../constants';
import { parseDetailLevel } from '../card-detail';
import { CARD_W, Mode } from '../glass';
import { ActionId } from '../actions';
import { Language, setLanguage, t } from '../i18n';
import type { MigrationDirection } from '../diff/migration';
import { actSelector } from '../motion';
import { qualifiedEndpointTable, qualifiedTableName, type IndexDef, type IndexType, type RefAction, type RefKind, type SqlDialectId } from '../types';
import { WorkbenchPart } from './part';
import { propertyOwner } from './inspector-view';

type Data = DOMStringMap;

export class ActDispatcher extends WorkbenchPart {
  handleAct(act: string, el: HTMLElement): void {
    this.ctx.render.fxStart(actSelector(act, el.dataset), 'fx-press');
    this.handleActInner(act, el);
    // popover Aparência continua aberto para ver o efeito
    if (el.dataset.keep) { this.ctx.overlays.appearanceMenu(); this.ctx.render.applyFx(); }
  }

  private handleActInner(act: string, el: HTMLElement): void {
    const d = el.dataset;
    if (this.handlePrefAct(act, d)) {
      this.ctx.overlays.closeMenus();
      this.ctx.prefsStore.savePrefs();
      this.ctx.render.scheduleRender();
      return;
    }
    if (d.keepMain) {
      // opção do submenu Aparência: aplica e redesenha o menu no lugar, já refletindo a mudança
      this.ctx.actions.runAction(act as ActionId);
      this.ctx.overlays.mainMenu();
      return;
    }
    if (
      this.handleMenuAct(act, el) ||
      this.handleConnectionsAct(act, el) ||
      this.handleNavAct(act, d) ||
      this.handleEnumAct(act, d) ||
      this.handleRefAct(act, d) ||
      this.handleColumnAct(act, d) ||
      this.handleIndexAct(act, d) ||
      this.handleDetailAct(act, d)
    ) {
      return;
    }
    this.ctx.overlays.closeMenus();
    this.ctx.actions.runAction(act as ActionId);
  }

  private handleDetailAct(act: string, d: Data): boolean {
    if (act === DETAIL_UI_ACT.SET_DIAGRAM) {
      const level = parseDetailLevel(d.level);
      if (level) this.ctx.edit.setDiagramDetail(level);
      return true;
    }
    if (act === DETAIL_UI_ACT.SET_TABLE) {
      const level = parseDetailLevel(d.level);
      if (d.table && level) this.ctx.edit.setTableDetail(d.table, level);
      return true;
    }
    if (act === DETAIL_UI_ACT.RESET_TABLE) {
      if (d.table) this.ctx.edit.clearTableDetail(d.table);
      return true;
    }
    return false;
  }

  /** Preferências de aparência: o chamador fecha menus, persiste e redesenha. */
  private handlePrefAct(act: string, d: Data): boolean {
    switch (act) {
      case 'set-mode': this.s.prefs.mode = d.mode as Mode; return true;
      case 'set-lang': this.s.prefs.lang = d.lang as Language; setLanguage(this.s.prefs.lang); return true;
      case 'set-ui': this.s.prefs.uiScale = parseFloat(d.ui || '1'); return true;
      default: return false;
    }
  }

  private handleMenuAct(act: string, el: HTMLElement): boolean {
    const d = el.dataset;
    switch (act) {
      case 'menu:appearance': this.ctx.overlays.appearanceMenu(); return true;
      case 'menu:main': this.s.menuBars = false; this.s.menuBarsSub = ''; this.ctx.overlays.mainMenu(); return true;
      case 'menu-sub':
        if (this.s.menuSub !== d.sub) { this.s.menuBars = false; this.s.menuBarsSub = ''; }
        this.s.menuSub = d.sub!;
        this.ctx.overlays.mainMenu();
        return true;
      case BARS_ACT.OPEN_MENU:
        this.s.menuBars = !this.s.menuBars;
        if (!this.s.menuBars) this.s.menuBarsSub = '';
        this.ctx.overlays.mainMenu();
        return true;
      case BARS_ACT.OPEN_SUB:
        this.s.menuBarsSub = this.s.menuBarsSub === d.sub3 ? '' : (d.sub3 as BarsSub);
        this.ctx.overlays.mainMenu();
        return true;
      // a alça da ilha só reage a arrasto, duplo clique e teclado (o clique simples não faz nada)
      case TOOLS_ISLAND.GRIP_ACT: return true;
      case 'menu:export-code': this.ctx.overlays.exportMenu(el, 'code'); return true;
      case 'menu:export-image': this.ctx.overlays.exportMenu(el, 'image'); return true;
      case 'menu:table-group': this.ctx.overlays.tableGroupMenu(el, d.table!); return true;
      case 'assign-group':
        this.ctx.overlays.closeMenus();
        this.ctx.doc.dispatch({ action: 'group_tables', payload: { name: d.group!, tables: [d.table!] } });
        return true;
      case 'toggle-sec': this.toggleSection(d.sec!); return true;
      case GROUP_COLLAPSE_UI.ACT_TOGGLE: this.ctx.overlays.closeMenus(); if (d.group) this.ctx.groups.toggleGroup(d.group); return true;
      case 'palette-run': { const item = this.ctx.overlays.paletteItems()[Number(d.index)]; this.ctx.overlays.closePalette(); if (item) this.ctx.overlays.runPaletteItem(item); return true; }
      case 'quick-search-run': { const item = this.ctx.overlays.quickSearchItems()[Number(d.index)]; this.ctx.overlays.closeModal(); if (item) this.ctx.overlays.runQuickSearchItem(item); return true; }
      default: return false;
    }
  }

  private toggleSection(k: string): void {
    if (k === 'refs' && this.s.schema.refs.length > 3 && this.s.selection.length > 0 && !this.s.collapsed.has('refs:open')) {
      this.s.collapsed.add('refs:open');
      this.s.collapsed.delete('refs');
    } else if (this.s.collapsed.has(k)) {
      this.s.collapsed.delete(k);
    } else {
      this.s.collapsed.add(k);
    }
    this.ctx.render.renderChrome();
  }

  private handleConnectionsAct(act: string, el: HTMLElement): boolean {
    const connId = el.getAttribute(CONNECTIONS_UI.DATA_CONN_ID) ?? '';
    const groupId = el.getAttribute(CONNECTIONS_UI.DATA_GROUP_ID) ?? '';
    switch (act) {
      case CONNECTIONS_UI.ACT_SEARCH_TOGGLE:
        this.s.connectionsSearchOpen = !this.s.connectionsSearchOpen;
        if (!this.s.connectionsSearchOpen) this.s.connectionsSearch = '';
        this.ctx.sidebar.renderSidebar();
        if (this.s.connectionsSearchOpen) {
          this.s.els['sidebar'].querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.SEARCH_INPUT_ID}`)?.focus();
        }
        return true;
      case CONNECTIONS_UI.ACT_SEARCH_CLEAR:
        this.s.connectionsSearch = '';
        this.ctx.sidebar.renderSidebar();
        this.s.els['sidebar'].querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.SEARCH_INPUT_ID}`)?.focus();
        return true;
      case CONNECTIONS_UI.ACT_NEW_CONN:
        this.ctx.overlays.closeMenus();
        this.ctx.connectDb.openConnectDbModal(false, { focusField: 'name' });
        return true;
      case CONNECTIONS_UI.ACT_NEW_GROUP:
        this.ctx.overlays.closeMenus();
        this.s.connectionsNewGroupOpen = true;
        this.ctx.sidebar.renderSidebar();
        return true;
      case CONNECTIONS_UI.ACT_RETRY_LOAD:
        void this.ctx.connections.reload('init');
        return true;
      case CONNECTIONS_UI.ACT_CONNECT:
        this.ctx.overlays.closeMenus();
        if (connId) void this.ctx.connections.connectSavedConnection(connId);
        return true;
      case CONNECTIONS_UI.ACT_MENU:
        this.ctx.sidebar.connectionsPanel.openRowContextMenu(el);
        return true;
      case CONNECTIONS_UI.ACT_WEAK_TLS_CONFIRM:
        if (connId) void this.ctx.connections.confirmWeakTlsAndConnect(connId);
        return true;
      case CONNECTIONS_UI.ACT_WEAK_TLS_CANCEL:
        this.ctx.connections.cancelWeakTlsPrompt(connId || undefined);
        return true;
      case CONNECTIONS_UI.ACT_EDIT: {
        this.ctx.overlays.closeMenus();
        const conn = this.s.connectionsData.connections.find((c) => c.id === connId);
        if (conn) this.ctx.connectDb.openSavedConnectionDialog(conn);
        return true;
      }
      case CONNECTIONS_UI.ACT_RENAME:
        this.ctx.overlays.closeMenus();
        if (connId) this.ctx.sidebar.connectionsPanel.startInlineRename('connection', connId);
        return true;
      case CONNECTIONS_UI.ACT_GROUP_RENAME:
        this.ctx.overlays.closeMenus();
        if (groupId) this.ctx.sidebar.connectionsPanel.startInlineRename('group', groupId);
        return true;
      case CONNECTIONS_UI.ACT_MOVE_TO_GROUP:
        if (connId) this.ctx.sidebar.connectionsPanel.openMoveToGroupMenu(connId);
        return true;
      case CONNECTIONS_UI.ACT_ASSIGN_GROUP:
        this.ctx.overlays.closeMenus();
        if (connId) {
          const targetGroup = !groupId || groupId === CONNECTIONS_UI.UNGROUPED_KEY ? null : groupId;
          void this.ctx.connections.moveConnectionToGroup(connId, targetGroup);
        }
        return true;
      case CONNECTIONS_UI.ACT_CREATE_AND_MOVE_GROUP: {
        const gName = (el.dataset.groupName ?? '').trim();
        if (!gName) {
          const inp = this.s.wb.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.MOVE_SEARCH_ID}`);
          if (inp) {
            inp.placeholder = t('Nome do grupo');
            inp.focus();
          }
          return true;
        }
        this.ctx.overlays.closeMenus();
        if (connId) void this.ctx.connections.createGroupAndMove(gName, connId);
        return true;
      }
      case CONNECTIONS_UI.ACT_DUPLICATE:
        this.ctx.overlays.closeMenus();
        if (connId) void this.ctx.connections.duplicateConnection(connId);
        return true;
      case CONNECTIONS_UI.ACT_COPY_MASKED:
        this.ctx.overlays.closeMenus();
        if (connId) void this.ctx.connections.copyMasked(connId);
        return true;
      case CONNECTIONS_UI.ACT_DELETE:
        this.ctx.overlays.closeMenus();
        if (connId) void this.ctx.connections.deleteConnection(connId);
        return true;
      case CONNECTIONS_UI.ACT_GROUP_DELETE:
        this.ctx.overlays.closeMenus();
        if (groupId) void this.ctx.connections.deleteGroup(groupId);
        return true;
      default:
        return false;
    }
  }

  /** Arquivos, diff, foco em tabela/enum e saltos para diagnósticos. */
  private handleNavAct(act: string, d: Data): boolean {
    switch (act) {
      case 'open-file': this.openFile(d.path!); return true;
      case DIFF_ACT.FOCUS: this.ctx.diffs.focusDiffItem(d.diffId!); return true;
      case DIFF_ACT.RETRY: this.ctx.diffs.retryDiff(); return true;
      case DIFF_ACT.BRING: this.ctx.diffs.bringToModel(d.diffId); return true;
      case DIFF_ACT.BRING_ALL: this.ctx.diffs.bringToModel(); return true;
      case DIFF_ACT.MIGRATION_CLOSE: this.ctx.diffs.closeMigration(); return true;
      case DIFF_ACT.DIALECT: this.ctx.diffs.updateMigration({ dialect: d.choice as SqlDialectId }); return true;
      case DIFF_ACT.DIRECTION: this.ctx.diffs.updateMigration({ direction: d.choice as MigrationDirection }); return true;
      case DIFF_ACT.RENAME: this.ctx.diffs.toggleRename(d.rename!); return true;
      case DIFF_ACT.COPY_SQL: void this.ctx.diffs.copyMigration(); return true;
      case DIFF_ACT.SAVE_SQL: void this.ctx.diffs.saveMigration(); return true;
      case 'focus-table': this.s.selectedEnum = null; this.ctx.canvas.focusTable(d.table!); return true;
      case 'focus-enum': this.focusEnumCard(d.enum!); return true;
      case 'goto-diag': this.gotoDiagnostic(parseInt(d.i!, 10)); return true;
      default: return false;
    }
  }

  private openFile(path: string): void {
    if (this.ctx.doc.isDirty()) {
      this.ctx.overlays.confirmSwitchFile(path);
      return;
    }
    void (async () => {
      try {
        if (this.s.saveTimer) await this.ctx.doc.saveLayout();
      } catch (error) {
        this.ctx.doc.layoutFailed(error);
        return;
      }
      await this.ctx.doc.openProjectFile(path);
    })();
  }

  private focusEnumCard(name: string): void {
    this.s.selection = [];
    this.s.selectedRef = null;
    this.s.selectedEnum = name;
    const p = this.s.positions[`enum:${name}`];
    if (p) {
      this.ctx.collab.stopFollowing();
      const r = this.s.els['surface'].getBoundingClientRect();
      this.s.pan = { x: r.width / 2 - (p.x + CARD_W / 2) * this.s.zoom, y: r.height / 2 - (p.y + 60) * this.s.zoom };
    }
    this.ctx.render.scheduleRender();
  }

  private gotoDiagnostic(index: number): void {
    const g = this.s.diags[index];
    if (!g) return;
    this.ctx.editor.openEditor();
    this.ctx.render.renderChrome();
    const ta = this.s.els['code'] as HTMLTextAreaElement;
    const off = this.ctx.editor.offsetOf(g.range.start.line, g.range.start.character);
    ta.focus();
    ta.setSelectionRange(off, off);
    ta.scrollTop = Math.max(0, (g.range.start.line - 3) * 22);
  }

  private handleEnumAct(act: string, d: Data): boolean {
    switch (act) {
      case 'enum-addval':
        this.ctx.doc.dispatch({ action: 'add_enum_value', payload: { enum_name: d.enum! } });
        return true;
      case 'enum-delval':
        this.ctx.doc.dispatch({ action: 'delete_enum_value', payload: { enum_name: d.enum!, value: d.val! } });
        return true;
      case 'enum-move':
        this.ctx.doc.dispatch({
          action: 'reorder_enum_value',
          payload: { enum_name: d.enum!, value: d.val!, up: d.up === '1' },
        });
        return true;
      case 'enum-del':
        this.ctx.doc.dispatch({ action: 'delete_enum', payload: { name: d.enum! } });
        this.s.selectedEnum = null;
        return true;
      default: return false;
    }
  }

  /** Relações e a tabela associativa (N:N). */
  private handleRefAct(act: string, d: Data): boolean {
    switch (act) {
      case 'del-ref':
        this.ctx.doc.dispatch({
          action: 'delete_ref',
          payload: { from_table: d.fromTable!, from_col: d.fromCol!, to_table: d.toTable!, to_col: d.toCol! },
        });
        return true;
      case 'del-selected-ref':
        if (this.s.selectedRef) {
          this.ctx.doc.dispatch({ action: 'delete_ref', payload: { ...this.s.selectedRef } });
          this.s.selectedRef = null;
        }
        return true;
      case 'update-ref-kind':
      case 'update-ref-del':
      case 'update-ref-upd':
        this.updateSelectedRef(act, d);
        return true;
      case JUNCTION_ACTION.START: this.startJunction(d.left!, d.right!); return true;
      case JUNCTION_ACTION.CONFIRM:
        this.ctx.inspector.confirmJunction();
        return true;
      case JUNCTION_ACTION.CANCEL:
        this.s.junctionDraft = null;
        this.ctx.inspector.renderInspector();
        return true;
      default: return false;
    }
  }

  private updateSelectedRef(act: string, d: Data): void {
    if (!this.s.selectedRef) return;
    const sr = this.s.selectedRef;
    const r = this.s.schema.refs.find(
      (x) =>
        (qualifiedEndpointTable(x.from) === sr.from_table &&
          x.from.column === sr.from_col &&
          qualifiedEndpointTable(x.to) === sr.to_table &&
          x.to.column === sr.to_col) ||
        (qualifiedEndpointTable(x.from) === sr.to_table &&
          x.from.column === sr.to_col &&
          qualifiedEndpointTable(x.to) === sr.from_table &&
          x.to.column === sr.from_col)
    );
    if (!r) return;
    const kind = act === 'update-ref-kind' ? (d.kind as RefKind) : r.kind;
    const on_delete = act === 'update-ref-del' ? ((d.val || null) as RefAction | null) : (r.on_delete ?? null);
    const on_update = act === 'update-ref-upd' ? ((d.val || null) as RefAction | null) : (r.on_update ?? null);
    this.ctx.doc.dispatch({
      action: 'update_ref',
      payload: {
        from_table: qualifiedEndpointTable(r.from),
        from_col: r.from.column,
        to_table: qualifiedEndpointTable(r.to),
        to_col: r.to.column,
        kind,
        on_delete,
        on_update,
      },
    });
  }

  private startJunction(left: string, right: string): void {
    const suggested =
      this.s.wasm?.suggest_junction_name?.(this.s.source, left, right) ??
      `${left.split('.').pop()}_${right.split('.').pop()}`;
    this.s.junctionDraft = { left, right, name: suggested };
    this.ctx.inspector.renderInspector();
    const inp = this.s.els['inspector'].querySelector(`#${JUNCTION_INPUT_ID}`) as HTMLInputElement | null;
    inp?.focus();
    inp?.select();
  }

  /** Cartões de coluna do inspetor: abrir/fechar, cor da tabela, flags, criar e excluir. */
  private handleColumnAct(act: string, d: Data): boolean {
    switch (act) {
      case 'toggle-col': {
        const ae = document.activeElement as HTMLElement | null;
        if (ae && this.s.els['inspector'].contains(ae)) ae.blur();
        this.s.openCol = this.s.openCol === d.col ? null : (d.col || null);
        if (this.s.fkPick && this.s.fkPick.col !== this.s.openCol) this.s.fkPick = null;
        this.ctx.inspector.renderInspector();
        return true;
      }
      case COLUMN_MOVE_ACT:
        // `data-up` = 1 sobe (delta -1); o foco volta ao botão da mesma coluna depois do redesenho
        this.s.focusColMove = { column: d.col!, up: d.up === '1' };
        if (!this.ctx.doc.dispatch({ action: 'move_column', payload: { table: d.table!, column: d.col!, delta: d.up === '1' ? -1 : 1 } })) {
          this.s.focusColMove = null;
        }
        return true;
      case 'set-color':
        this.ctx.doc.dispatch({ action: 'set_table_color', payload: { table: d.table!, color: d.color || null } });
        return true;
      case 'toggle-flag': this.toggleColumnFlag(d); return true;
      case FK_PICK.ACT_CHOOSE: this.ctx.inspector.chooseFkTarget(d.to!); return true;
      case FK_PICK.ACT_CANCEL: this.ctx.inspector.cancelFkPick(); return true;
      case 'del-col':
        this.ctx.doc.dispatch({ action: 'delete_column', payload: { table: d.table!, column: d.col! } });
        return true;
      case 'add-col':
        this.ctx.doc.dispatch({ action: 'add_column', payload: { table: d.table! } });
        return true;
      default: return false;
    }
  }

  /** Desligar FK remove a relação; as demais flags viram `set_column_flag`. */
  private toggleColumnFlag(d: Data): void {
    if (d.flag === 'fk' && d.on === '1') {
      const ref = this.s.schema.refs.find((r) => qualifiedEndpointTable(r.from) === d.table! && r.from.column === d.col!);
      if (ref) {
        this.ctx.doc.dispatch({
          action: 'delete_ref',
          payload: { from_table: qualifiedEndpointTable(ref.from), from_col: ref.from.column, to_table: qualifiedEndpointTable(ref.to), to_col: ref.to.column },
        });
        return;
      }
    }
    if (d.flag === 'fk' && d.on !== '1') {
      this.startFkLink(d.table!, d.col!);
      return;
    }
    this.ctx.doc.dispatch({ action: 'set_column_flag', payload: { table: d.table!, column: d.col!, flag: d.flag!, value: d.on !== '1' } });
  }

  /**
   * Ligar FK (#239): o nome indica o destino → cria a relação; senão abre o seletor de tabelas
   * no inspetor; sem candidatas (ou na PK da própria tabela) só mostra a dica de arrastar.
   */
  private startFkLink(table: string, col: string): void {
    const target = this.s.wasm?.fk_target?.(this.s.source, table, col) ?? {
      kind: FK_TARGET_KIND.AMBIGUOUS,
      candidates: this.s.schema.tables.map(qualifiedTableName).filter((q) => q !== table),
    };
    if (target.kind === FK_TARGET_KIND.INFERRED) {
      this.s.fkPick = null;
      this.ctx.doc.dispatch({ action: 'set_column_flag', payload: { table, column: col, flag: 'fk', value: true } });
      return;
    }
    if (target.kind === FK_TARGET_KIND.AMBIGUOUS && target.candidates.length > 0) {
      this.ctx.inspector.openFkPick(table, col, target.candidates);
      return;
    }
    this.s.fkPick = null;
    this.ctx.chrome.toast(t('Arraste da coluna até a tabela de destino para criar a FK'));
  }

  private handleIndexAct(act: string, d: Data): boolean {
    switch (act) {
      case 'add-index': this.addIndex(d.table!); return true;
      case 'del-index':
        this.ctx.doc.dispatch({
          action: 'delete_index',
          payload: { table: d.table!, index_idx: parseInt(d.idx!, 10) },
        });
        return true;
      case 'idx-toggle-col':
      case 'idx-toggle-flag':
      case 'idx-set-type':
        this.updateIndex(act, d);
        return true;
      case DBML_2026_UI.ACT_DEL_INH_COL:
        this.ctx.doc.dispatch({
          action: 'delete_inherited_column',
          payload: { table: d.table!, column: d.col!, from_partial: d.fromPartial === '1' },
        });
        return true;
      case DBML_2026_UI.ACT_ADD_PROP:
        this.ctx.doc.dispatch({ action: 'add_custom_property', payload: propertyOwner(d) });
        return true;
      case DBML_2026_UI.ACT_DEL_PROP:
        this.ctx.doc.dispatch({
          action: 'set_custom_property',
          payload: { ...propertyOwner(d), key: d.key!, value: null },
        });
        return true;
      case DBML_2026_UI.ACT_ADD_REC: {
        const tb = this.s.schema.tables.find((x) => qualifiedTableName(x) === d.table!);
        const cols = (tb?.columns || []).map((c) => c.name);
        const vals = Array(Math.max(1, cols.length)).fill('null');
        this.ctx.doc.dispatch({
          action: 'add_record_row',
          payload: { table: d.table!, columns: cols, values: vals },
        });
        return true;
      }
      case DBML_2026_UI.ACT_DEL_REC:
        this.ctx.doc.dispatch({
          action: 'delete_record_row',
          payload: { table: d.table!, row_index: parseInt(d.idx!, 10) },
        });
        return true;
      case DBML_2026_UI.ACT_OPEN_EDITOR_RECORDS:
        this.ctx.editor.openEditor();
        this.ctx.render.renderChrome();
        return true;
      default: return false;
    }
  }

  private addIndex(table: string): void {
    const tb = this.s.schema.tables.find((x) => qualifiedTableName(x) === table);
    const firstCol = tb?.columns[0]?.name;
    if (!firstCol) return;
    this.ctx.doc.dispatch({
      action: 'add_index',
      payload: {
        table,
        index: {
          columns: [{ kind: 'column', value: firstCol }],
          unique: false,
          pk: false,
          name: null,
          index_type: null,
        },
      },
    });
  }

  private updateIndex(act: string, d: Data): void {
    const tb = this.s.schema.tables.find((x) => qualifiedTableName(x) === d.table!);
    const idxNum = parseInt(d.idx!, 10);
    const ix = tb?.indexes?.[idxNum];
    if (!ix) return;
    const next: IndexDef = {
      columns: [...ix.columns],
      unique: ix.unique,
      pk: ix.pk,
      name: ix.name ?? null,
      index_type: ix.index_type ?? null,
    };
    if (act === 'idx-toggle-col') {
      const colName = d.col!;
      const pos = next.columns.findIndex((c) => c.kind === 'column' && c.value === colName);
      if (pos >= 0) {
        if (next.columns.length > 1) next.columns.splice(pos, 1);
      } else {
        next.columns.push({ kind: 'column', value: colName });
      }
    } else if (act === 'idx-toggle-flag') {
      if (d.flag === 'unique') next.unique = !next.unique;
      else if (d.flag === 'pk') next.pk = !next.pk;
    } else if (act === 'idx-set-type') {
      next.index_type = (d.type || null) as IndexType | null;
    }
    this.ctx.doc.dispatch({
      action: 'update_index',
      payload: { table: d.table!, index_idx: idxNum, index: next },
    });
  }
}
