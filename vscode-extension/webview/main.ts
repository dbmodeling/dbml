import {
  DIAGRAM_COMMAND,
  DIAGRAM_EVENT,
  DIAGRAM_PLACEHOLDER_CLASS,
  DIAGRAM_ROOT_ID,
  parseHostMessage,
  type DiagramToHost,
  type DocumentSnapshot,
  type HostToDiagram,
  type ZoomValue,
} from '../shared/protocol.js';
import {
  ATTR_CLASS,
  ATTR_ROLE,
  LOADING_TEXT,
  PLACEHOLDER_TAG,
  ROLE_STATUS,
  WINDOW_MESSAGE_EVENT,
} from './constants.js';
import { installThemeTokens, type ThemeDocument } from './theme-tokens.js';

/** API devolvida por `acquireVsCodeApi()` (só o que o componente usa). */
export interface VsCodeApi {
  postMessage(message: DiagramToHost): void;
}

export const DIAGRAM_PHASE = {
  LOADING: 'loading',
  INITIALIZED: 'initialized',
} as const;
export type DiagramPhase = (typeof DIAGRAM_PHASE)[keyof typeof DIAGRAM_PHASE];

type MessageTarget = Pick<Window, 'addEventListener'>;

declare function acquireVsCodeApi(): VsCodeApi;

/** Descarta o discriminante e fica só com os dados do documento. */
function withoutType<T extends { type: string }>(message: T): Omit<T, 'type'> {
  const { type: _type, ...data } = message;
  return data;
}

/**
 * Raiz do diagrama no webview. Neste esqueleto só fala o protocolo (`ready` -> `init`)
 * e mostra o placeholder; o desenho do diagrama entra nos próximos tickets.
 */
export class DiagramApp {
  private currentPhase: DiagramPhase = DIAGRAM_PHASE.LOADING;
  private snapshot: DocumentSnapshot | undefined;
  private zoom: ZoomValue | undefined;
  private actions: string[] = [];

  constructor(
    private readonly root: HTMLElement,
    private readonly host: VsCodeApi,
    private readonly win: MessageTarget
  ) {}

  get phase(): DiagramPhase {
    return this.currentPhase;
  }

  /** Último estado do documento recebido do host (`init`, `update` ou `externalChange`). */
  get document(): DocumentSnapshot | undefined {
    return this.snapshot;
  }

  /** Último `set_zoom` recebido; a aplicação ao viewport entra com o motor SVG. */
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
    this.render();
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
        this.currentPhase = DIAGRAM_PHASE.INITIALIZED;
        this.render();
        break;
      case DIAGRAM_EVENT.UPDATE:
        this.snapshot = withoutType(message);
        break;
      case DIAGRAM_EVENT.EXTERNAL_CHANGE:
        this.snapshot = { ...this.snapshot, ...withoutType(message) };
        break;
      case DIAGRAM_EVENT.SET_ZOOM:
        this.zoom = message.value;
        break;
      case DIAGRAM_EVENT.RUN_ACTION:
        this.actions = [...this.actions, message.id];
        break;
      case DIAGRAM_EVENT.REVEAL:
      case DIAGRAM_EVENT.RESULT:
        // Tratados quando o diagrama for desenhado (reveal) e quando houver edições (result).
        break;
    }
  }

  private render(): void {
    const placeholder = this.root.ownerDocument.createElement(PLACEHOLDER_TAG);
    placeholder.setAttribute(ATTR_CLASS, DIAGRAM_PLACEHOLDER_CLASS);
    placeholder.setAttribute(ATTR_ROLE, ROLE_STATUS);
    placeholder.textContent = LOADING_TEXT;
    this.root.replaceChildren(placeholder);
  }
}

if (typeof document !== 'undefined' && typeof acquireVsCodeApi === 'function') {
  const root = document.getElementById(DIAGRAM_ROOT_ID);
  if (root) {
    installThemeTokens(document as unknown as ThemeDocument);
    new DiagramApp(root, acquireVsCodeApi(), window).start();
  }
}
