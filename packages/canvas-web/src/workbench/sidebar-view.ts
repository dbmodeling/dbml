/**
 * Painel lateral: Arquivos, Esquema (com filtro), Problemas e Diferenças.
 */

import { CONNECTIONS_PANE_ID, CONNECTIONS_UI, DIFF_PANE_ID } from '../constants';
import { qualifiedEndpointTable, qualifiedTableName } from '../types';
import { IconName } from '../icons';
import { diagnosticMessage, t } from '../i18n';
import { actSelector } from '../motion';
import { renderDiffPanel } from '../diff/render';
import { ConnectionsPanelView } from './connections-panel';
import { esc, ICON, diagnosticLabels } from './shared';
import type { Pane } from './state';
import { WorkbenchPart } from './part';

export class SidebarView extends WorkbenchPart {
  readonly connectionsPanel = new ConnectionsPanelView(this.ctx);

  renderSidebar(): void {
    const left = this.ctx.render.leftPane();
    const el = this.s.els['sidebar'];
    const active = document.activeElement as HTMLElement | null;
    const focus = active?.dataset.act && el.contains(active) ? actSelector(active.dataset.act, active.dataset) : null;
    const treeItemKey =
      left === CONNECTIONS_PANE_ID && active && el.contains(active)
        ? active.getAttribute(CONNECTIONS_UI.DATA_ITEM_KEY)
        : null;
    if (!left || left === 'dbml') return;
    if (left === 'files') {
      el.innerHTML = this.filesHtml();
    } else if (left === 'schema') {
      el.innerHTML = this.schemaHtml();
      this.bindSchemaFilter(el);
    } else if (left === CONNECTIONS_PANE_ID) {
      this.ctx.connections.ensureLoaded();
      el.innerHTML = this.connectionsPanel.renderHtml();
      this.connectionsPanel.bind(el);
    } else if (left === DIFF_PANE_ID) {
      el.innerHTML = renderDiffPanel(this.s.diff, this.s.migration);
    } else {
      el.innerHTML = this.problemsHtml();
    }
    if (focus) {
      el.querySelector<HTMLElement>(focus)?.focus({ preventScroll: true });
    } else if (treeItemKey && !this.s.connectionsInlineEdit && !this.s.connectionsNewGroupOpen) {
      el.querySelector<HTMLElement>(
        `[${CONNECTIONS_UI.DATA_ITEM_KEY}="${CSS.escape(treeItemKey)}"]`
      )?.focus({ preventScroll: true });
    }
  }

  renderConnectionsIfActive(): void {
    if (this.ctx.render.leftPane() === CONNECTIONS_PANE_ID) {
      this.renderSidebar();
    }
  }

  private filesHtml(): string {
    const folder = this.ctx.chrome.projectName().toUpperCase();
    const hasOpenDoc = !this.s.files.length && Boolean(this.s.title);
    const count = this.s.files.length || (hasOpenDoc ? 1 : 0);
    const list = this.s.files.length
      ? this.s.files
          .map((f) => {
            const active = f.active && !this.s.virtualSample;
            return `<button type="button" aria-current="${active}" class="trow frow ${active ? 'on' : ''}" data-act="open-file" data-path="${esc(f.path)}">
          <span style="color:${active ? 'var(--accent)' : 'var(--faint)'};display:flex">${ICON('FileCode', 14)}</span><span class="nm">${esc(f.name)}</span><span class="grow"></span><span class="cnt-mono">${active ? `${this.s.schema.tables.length} tab` : ''}</span></button>`;
          })
          .join('')
      : hasOpenDoc
        ? `<div class="trow frow on" aria-current="true">
            <span style="color:var(--accent);display:flex">${ICON('FileCode', 14)}</span><span class="nm">${esc(this.s.title)}</span><span class="grow"></span><span class="cnt-mono">${this.s.schema.tables.length} tab</span></div>
          <div class="pempty">${t("Este painel lista os arquivos .dbml de uma pasta aberta.")}</div>`
        : `<div class="pempty">${t("Nenhum arquivo .dbml encontrado no workspace.")}</div>`;
    return `<div class="phead">${t("Projeto")}<span class="grow"></span>
        <button class="ib sm" data-act="NewFile" title="${t("Novo arquivo · Ctrl+N")}">${ICON('FilePlus', 14)}</button>
        <button class="ib sm" data-act="OpenSample" title="${t("Ver exemplo")}">${ICON('FileCode', 14)}</button>
        <button class="ib sm" data-act="ToggleSidebar" title="${t("Fechar painel · Ctrl+B")}">${ICON('ChevronsLeft', 14)}</button></div>
        <div class="pbody">
          <div class="psec">
            <div class="pshd"><span style="color:var(--faint);display:flex">${ICON('ChevronDown', 13)}</span><span>${esc(folder)}</span><span class="pill">${count}</span></div>
            ${list}
          </div>
          <div class="grow" style="border-top:1px solid var(--edge-soft)"></div>
        </div>`;
  }

