/**
 * Menu do botão direito do canvas (tabela e fundo), também aberto pelo teclado (tecla Menu ou
 * Shift+F10) e navegável com setas, Home/End, Enter e Esc. O menu das relações continua em
 * `InputController`.
 */

import { ActionId, catalog } from '../actions';
import { CANVAS_EDIT } from '../constants';
import { t } from '../i18n';
import { cssQ } from '../motion';
import { ACTION_ICON, ICON, esc } from './shared';
import { WorkbenchPart } from './part';

/** Itens do menu: ação do catálogo ou separador (`null`). */
type MenuEntry = ActionId | null;

/** Alvo do menu: tabela(s), fundo, etiqueta de grupo expandido ou bloco de grupo recolhido. */
type MenuKind = 'table' | 'canvas' | 'group' | 'block';

/** Ações de recolher/expandir; nenhum menu de grupo ou bloco tem "Excluir" (tabelas escondidas). */
const GROUP_ENTRIES: readonly MenuEntry[] = ['ToggleGroupCollapse', null, 'CollapseAllGroups', 'ExpandAllGroups'];

const KEY = { UP: 'ArrowUp', DOWN: 'ArrowDown', HOME: 'Home', END: 'End', ESCAPE: 'Escape', TAB: 'Tab' } as const;

/** Regiões flutuantes do canvas que mantêm o menu nativo do navegador. */
const NATIVE_MENU_AREAS = '.island, .legend, .minimap, .empty, .card[data-enum]';

export class ContextMenuController extends WorkbenchPart {
  /** `contextmenu` do mouse no canvas; `false` quando o evento não é nosso (relações, ilhas, enums). */
  onContextMenu(e: MouseEvent): boolean {
    if (this.s.diff.status !== 'off') return false;
    const target = e.target as Element;
    if (target.closest(NATIVE_MENU_AREAS)) return false;
    // a mesma tecla de menu já abriu o menu: o evento do navegador não abre outro por cima
    if (performance.now() - this.s.contextMenuKeyAt < CANVAS_EDIT.KEY_MENU_DEDUP_MS) {
      e.preventDefault();
      return true;
    }
    e.preventDefault();
    const block = target.closest<HTMLElement>('[data-block]');
    if (block) {
      if (!this.s.selectedBlocks.includes(block.dataset.block!)) this.ctx.groups.selectBlock(block.dataset.block!, false);
      this.ctx.render.scheduleRender();
      this.show('block', e.clientX, e.clientY);
      return true;
    }
    const label = target.closest<HTMLElement>('.gl[data-group]');
    if (label) {
      this.ctx.groups.selectGroupTables(label.dataset.group!);
      this.ctx.render.scheduleRender();
      this.show('group', e.clientX, e.clientY);
      return true;
    }
    const card = target.closest<HTMLElement>('.card[data-table]');
    if (card) this.selectForMenu(card.dataset.table!);
    this.show(card ? 'table' : 'canvas', e.clientX, e.clientY);
    return true;
  }

  /** Tecla Menu / Shift+F10: abre o menu junto da tabela focada ou selecionada (ou no fundo). */
  openAtSelection(): void {
    if (this.s.diff.status !== 'off') return;
    this.s.contextMenuKeyAt = performance.now();
    const ae = document.activeElement as HTMLElement | null;
    const focused = ae?.closest<HTMLElement>('.card[data-table]');
    if (focused && !this.s.selection.includes(focused.dataset.table!)) this.selectForMenu(focused.dataset.table!);
    const first = this.s.selection[0];
    const focusedBlock = ae?.closest<HTMLElement>('[data-block]')?.dataset.block;
    if (focusedBlock && !this.s.selectedBlocks.includes(focusedBlock)) this.ctx.groups.selectBlock(focusedBlock, false);
    const blockName = focusedBlock ?? (first ? undefined : this.s.selectedBlocks[0]);
    if (blockName) {
      const el = this.s.els['world'].querySelector<HTMLElement>(`[data-block="${cssQ(blockName)}"]`);
      const r = (el ?? this.s.els['surface']).getBoundingClientRect();
      this.show('block', r.left + CANVAS_EDIT.MENU_KEY_OFFSET, r.top + CANVAS_EDIT.MENU_KEY_OFFSET);
      return;
    }
    const card = first ? this.s.els['world'].querySelector<HTMLElement>(`.card[data-table="${cssQ(first)}"]`) : null;
    const anchor = (card ?? this.s.els['surface']).getBoundingClientRect();
    this.show(first ? 'table' : 'canvas', anchor.left + CANVAS_EDIT.MENU_KEY_OFFSET, anchor.top + CANVAS_EDIT.MENU_KEY_OFFSET);
  }

