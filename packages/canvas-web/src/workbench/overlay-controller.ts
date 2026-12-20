/**
 * Menus, modais, command palette, busca rápida, atalhos e troca de arquivo.
 */

import { qualifiedTableName } from '../types';
import {
  BARS_ACT,
  BARS_SUB,
  CANVAS_EDIT,
  RAIL_ALWAYS_VISIBLE,
  RAIL_ALWAYS_VISIBLE_HINT,
  RAIL_BUTTON_LABEL,
  RAIL_HIDEABLE,
  RAIL_SIDE,
  TOOLS_DOCK,
  TOOLS_ISLAND,
  type BarsSub,
} from '../constants';
import { IconName } from '../icons';
import {
  AGENT_ACTIONS, ActionId, GROUP_EXPORT_CODE, GROUP_EXPORT_IMAGE, RAIL_SIDE_ACTION, RAIL_TOGGLE_ACTION, SHORTCUT_HINTS, TOOLS_DOCK_ACTION, catalog,
} from '../actions';
import { isPublicDemo } from '../demo-mode';
import { t, t as translate } from '../i18n';
import { MOTION, noMotion } from '../motion';
import { formatShortcutKeys } from '../platform';
import { formatConnectionTarget, sortedSavedConnectionsView } from '../saved-model';
import { esc, ICON, UI_STEPS, ACTION_ICON, MAIN_MENU, MAIN_MENU_VIEW, KEEP_MENU_ATTR, EXPORT_CODE_ROWS, EXPORT_IMAGE_ROWS } from './shared';
import { WorkbenchPart } from './part';

function fuzzyMatch(haystack: string, needleLower: string): boolean {
  if (!needleLower) return true;
  let i = 0;
  for (const ch of haystack.toLowerCase()) {
    if (ch === needleLower[i]) {
      i++;
      if (i >= needleLower.length) return true;
    }
  }
  return i >= needleLower.length;
}

export class OverlayController extends WorkbenchPart {
  // ───────────────────────── menus / paleta / atalhos ─────────────────────────

  closeMenus(instant = false): void {
    this.s.wb.querySelectorAll(instant ? '.menu, .menus, .suggest' : '.menu:not(.out), .menus:not(.out), .suggest').forEach((n) => this.fadeOut(n, instant));
  }

  /** Remove uma sobreposição com saída animada (inerte enquanto some). */
  private fadeOut(n: Element, instant = false): void {
    if (instant || noMotion() || n.classList.contains('suggest')) { n.remove(); return; }
    n.classList.add('out');
    window.setTimeout(() => n.remove(), MOTION.fast);
  }

  openMenu(anchor: HTMLElement, html: string, width: number, className = ''): void {
    this.closeMenus();
    const m = document.createElement('div');
    m.className = className ? `menu ${className}` : 'menu';
    m.style.width = width + 'px';
    m.innerHTML = html;
    this.s.wb.appendChild(m);
    const r = anchor.getBoundingClientRect();
    const gap = TOOLS_ISLAND.EDGE_GAP_PX / 2;
    const margin = CANVAS_EDIT.MENU_EDGE_GAP;
    if (anchor.closest('.rail')) {
      // botão do rail: o menu abre para dentro da janela (ao lado do rail), alinhado ao botão
      const room = this.s.prefs.railSide === RAIL_SIDE.RIGHT ? r.left - gap - width : r.right + gap;
      m.style.left = Math.max(margin, Math.min(room, window.innerWidth - width - margin)) + 'px';
      m.style.top = Math.max(margin, Math.min(r.top, window.innerHeight - m.offsetHeight - margin)) + 'px';
      return;
    }
    m.style.top = Math.min(r.bottom + gap, window.innerHeight - m.offsetHeight - margin) + 'px';
    m.style.left = Math.max(margin, Math.min(r.right - width, window.innerWidth - width - margin)) + 'px';
  }

  private keysOf(id: ActionId): string {
    return catalog().find((e) => e.id === id)?.displayKeys.join(' ') || '';
  }

  miHtml(id: ActionId, label: string): string {
    return `<button class="mi" data-act="${id}">${ICON(ACTION_ICON[id] || 'Command', 14)}${esc(label)}<span class="k">${esc(this.keysOf(id))}</span></button>`;
  }

