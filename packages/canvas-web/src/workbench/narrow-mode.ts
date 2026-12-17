/**
 * Modo estreito (#252): abaixo de `VIEW_DEFAULTS.NARROW_MAX_WIDTH_PX` o painel lateral e o
 * inspetor começam fechados e abrem por cima do diagrama, Legenda e Minimapa fecham, o rodapé fica
 * enxuto e o diagrama é ajustado à tela. As preferências de antes voltam ao alargar a janela e são
 * as únicas gravadas enquanto o modo durar.
 */

import { VIEW_DEFAULTS } from '../constants';
import { isNarrowWidth } from '../view-defaults';
import { WorkbenchPart } from './part';

export class NarrowMode extends WorkbenchPart {
  /** Largura do workbench; sem layout (jsdom, ainda oculto) cai na da janela. */
  private width(): number {
    return this.s.wb?.clientWidth || window.innerWidth;
  }

  bind(): void {
    window.addEventListener('resize', () => this.sync(), { signal: this.s.abort.signal });
    this.sync();
  }

  /** Entra ou sai do modo conforme a largura atual. */
  sync(): void {
    const narrow = isNarrowWidth(this.width());
    if (narrow === this.s.narrow) return;
    if (narrow) this.enter();
    else this.exit();
    this.ctx.render.scheduleRender();
  }

  /** Em modo estreito, fecha painéis sobrepostos ao tocar/clicar no diagrama; `true` se fechou algo. */
  dismissOverlays(): boolean {
    if (!this.s.narrow) return false;
    if (!this.s.prefs.sidebar && !this.s.editorOpen && !this.s.prefs.inspector) return false;
    this.s.prefs.sidebar = false;
    this.s.editorOpen = false;
    this.s.prefs.inspector = false;
    this.ctx.render.scheduleRender();
    return true;
  }

  private enter(): void {
    const p = this.s.prefs;
    this.s.narrowSaved = { sidebar: p.sidebar, inspector: p.inspector, legend: p.legend, minimapOpen: p.minimapOpen };
    Object.assign(p, { sidebar: false, inspector: false, legend: false, minimapOpen: false });
    this.s.narrow = true;
    this.s.needsFit = true;
    this.s.wb.classList.add(VIEW_DEFAULTS.NARROW_CLASS);
  }

  private exit(): void {
    if (this.s.narrowSaved) Object.assign(this.s.prefs, this.s.narrowSaved);
    this.s.narrowSaved = null;
    this.s.narrow = false;
    this.s.wb.classList.remove(VIEW_DEFAULTS.NARROW_CLASS);
  }
}
