import { describe, expect, it } from 'vitest';
import { createTypeCombobox } from './inspector-combobox.js';
import { COMBOBOX_ATTR, INSPECTOR_ATTR as A, INSPECTOR_CLS as C, INSPECTOR_KEY as K, INSPECTOR_ROLE as R, INSPECTOR_TEXT,
  INSPECTOR_FIELD,
} from './inspector-constants.js';
import { FakeDocument, FakeElement } from './test/fakeDom.js';

type Input = FakeElement & { value: string };

function setup(value = 'int', enums: string[] = ['order_status'], used: string[] = ['numeric(10,2)']) {
  const doc = new FakeDocument();
  const commits: string[] = [];
  const root = createTypeCombobox({
    doc: doc as unknown as Document,
    inputId: 'ty',
    fieldKey: INSPECTOR_FIELD.COLUMN_TYPE,
    value,
    text: INSPECTOR_TEXT,
    enums,
    used,
    onCommit: (v) => commits.push(v),
  }) as unknown as FakeElement;
  const input = root.findAll((e) => e.getAttribute(A.DATA_FIELD) === INSPECTOR_FIELD.COLUMN_TYPE)[0] as Input;
  const listbox = root.findAll((e) => e.getAttribute(A.ROLE) === R.LISTBOX)[0];
  const options = () => listbox.findAll((e) => e.getAttribute(A.ROLE) === R.OPTION);
  const values = () => options().map((o) => o.getAttribute(A.DATA_VALUE));
  const key = (k: string) => input.dispatch('keydown', { key: k });
  const type = (text: string) => {
    input.value = text;
    input.dispatch('input');
  };
  const isOpen = () => input.getAttribute(A.ARIA_EXPANDED) === 'true';
  const active = () => options().findIndex((o) => (o.attrs.class ?? '').split(/\s+/).includes(C.OPTION_ACTIVE));
  return { root, input, listbox, options, values, key, type, isOpen, active, commits };
}

describe('combobox de Tipo (busca de tipos SQL e enums)', () => {
  it('expõe o padrão ARIA de combobox com lista de opções', () => {
    const { input, listbox, isOpen } = setup();
    expect(input.getAttribute(A.ROLE)).toBe(R.COMBOBOX);
    expect(input.getAttribute(A.ARIA_AUTOCOMPLETE)).toBe(COMBOBOX_ATTR.AUTOCOMPLETE_LIST);
    expect(input.getAttribute(A.ARIA_CONTROLS)).toBe(listbox.getAttribute(A.ID));
    expect(input.getAttribute(A.ID)).toBe('ty');
    expect(isOpen()).toBe(false);
    expect(listbox.getAttribute(A.HIDDEN)).not.toBeNull();
  });

  it('foco abre a lista com todos os tipos, enums e tipos já usados', () => {
    const { input, values, isOpen, listbox } = setup();
    input.dispatch('focus');
    expect(isOpen()).toBe(true);
    expect(listbox.getAttribute(A.HIDDEN)).toBeNull();
    expect(values()).toContain('uuid');
    expect(values()).toContain('order_status');
    expect(values()).toContain('numeric(10,2)');
  });

  it('digitar filtra as opções; sem opção ativa o Enter aplica o texto livre', () => {
    const { input, type, values, key, commits, active } = setup();
    input.dispatch('focus');
    type('stat');
    expect(values()).toEqual(['order_status']);
    expect(active()).toBe(-1);
    key(K.ENTER);
    expect(commits).toEqual(['stat']);
  });

  it('texto sem correspondência continua valendo e a lista mostra a dica', () => {
    const { input, type, values, listbox, key, commits } = setup();
    input.dispatch('focus');
    type('geometry(Point,4326)');
    expect(values()).toEqual([]);
    expect(listbox.byClass(C.OPTION_EMPTY)).toHaveLength(1);
    key(K.ENTER);
    expect(commits).toEqual(['geometry(Point,4326)']);
  });

  it('setas navegam (com volta ao fim), Enter escolhe a opção ativa e fecha', () => {
    const { input, type, values, key, commits, active, isOpen } = setup();
    input.dispatch('focus');
    type('in');
    expect(values()).toEqual(['int', 'bigint', 'smallint']);
    key(K.ARROW_DOWN);
    expect(active()).toBe(0);
    key(K.ARROW_DOWN);
    expect(active()).toBe(1);
    key(K.ARROW_UP);
    key(K.ARROW_UP);
    expect(active()).toBe(2);
    const activeId = input.getAttribute(A.ARIA_ACTIVEDESCENDANT);
    expect(activeId).toContain('ty');
    key(K.ENTER);
    expect(commits).toEqual(['smallint']);
    expect(input.value).toBe('smallint');
    expect(isOpen()).toBe(false);
  });

  it('seta para baixo com a lista fechada abre e ativa a primeira opção', () => {
    const { input, key, isOpen, active } = setup();
    key(K.ARROW_DOWN);
    expect(isOpen()).toBe(true);
    expect(active()).toBe(0);
    expect(input.getAttribute(A.ARIA_ACTIVEDESCENDANT)).not.toBeNull();
  });

  it('Esc fecha a lista sem aplicar; um segundo Esc devolve o valor original', () => {
    const { input, type, key, commits, isOpen } = setup('int');
    input.dispatch('focus');
    type('varchar');
    const first = input.dispatch('keydown', { key: K.ESCAPE });
    expect(first.defaultPrevented).toBe(true);
    expect(isOpen()).toBe(false);
    expect(commits).toEqual([]);
    expect(input.value).toBe('varchar');
    key(K.ESCAPE);
    expect(input.value).toBe('int');
    expect(commits).toEqual([]);
  });

  it('clicar numa opção aplica o tipo sem deixar o campo perder o foco', () => {
    const { input, options, commits, isOpen } = setup();
    input.dispatch('focus');
    const uuid = options().find((o) => o.getAttribute(A.DATA_VALUE) === 'uuid')!;
    const state = uuid.dispatch('mousedown');
    expect(state.defaultPrevented).toBe(true);
    expect(commits).toEqual(['uuid']);
    expect(input.value).toBe('uuid');
    expect(isOpen()).toBe(false);
  });

  it('change (saída do campo) aplica o texto; valor igual ao atual não gera comando', () => {
    const { input, type, commits } = setup('int');
    type('numeric');
    input.dispatch('change');
    expect(commits).toEqual(['numeric']);
    input.dispatch('change');
    expect(commits).toEqual(['numeric']);
    const same = setup('int');
    same.input.dispatch('change');
    expect(same.commits).toEqual([]);
  });

  it('texto vazio nunca vira comando', () => {
    const { input, type, key, commits } = setup('int');
    type('   ');
    key(K.ENTER);
    input.dispatch('change');
    expect(commits).toEqual([]);
  });

  it('cada opção mostra o tipo e a descrição', () => {
    const { input, options } = setup();
    input.dispatch('focus');
    const intOpt = options().find((o) => o.getAttribute(A.DATA_VALUE) === 'int')!;
    expect(intOpt.byClass(C.OPTION_VALUE)[0].textContent).toBe('int');
    expect(intOpt.byClass(C.OPTION_DESC)[0].textContent).toBe(INSPECTOR_TEXT.TYPE_DESC_INT);
  });
});