  /** Menu principal: seções à esquerda, itens da ativa ao lado e, em Exibir, o submenu Aparência em cascata. */
  mainMenu(): void {
    // reabrir após um clique dentro dele (ex.: marcar uma opção): troca no lugar, sem animar de novo
    const reopen = !!this.s.wb.querySelector('.menus:not(.out)');
    this.closeMenus(reopen);
    const labels = new Map(catalog().map((e) => [e.id, e.label]));
    const root = MAIN_MENU.map(
      ([name, icon]) =>
        `<button class="mi ${name === this.s.menuSub ? 'on' : ''}" data-act="menu-sub" data-sub="${name}">${ICON(icon, 14)}${t(name)}<span class="k">${ICON('ChevronRight', 13)}</span></button>`
    ).join('');
    const exibir = this.s.menuSub === MAIN_MENU_VIEW;
    const barsRow = exibir
      ? `<button class="mi ${this.s.menuBars ? 'on' : ''}" data-act="${BARS_ACT.OPEN_MENU}" aria-haspopup="menu" aria-expanded="${this.s.menuBars}">${ICON('SlidersHorizontal', 14)}${t('Aparência')}<span class="k">${ICON('ChevronRight', 13)}</span></button><hr>`
      : '';
    const items = (MAIN_MENU.find((m) => m[0] === this.s.menuSub) || MAIN_MENU[0])[2]
      .filter((id) => !(isPublicDemo() && AGENT_ACTIONS.includes(id)))
      .map((id) => this.miHtml(id, labels.get(id) || id))
      .join('');
    const bars = exibir && this.s.menuBars ? this.barsMenuHtml() : '';
    const m = document.createElement('div');
    m.className = 'menus';
    m.innerHTML = `<div class="menu" style="width:220px">${root}<hr>
        <button class="mi" data-act="OpenPalette">${ICON('Command', 14)}${t('Paleta de comandos')}<span class="k">Ctrl K</span></button>
        <button class="mi" data-act="ShowShortcuts">${ICON('Keyboard', 14)}${t('Atalhos de teclado')}<span class="k">Ctrl /</span></button>
        <button class="mi" data-act="ShowTour">${ICON('Info', 14)}${t('Tour guiado')}</button>
        <button class="mi" data-act="ShowWhatsNew">${ICON('WandSparkles', 14)}${t('O que há de novo')}</button>
        <button class="mi" data-act="OpenSample">${ICON('FileCode', 14)}${t('Ver exemplo')}</button>
        <button class="mi" data-act="ReportIssue">${ICON('TriangleAlert', 14)}${t('Reportar problema')}</button></div>
      <div class="menu" style="width:280px">${barsRow}${items}</div>${bars}`;
    if (reopen) m.querySelectorAll('.menu').forEach((n) => n.classList.add('noanim'));
    this.s.wb.appendChild(m);
  }

  /** Item de rádio/caixa do submenu Aparência: `aria-checked` reflete a preferência atual. */
  private checkItem(act: string, label: string, checked: boolean, radio: boolean, extra = ''): string {
    return `<button class="mi" role="${radio ? 'menuitemradio' : 'menuitemcheckbox'}" aria-checked="${checked}" data-act="${act}"${extra}><span class="mk" aria-hidden="true">${checked ? (radio ? '•' : '✓') : ''}</span>${esc(label)}</button>`;
  }

  private subRow(sub: BarsSub, label: string): string {
    const on = this.s.menuBarsSub === sub;
    return `<button class="mi ${on ? 'on' : ''}" data-act="${BARS_ACT.OPEN_SUB}" data-sub3="${sub}" aria-haspopup="menu" aria-expanded="${on}">${esc(label)}<span class="k">${ICON('ChevronRight', 13)}</span></button>`;
  }

