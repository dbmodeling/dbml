/**
 * Moldura do workbench: tema, barra de título, trilhos, ilhas de ferramentas/zoom, barra de status e toast.
 */

import { WHITE, WHITE_30, WHITE_20, WHITE_75, BLACK_20, BLACK_30, getGlass, UI_BASE } from '../glass';
import { DETAIL_LEVEL } from '../card-detail';
import {
  COLLAB_LABEL,
  COLLAB_SHELL_MODE,
  CONNECTIONS_LIMITS,
  CONNECTIONS_PANE_ID,
  CONNECTIONS_UI,
  DETAIL_UI_ACT,
  ID_COLLAB_TRANSPORT_STATUS,
  ID_TOOL_COLLAB,
  RAIL_BUTTON,
  RAIL_EXPORT_BUTTONS,
  TOOLS_DOCK,
  TOOLS_ISLAND,
  TOUR_ATTR,
  TOUR_EXPORT_TARGET,
  TOUR_TARGET,
  type RailButtonId,
  type ToolsDock,
} from '../constants';
import { IconName } from '../icons';
import { isPublicDemo } from '../demo-mode';
import { t, t as translate } from '../i18n';
import { MOTION, noMotion } from '../motion';
import { formatShortcutLabel } from '../platform';
import { APP_VERSION } from '../guide';
import { esc, ICON, diagnosticLabels } from './shared';
import { effectiveCollapsed, isHorizontalDock } from './bars-layout';
import { WorkbenchPart } from './part';

/** `data-act` do botão da ilha recolhida (expande) e atributo/valor do alvo do tour no rail. */
const TOOLS_ACT_TOGGLE = 'ToolsToggleCollapsed';

/** Chevron da ilha recolhida: aponta para dentro do canvas a partir da borda onde ela está. */
const COLLAPSED_CHEVRON: Record<ToolsDock, IconName> = {
  [TOOLS_DOCK.LEFT]: 'ChevronRight',
  [TOOLS_DOCK.RIGHT]: 'ChevronLeft',
  [TOOLS_DOCK.TOP]: 'ChevronDown',
  [TOOLS_DOCK.BOTTOM]: 'ChevronUp',
};

export class ChromeView extends WorkbenchPart {
  applyTheme(): void {
    const g = getGlass(this.s.prefs.mode, this.s.prefs.uiScale * UI_BASE, this.s.prefs.translucent);
    const v: Record<string, string> = {
      white: WHITE, 'white-30': WHITE_30, 'white-20': WHITE_20, 'white-75': WHITE_75,
      'black-20': BLACK_20, 'black-30': BLACK_30,
      wall: g.wall, blur: g.blur, chrome: g.chrome, sidebar: g.sidebar, surface: g.surface, grid: g.grid, card: g.card,
      'card-translucent': g.cardTranslucent, island: g.island, edge: g.edge, 'edge-soft': g.edgeSoft,
      hover: g.hover, active: g.active, selected: g.selected, text: g.text, muted: g.textMuted,
      faint: g.textFaint, accent: g.accent, danger: g.danger, warning: g.warning, ok: g.ok, err: g.danger,
      'card-shadow': g.cardShadow, 'card-shadow-sel': g.cardShadowSelected, 'island-shadow': g.islandShadow,
      rail: g.rail, editor: g.editor, gutter: g.gutter, lnum: g.lnum, sel: g.sel, 'sel-shadow': g.selShadow,
      input: g.input, 'input-solid': g.inputSolid, 'edge-strong': g.edgeStrong, pop: g.pop, modal: g.modal,
      scrim: g.scrim, 'pop-shadow': g.popShadow, 'syn-kw': g.synKw, 'syn-type': g.synType, 'syn-attr': g.synAttr,
      'syn-num': g.synNum, 'syn-comment': g.synComment, 'syn-punct': g.synPunct,
      'rel-line': g.relLine, 'rel-stroke': g.relStroke, 'rel-label': g.relLabel,
      link: g.link, idx: g.idx, 'swatch-ring': g.swatchRing,
      ui: String(g.uiScale),
    };
    for (const k of Object.keys(v)) this.s.wb.style.setProperty('--' + k, v[k]);
    this.s.wb.classList.toggle('glass', this.s.prefs.translucent);
    this.s.wb.classList.toggle('translucent', this.s.prefs.translucent);
  }