  // ───────────── Esquema ─────────────

  private collapsed(key: string): boolean {
    return this.s.collapsed.has(key);
  }

  /** Filtro do esquema: vazio casa tudo. */
  private matches(s: string): boolean {
    const q = this.s.schemaFilter.trim().toLowerCase();
    return !q || s.toLowerCase().includes(q);
  }

  private section(key: string, label: string, n: number, body: string, forceRight = false): string {
    const colp = this.collapsed(key);
    return `<div class="psec"><button type="button" class="pshd" aria-expanded="${!colp && !forceRight}" data-act="toggle-sec" data-sec="${key}"><span style="color:var(--faint);display:flex">${ICON(colp || forceRight ? 'ChevronRight' : 'ChevronDown', 13)}</span><span>${t(label)}</span><span class="pill">${n}</span></button>${colp || forceRight ? '' : body}</div>`;
  }

  private tableRow(name: string, cnt: number, cls = ''): string {
    const tint = this.ctx.world.tint(name);
    const on = this.s.selection.includes(name);
    return `<button type="button" aria-pressed="${on}" class="trow ${cls} ${on ? 'on' : ''}" data-act="focus-table" data-table="${esc(name)}">
          <span style="color:${tint || 'var(--accent)'};display:flex">${ICON('Table2', 14)}</span><span class="nm">${esc(name)}</span><span class="grow"></span><span class="cnt-mono">${cnt}</span></button>`;
  }

  private groupsSection(): string {
    const groups = this.s.scene?.groups || [];
    if (!groups.length) return '';
    const filtering = this.s.schemaFilter.trim().length > 0;
    let gbody = '';
    for (const gr of groups) {
      const gTables = gr.tables.filter((n) => this.matches(n) || this.matches(gr.name));
      if (filtering && !gTables.length) continue;
      gbody += `<button type="button" class="trow grp" aria-expanded="${!this.collapsed('g:' + gr.name)}" data-act="toggle-sec" data-sec="g:${esc(gr.name)}"><span style="color:${gr.color};display:flex">${ICON('Layers', 14)}</span><span class="nm">${esc(gr.name)}</span><span class="grow"></span><span class="cnt-mono">${gr.tables.length}</span></button>`;
      if (!this.collapsed('g:' + gr.name)) {
        for (const n of gTables) {
          const tb = this.s.schema.tables.find((x) => qualifiedTableName(x) === n);
          if (tb) gbody += this.tableRow(n, tb.columns.length, 'sub');
        }
      }
    }
    return this.section('groups', 'GRUPOS', groups.length, gbody);
  }