  /** Exibir → Aparência: lado do rail, borda das ferramentas, recolher, botões do rail e restaurar. */
  private barsMenuHtml(): string {
    const p = this.s.prefs;
    const radio = (act: ActionId, label: string, checked: boolean) => this.checkItem(act, label, checked, true, KEEP_MENU_ATTR);
    let third = '';
    if (this.s.menuBarsSub === BARS_SUB.RAIL_SIDE) {
      third = [
        radio(RAIL_SIDE_ACTION[RAIL_SIDE.LEFT], t('Esquerda'), p.railSide === RAIL_SIDE.LEFT),
        radio(RAIL_SIDE_ACTION[RAIL_SIDE.RIGHT], t('Direita'), p.railSide === RAIL_SIDE.RIGHT),
      ].join('');
    } else if (this.s.menuBarsSub === BARS_SUB.TOOLS_DOCK) {
      third = ([
        [TOOLS_DOCK.LEFT, 'Esquerda'], [TOOLS_DOCK.RIGHT, 'Direita'], [TOOLS_DOCK.TOP, 'Topo'], [TOOLS_DOCK.BOTTOM, 'Base'],
      ] as const).map(([dock, label]) => radio(TOOLS_DOCK_ACTION[dock], t(label), p.toolsDock === dock)).join('');
    } else if (this.s.menuBarsSub === BARS_SUB.RAIL_BUTTONS) {
      const hidden = p.railHidden as readonly string[];
      third = RAIL_HIDEABLE
        .map((id) => this.checkItem(RAIL_TOGGLE_ACTION[id], t(RAIL_BUTTON_LABEL[id]), !hidden.includes(id), false, KEEP_MENU_ATTR))
        .join('') + '<hr>' + RAIL_ALWAYS_VISIBLE
        .map((id) => `<button class="mi" role="menuitemcheckbox" aria-checked="true" aria-disabled="true" disabled data-rail-fixed="${id}"><span class="mk" aria-hidden="true">✓</span>${esc(t(RAIL_BUTTON_LABEL[id]))}<span class="k">${esc(t(RAIL_ALWAYS_VISIBLE_HINT))}</span></button>`)
        .join('');
    }
    return `<div class="menu" style="width:250px" role="menu" aria-label="${esc(t('Aparência'))}">
        ${this.subRow(BARS_SUB.RAIL_SIDE, t('Posição da barra de atividades'))}
        ${this.subRow(BARS_SUB.TOOLS_DOCK, t('Posição das ferramentas'))}
        ${this.checkItem('ToolsToggleCollapsed', t('Recolher ferramentas'), p.toolsCollapsed, false, KEEP_MENU_ATTR)}<hr>
        ${this.subRow(BARS_SUB.RAIL_BUTTONS, t('Botões da barra de atividades'))}<hr>
        <button class="mi" data-act="RestoreBarsLayout"${KEEP_MENU_ATTR}>${ICON('RefreshCw', 14)}${t('Restaurar layout padrão')}</button>
      </div>${third ? `<div class="menu" style="width:230px" role="menu">${third}</div>` : ''}`;
  }

  appearanceMenu(): void {
    // reabrir após um clique dentro dele: troca no lugar, sem sair e entrar de novo
    const reopen = !!this.s.wb.querySelector('.menu.app');
    this.closeMenus(reopen);
    const p = this.s.prefs;
    const sc = (v: number) => Math.abs(p.uiScale - v) < 0.05;
    const tgl = (act: string, on: boolean, name: string, desc: string) =>
      `<button class="tgl ${on ? 'on' : ''}" data-act="${act}" data-keep="1"><span class="tx"><span>${name}</span><small>${desc}</small></span><span class="sw2"><i></i></span></button>`;
    const m = document.createElement('div');
    m.className = 'menu app ui' + (reopen ? ' noanim' : '');
    m.innerHTML = `
      <div class="blk"><div class="ilabel">${t('TEMA')}<span class="cnt-mono">Ctrl T</span></div>
        <div class="seg" style="grid-template-columns:1fr 1fr">
          ${([['light', 'Claro'], ['dark', 'Escuro']] as const).map(([mode, label]) => `<button class="${p.mode === mode ? 'on' : ''}" data-act="set-mode" data-mode="${mode}" data-keep="1">${t(label)}</button>`).join('')}</div>
</div>
      <div class="blk"><div class="ilabel">${t('IDIOMA')}</div>
        <div class="seg" style="grid-template-columns:1fr 1fr">
          <button class="${p.lang === 'pt-BR' ? 'on' : ''}" data-act="set-lang" data-lang="pt-BR" data-keep="1">Português</button>
          <button class="${p.lang === 'en' ? 'on' : ''}" data-act="set-lang" data-lang="en" data-keep="1">English</button></div></div>
      <div class="blk"><div class="ilabel">${t('ESCALA DA UI')}<span class="cnt-mono">Ctrl Shift = / -</span></div>
        <div class="seg" style="grid-template-columns:1fr 1fr 1fr">${UI_STEPS.map((s) => `<button class="${sc(s) ? 'on' : ''}" data-act="set-ui" data-ui="${s}" data-keep="1">${Math.round(s * 100)}%</button>`).join('')}</div></div>
      <div class="blk"><div class="ilabel" style="padding:0 8px 4px">${t('PAINÉIS')}</div>
        ${tgl('ToggleAutoCollapseInspector', p.autoHide, t('Recolher inspetor automaticamente'), t('Oculta quando nada está selecionado'))}</div>`;
    this.s.wb.appendChild(m);
  }

