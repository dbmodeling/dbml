/**
 * Layout configurável das barras: lado do rail, botões visíveis, borda/recolhimento da ilha de
 * ferramentas e o gesto de arrastar a alça. As preferências são globais (`Prefs`), nunca vão para o DBML
 * nem para o sidecar e não entram no undo do documento.
 */

import {
  BARS_DEFAULT,
  RAIL_RIGHT_CLASS,
  RAIL_SIDE,
  TOOLS_DOCK,
  TOOLS_ISLAND,
  type RailSide,
  type ToolsDock,
} from '../constants';
import { dockFromArrowKey, tooLittleRoom, isHorizontalDock, nearestEdge, toggleRailHidden } from './bars-layout';
import { WorkbenchPart } from './part';

const DOCK_ZONES: readonly ToolsDock[] = [TOOLS_DOCK.LEFT, TOOLS_DOCK.RIGHT, TOOLS_DOCK.TOP, TOOLS_DOCK.BOTTOM];

export class BarsController extends WorkbenchPart {
  /** Liga os eventos da alça (a ilha é redesenhada, então tudo é delegado no contêiner e na janela). */
  bind(): void {
    const tools = this.s.els['tools'];
    const { signal } = this.s.abort;
    tools.addEventListener('pointerdown', (e) => this.onGripDown(e));
    // o contêiner é estável (a alça é redesenhada), então ele é quem captura o ponteiro
    tools.addEventListener('lostpointercapture', () => this.cancelDrag());
    window.addEventListener('pointercancel', () => this.cancelDrag(), { signal });
    tools.addEventListener('dblclick', (e) => {
      if (this.gripOf(e.target)) this.toggleToolsCollapsed();
    });
    tools.addEventListener('keydown', (e) => this.onGripKey(e));
    window.addEventListener('pointermove', (e) => this.onDragMove(e), { signal });
    window.addEventListener('pointerup', (e) => this.onDragEnd(e), { signal });
    // Esc cancela o arrasto antes de qualquer outro atalho (Deselect, fechar modal…)
    window.addEventListener('keydown', (e) => {
      if (!this.s.toolsDrag || e.key !== 'Escape') return;
      e.preventDefault();
      e.stopImmediatePropagation();
      this.cancelDrag();
    }, { capture: true, signal });
  }

  /** Reflete `railSide`/`toolsDock` no contêiner (CSS espelha o layout a partir daqui). */
  applyLayout(): void {
    const { railSide, toolsDock } = this.s.prefs;
    const wb = this.s.wb;
    wb.dataset.railSide = railSide;
    wb.dataset.toolsDock = toolsDock;
    wb.classList.toggle(RAIL_RIGHT_CLASS, railSide === RAIL_SIDE.RIGHT);
  }

  isRailVisible(id: string): boolean {
    return !(this.s.prefs.railHidden as readonly string[]).includes(id);
  }

  setRailSide(side: RailSide): void {
    if (this.s.prefs.railSide === side) return;
    this.s.prefs.railSide = side;
    this.commit();
  }

  setToolsDock(dock: ToolsDock): void {
    if (this.s.prefs.toolsDock === dock) return;
    this.s.prefs.toolsDock = dock;
    // a abertura temporária valia para a borda anterior; na nova, a regra de espaço recomeça
    this.s.toolsTempExpanded = false;
    this.commit();
  }

  /**
   * Recolhida pela preferência: expande (grava `false`) e, se o canvas é pequeno, liga a abertura temporária
   * para o primeiro clique abrir de fato. Recolhida só por falta de espaço: abre temporariamente, sem gravar.
   */
  toggleToolsCollapsed(): void {
    const p = this.s.prefs;
    const small = tooLittleRoom(this.s.els['surface'].getBoundingClientRect(), p.toolsDock);
    if (p.toolsCollapsed) {
      p.toolsCollapsed = false;
      this.s.toolsTempExpanded = small;
    } else if (small && !this.s.toolsTempExpanded) {
      this.s.toolsTempExpanded = true;
    } else {
      p.toolsCollapsed = true;
      this.s.toolsTempExpanded = false;
    }
    this.commit();
  }

  toggleRailButton(id: string): void {
    this.s.prefs.railHidden = toggleRailHidden(this.s.prefs.railHidden, id);
    this.commit();
  }