  /** Tabelas fora de grupos (ou todas, sem grupos). */
  private looseTablesSection(): string {
    const groups = this.s.scene?.groups || [];
    const grouped = new Set<string>();
    for (const gr of groups) for (const n of gr.tables) grouped.add(n);
    const loose = this.s.schema.tables.filter((tb) => !grouped.has(qualifiedTableName(tb)) && this.matches(qualifiedTableName(tb)));
    const looseTotal = this.s.schema.tables.filter((tb) => !grouped.has(qualifiedTableName(tb))).length;
    const looseHtml = loose.map((tb) => this.tableRow(qualifiedTableName(tb), tb.columns.length)).join('');
    return this.section('tables', groups.length ? 'SEM GRUPO' : 'TABELAS', looseTotal, looseHtml, looseTotal === 0);
  }

  private enumsSection(): string {
    const enums = (this.s.scene?.enums || []).filter((ev) => this.matches(ev.name));
    const enumsTotal = (this.s.scene?.enums || []).length;
    const enumsHtml = enums
      .map(
        (ev) => `<button type="button" aria-pressed="${this.s.selectedEnum === ev.name}" class="trow ${this.s.selectedEnum === ev.name ? 'on' : ''}" data-act="focus-enum" data-enum="${esc(ev.name)}">
          <span style="color:var(--accent);display:flex">${ICON('List', 14)}</span><span class="nm">${esc(ev.name)}</span><span class="grow"></span><span class="cnt-mono">${ev.values.length}</span></button>`
      )
      .join('');
    return this.section('enums', 'ENUMS', enumsTotal, enumsHtml, enumsTotal === 0);
  }

  /** Relações: recolhe sozinha com muitas relações e algo selecionado, até o usuário abrir. */
  private refsSection(): string {
    const refsAutoCollapse =
      this.s.schema.refs.length > 3 && this.s.selection.length > 0 && !this.s.collapsed.has('refs:open');
    const refsCollapsed = this.collapsed('refs') || refsAutoCollapse;
    const refsHtml = this.s.schema.refs
      .filter((r) => this.matches(qualifiedEndpointTable(r.from)) || this.matches(qualifiedEndpointTable(r.to)))
      .map((r) => `<div class="trow rel"><span style="color:var(--faint);display:flex">${ICON('ArrowUpRight', 14)}</span><span class="nm">${esc(qualifiedEndpointTable(r.from))} → ${esc(qualifiedEndpointTable(r.to))}</span></div>`)
      .join('');
    return `<div class="psec"><button type="button" class="pshd" aria-expanded="${!refsCollapsed}" data-act="toggle-sec" data-sec="refs"><span style="color:var(--faint);display:flex">${ICON(refsCollapsed ? 'ChevronRight' : 'ChevronDown', 13)}</span><span>${t("RELAÇÕES")}</span><span class="pill">${this.s.schema.refs.length}</span></button>${refsCollapsed ? '' : refsHtml}</div>`;
  }

  private schemaHtml(): string {
    const groupsSec = this.groupsSection();
    const tablesSec = this.looseTablesSection();
    const enumsSec = this.enumsSection();
    const refsSec = this.refsSection();
    const errs = this.ctx.chrome.errorCount();
    const totalCols = this.s.schema.tables.reduce((acc, tb) => acc + tb.columns.length, 0);
    const warnings = this.s.diags.filter((d) => d.severity === 'warning').length;
    const validTxt = diagnosticLabels(this.s.diags).footer;
    const filterBar = this.s.schemaFilterOpen
      ? `<div style="padding:0 10px 8px"><input class="fld" id="schema-filter" placeholder="${t('Filtrar esquema…')}" value="${esc(this.s.schemaFilter)}"></div>`
      : '';
    return `<div class="phead">${t("Esquema")}<span class="grow"></span>
        <button class="ib sm ${this.s.schemaFilterOpen ? 'on' : ''}" data-act="FilterExplorer" title="${t("Filtrar esquema · Ctrl+Shift+F")}">${ICON('ListFilter', 14)}</button>
        <button class="ib sm" data-act="NewTable" title="${t("Nova tabela · T")}">${ICON('Plus', 14)}</button>
        <button class="ib sm" data-act="ToggleSidebar" title="${t("Fechar painel · Ctrl+B")}">${ICON('ChevronsLeft', 14)}</button></div>
        ${filterBar}
        <div class="pbody">
          ${groupsSec}${tablesSec}${enumsSec}${refsSec}
          <div class="grow" style="border-top:1px solid var(--edge-soft)"></div>
        </div>
        <button type="button" class="pfoot" data-act="ShowProblems" title="${t("Problemas")}">
          <span style="color:${errs ? 'var(--danger)' : warnings ? 'var(--warning)' : 'var(--ok)'};display:flex">${ICON(errs || warnings ? 'CircleX' : 'CircleCheck', 14)}</span>
          <span>${validTxt}</span><span class="grow"></span>
          <span class="cnt-mono">${this.s.schema.tables.length} · ${totalCols} · ${this.s.schema.refs.length}</span>
        </button>`;
  }