  /** Popover sob o botão: exportar código (linhas de 32px) ou imagem (44px com descrição). */
  exportMenu(anchor: HTMLElement, kind: 'code' | 'image'): void {
    const code = kind === 'code';
    const rows = code
      ? EXPORT_CODE_ROWS.map(
          ([id, n, ext]) => `<button class="mi" data-act="${id}">${ICON(id === 'ExportMermaid' ? 'GitFork' : 'Database', 14)}${n}<span class="ext">${ext}</span></button>`
        )
      : EXPORT_IMAGE_ROWS.map(
          ([id, n, d, ext]) => `<button class="mi image-option" data-act="${id}"><span class="image-icon">${ICON(ACTION_ICON[id] || 'Image', 16)}</span><span class="two"><span>${translate(n)}</span><small>${translate(d)}</small></span><span class="ext">${ext}</span></button>`
        );
    const on = this.s.prefs.sqlRecords;
    const options = code
      ? `<hr><button class="mi" role="menuitemcheckbox" aria-checked="${on}" data-act="ToggleSqlRecords">${ICON('Database', 14)}${translate('Incluir dados de exemplo (Records)')}<span class="k" aria-hidden="true">${on ? '✓' : ''}</span></button>`
      : '';
    this.openMenu(anchor, `<div class="lb">${t(code ? GROUP_EXPORT_CODE : GROUP_EXPORT_IMAGE).toUpperCase()}</div>${rows.join('')}${options}`, Math.min(290, window.innerWidth - 16), code ? '' : 'image-menu');
  }

  tableGroupMenu(anchor: HTMLElement, table: string): void {
    const rows = this.s.schema.groups
      .map((gr) => {
        const col = this.s.scene?.groups.find((x) => x.name === gr.name)?.color || 'var(--accent)';
        return `<button class="mi" data-act="assign-group" data-table="${esc(table)}" data-group="${esc(gr.name)}"><span style="color:${col};display:flex">${ICON('Layers', 14)}</span>${esc(gr.name)}</button>`;
      })
      .join('');
    this.openMenu(
      anchor,
      `${rows}${rows ? '<hr>' : ''}<button class="mi" data-act="GroupSelection">${ICON('Plus', 14)}${translate("Criar grupo")}<span class="k">Ctrl G</span></button><button class="mi" data-act="UngroupSelection">${ICON('X', 14)}${translate("Sem grupo")}<span class="k">Ctrl Shift G</span></button>`,
      Math.max(anchor.offsetWidth, 180)
    );
  }

  /** `stacked` abre sobre o modal atual em vez de substituí-lo (a paleta sobre o diálogo de conexão). */
  modal(inner: string, cls = '', bgCls = '', stacked = false): HTMLElement {
    if (!stacked) this.closeModal();
    const bg = document.createElement('div');
    bg.className = 'modal-bg ' + bgCls;
    bg.dataset.modal = '1';
    if (stacked) bg.dataset.stacked = '1';
    bg.innerHTML = `<div class="modal ${cls}">${inner}</div>`;
    bg.addEventListener('mousedown', (e) => {
      if (e.target !== bg) return;
      if (stacked) this.closePalette();
      else this.closeModal();
    });
    this.s.wb.appendChild(bg);
    return bg;
  }

  closeModal(): void {
    this.s.wb.querySelectorAll('[data-modal]:not(.out)').forEach((n) => this.fadeOut(n));
    this.s.paletteOpen = false;
    this.s.quickSearchOpen = false;
    this.s.shortcutsOpen = false;
    this.s.whatsNewOpen = false;
  }

  /** Fecha a paleta; se ela está sobre o diálogo de conexão, só ela sai e o diálogo continua. */
  closePalette(): void {
    const stacked = this.s.wb.querySelector<HTMLElement>('[data-stacked]:not(.out)');
    if (!stacked) { this.closeModal(); return; }
    this.s.paletteOpen = false;
    this.fadeOut(stacked);
  }

  confirmSwitchFile(path: string): void {
    const bg = this.modal(`
      <div style="padding:18px;display:flex;flex-direction:column;gap:14px">
        <div style="font-weight:600;font-size:15px">${translate("Alterações não salvas")}</div>
        <div style="font-size:13px;color:var(--muted)">${translate('Deseja salvar as alterações feitas em "{}"?', esc(this.s.title))}</div>
        <div style="display:flex;justify-content:flex-end;gap:8px">
          <button class="btn ghost" id="dlg-cancel">${translate("Cancelar")}</button>
          <button class="btn" id="dlg-discard" ${this.s.canDiscard ? '' : 'disabled'}>${translate("Descartar alterações")}</button>
          <button class="btn primary" id="dlg-save">${translate("Salvar")}</button>
        </div>
      </div>`, 'w560', 'mid');
    bg.querySelector('#dlg-cancel')?.addEventListener('click', () => this.closeModal());
    bg.querySelector('#dlg-discard')?.addEventListener('click', async () => {
      const revert = this.s.savedSource;
      this.closeModal();
      if (revert !== this.s.source) {
        this.ctx.doc.applyPatch(this.ctx.doc.fullReplace(revert));
      }
      if (!await this.ctx.doc.saveDocument()) return;
      try { await this.ctx.doc.saveLayout(); } catch (error) { this.ctx.doc.layoutFailed(error, true); return; }
      await this.ctx.doc.openProjectFile(path);
    });
    bg.querySelector('#dlg-save')?.addEventListener('click', async () => {
      if (!await this.ctx.doc.saveDocument() || this.ctx.doc.isDirty()) return;
      try { await this.ctx.doc.saveLayout(); } catch (error) { this.ctx.doc.layoutFailed(error, true); return; }
      this.closeModal();
      await this.ctx.doc.openProjectFile(path);
    });
  }

