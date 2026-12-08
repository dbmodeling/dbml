import {
  DIAGRAM_COMMAND,
  DIAGRAM_EVENT,
  DIAGRAM_PLACEHOLDER_CLASS,
  DIAGRAM_ROOT_ID,
  parseHostMessage,
  type DiagramToHost,
  type DocumentSnapshot,
  type ExportImageFormat,
  type HostToDiagram,
  type ZoomValue,
} from '../shared/protocol.js';
import {
  ATTR_CLASS,
  ATTR_ROLE,
  ERROR_NO_PARSER,
  ERROR_RENDER_PREFIX,
  LOADING_TEXT,
  PLACEHOLDER_TAG,
  ROLE_ALERT,
  ROLE_STATUS,
  VIEW,
  WINDOW_MESSAGE_EVENT,
  WINDOW_RESIZE_EVENT,
} from './constants.js';
import { browserExportEnv, exportDiagramImage, type ExportEnv } from './export.js';
import { installThemeTokens, type ThemeDocument } from './theme-tokens.js';
import { DiagramView } from './diagram-view.js';
import { readSidecarViewport, withViewport } from './layout-sidecar.js';
import { ScenePipeline } from './scene-pipeline.js';
import type { DbmParser, Size } from './scene-types.js';

/** API devolvida por `acquireVsCodeApi()` (só o que o componente usa). */
export interface VsCodeApi {
  postMessage(message: DiagramToHost): void;
}

export const DIAGRAM_PHASE = {
  LOADING: 'loading',
  INITIALIZED: 'initialized',
} as const;
export type DiagramPhase = (typeof DIAGRAM_PHASE)[keyof typeof DIAGRAM_PHASE];

/** `window` do webview: eventos e, quando o bundle Wasm já carregou, o `DbModelingParser`. */
export interface DiagramWindow extends Pick<Window, 'addEventListener'> {
  DbModelingParser?: DbmParser;
}

declare function acquireVsCodeApi(): VsCodeApi;

/** Descarta o discriminante e fica só com os dados do documento. */
function withoutType<T extends { type: string }>(message: T): Omit<T, 'type'> {
  const { type: _type, ...data } = message;
  return data;
}

/**
 * Raiz do diagrama no webview: fala o protocolo com o host, interpreta o DBML com o `dbml-wasm`
 * e entrega a cena ao `DiagramView` (SVG, pan/zoom, culling). Edição e seleção entram no ticket 06.
 */
