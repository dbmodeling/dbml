import { ACTION_ID, type ActionId } from '../shared/protocol.js';
import { DIRECTION, EVENT, KEY, type Direction } from './constants.js';
import { isTypingTarget } from './viewport-controller.js';

type KeyTarget = Pick<Window, 'addEventListener'>;

interface Binding {
  /** `KeyboardEvent.key` (letras em minúscula). */
  key?: string;
  /** `KeyboardEvent.code`, para teclas cujo `key` muda com o layout (Shift+1). */
  code?: string;
  /** Exige Ctrl (ou Cmd no macOS). */
  ctrl?: boolean;
  shift?: boolean;
  action: ActionId;
}

/**
 * Atalhos de canvas (design D8). Valem só com o foco no webview (o listener é da janela do webview) e
 * nunca em campos de texto. Ctrl+K, Ctrl+B, Ctrl+E, Ctrl+T e Ctrl+N não aparecem aqui de propósito:
 * qualquer Ctrl que não esteja na lista passa direto para o VS Code. Copiar, recortar e colar não estão
 * aqui: o VS Code os entrega como eventos DOM `copy`/`cut`/`paste` (tratados em `main.ts`).
 */
export const KEY_BINDINGS: readonly Binding[] = [
  { key: 'v', action: ACTION_ID.SELECT_TOOL },
  { key: 'h', action: ACTION_ID.HAND_TOOL },
  { key: 't', action: ACTION_ID.NEW_TABLE },
  { key: 'e', action: ACTION_ID.NEW_ENUM },
  { key: 'f', action: ACTION_ID.ZOOM_TO_SELECTION },
  { key: 'l', ctrl: true, action: ACTION_ID.RELAYOUT },
  { key: KEY.A, ctrl: true, action: ACTION_ID.SELECT_ALL },
  { key: KEY.D, ctrl: true, action: ACTION_ID.DUPLICATE },
  { key: KEY.C, action: ACTION_ID.TOGGLE_CARD_DETAIL },
  { key: KEY.DELETE, action: ACTION_ID.DELETE_SELECTION },
  { key: KEY.BACKSPACE, action: ACTION_ID.DELETE_SELECTION },
  { code: KEY.DIGIT_1_CODE, shift: true, action: ACTION_ID.ZOOM_FIT },
  { key: KEY.K, shift: true, action: ACTION_ID.TOGGLE_GROUP_COLLAPSE },
];

const ARROWS: Readonly<Record<string, Direction>> = {
  [KEY.ARROW_UP]: DIRECTION.UP,
  [KEY.ARROW_DOWN]: DIRECTION.DOWN,
  [KEY.ARROW_LEFT]: DIRECTION.LEFT,
  [KEY.ARROW_RIGHT]: DIRECTION.RIGHT,
};

export interface KeyboardHost {
  run(id: ActionId): void;
  /** Esc: cancela o gesto em curso (relação/retângulo) ou, sem gesto, limpa a seleção. */
  clearSelection(): void;
  /** F2: renomear o elemento selecionado no próprio cartão. */
  rename(): void;
  /** Setas: foco e seleção passam ao cartão vizinho. */
  navigate(direction: Direction): void;
  /** Alt+seta (`fine` = com Shift): move as tabelas selecionadas. */
  nudge(direction: Direction, fine: boolean): void;
  /** Enter: expande os blocos selecionados (só com foco no canvas); `true` se fez algo. */
  activate?(target: EventTarget | null): boolean;
  /** Ctrl+Z depois de movimento/alinhamento: devolve `true` se desfez posição (senão passa ao VS Code). */
  undoPosition?(): boolean;
  /** Ctrl+Shift+Z / Ctrl+Y: devolve `true` se refez posição (senão passa ao VS Code). */
  redoPosition?(): boolean;
}

function matches(binding: Binding, e: KeyboardEvent): boolean {
  if (e.altKey) return false;
  if (Boolean(binding.ctrl) !== Boolean(e.ctrlKey || e.metaKey)) return false;
  if (Boolean(binding.shift) !== Boolean(e.shiftKey)) return false;
  if (binding.code !== undefined) return e.code === binding.code;
  return binding.key !== undefined && e.key.toLowerCase() === binding.key.toLowerCase();
}

export class KeyboardController {
  constructor(
    win: KeyTarget,
    private readonly host: KeyboardHost
  ) {
    win.addEventListener(EVENT.KEY_DOWN, (e) => this.onKeyDown(e as KeyboardEvent));
  }

  private onKeyDown(e: KeyboardEvent): void {
    if (isTypingTarget(e.target)) return;
    if (e.key === KEY.ESCAPE) {
      this.host.clearSelection();
      return;
    }
    if (e.key === KEY.ENTER && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey && this.host.activate?.(e.target)) {
      e.preventDefault();
      return;
    }
    if (e.key === KEY.F2 && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
      e.preventDefault();
      this.host.rename();
      return;
    }
    const arrow = ARROWS[e.key];
    // As setas puras trocam a seleção; o movimento é com Alt (8 unidades) ou Alt+Shift (1).
    if (arrow && e.altKey && !e.ctrlKey && !e.metaKey) {
      e.preventDefault();
      this.host.nudge(arrow, e.shiftKey);
      return;
    }
    if (arrow && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      this.host.navigate(arrow);
      return;
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey) {
      const k = e.key.toLowerCase();
      if (k === KEY.Z && !e.shiftKey && this.host.undoPosition?.()) {
        e.preventDefault();
        return;
      }
      if (((k === KEY.Z && e.shiftKey) || (k === KEY.Y && !e.shiftKey)) && this.host.redoPosition?.()) {
        e.preventDefault();
        return;
      }
    }
    const binding = KEY_BINDINGS.find((b) => matches(b, e));
    if (!binding) return;
    e.preventDefault();
    this.host.run(binding.action);
  }
}