  openPalette(): void {
    this.ctx.connections.ensureLoaded();
    this.s.paletteQuery = '';
    this.s.paletteIdx = 0;
    const bg = this.modal(
      `<div class="mbar">${ICON('Search', 15)}<input id="pal-q" placeholder="${translate('Buscar tabelas, colunas, comandos…')}" autocomplete="off"><span class="esc">Esc</span></div>
       <div class="list" id="pal-list"></div>
       <div class="mfoot"><span>${translate("↑↓ navegar")}</span><span>${translate("↵ executar")}</span><span>${translate("Esc fechar")}</span><span class="grow"></span><span id="pal-n"></span></div>`,
      '', '', !!this.ctx.connectDb.connectDialogOpen()
    );
    this.s.paletteOpen = true; // depois de modal(), que zera os flags
    const q = bg.querySelector('#pal-q') as HTMLInputElement;
    const draw = () => {
      const items = this.paletteItems();
      this.s.paletteIdx = Math.min(this.s.paletteIdx, Math.max(items.length - 1, 0));
      let last = '';
      (bg.querySelector('#pal-list') as HTMLElement).innerHTML = items
        .map((a, i) => {
          const head = a.group !== last ? `<div class="grp">${esc(a.group)}</div>` : '';
          last = a.group;
          const ic: IconName = a.connectionId ? 'Server' : a.table ? 'Table2' : ACTION_ICON[a.id] || 'Command';
          const detail = a.detail ? `<span class="mono" style="margin-left:auto;font-size:11px;color:var(--faint)">${esc(a.detail)}</span>` : '';
          return `${head}<div class="it ${i === this.s.paletteIdx ? 'on' : ''}" data-act="palette-run" data-index="${i}">${ICON(ic, 14)}<span>${esc(a.label)}</span>${detail}<span class="keys">${a.displayKeys.map((k) => `<kbd>${k}</kbd>`).join('')}</span></div>`;
        })
        .join('');
      (bg.querySelector('#pal-n') as HTMLElement).textContent = `${t('{} resultados', items.length)}`;
      (bg.querySelector('.it.on') as HTMLElement | null)?.scrollIntoView({ block: 'nearest' });
    };
    q.addEventListener('input', () => { this.s.paletteQuery = q.value; this.s.paletteIdx = 0; draw(); });
    q.addEventListener('keydown', (e) => {
      const items = this.paletteItems();
      if (e.key === 'ArrowDown') { this.s.paletteIdx = Math.min(this.s.paletteIdx + 1, items.length - 1); draw(); e.preventDefault(); }
      else if (e.key === 'ArrowUp') { this.s.paletteIdx = Math.max(this.s.paletteIdx - 1, 0); draw(); e.preventDefault(); }
      else if (e.key === 'Enter') { const a = items[this.s.paletteIdx]; this.closePalette(); if (a) this.runPaletteItem(a); e.preventDefault(); }
      else if (e.key === 'Escape') { this.closePalette(); e.stopPropagation(); }
    });
    draw();
    q.focus();
  }