export class DiagramApp {
  private currentPhase: DiagramPhase = DIAGRAM_PHASE.LOADING;
  private snapshot: DocumentSnapshot | undefined;
  private zoom: ZoomValue | undefined;
  private actions: string[] = [];
  /** Sidecar mais recente (do host, ou com o viewport que gravamos por cima). */
  private layoutData: unknown;
  private pipeline: ScenePipeline | undefined;
  private view: DiagramView | undefined;
  private mounted = false;
  private saveTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private readonly root: HTMLElement,
    private readonly host: VsCodeApi,
    private readonly win: DiagramWindow,
    private readonly parser?: DbmParser,
    /** Ambiente da exportação de imagem (cores do tema e rasterização); padrão: o do navegador do webview. */
    private readonly exportEnv?: ExportEnv
  ) {}

  get phase(): DiagramPhase {
    return this.currentPhase;
  }

  /** Último estado do documento recebido do host (`init`, `update` ou `externalChange`). */
  get document(): DocumentSnapshot | undefined {
    return this.snapshot;
  }

  /** Último `set_zoom` recebido (número = fator de escala, 1 = 100%; ou `'fit'`). */
  get requestedZoom(): ZoomValue | undefined {
    return this.zoom;
  }

  /** `run_action` recebidos e ainda não executados (a execução entra com as ações do diagrama). */
  get pendingActions(): readonly string[] {
    return this.actions;
  }

  start(): void {
    // Ouve antes de avisar: o host pode responder ao `ready` de imediato.
    this.win.addEventListener(WINDOW_MESSAGE_EVENT, (event: MessageEvent) => this.onMessage(event.data));
    this.win.addEventListener(WINDOW_RESIZE_EVENT, () => this.view?.resize(this.measure()));
    this.showPlaceholder(LOADING_TEXT, ROLE_STATUS);
    this.host.postMessage({ command: DIAGRAM_COMMAND.READY });
  }

  private onMessage(data: unknown): void {
    const message = parseHostMessage(data);
    if (message) this.handle(message);
  }

  private handle(message: HostToDiagram): void {
    switch (message.type) {
      case DIAGRAM_EVENT.INIT:
        this.snapshot = withoutType(message);
        this.layoutData = message.layout;
        this.currentPhase = DIAGRAM_PHASE.INITIALIZED;
        this.draw();
        break;
      case DIAGRAM_EVENT.UPDATE:
        this.snapshot = withoutType(message);
        this.layoutData = message.layout;
        this.draw();
        break;
      case DIAGRAM_EVENT.EXTERNAL_CHANGE:
        this.snapshot = { ...this.snapshot, ...withoutType(message) };
        this.draw();
        break;
      case DIAGRAM_EVENT.SET_ZOOM:
        this.zoom = message.value;
        this.view?.zoomTo(message.value);
        break;
      case DIAGRAM_EVENT.RUN_ACTION:
        this.actions = [...this.actions, message.id];
        break;
      case DIAGRAM_EVENT.EXPORT_REQUEST:
        void this.exportImage(message.id, message.format);
        break;
      case DIAGRAM_EVENT.REVEAL:
      case DIAGRAM_EVENT.RESULT:
        // Tratados com a seleção (reveal) e com as edições (result).
        break;
    }
  }

  private draw(): void {
    const source = this.snapshot?.source;
    const parser = this.parser ?? this.win.DbModelingParser;
    if (source === undefined) return;
    if (!parser) {
      this.showPlaceholder(ERROR_NO_PARSER, ROLE_ALERT);
      return;
    }
    try {
      this.pipeline ??= new ScenePipeline(parser);
      const model = this.pipeline.compute(source, this.layoutData);
      this.view ??= new DiagramView(this.root.ownerDocument, this.win, this.measure(), () => this.scheduleViewportSave());
      this.view.setScene(model, readSidecarViewport(this.layoutData));
      if (!this.mounted) {
        this.root.replaceChildren(this.view.element);
        this.mounted = true;
      }
    } catch (err) {
      const reason = err instanceof Error ? err.message : String(err);
      if (this.mounted) console.error(ERROR_RENDER_PREFIX + reason);
      else this.showPlaceholder(ERROR_RENDER_PREFIX + reason, ROLE_ALERT);
    }
  }

  /** Responde ao `export_request` do host com a imagem (ou o motivo da falha). */
  private async exportImage(id: number, format: ExportImageFormat): Promise<void> {
    const source = this.snapshot?.source;
    const model = source === undefined ? undefined : this.pipeline?.compute(source, this.layoutData);
    const env = this.exportEnv ?? browserExportEnv(this.root.ownerDocument);
    const body = await exportDiagramImage(format, model, env);
    this.host.postMessage({ command: DIAGRAM_COMMAND.EXPORT_DATA, id, ...body });
  }

  private measure(): Size {
    return { w: this.root.clientWidth || VIEW.FALLBACK_W, h: this.root.clientHeight || VIEW.FALLBACK_H };
  }

  /** Pan/zoom do usuário viram `save_layout` (viewport no sidecar), agrupados por debounce. */
  private scheduleViewportSave(): void {
    clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => this.saveViewport(), VIEW.SAVE_DEBOUNCE_MS);
  }

  private saveViewport(): void {
    if (!this.view) return;
    const layout = withViewport(this.layoutData, this.view.viewport);
    this.layoutData = layout;
    this.host.postMessage({ command: DIAGRAM_COMMAND.SAVE_LAYOUT, layout });
  }

  private showPlaceholder(text: string, role: string): void {
    const placeholder = this.root.ownerDocument.createElement(PLACEHOLDER_TAG);
    placeholder.setAttribute(ATTR_CLASS, DIAGRAM_PLACEHOLDER_CLASS);
    placeholder.setAttribute(ATTR_ROLE, role);
    placeholder.textContent = text;
    this.root.replaceChildren(placeholder);
    this.mounted = false;
  }
}

if (typeof document !== 'undefined' && typeof acquireVsCodeApi === 'function') {
  const root = document.getElementById(DIAGRAM_ROOT_ID);
  if (root) {
    installThemeTokens(document as unknown as ThemeDocument);
    new DiagramApp(root, acquireVsCodeApi(), window as unknown as DiagramWindow).start();
  }
}