  restoreDefaults(): void {
    const p = this.s.prefs;
    p.railSide = BARS_DEFAULT.RAIL_SIDE;
    p.toolsDock = BARS_DEFAULT.TOOLS_DOCK;
    p.toolsCollapsed = BARS_DEFAULT.TOOLS_COLLAPSED;
    p.railHidden = [];
    this.s.toolsTempExpanded = false;
    this.commit();
  }

  private commit(): void {
    this.ctx.prefsStore.savePrefs();
    this.applyLayout();
    this.ctx.render.scheduleRender();
  }

  // ───────────────────────── alça da ilha ─────────────────────────

  private gripOf(target: EventTarget | null): HTMLElement | null {
    return target instanceof Element ? target.closest<HTMLElement>(`[data-act="${TOOLS_ISLAND.GRIP_ACT}"]`) : null;
  }

  private onGripKey(e: KeyboardEvent): void {
    if (!this.gripOf(e.target) || e.ctrlKey || e.metaKey || e.altKey) return;
    const dock = e.shiftKey ? dockFromArrowKey(e.key) : null;
    if (dock) {
      e.preventDefault();
      e.stopPropagation();
      this.setToolsDock(dock);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      e.stopPropagation();
      this.toggleToolsCollapsed();
    }
  }

  private onGripDown(e: PointerEvent): void {
    if (e.button !== 0 || !this.gripOf(e.target)) return;
    this.s.els['tools'].setPointerCapture?.(e.pointerId);
    this.s.toolsDrag = { startX: e.clientX, startY: e.clientY, active: false, target: this.s.prefs.toolsDock };
  }

  private onDragMove(e: PointerEvent): void {
    const drag = this.s.toolsDrag;
    if (!drag) return;
    if (!drag.active) {
      if (Math.hypot(e.clientX - drag.startX, e.clientY - drag.startY) < TOOLS_ISLAND.DRAG_THRESHOLD_PX) return;
      drag.active = true;
      this.showDragOverlays();
    }
    const surface = this.s.els['surface'].getBoundingClientRect();
    const x = e.clientX - surface.left;
    const y = e.clientY - surface.top;
    drag.target = nearestEdge({ x, y }, surface, this.s.prefs.toolsDock);
    const preview = this.s.wb.querySelector<HTMLElement>(`#${TOOLS_ISLAND.PREVIEW_ID}`);
    if (preview) {
      preview.style.left = `${x}px`;
      preview.style.top = `${y}px`;
    }
    this.s.wb.querySelectorAll<HTMLElement>(`.${TOOLS_ISLAND.ZONE_CLASS}`).forEach((zone) => {
      zone.classList.toggle('on', zone.dataset.zone === drag.target);
    });
  }

  private onDragEnd(e: PointerEvent): void {
    const drag = this.s.toolsDrag;
    if (!drag) return;
    this.onDragMove(e);
    this.cancelDrag();
    if (drag.active) this.setToolsDock(drag.target);
  }

  private cancelDrag(): void {
    this.s.toolsDrag = null;
    this.s.wb.querySelector(`#${TOOLS_ISLAND.PREVIEW_ID}`)?.remove();
    this.s.wb.querySelectorAll(`.${TOOLS_ISLAND.ZONE_CLASS}`).forEach((zone) => zone.remove());
  }

  /** Contorno da ilha que segue o ponteiro e as quatro zonas de encaixe. */
  private showDragOverlays(): void {
    const surface = this.s.els['surface'];
    const size = this.s.els['tools'].getBoundingClientRect();
    const preview = document.createElement('div');
    preview.id = TOOLS_ISLAND.PREVIEW_ID;
    preview.className = 'island tools-preview';
    preview.setAttribute('aria-hidden', 'true');
    preview.style.width = `${size.width}px`;
    preview.style.height = `${size.height}px`;
    surface.appendChild(preview);
    for (const dock of DOCK_ZONES) {
      const zone = document.createElement('div');
      zone.className = `${TOOLS_ISLAND.ZONE_CLASS} ${isHorizontalDock(dock) ? 'h' : 'v'}`;
      zone.dataset.zone = dock;
      zone.setAttribute('aria-hidden', 'true');
      surface.appendChild(zone);
    }
  }
}