  /** Picker dedicado "Conectar a…" com busca fuzzy por nome, grupo e host. */
  openConnectToPalette(): void {
    this.ctx.connections.ensureLoaded();
    let query = '';
    let idx = 0;
    const bg = this.modal(
      `<div class="mbar">${ICON('PlugZap', 15)}<input id="pal-conn-q" placeholder="${translate('Conectar a…')}" autocomplete="off"><span class="esc">Esc</span></div>
       <div class="list" id="pal-conn-list"></div>
       <div class="mfoot"><span>${translate("↑↓ navegar")}</span><span>${translate("↵ executar")}</span><span>${translate("Esc fechar")}</span><span class="grow"></span><span id="pal-conn-n"></span></div>`,
      '', '', false
    );
    this.s.paletteOpen = true;
    const q = bg.querySelector('#pal-conn-q') as HTMLInputElement;
    const filtered = () => this.connectToPaletteItems(query);
    const draw = () => {
      const items = filtered();
      idx = Math.min(idx, Math.max(items.length - 1, 0));
      const listEl = bg.querySelector('#pal-conn-list') as HTMLElement;
      listEl.innerHTML = items.length
        ? items
            .map(
              (it, i) => `<div class="it ${i === idx ? 'on' : ''}" data-conn-pick="${i}">
                ${ICON('Server', 14)}
                <span>${esc(it.name)}</span>
                ${it.groupName ? `<span class="pill">${esc(it.groupName)}</span>` : ''}
                <span class="mono" style="margin-left:auto;font-size:11px;color:var(--faint)">${esc(it.target)}</span>
              </div>`
            )
            .join('')
        : `<div class="pempty">${esc(t('Nenhuma conexão salva ainda.'))}</div>`;
      listEl.querySelectorAll<HTMLElement>('[data-conn-pick]').forEach((row) => {
        row.addEventListener('click', () => {
          const picked = items[Number(row.dataset.connPick)];
          this.closeModal();
          if (picked) void this.ctx.connections.connectSavedConnection(picked.id);
        });
      });
      (bg.querySelector('#pal-conn-n') as HTMLElement).textContent = `${t('{} resultados', items.length)}`;
      (bg.querySelector('.it.on') as HTMLElement | null)?.scrollIntoView({ block: 'nearest' });
    };
    q.addEventListener('input', () => { query = q.value; idx = 0; draw(); });
    q.addEventListener('keydown', (e) => {
      const items = filtered();
      if (e.key === 'ArrowDown') { idx = Math.min(idx + 1, items.length - 1); draw(); e.preventDefault(); }
      else if (e.key === 'ArrowUp') { idx = Math.max(idx - 1, 0); draw(); e.preventDefault(); }
      else if (e.key === 'Enter') { const picked = items[idx]; this.closeModal(); if (picked) void this.ctx.connections.connectSavedConnection(picked.id); e.preventDefault(); }
      else if (e.key === 'Escape') { this.closeModal(); e.stopPropagation(); }
    });
    draw();
    q.focus();
  }

  connectToPaletteItems(query: string): Array<{ id: string; name: string; groupName: string; target: string }> {
    const q = query.trim().toLowerCase();
    const view = sortedSavedConnectionsView(this.s.wasm, this.s.connectionsData);
    const all: Array<{ id: string; name: string; groupName: string; target: string }> = [];
    for (const g of view.groups) {
      for (const c of g.connections) {
        all.push({ id: c.id, name: c.name, groupName: g.group.name, target: formatConnectionTarget(c) });
      }
    }
    for (const c of view.ungrouped) {
      all.push({ id: c.id, name: c.name, groupName: '', target: formatConnectionTarget(c) });
    }
    if (!q) return all;
    return all.filter(
      (it) => fuzzyMatch(it.name, q) || (it.groupName && fuzzyMatch(it.groupName, q)) || fuzzyMatch(it.target, q)
    );
  }

  paletteItems() {
    const q = this.s.paletteQuery.trim().toLowerCase();
    const hasUnsavedOrigin = !!this.s.docOrigin?.unsavedParams;
    const hasSavedOrigin = !!this.s.docOrigin?.connectionId;
    const commands = catalog().filter(
      (a) =>
        (this.s.selectedRef || (a.id !== 'ToggleEdgeStraight' && a.id !== 'ResetEdgeCurve')) &&
        a.id !== 'OpenPalette' &&
        !(isPublicDemo() && AGENT_ACTIONS.includes(a.id)) &&
        (a.id !== 'ToggleConnectPassword' || !!this.ctx.connectDb.connectDialogOpen()) &&
        (a.id !== 'SaveCurrentConnection' || hasUnsavedOrigin) &&
        (a.id !== 'ReimportFromOrigin' || hasSavedOrigin) &&
        (a.id !== 'CompareWithOrigin' || hasSavedOrigin) &&
        (!q || fuzzyMatch(a.label, q) || fuzzyMatch(a.group, q))
    );
    const tables = q
      ? this.s.schema.tables.flatMap((table) => {
          const name = qualifiedTableName(table);
          const items = [
            { label: name, group: translate('Tabelas'), table: name },
            ...table.columns.map((col) => ({ label: `${name}.${col.name}`, group: translate('Colunas'), table: name })),
          ];
          return items
            .filter((item) => fuzzyMatch(item.label, q))
            .map((item) => ({ ...item, id: '' as ActionId, displayKeys: [] as string[], connectionId: '', detail: '' }));
        })
      : [];
    const savedConns = q
      ? this.connectToPaletteItems(q).map((c) => ({
          id: '' as ActionId,
          table: '',
          connectionId: c.id,
          label: c.name,
          group: translate('Conexões'),
          displayKeys: [] as string[],
          detail: c.groupName ? `${c.groupName} · ${c.target}` : c.target,
        }))
      : [];
    return [
      ...commands.map((a) => ({ ...a, table: '', connectionId: '', detail: '' })),
      ...savedConns,
      ...tables,
    ];
  }