  private tbtn(act: string, icon: IconName, tip: string, cls = '', size = 15): string {
    return `<button class="ib ${cls}" data-act="${act}" title="${esc(t(tip))}">${ICON(icon, size)}</button>`;
  }

  projectName(): string {
    if (this.s.files.length) {
      const dir = this.s.files[0].path.split(/[\\/]/).slice(-2, -1)[0];
      if (dir) return dir;
    }
    return 'dbm-proj';
  }

  renderTitlebar(): void {
    const brand = [
      'left:16%;top:18%;width:38%;height:10%;border-radius:1px 1px 0 0',
      'left:16%;top:28%;width:38%;height:20%;opacity:.5',
      'left:46%;top:52%;width:38%;height:10%;border-radius:1px 1px 0 0',
      'left:46%;top:62%;width:38%;height:20%;opacity:.5',
      'left:31%;top:48%;width:6%;height:21%',
      'left:31%;top:63%;width:15%;height:6%',
    ].map((st) => `<span style="${st}"></span>`).join('');
    const left = this.ctx.render.leftPane();
    const hasSel = this.s.selection.length > 0 || !!this.s.selectedRef || !!this.s.selectedEnum;
    const insp = this.ctx.render.inspectorVisible();
    this.s.els['titlebar'].innerHTML = `
      ${this.tbtn('ToggleSidebar', 'PanelLeft', 'Alternar painel lateral · Ctrl+B', left ? 'on' : '', 16)}
      <div class="tb-sep"></div>
      <button class="proj-btn" data-act="menu:main" title="Menu">
        <div class="brand">${brand}</div>
        <span class="pname">${esc(this.projectName())}</span>
        <span style="color:var(--faint);display:flex">${ICON('ChevronDown', 12)}</span>
      </button>
      <div class="tab"><span style="color:var(--accent);display:flex">${ICON('FileCode', 14)}</span><span class="nm">${esc(this.s.title)}</span>${this.ctx.doc.isDirty() ? `<span class="dirty" title="${t('Alterações não salvas')}"></span>` : ''}</div>
      ${this.tbtn('NewFile', 'Plus', 'Novo arquivo · Ctrl+N', 'tab-new', 14)}
      <div class="grow"></div>
      <button class="search wide" data-act="OpenPalette" ${TOUR_ATTR}="${TOUR_TARGET.SEARCH}">${ICON('Search', 14)}<span>${t("Buscar tabelas, colunas, comandos…")}</span><span class="grow"></span><span class="kbd">Ctrl K</span></button>
      <button class="search narrow" data-act="OpenPalette" ${TOUR_ATTR}="${TOUR_TARGET.SEARCH}" title="${t("Buscar tabelas, colunas, comandos · Ctrl+K")}">${ICON('Search', 15)}</button>
      <div class="tb-sep"></div>
      <div class="tb-views" ${TOUR_ATTR}="${TOUR_TARGET.VIEW_SWITCHER}">
        <button class="${left !== 'dbml' ? 'on' : ''}" data-act="ShowDiagramView" title="${t("Diagrama · Ctrl+1")}">${ICON('Workflow', 14)}</button>
        <button class="${left === 'dbml' ? 'on' : ''}" data-act="ShowSplitView" title="${t("Dividido · DBML · Ctrl+2")}">${ICON('Columns2', 14)}</button>
      </div>
      <button class="ib ${insp ? 'on' : ''}" style="margin-left:2px" data-act="ToggleInspector" title="${t("Alternar inspector · Ctrl+I")}">${ICON('PanelRight', 16)}${hasSel && !insp ? '<span class="insp-dot"></span>' : ''}</button>`;
  }

  errorCount(): number {
    return this.s.diags.filter((d) => d.severity === 'error').length;
  }

