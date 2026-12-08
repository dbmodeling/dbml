import { ACTION_ID, WEBVIEW_CODICONS_BUNDLED, type ActionId } from '../shared/protocol.js';
import type { ActionRegistry, ActionSpec } from './actions.js';
import {
  ARIA_FALSE,
  ARIA_LIVE_POLITE,
  ARIA_TRUE,
  ATTR,
  BUTTON_TYPE,
  CLS,
  EVENT,
  HTML_ATTR,
  HTML_TAG,
  INTERACTION,
  PERCENT_SIGN,
  ORIENTATION_VERTICAL,
  ROLE_SEPARATOR,
  ROLE_TOOLBAR,
  SHORTCUT_CLOSE,
  SHORTCUT_OPEN,
  TOOLBAR_LABEL,
  ZOOM_LABEL,
} from './constants.js';
import { TOOLBAR_STYLESHEET } from './styles.js';

/** Só o que a barra usa do `Document` (o teste usa um DOM mínimo). */
type ToolbarDocument = Pick<Document, 'createElement'>;

const pressedAttr = (on: boolean): string => (on ? ARIA_TRUE : ARIA_FALSE);

/** Texto do tooltip: nome da ação e, se houver, o atalho entre parênteses. */
export function tooltipFor(spec: ActionSpec): string {
  return spec.shortcut ? `${spec.label}${SHORTCUT_OPEN}${spec.shortcut}${SHORTCUT_CLOSE}` : spec.label;
}

/**
 * Barra compacta flutuante (canto superior esquerdo). Só desenha botões e delega cada clique a
 * `ActionRegistry.run`, o mesmo caminho dos atalhos e do `run_action`.
 */
export class Toolbar {
  readonly element: HTMLElement;
  private readonly buttons = new Map<ActionId, HTMLElement>();
  private readonly zoomLabel: HTMLElement;

  constructor(
    private readonly doc: ToolbarDocument,
    registry: ActionRegistry
  ) {
    this.element = this.create(HTML_TAG.DIV, CLS.TOOLBAR);
    this.element.setAttribute(ATTR.ROLE, ROLE_TOOLBAR);
    this.element.setAttribute(ATTR.ARIA_LABEL, TOOLBAR_LABEL);

    const style = this.create(HTML_TAG.STYLE);
    style.textContent = TOOLBAR_STYLESHEET;
    this.element.append(style);

    this.zoomLabel = this.create(HTML_TAG.SPAN, CLS.TOOLBAR_ZOOM);
    this.zoomLabel.setAttribute(ATTR.ARIA_LABEL, ZOOM_LABEL);
    this.zoomLabel.setAttribute(HTML_ATTR.ARIA_LIVE, ARIA_LIVE_POLITE);

    let group: HTMLElement | undefined;
    let currentGroup: string | undefined;
    for (const spec of registry.specs) {
      if (!spec.group) continue;
      if (spec.group !== currentGroup) {
        if (group) this.element.append(this.separator());
        group = this.create(HTML_TAG.DIV, CLS.TOOLBAR_GROUP);
        this.element.append(group);
        currentGroup = spec.group;
      }
      const button = this.button(spec, registry);
      // O percentual fica entre "Diminuir" e "Aumentar".
      if (spec.id === ACTION_ID.ZOOM_IN) group!.append(this.zoomLabel);
      group!.append(button);
    }
    this.setZoom(1);
  }

  /** Marca o botão como ligado (`aria-pressed` + classe), para as ferramentas e o modo foco. */
  setPressed(id: ActionId, on: boolean): void {
    const button = this.buttons.get(id);
    if (!button) return;
    button.setAttribute(HTML_ATTR.ARIA_PRESSED, pressedAttr(on));
    button.classList.toggle(CLS.TOOLBAR_ACTIVE, on);
  }

  setZoom(factor: number): void {
    this.zoomLabel.textContent = `${Math.round(factor * INTERACTION.PERCENT)}${PERCENT_SIGN}`;
  }

  /** Botão de uma ação (para testes e para foco programático). */
  buttonFor(id: ActionId): HTMLElement | undefined {
    return this.buttons.get(id);
  }

  private button(spec: ActionSpec, registry: ActionRegistry): HTMLElement {
    const button = this.create(HTML_TAG.BUTTON, CLS.TOOLBAR_BUTTON);
    button.setAttribute(HTML_ATTR.TYPE, BUTTON_TYPE);
    button.setAttribute(ATTR.ARIA_LABEL, spec.label);
    button.setAttribute(HTML_ATTR.TITLE, tooltipFor(spec));
    button.setAttribute(HTML_ATTR.DATA_ACTION, spec.id);
    if (spec.toggle) button.setAttribute(HTML_ATTR.ARIA_PRESSED, ARIA_FALSE);
    if (WEBVIEW_CODICONS_BUNDLED) {
      const icon = this.create(HTML_TAG.SPAN, `${CLS.CODICON} ${CLS.CODICON}-${spec.icon}`);
      icon.setAttribute(ATTR.ARIA_HIDDEN, ARIA_TRUE);
      button.append(icon);
    } else {
      button.textContent = spec.shortLabel;
    }
    button.addEventListener(EVENT.CLICK, () => registry.run(spec.id));
    this.buttons.set(spec.id, button);
    return button;
  }

  private separator(): HTMLElement {
    const sep = this.create(HTML_TAG.DIV, CLS.TOOLBAR_SEPARATOR);
    sep.setAttribute(ATTR.ROLE, ROLE_SEPARATOR);
    sep.setAttribute(HTML_ATTR.ARIA_ORIENTATION, ORIENTATION_VERTICAL);
    return sep;
  }

  private create(tag: string, cls?: string): HTMLElement {
    const el = this.doc.createElement(tag);
    if (cls) el.setAttribute(ATTR.CLASS, cls);
    return el;
  }
}