  runPaletteItem(item: { id: ActionId; table: string; connectionId?: string }): void {
    if (item.connectionId) {
      void this.ctx.connections.connectSavedConnection(item.connectionId);
    } else if (item.table) {
      this.s.selectedEnum = null;
      this.ctx.canvas.focusTable(item.table);
    } else {
      this.ctx.actions.runAction(item.id);
    }
  }

  openQuickSearch(): void {
    this.s.quickSearchQuery = '';
    this.s.quickSearchIdx = 0;
    const bg = this.modal(
      `<div class="mbar">${ICON('Search', 15)}<input id="qs-q" placeholder="${translate('Buscar tabelas, colunas, tipos, enums…')}" autocomplete="off"><span class="esc">Esc</span></div>
       <div class="list" id="qs-list"></div>
       <div class="mfoot"><span>${translate("↑↓ navegar")}</span><span>${translate("↵ ir para")}</span><span>${translate("Esc fechar")}</span><span class="grow"></span><span id="qs-n"></span></div>`
    );
    this.s.quickSearchOpen = true;
    const q = bg.querySelector('#qs-q') as HTMLInputElement;
    const draw = () => {
      const items = this.quickSearchItems();
      this.s.quickSearchIdx = Math.min(this.s.quickSearchIdx, Math.max(items.length - 1, 0));
      (bg.querySelector('#qs-list') as HTMLElement).innerHTML = items
        .map((it, i) => {
          const ic: IconName = it.kind === 'table' ? 'Table2' : it.kind === 'enum' ? 'List' : 'Columns2';
          const badge = it.kind === 'table' ? 'TABLE' : it.kind === 'enum' ? 'ENUM' : 'COL';
          return `<div class="it ${i === this.s.quickSearchIdx ? 'on' : ''}" data-act="quick-search-run" data-index="${i}">
            ${ICON(ic, 14)}
            <span class="mono" style="flex:1;overflow:hidden;text-overflow:ellipsis">${esc(it.label)}</span>
            <span class="mono" style="font-size:11px;color:var(--faint)">${esc(it.detail)}</span>
            <span class="pill" style="font-family:var(--mono);font-size:9.5px">${badge}</span>
          </div>`;
        })
        .join('');
      (bg.querySelector('#qs-n') as HTMLElement).textContent = `${t('{} resultados', items.length)}`;
      (bg.querySelector('.it.on') as HTMLElement | null)?.scrollIntoView({ block: 'nearest' });
    };
    q.addEventListener('input', () => { this.s.quickSearchQuery = q.value; this.s.quickSearchIdx = 0; draw(); });
    q.addEventListener('keydown', (e) => {
      const items = this.quickSearchItems();
      if (e.key === 'ArrowDown') { this.s.quickSearchIdx = Math.min(this.s.quickSearchIdx + 1, items.length - 1); draw(); e.preventDefault(); }
      else if (e.key === 'ArrowUp') { this.s.quickSearchIdx = Math.max(this.s.quickSearchIdx - 1, 0); draw(); e.preventDefault(); }
      else if (e.key === 'Enter') { const it = items[this.s.quickSearchIdx]; this.closeModal(); if (it) this.runQuickSearchItem(it); e.preventDefault(); }
      else if (e.key === 'Escape') this.closeModal();
    });
    draw();
    q.focus();
  }