  renderRails(): void {
    const errs = this.errorCount();
    const left = this.ctx.render.leftPane();
    const dark = this.s.prefs.mode === 'dark';
    const visible = (id: RailButtonId) => this.ctx.bars.isRailVisible(id) && !(id === RAIL_BUTTON.AGENT && isPublicDemo());
    // `data-rail` guarda o ID estável do botão (o mesmo de `rail_hidden` e do Desktop)
    const rb = (id: RailButtonId, act: string, icon: IconName, tip: string, on = false, extra = '', popup = false) =>
      visible(id)
        ? `<button class="rbtn ${on ? 'on' : ''}" data-act="${act}" data-rail="${id}"${popup ? ' aria-haspopup="menu"' : ''} title="${esc(t(tip))}" aria-label="${esc(t(tip.split(' · ')[0]))}">${ICON(icon, 16)}${extra}</button>`
        : '';
    const exports = RAIL_EXPORT_BUTTONS.some(visible);
    const exportDbml = rb(RAIL_BUTTON.EXPORT_DBML, 'ExportDbml', 'FileDown', 'Exportar DBML');
    this.s.els['rail-left'].innerHTML = `
      ${rb(RAIL_BUTTON.FILES, 'ShowFiles', 'Folder', formatShortcutLabel('Arquivos · Ctrl+Shift+E'), left === 'files')}
      ${rb(RAIL_BUTTON.SCHEMA, 'ShowSchema', 'Table2', formatShortcutLabel('Tabelas · Ctrl+Shift+D'), left === 'schema')}
      ${visible(RAIL_BUTTON.CONNECT) ? `<button class="rbtn ${left === CONNECTIONS_PANE_ID ? 'on' : ''}" data-act="ShowConnections" title="${esc(t(formatShortcutLabel('Conexões · Ctrl+Shift+O')))}" aria-label="${esc(t('Conexões'))}">${ICON('Server', 16)}</button>` : ''}
      ${rb(RAIL_BUTTON.PROBLEMS, 'ShowProblems', 'TriangleAlert', formatShortcutLabel('Problemas · Ctrl+Shift+M'), left === 'problems', errs ? `<span class="rbadge">${errs}</span>` : '')}
      ${rb(RAIL_BUTTON.EDITOR, 'ToggleEditor', 'Braces', 'Editor DBML · Ctrl+E', left === 'dbml')}
      ${rb(RAIL_BUTTON.DIFF, 'ToggleDiff', 'GitCompare', 'Comparar com o git HEAD · D', this.s.diff.status !== 'off')}
      ${rb(RAIL_BUTTON.CONNECT, 'ConnectDatabase', 'Database', 'Conectar ao banco')}
      ${rb(RAIL_BUTTON.IMPORT, 'ImportSqlDdl', 'FileInput', 'Importar SQL DDL')}
      ${exports ? '<div class="rdiv" role="separator"></div>' : ''}
      ${exportDbml}
      ${rb(RAIL_BUTTON.EXPORT_CODE, 'menu:export-code', 'DatabaseZap', 'Exportar código', false, '', true)}
      ${rb(RAIL_BUTTON.EXPORT_IMAGE, 'menu:export-image', 'ImageDown', 'Exportar imagem', false, '', true)}
      ${rb(RAIL_BUTTON.AGENT, 'ToggleAgentPanel', 'WandSparkles', 'Agente ACP · Ctrl+Shift+A', this.s.acpPanel.open)}
      <div class="grow"></div>
      ${rb(RAIL_BUTTON.THEME, 'ToggleTheme', dark ? 'Moon' : 'Sun', 'Alternar tema · Ctrl+T')}
      ${rb(RAIL_BUTTON.APPEARANCE, 'menu:appearance', 'Palette', 'Aparência', false, '', true)}
      ${rb(RAIL_BUTTON.SHORTCUTS, 'ShowShortcuts', 'Keyboard', 'Atalhos de teclado · Ctrl+/')}
      ${rb(RAIL_BUTTON.PALETTE, 'OpenPalette', 'Command', 'Paleta de comandos · Ctrl+K')}`;
    // alvos do tour: o rail inteiro e, dentro dele, o botão Exportar DBML (oculto, o próprio rail
    // responde pelos dois nomes)
    const railEl = this.s.els['rail-left'];
    const exportBtn = railEl.querySelector('[data-act="ExportDbml"]');
    exportBtn?.setAttribute(TOUR_ATTR, TOUR_EXPORT_TARGET);
    railEl.setAttribute(TOUR_ATTR, exportBtn ? TOUR_TARGET.RAIL : `${TOUR_TARGET.RAIL} ${TOUR_EXPORT_TARGET}`);
  }

