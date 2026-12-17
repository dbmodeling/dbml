import { SceneRenderer } from './scene-renderer.js';
import type { SceneModel } from './scene-model.js';
import type { Rect, Size } from './scene-types.js';
import { ZOOM_FIT } from '../shared/protocol.js';
import { Viewport } from './viewport.js';
import { ViewportController } from './viewport-controller.js';

type KeyTarget = Pick<Window, 'addEventListener'>;

/** `número` = fator de escala (1 = 100%); `'fit'` = ajustar à tela (mesma convenção do protocolo). */
export type ZoomRequest = number | typeof ZOOM_FIT;

/**
 * Junta renderer, viewport e gestos. Não conhece o host: quem usa decide o que fazer quando o
 * usuário mexe na câmera (`onViewportChange`), por exemplo gravar no sidecar.
 */
export class DiagramView {
  readonly renderer: SceneRenderer;
  readonly viewport = new Viewport();
  private readonly controller: ViewportController;
  private model: SceneModel | undefined;
  private size: Size;

  constructor(
    doc: Document,
    win: KeyTarget,
    size: Size,
    private readonly onViewportChange: (viewport: Viewport) => void
  ) {
    this.size = size;
    this.renderer = new SceneRenderer(doc);
    this.controller = new ViewportController(this.renderer.svg, win, this.viewport, () => this.userMoved());
  }

  get element(): SVGSVGElement {
    return this.renderer.svg;
  }

  /** Ferramenta Mão (barra ou atalho H). */
  setHandTool(active: boolean): void {
    this.controller.setHandTool(active);
  }

  /** Mão da barra ou espaço seguro: o botão primário faz pan em vez de selecionar. */
  get handActive(): boolean {
    return this.controller.handActive;
  }

  /** Tamanho atual da janela do diagrama (px). */
  get viewSize(): Size {
    return this.size;
  }

  /** Cena desenhada por último. */
  get scene(): SceneModel | undefined {
    return this.model;
  }

  /** Centraliza `rect` na janela, mantendo o zoom (revelar/selecionar a partir do host). */
  centerOn(rect: Rect): void {
    const { zoom } = this.viewport;
    this.viewport.panX = this.size.w / 2 - (rect.x + rect.w / 2) * zoom;
    this.viewport.panY = this.size.h / 2 - (rect.y + rect.h / 2) * zoom;
    this.userMoved();
  }

  /** Enquadra `rect` na janela (zoom para a seleção). */
  fitRect(rect: Rect): void {
    this.viewport.fit(rect, this.size);
    this.userMoved();
  }

  /** Multiplica o zoom por `factor` em torno do centro da janela. */
  zoomBy(factor: number): void {
    this.zoomTo(this.viewport.zoom * factor);
  }

  /**
   * Desenha a cena. Na primeira vez usa o viewport salvo ou, sem ele, ajusta à tela (sem avisar:
   * abrir não suja o sidecar). Nas seguintes a câmera continua onde o usuário deixou.
   */
  setScene(model: SceneModel, saved: Viewport | undefined): void {
    const first = this.model === undefined;
    this.model = model;
    this.renderer.render(model);
    if (first) {
      if (saved) Object.assign(this.viewport, { zoom: saved.zoom, panX: saved.panX, panY: saved.panY });
      else this.viewport.fit(model.bounds, this.size);
    }
    this.renderer.applyViewport(this.viewport, this.size);
  }

  fit(): void {
    this.viewport.fit(this.model?.bounds, this.size);
    this.userMoved();
  }

  /**
   * Câmera imposta de fora (modo Seguir da sala ao vivo): aplica sem avisar `onViewportChange`,
   * para não gravar no sidecar nem contar como gesto do usuário.
   */
  setViewport(next: Viewport): void {
    Object.assign(this.viewport, { zoom: next.zoom, panX: next.panX, panY: next.panY });
    this.renderer.applyViewport(this.viewport, this.size);
  }

  zoomTo(value: ZoomRequest): void {
    if (value === ZOOM_FIT) return this.fit();
    this.viewport.setZoomAt({ x: this.size.w / 2, y: this.size.h / 2 }, value);
    this.userMoved();
  }

  resize(size: Size): void {
    this.size = size;
    this.renderer.applyViewport(this.viewport, this.size);
  }

  private userMoved(): void {
    this.renderer.applyViewport(this.viewport, this.size);
    this.onViewportChange(this.viewport);
  }
}
