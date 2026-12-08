import { DIAGRAM_COMMAND, DIAGRAM_EVENT, DIAGRAM_PLACEHOLDER_CLASS, DIAGRAM_ROOT_ID } from '../shared/protocol.js';
import {
  ATTR_CLASS,
  ATTR_ROLE,
  LOADING_TEXT,
  PLACEHOLDER_TAG,
  ROLE_STATUS,
  WINDOW_MESSAGE_EVENT,
} from './constants.js';

/** API devolvida por `acquireVsCodeApi()` (só o que o componente usa). */
export interface VsCodeApi {
  postMessage(message: unknown): void;
}

export const DIAGRAM_PHASE = {
  LOADING: 'loading',
  INITIALIZED: 'initialized',
} as const;
export type DiagramPhase = (typeof DIAGRAM_PHASE)[keyof typeof DIAGRAM_PHASE];

export type InitPayload = { type: typeof DIAGRAM_EVENT.INIT } & Record<string, unknown>;

type MessageTarget = Pick<Window, 'addEventListener'>;

declare function acquireVsCodeApi(): VsCodeApi;

const isInitMessage = (data: unknown): data is InitPayload =>
  typeof data === 'object' && data !== null && (data as { type?: unknown }).type === DIAGRAM_EVENT.INIT;

/**
 * Raiz do diagrama no webview. Neste esqueleto só fala o protocolo (`ready` -> `init`)
 * e mostra o placeholder; o desenho do diagrama entra nos próximos tickets.
 */
export class DiagramApp {
  private currentPhase: DiagramPhase = DIAGRAM_PHASE.LOADING;
  private payload: InitPayload | undefined;

  constructor(
    private readonly root: HTMLElement,
    private readonly host: VsCodeApi,
    private readonly win: MessageTarget
  ) {}

  get phase(): DiagramPhase {
    return this.currentPhase;
  }

  get initPayload(): InitPayload | undefined {
    return this.payload;
  }

  start(): void {
    // Ouve antes de avisar: o host pode responder ao `ready` de imediato.
    this.win.addEventListener(WINDOW_MESSAGE_EVENT, (event: MessageEvent) => this.onMessage(event.data));
    this.render();
    this.host.postMessage({ command: DIAGRAM_COMMAND.READY });
  }

  private onMessage(data: unknown): void {
    if (!isInitMessage(data)) return;
    this.payload = data;
    this.currentPhase = DIAGRAM_PHASE.INITIALIZED;
    this.render();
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
  if (root) new DiagramApp(root, acquireVsCodeApi(), window).start();
}