  renderIslands(): void {
    const tb = (act: string, icon: IconName, tip: string, cls = '') =>
      `<button class="tb ${cls}" data-act="${act}" title="${esc(t(tip))}">${ICON(icon, 16)}</button>`;
    const el = this.s.els['tools'];
    const dock = this.s.prefs.toolsDock;
    const horizontal = isHorizontalDock(dock);
    const collapsed = effectiveCollapsed(this.s.prefs.toolsCollapsed, this.s.els['surface'].getBoundingClientRect(), dock, this.s.toolsTempExpanded);
    const orientation = horizontal ? 'horizontal' : 'vertical';
    // foco na alça (ou no botão de recolher) sobrevive ao redesenho
    const focusedAct = el.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.act : undefined;
    // barra da sala ao vivo ou do Modo Foco no topo: o CSS desce a ilha encaixada no topo/direita
    this.s.wb.dataset.topBar = String(this.ctx.collab.isActive() || (this.s.focusMode && this.s.selection.length > 0));
    el.dataset.dock = dock;
    el.dataset.orientation = orientation;
    el.dataset.collapsed = String(collapsed);
    el.setAttribute('aria-orientation', orientation);
    if (collapsed) {
      const active = this.s.tool === 'hand' ? 'Hand' : 'MousePointer2';
      const label = t('Expandir ferramentas');
      el.innerHTML = `<button class="tb on tb-collapsed" data-act="${TOOLS_ACT_TOGGLE}" aria-expanded="false" aria-label="${esc(label)}" title="${esc(label)}">${ICON(active, 16)}${ICON(COLLAPSED_CHEVRON[dock], 12)}</button>`;
    } else {
      const grip = t('Mover ferramentas');
      const gripTip = t('Arraste para mover · duplo clique recolhe · Shift+setas muda a borda');
      el.innerHTML = `
      <button class="tb grip" data-act="${TOOLS_ISLAND.GRIP_ACT}" aria-label="${esc(grip)}" title="${esc(gripTip)}">${ICON(horizontal ? 'GripVertical' : 'GripHorizontal', 16)}</button>
      <div class="sep"></div>
      ${tb('ToolSelect', 'MousePointer2', 'Selecionar · V', this.s.tool === 'select' ? 'on' : '')}
      ${tb('ToolHand', 'Hand', 'Mão: mover a vista · H', this.s.tool === 'hand' ? 'on' : '')}
      <div class="sep"></div>
      <button class="tb" data-act="NewTable" title="${esc(t('Nova tabela · T'))}">${ICON('SquarePlus', 16)}</button>
      ${tb('NewEnum', 'ListPlus', 'Novo enum · E')}
      ${tb('GroupSelection', 'Group', 'Agrupar seleção · Ctrl+G')}
      <div class="sep"></div>
      ${tb('Relayout', 'LayoutGrid', 'Auto-layout · Ctrl+L')}
      ${tb('ToggleFocusMode', 'Scan', 'Modo Foco (vizinhança FK) · F', this.s.focusMode && this.s.selection.length > 0 ? 'acc' : '')}
      <button class="tb ${this.s.diff.status !== 'off' ? 'acc' : ''}" data-act="ToggleDiff" aria-pressed="${this.s.diff.status !== 'off'}" aria-label="${esc(t('Comparar com o git HEAD'))}" title="${esc(t('Comparar com o git HEAD · D'))}">${ICON('GitCompare', 16)}</button>
      ${tb('ToggleEditor', 'Braces', 'Editor DBML · Ctrl+E', this.s.editorOpen ? 'acc' : '')}
      <div class="sep"></div>
      <button id="${ID_TOOL_COLLAB}" class="tb ${this.ctx.collab.isActive() || this.ctx.collab.isPopoverOpen() ? 'acc' : ''}" data-act="ToggleCollabPopover" aria-pressed="${this.ctx.collab.isActive()}" title="${esc(t('Modo Ao Vivo (E2EE)'))}">${ICON('Radio', 16)}</button>`;
    }
    if (focusedAct === TOOLS_ISLAND.GRIP_ACT || focusedAct === TOOLS_ACT_TOGGLE) {
      el.querySelector<HTMLElement>(`[data-act="${TOOLS_ISLAND.GRIP_ACT}"], [data-act="${TOOLS_ACT_TOGGLE}"]`)?.focus();
    }
    const existingFocusBar = this.s.wb.querySelector('#focus-mode-bar');
    if (this.s.focusMode && this.s.selection.length > 0) {
      const barHtml = `<span style="font-size:11.5px;font-weight:600;color:var(--accent)">${t('Modo Foco')}</span>
        <button class="ib sm" style="width:auto;padding:0 7px;font-family:var(--mono);font-size:11px;color:var(--accent);background:color-mix(in srgb,var(--accent) 16%,transparent)" data-act="CycleFocusDepth" title="${t('Alternar 1-hop / 2-hop · Shift+F')}">${this.s.focusDepth}-hop</button>
        <button class="ib sm" style="width:auto;padding:0 6px;font-size:11px;color:var(--muted)" data-act="ToggleFocusMode" title="${t('Sair do Modo Foco · Esc')}">Esc</button>`;
      if (existingFocusBar) {
        existingFocusBar.innerHTML = barHtml;
      } else {
        const bar = document.createElement('div');
        bar.id = 'focus-mode-bar';
        bar.className = 'island';
        bar.style.cssText = 'position:absolute;top:var(--focus-bar-top,12px);left:50%;transform:translateX(-50%);z-index:20;display:flex;align-items:center;gap:8px;padding:4px 10px';
        bar.innerHTML = barHtml;
        this.s.els['surface'].appendChild(bar);
      }
    } else if (existingFocusBar) {
      existingFocusBar.remove();
    }
    this.s.els['zoomi'].innerHTML = `<button class="zbtn" data-act="ZoomOut" title="${t("Diminuir zoom · Ctrl+-")}">${ICON('Minus', 13)}</button>
      <button class="pct" data-act="FitView" title="${t("Ajustar à tela · Shift+1")}">${Math.round(this.s.zoom * 100)}%</button>
      <button class="zbtn" data-act="ZoomIn" title="${t("Aumentar zoom · Ctrl+=")}">${ICON('Plus', 13)}</button>
      <span class="zsep"></span>
      <button class="zbtn" data-act="FitView" title="${t("Ajustar à tela · Shift+1")}">${ICON('Scan', 13)}</button>
      <span class="zsep"></span>
      <button class="zbtn ${this.ctx.world.minimapShown() ? 'acc' : ''}" data-act="ToggleMinimap" title="${t("Minimapa · M")}">${ICON('Frame', 13)}</button>
      <button class="zbtn ${this.s.prefs.legend ? 'acc' : ''}" data-act="ToggleLegend" title="${t("Legenda · Ctrl+Shift+L")}">${ICON('Info', 13)}</button>`;
    this.ctx.world.renderMinimap();
  }

