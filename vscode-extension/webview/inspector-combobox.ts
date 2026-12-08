import {
  COMBOBOX_ATTR,
  INPUT_TYPE,
  INSPECTOR_ATTR as A,
  INSPECTOR_CLS as C,
  INSPECTOR_EVENT as E,
  INSPECTOR_KEY as K,
  INSPECTOR_ROLE as R,
  INSPECTOR_TAG as TAG,
  type InspectorText,
} from './inspector-constants.js';
import { createEl } from './inspector-dom.js';
import { buildTypeOptions, type TypeOption } from './inspector-types.js';

export interface TypeComboboxOptions {
  doc: Document;
  /** `id` do `<input>` (o `<label for>` aponta para ele). */
  inputId: string;
  fieldKey: string;
  value: string;
  text: InspectorText;
  enums: readonly string[];
  used: readonly string[];
  /** Chamado com o tipo escolhido ou digitado (já aparado, nunca vazio, sempre diferente do atual). */
  onCommit(value: string): void;
}

/**
 * Campo Tipo com busca: tipos SQL, enums do esquema e tipos já usados. Digitação livre continua valendo.
 * Setas navegam, Enter aplica (a opção ativa ou o texto), Esc fecha e depois restaura o valor.
 */
export function createTypeCombobox(opts: TypeComboboxOptions): HTMLElement {
  const { doc, inputId, text } = opts;
  const listboxId = `${inputId}-listbox`;
  const optionId = (i: number): string => `${inputId}-${COMBOBOX_ATTR.OPTION_ID_PREFIX}-${i}`;

  const wrap = createEl(doc, TAG.DIV, C.COMBOBOX);
  const input = createEl(doc, TAG.INPUT, C.INPUT);
  input.setAttribute(A.ID, inputId);
  input.setAttribute(A.TYPE, INPUT_TYPE.TEXT);
  input.setAttribute(A.DATA_FIELD, opts.fieldKey);
  input.setAttribute(A.ROLE, R.COMBOBOX);
  input.setAttribute(A.ARIA_AUTOCOMPLETE, COMBOBOX_ATTR.AUTOCOMPLETE_LIST);
  input.setAttribute(A.ARIA_CONTROLS, listboxId);
  input.setAttribute(A.ARIA_EXPANDED, String(false));
  input.setAttribute(A.AUTOCOMPLETE, COMBOBOX_ATTR.AUTOCOMPLETE_OFF);
  input.value = opts.value;

  const listbox = createEl(doc, TAG.DIV, C.LISTBOX);
  listbox.setAttribute(A.ID, listboxId);
  listbox.setAttribute(A.ROLE, R.LISTBOX);
  listbox.setAttribute(A.ARIA_LABEL, text.TYPE_LISTBOX_LABEL);
  listbox.setAttribute(A.HIDDEN, '');
  wrap.append(input, listbox);

  let committed = opts.value;
  let open = false;
  let active = -1;
  let current: TypeOption[] = [];

  const optionsFor = (q: string): TypeOption[] =>
    buildTypeOptions({ query: q, enums: opts.enums, used: opts.used, text });

  const paint = (): void => {
    listbox.replaceChildren(
      ...(current.length === 0
        ? [createEl(doc, TAG.DIV, C.OPTION_EMPTY, text.TYPE_NO_MATCH)]
        : current.map((o, i) => {
            const row = createEl(doc, TAG.DIV, i === active ? `${C.OPTION} ${C.OPTION_ACTIVE}` : C.OPTION);
            row.setAttribute(A.ID, optionId(i));
            row.setAttribute(A.ROLE, R.OPTION);
            row.setAttribute(A.DATA_VALUE, o.value);
            row.setAttribute(A.ARIA_SELECTED, String(i === active));
            row.append(createEl(doc, TAG.SPAN, C.OPTION_VALUE, o.value), createEl(doc, TAG.SPAN, C.OPTION_DESC, o.description));
            // mousedown + preventDefault: aplica o tipo antes do blur do campo salvar o texto incompleto
            row.addEventListener(E.MOUSE_DOWN, (ev: Event) => {
              ev.preventDefault();
              choose(o.value);
            });
            return row;
          }))
    );
    if (active >= 0) input.setAttribute(A.ARIA_ACTIVEDESCENDANT, optionId(active));
    else input.removeAttribute(A.ARIA_ACTIVEDESCENDANT);
  };

  const show = (q: string): void => {

    current = optionsFor(q);
    active = -1;
    open = true;
    listbox.removeAttribute(A.HIDDEN);
    input.setAttribute(A.ARIA_EXPANDED, String(true));
    paint();
  };

  const close = (): void => {
    open = false;
    active = -1;
    listbox.setAttribute(A.HIDDEN, '');
    input.setAttribute(A.ARIA_EXPANDED, String(false));
    input.removeAttribute(A.ARIA_ACTIVEDESCENDANT);
  };

  const commit = (raw: string): void => {
    const value = raw.trim();
    if (!value || value === committed) return;
    committed = value;
    opts.onCommit(value);
  };

  function choose(value: string): void {
    input.value = value;
    close();
    commit(value);
  }

  const move = (delta: number): void => {
    if (!open) {
      show('');
      active = 0;
      paint();
      return;
    }
    if (current.length === 0) return;
    active = active < 0 ? (delta > 0 ? 0 : current.length - 1) : (active + delta + current.length) % current.length;
    paint();
  };

  input.addEventListener(E.FOCUS, () => show(''));
  input.addEventListener(E.INPUT, () => show(input.value));
  input.addEventListener(E.BLUR, close);
  input.addEventListener(E.CHANGE, () => commit(input.value));
  input.addEventListener(E.KEY_DOWN, (ev: KeyboardEvent) => {
    switch (ev.key) {
      case K.ARROW_DOWN:
        ev.preventDefault();
        move(1);
        break;
      case K.ARROW_UP:
        ev.preventDefault();
        move(-1);
        break;
      case K.ENTER: {
        ev.preventDefault();
        const picked = open && active >= 0 ? current[active] : undefined;
        if (picked) choose(picked.value);
        else {
          close();
          commit(input.value);
        }
        break;
      }
      case K.ESCAPE:
        if (open) {
          ev.preventDefault();
          close();
        } else if (input.value !== committed) {
          ev.preventDefault();
          input.value = committed;
        }
        break;
      default:
        break;
    }
  });

  return wrap;
}