  quickSearchItems(): Array<{ kind: 'table' | 'column' | 'enum'; table?: string; column?: string; enumName?: string; label: string; detail: string; score: number }> {
    const q = this.s.quickSearchQuery.trim().toLowerCase();
    const scoreOf = (cand: string): number | null => {
      const c = cand.toLowerCase();
      if (c === q) return 0;
      if (c.startsWith(q)) return 1;
      if (c.includes(q)) return 2;
      let qi = 0;
      for (const ch of c) {
        if (ch === q[qi]) {
          qi++;
          if (qi >= q.length) return 3;
        }
      }
      return null;
    };
    if (!q) {
      return [
        ...this.s.schema.tables.map((tb) => {
          const qn = qualifiedTableName(tb);
          return { kind: 'table' as const, table: qn, label: qn, detail: `${tb.columns.length} cols`, score: 0 };
        }),
        ...(this.s.scene?.enums || []).map((ev) => ({
          kind: 'enum' as const, enumName: ev.name, label: ev.name, detail: `${ev.values.length} values`, score: 0,
        })),
      ].slice(0, 60);
    }
    const out: Array<{ kind: 'table' | 'column' | 'enum'; table?: string; column?: string; enumName?: string; label: string; detail: string; score: number; typeOnly: number }> = [];
    for (const tb of this.s.schema.tables) {
      const qn = qualifiedTableName(tb);
      const ts = [scoreOf(tb.name), scoreOf(qn)].filter((x): x is number => x !== null);
      if (ts.length) {
        out.push({ kind: 'table', table: qn, label: qn, detail: `${tb.columns.length} cols`, score: Math.min(...ts), typeOnly: 0 });
      }
      for (const c of tb.columns) {
        const full = `${qn}.${c.name}`;
        const ns = [scoreOf(c.name), scoreOf(full)].filter((x): x is number => x !== null);
        const tys = scoreOf(c.ty);
        const nameScore = ns.length ? Math.min(...ns) : null;
        const best = nameScore !== null ? nameScore : (tys !== null ? Math.min(3, tys + 1) : null);
        if (best !== null) {
          out.push({ kind: 'column', table: qn, column: c.name, label: full, detail: c.ty, score: best, typeOnly: nameScore === null ? 1 : 0 });
        }
      }
    }
    for (const ev of this.s.scene?.enums || []) {
      const es = scoreOf(ev.name);
      if (es !== null) {
        out.push({ kind: 'enum', enumName: ev.name, label: ev.name, detail: `${ev.values.length} values`, score: es, typeOnly: 0 });
      }
    }
    const rank = { table: 0, enum: 1, column: 2 } as const;
    out.sort((a, b) => a.score - b.score || a.typeOnly - b.typeOnly || rank[a.kind] - rank[b.kind] || a.label.localeCompare(b.label));
    return out.slice(0, 60);
  }

  runQuickSearchItem(it: { kind: 'table' | 'column' | 'enum'; table?: string; column?: string; enumName?: string }): void {
    if (it.kind === 'table' && it.table) this.ctx.canvas.focusTable(it.table);
    else if (it.kind === 'column' && it.table && it.column) this.ctx.canvas.focusTable(it.table, it.column);
    else if (it.kind === 'enum' && it.enumName) this.ctx.canvas.focusEnum(it.enumName);
  }

  openShortcuts(): void {
    const bg = this.modal(
      `<div class="shd">${`<span style="color:var(--accent);display:flex">${ICON('Keyboard', 16)}</span>`}<span class="tt">${translate("Atalhos de teclado")}</span><span class="grow"></span>
         <input id="sc-q" placeholder="${translate("Filtrar atalhos")}" autocomplete="off"><button class="ib" id="sc-x" title="${t("Fechar")}">${ICON('X', 15)}</button></div>
       <div class="shc" id="sc-body"></div>`,
      'w800',
      'mid'
    );
    this.s.shortcutsOpen = true;
    const draw = (q: string) => {
      const cols: string[][] = [[], []];
      const groups = new Map<string, string>();
      const entries = [
        ...catalog(),
        ...SHORTCUT_HINTS.map((h) => ({
          group: translate(h.group),
          label: translate(h.label),
          displayKeys: formatShortcutKeys(h.displayKeys),
        })),
      ];
      for (const a of entries) {
        if (!a.displayKeys.length || (q && !a.label.toLowerCase().includes(q) && !a.group.toLowerCase().includes(q))) continue;
        groups.set(a.group, (groups.get(a.group) || '') +
          `<div class="sr"><span>${esc(a.label)}</span>${a.displayKeys.map((k) => `<kbd>${k}</kbd>`).join('')}</div>`);
      }
      const total = [...groups.values()].reduce((n, h) => n + h.split('class="sr"').length, 0);
      let acc = 0;
      for (const [g, h] of groups) {
        cols[acc < total / 2 ? 0 : 1].push(`<div class="gt">${esc(g)}</div>${h}`);
        acc += h.split('class="sr"').length;
      }
      (bg.querySelector('#sc-body') as HTMLElement).innerHTML = cols.map((c) => `<div>${c.join('')}</div>`).join('');
    };
    draw('');
    const input = bg.querySelector('#sc-q') as HTMLInputElement;
    input.addEventListener('input', () => draw(input.value.trim().toLowerCase()));
    (bg.querySelector('#sc-x') as HTMLButtonElement).addEventListener('click', () => this.closeModal());
    input.focus();
  }
}