  private hint(): string {
    const d = this.s.drag;
    if (d?.kind === 'cards') return translate('Movendo {}', this.s.selection.join(', '));
    if (d?.kind === 'group') return translate('Movendo grupo {}', d.name);
    if (d?.kind === 'link') return translate('Relação de {}.{}: solte na tabela de destino', d.table, d.col);
    if (d?.kind === 'marquee') return translate("Selecionando: solte para selecionar as tabelas tocadas");
    if (this.s.diff.status === 'ready' && this.s.diff.database) return translate('Comparando com {}', this.s.diff.database.label);
    if (this.s.diff.status === 'ready') return translate('Comparando com o git HEAD · somente leitura');
    if (this.s.diff.status === 'loading') return translate('Carregando comparação…');
    if (this.s.selectedEnum) return translate("Enum selecionado · edite os valores no inspetor · Delete exclui o enum · Esc limpa a seleção");
    if (this.s.selectedRef) return translate("Relação selecionada · Delete remove a linha e a coluna FK · Esc limpa a seleção");
    if (this.s.selection.length > 1) return translate('{} tabelas selecionadas · Ctrl+G agrupa', this.s.selection.length);
    if (this.s.selection.length === 1) return translate("Arraste para mover a tabela · Esc limpa a seleção");
    return translate("Clique em uma tabela para inspecionar · arraste o fundo para selecionar · role para mover · Ctrl+role para zoom");
  }

  private engineHtml(): string {
    if (!this.s.engineFailed) return '';
    return `<span class="stat" role="status" data-engine-failed style="color:var(--danger)">${ICON('CircleX', 12)}${esc(t('Motor de análise parado. Recarregue a página.'))}</span>`;
  }