  /** Botão direito numa tabela fora da seleção a seleciona; dentro dela, a seleção múltipla fica. */
  private selectForMenu(name: string): void {
    if (!this.s.selection.includes(name)) this.s.selection = [name];
    this.s.selectedEnum = null;
    this.s.selectedRef = null;
    this.s.top = name;
    this.ctx.render.scheduleRender();
  }

  private entries(kind: MenuKind): MenuEntry[] {
    if (kind === 'block' || kind === 'group') return [...GROUP_ENTRIES];
    if (kind === 'canvas') {
      const groups: MenuEntry[] = this.s.schema.groups.length ? [null, 'CollapseAllGroups', 'ExpandAllGroups'] : [];
      return ['NewTable', 'NewEnum', 'PasteTables', 'SelectAllTables', null, 'Relayout', 'FitView', ...groups];
    }
    const count = this.s.selection.length;
    const grouped = this.s.schema.groups.some((g) => g.tables.some((n) => this.s.selection.includes(n)));
    const entries: MenuEntry[] = [
      ...(count === 1 ? (['RenameSelected'] as const) : []),
      'CopyTables', 'CutTables', 'DuplicateTables',
      ...(count === 1 ? (['RevealInDbml'] as const) : []),
      'CycleCardDetail',
    ];
    if (count >= CANVAS_EDIT.ARRANGE_MIN) {
      entries.push(null, 'AlignLeft', 'AlignCenterX', 'AlignRight', 'AlignTop', 'AlignCenterY', 'AlignBottom');
      if (count >= CANVAS_EDIT.DISTRIBUTE_MIN) entries.push('DistributeX', 'DistributeY');
    }
    entries.push(null, 'GroupSelection', ...(grouped ? (['UngroupSelection', 'ToggleGroupCollapse'] as const) : []), null, 'DeleteSelection');
    return entries;
  }

  private show(kind: MenuKind, x: number, y: number): void {
    const labels = new Map(catalog().map((a) => [a.id, a]));
    const rows = this.entries(kind).map((entry) => {
      if (!entry) return '<hr role="separator">';
      const action = labels.get(entry);
      const keys = action?.displayKeys.join(' ') ?? '';
      return `<button class="mi" role="menuitem" tabindex="-1" data-act="${entry}">${ICON(ACTION_ICON[entry] || 'Command', 14)}${esc(action?.label ?? entry)}<span class="k">${esc(keys)}</span></button>`;
    });
    this.ctx.overlays.closeMenus(true);
    const menu = document.createElement('div');
    menu.className = 'menu ctx';
    menu.setAttribute('role', 'menu');
    menu.setAttribute('aria-label', t('Menu de contexto'));
    menu.innerHTML = rows.join('');
    menu.addEventListener('keydown', (e) => this.onMenuKey(menu, e));
    this.s.wb.appendChild(menu);
    const gap = CANVAS_EDIT.MENU_EDGE_GAP;
    menu.style.left = `${Math.max(gap, Math.min(x, window.innerWidth - menu.offsetWidth - gap))}px`;
    menu.style.top = `${Math.max(gap, Math.min(y, window.innerHeight - menu.offsetHeight - gap))}px`;
    menu.querySelector<HTMLElement>('.mi')?.focus();
  }

  /** Setas, Home/End e Esc dentro do menu; nenhuma tecla vaza para os atalhos do canvas. */
  private onMenuKey(menu: HTMLElement, e: KeyboardEvent): void {
    const items = Array.from(menu.querySelectorAll<HTMLElement>('.mi'));
    const at = items.indexOf(document.activeElement as HTMLElement);
    const move = (to: number) => items[(to + items.length) % items.length]?.focus();
    switch (e.key) {
      case KEY.DOWN: move(at + 1); break;
      case KEY.UP: move(at < 0 ? -1 : at - 1); break;
      case KEY.HOME: move(0); break;
      case KEY.END: move(-1); break;
      case KEY.ESCAPE:
      case KEY.TAB:
        this.ctx.overlays.closeMenus(true);
        this.s.els['surface'].focus();
        break;
      default:
        // Enter e Espaço ativam o botão; as demais teclas não disparam atalhos por baixo do menu
        e.stopPropagation();
        return;
    }
    e.preventDefault();
    e.stopPropagation();
  }
}