  /** O campo de filtro é recriado a cada tecla: devolve o foco e o cursor. */
  private bindSchemaFilter(el: HTMLElement): void {
    if (!this.s.schemaFilterOpen) return;
    const fi = el.querySelector('#schema-filter') as HTMLInputElement | null;
    fi?.addEventListener('input', () => {
      this.s.schemaFilter = fi.value;
      const pos = fi.selectionStart || 0;
      this.renderSidebar();
      const next = el.querySelector('#schema-filter') as HTMLInputElement | null;
      next?.focus();
      next?.setSelectionRange(pos, pos);
    });
  }

  // ───────────── Problemas ─────────────

  private problemsHtml(): string {
    const hasProb = this.ctx.chrome.errorCount() > 0 || this.s.diags.length > 0;
    const items = this.s.diags
      .map((d, i) => {
        const [ic, col] = d.severity === 'error' ? (['CircleX', 'var(--danger)'] as const)
          : d.severity === 'warning' ? (['TriangleAlert', 'var(--warning)'] as const)
          : (['Info', 'var(--faint)'] as const);
        return `<button type="button" class="prob" data-act="goto-diag" data-i="${i}"><span style="color:${col};padding-top:1px;display:flex">${ICON(ic as IconName, 14)}</span>
            <div style="min-width:0"><div class="msg">${esc(diagnosticMessage(d.message))}</div><div class="sub">${esc(this.s.title)} · ${t('linha')} ${d.range.start.line + 1}</div></div></button>`;
      })
      .join('');
    const pillStyle = hasProb
      ? 'background:color-mix(in srgb, var(--danger) 10%, transparent);color:var(--danger)'
      : '';
    return `<div class="phead">${t("Problemas")}<span class="pill" style="${pillStyle}">${this.s.diags.length}</span><span class="grow"></span>
        <button class="ib sm" data-act="ToggleSidebar" title="${t("Fechar painel · Ctrl+B")}">${ICON('ChevronsLeft', 14)}</button></div>
        <div class="pbody">
          <div class="psec" style="padding:6px 0">
            <div class="pshd"><span style="color:var(--faint);display:flex">${ICON('ChevronDown', 13)}</span><span class="mono" style="letter-spacing:0;font-weight:500">${esc(this.s.title)}</span></div>
            ${items || `<div class="pempty"><span style="color:var(--ok);display:flex">${ICON('CircleCheck', 14)}</span>${t("Nenhum problema neste arquivo")}</div>`}
          </div>
          <div class="grow" style="border-top:1px solid var(--edge-soft)"></div>
        </div>`;
  }

  showPane(p: Pane): void {
    if (this.ctx.render.leftPane() === p) {
      // clicar no painel ativo recolhe
      this.s.prefs.sidebar = false;
    } else {
      this.s.pane = p;
      this.s.prefs.sidebar = true;
      this.s.editorOpen = false;
    }
    this.ctx.prefsStore.savePrefs();
    this.ctx.sessions.saveDocSession();
    this.ctx.render.renderChrome();
  }
}