  /** Só aparece fora do estado `online`: edições feitas sem canal com o servidor não são gravadas. */
  private connectionHtml(): string {
    if (this.s.connection === 'online') return '';
    if (isPublicDemo()) {
      return `<span class="stat conn" role="status" data-conn="${COLLAB_SHELL_MODE.META_DEMO}">${ICON('Info', 12)}${esc(t('Demo: o que você fizer fica só neste navegador. Use Exportar DBML para guardar.'))}</span>`;
    }
    const offline = this.s.connection === 'offline';
    const label = esc(offline ? t('Sem conexão com o servidor. Edições não serão salvas.') : t('Reconectando ao servidor…'));
    // modo estreito: só o ícone, o texto inteiro fica no título e no nome acessível (#252)
    const text = this.s.narrow ? '' : label;
    return `<span class="stat conn" role="status" data-conn="${this.s.connection}" title="${label}" aria-label="${label}" style="color:var(--${offline ? 'danger' : 'warning'})">${ICON(offline ? 'CircleX' : 'TriangleAlert', 12)}${text}</span>`;
  }

  /** Estado do transporte da Sala P2P (`Direto (P2P)` · `Conectando direto…` · `Via relay`); vazio nas demais salas. */
  private transportHtml(): string {
    const status = this.ctx.collab.transportStatus();
    if (status === null) return '';
    const label = this.ctx.collab.transportStatusText() ?? '';
    return `<span class="stat transport" role="status" id="${ID_COLLAB_TRANSPORT_STATUS}" data-transport="${status}" title="${esc(t(COLLAB_LABEL.STATUS_TITLE))}">${ICON(status === 'rtc' ? 'Link2' : 'Radio', 12)}${esc(label)}</span>`;
  }

  private detailStatusHtml(): string {
    if (this.s.diff.status === 'ready') return '';
    const current = this.ctx.doc.detailLevels().default;
    const opts: ReadonlyArray<[string, string]> = [
      [DETAIL_LEVEL.FULL, 'Todas'],
      [DETAIL_LEVEL.KEYS_ONLY, 'Chaves'],
      [DETAIL_LEVEL.COLLAPSED, 'Cabeçalho'],
    ];
    const btns = opts
      .map(([lvl, label]) => `<button type="button" class="${current === lvl ? 'on' : ''}" data-act="${DETAIL_UI_ACT.SET_DIAGRAM}" data-level="${lvl}" aria-pressed="${current === lvl}">${esc(t(label))}</button>`)
      .join('');
    const gridBtn = `<button type="button" class="grid-snap-btn ${this.s.gridSnap ? 'on' : ''}" data-act="ToggleGridSnap" aria-pressed="${this.s.gridSnap}" title="${esc(t('Alinhar à grade'))}">${esc(t('Grade'))}</button>`;
    return `<span class="detail-seg status" role="group" aria-label="${esc(t('Nível de detalhe do diagrama'))}">${btns}</span>${gridBtn}`;
  }

  renderStatus(): void {
    const errs = this.errorCount();
    const dark = this.s.prefs.mode === 'dark';
    const problems = this.s.diags.filter((d) => d.severity === 'error' || d.severity === 'warning').length;
    const probTxt = diagnosticLabels(this.s.diags).status;
    const nt = this.s.schema.tables.length;
    const nr = this.s.schema.refs.length;
    const countsText = `${nt === 1 ? t('{} tabela', nt) : t('{} tabelas', nt)} · ${nr === 1 ? t('{} relação', nr) : t('{} relações', nr)}`;
    const essentials = `
      <span class="stat" data-act="ShowProblems" title="${t("Problemas")}" style="color:${errs ? 'var(--danger)' : problems ? 'var(--warning)' : 'var(--ok)'}">${ICON(problems ? 'CircleX' : 'CircleCheck', 12)}${probTxt}</span>
      <span class="cnts">${ICON('Table2', 12)}${countsText}</span>
      ${this.connectionHtml()}${this.transportHtml()}${this.engineHtml()}`;
    // modo estreito: só o essencial, sem dica, nível de detalhe, versão e tema (#252)
    if (this.s.narrow) {
      this.s.els['status'].innerHTML = `${essentials}<span class="grow"></span><span>${Math.round(this.s.zoom * 100)}%</span>`;
      return;
    }
    this.s.els['status'].innerHTML = `${essentials}
      <span class="hint">${esc(this.hint())}</span>
      ${this.detailStatusHtml()}
      <span>${Math.round(this.s.zoom * 100)}%</span><span>DBML</span><button type="button" class="ver-btn" data-act="ShowWhatsNew" title="${esc(t('Ver novidades desta versão'))}">v${APP_VERSION}</button>
      <span class="theme" data-act="ToggleTheme" title="${t("Alternar tema · Ctrl+T")}">${ICON(dark ? 'Moon' : 'Sun', 12)}${t(dark ? 'Escuro' : 'Claro')}</span>`;
  }

  toast(
    msg: string,
    options?: { durationMs?: number; actionLabel?: string; onAction?: () => void }
  ): void {
    if (this.s.destroyed) return;
    const toastEl = this.s.els['toast'];
    if (!toastEl) return;
    this.ensureToastListeners(toastEl);
    window.clearTimeout(this.s.toastTimer);
    this.s.toastActionHandler = options?.onAction ?? null;

    if (options?.actionLabel && options?.onAction) {
      toastEl.innerHTML = `<span class="toast-msg">${esc(msg)}</span><button type="button" class="btn sm toast-act" id="${CONNECTIONS_UI.TOAST_ACTION_BTN_ID}" ${CONNECTIONS_UI.TOAST_ACTION_ATTR}="1">${esc(options.actionLabel)}</button>`;
      toastEl.querySelector(`#${CONNECTIONS_UI.TOAST_ACTION_BTN_ID}`)?.addEventListener('click', () => {
        const handler = this.s.toastActionHandler;
        this.dismissToast();
        handler?.();
      });
    } else {
      toastEl.textContent = msg;
    }

    toastEl.classList.remove('out');
    toastEl.style.display = options?.actionLabel ? 'inline-flex' : 'block';
    const duration = options?.durationMs ?? CONNECTIONS_LIMITS.DEFAULT_TOAST_MS;
    this.s.toastRemainingMs = duration;
    this.s.toastHoveredOrFocused = false;
    this.scheduleToastHide(duration);
  }

  dismissToast(): void {
    const toastEl = this.s.els['toast'];
    if (!toastEl) return;
    window.clearTimeout(this.s.toastTimer);
    this.s.toastTimer = 0;
    this.s.toastRemainingMs = 0;
    this.s.toastActionHandler = null;
    toastEl.classList.add('out');
    const delay = noMotion() ? 0 : MOTION.base;
    if (delay === 0) {
      toastEl.style.display = 'none';
    } else {
      this.s.toastTimer = window.setTimeout(() => {
        toastEl.style.display = 'none';
      }, delay);
    }
  }

  private scheduleToastHide(ms: number): void {
    const toastEl = this.s.els['toast'];
    window.clearTimeout(this.s.toastTimer);
    this.s.toastDeadline = Date.now() + ms;
    this.s.toastTimer = window.setTimeout(() => {
      if (this.s.toastHoveredOrFocused) return;
      this.dismissToast();
    }, ms);
    toastEl.dataset.toastActive = '1';
  }

  private ensureToastListeners(toastEl: HTMLElement): void {
    if (toastEl.dataset.pauseBound === '1') return;
    toastEl.dataset.pauseBound = '1';
    const pause = () => {
      if (!this.s.toastTimer || this.s.toastHoveredOrFocused) return;
      this.s.toastHoveredOrFocused = true;
      this.s.toastRemainingMs = Math.max(0, this.s.toastDeadline - Date.now());
      window.clearTimeout(this.s.toastTimer);
      this.s.toastTimer = 0;
    };
    const resume = () => {
      if (!this.s.toastHoveredOrFocused) return;
      if (toastEl.matches(':hover') || toastEl.contains(document.activeElement)) return;
      this.s.toastHoveredOrFocused = false;
      const remaining = Math.max(200, this.s.toastRemainingMs);
      this.scheduleToastHide(remaining);
    };
    toastEl.addEventListener('mouseenter', pause);
    toastEl.addEventListener('focusin', pause);
    toastEl.addEventListener('mouseleave', resume);
    toastEl.addEventListener('focusout', resume);
  }
}
