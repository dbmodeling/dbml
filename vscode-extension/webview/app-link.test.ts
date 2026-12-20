import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ACTION_ID, DIAGRAM_COMMAND, DIAGRAM_EVENT, ELEMENT_KIND } from '../shared/protocol.js';
import { CLS, DATA, EVENT, EXPORT_OMITTED_RULE_MARKERS, HTML_TAG, KEY, LINK_NEEDS_COLUMN_EN, VIEW } from './constants.js';
import { DIAGRAM_STYLE_RULES, THEME_VAR } from './styles.js';
import { THEME_TOKEN, THEME_TOKEN_MAP } from './theme-tokens.js';
import { FAKE_METRICS } from './test/fakeParser.js';
import { HARNESS_SOURCE, setupApp } from './test/appHarness.js';
import type { FakeElement } from './test/fakeDom.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

/** Centro (mundo) da linha `id` (primeira coluna) dos cartões do parser de mentira. */
const ROW_MID_Y = FAKE_METRICS.header_h + FAKE_METRICS.row_top_offset + FAKE_METRICS.row_h / 2;
const TABLE_B_X = 400;

type App = ReturnType<typeof setupApp>;

const port = (s: App, table: string): FakeElement => s.card(table).byClass(CLS.PORT)[0];
const ghosts = (s: App) => s.svg().byClass(CLS.LINK_GHOST);
const targets = (s: App) => s.svg().byClass(CLS.LINK_TARGET);

function startLink(s: App, table = 'a') {
  s.ptr(EVENT.POINTER_DOWN, port(s, table), s.toScreen({ x: 260, y: ROW_MID_Y }));
}
const moveTo = (s: App, x: number, y: number) => s.ptr(EVENT.POINTER_MOVE, s.svg(), s.toScreen({ x, y }));
const upAt = (s: App, x: number, y: number) => s.ptr(EVENT.POINTER_UP, s.svg(), s.toScreen({ x, y }));

describe('criar relação arrastando da coluna', () => {
  it('cada linha de tabela tem a alça (porta) com o nome da coluna; enum não tem', () => {
    const s = setupApp();
    const p = port(s, 'a');
    expect(p).toBeDefined();
    expect(p.parent?.attrs[DATA.COLUMN]).toBe('id');
    expect(s.card('st').byClass(CLS.PORT)).toHaveLength(0);
  });

  it('linha-fantasma e destaque da coluna-alvo durante o arraste; ao soltar manda add_ref como patch', () => {
    const s = setupApp();
    startLink(s);
    moveTo(s, TABLE_B_X + 100, ROW_MID_Y);
    expect(ghosts(s)).toHaveLength(1);
    expect(ghosts(s)[0].classList.contains(CLS.LINK_VALID)).toBe(true);
    expect(targets(s).map((t) => t.attrs[DATA.COLUMN])).toEqual(['id']);
    expect(targets(s)[0].parent).toBe(s.card('b'));

    upAt(s, TABLE_B_X + 100, ROW_MID_Y);
    expect(ghosts(s)).toHaveLength(0);
    expect(targets(s)).toHaveLength(0);
    const [patch] = s.sent(DIAGRAM_COMMAND.APPLY_PATCH);
    // #307: da coluna de origem para a coluna solta, sem criar coluna
    expect(patch.patch.new_text).toBe('\nRef: a.id > b.id');
    s.ack();
    expect(s.app.document?.source).toBe(`${HARNESS_SOURCE}\nRef: a.id > b.id`);
  });

  it('soltar numa coluna sem id manda add_ref com a coluna de origem e a de destino', () => {
    const s = setupApp('Table a {}\nTable b {\ncliente_id int [pk]\nnome text\n}\nEnum st {}');
    startLink(s);
    upAt(s, TABLE_B_X + 100, ROW_MID_Y + FAKE_METRICS.row_h);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)[0].patch.new_text).toBe('\nRef: a.id > b.nome');
  });

  it('sobre o cartão (fora das linhas) o alvo é a tabela inteira e vale a PK única', () => {
    const s = setupApp();
    startLink(s);
    moveTo(s, TABLE_B_X + 100, 10);
    expect(targets(s)).toEqual([s.card('b')]);
    upAt(s, TABLE_B_X + 100, 10);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH).map((p) => p.patch.new_text)).toEqual(['\nRef: a.id > b.id']);
  });

  it('cartão sem PK única: nada é gravado e aparece o aviso', () => {
    const s = setupApp('Table a {}\nTable b {\ntexto text\n}\nEnum st {}');
    startLink(s);
    upAt(s, TABLE_B_X + 100, 10);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
    expect(s.root.byClass(CLS.NOTICE)[0]?.textContent).toBe(LINK_NEEDS_COLUMN_EN('b'));
  });

  it('fora de qualquer tabela a linha fica inválida e soltar não edita', () => {
    const s = setupApp();
    startLink(s);
    moveTo(s, 330, 500);
    expect(ghosts(s)[0].classList.contains(CLS.LINK_VALID)).toBe(false);
    expect(targets(s)).toHaveLength(0);
    upAt(s, 330, 500);
    expect(ghosts(s)).toHaveLength(0);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
  });

  it('a própria tabela não é alvo (o núcleo não liga a tabela a ela mesma)', () => {
    const s = setupApp();
    startLink(s);
    moveTo(s, 100, ROW_MID_Y);
    expect(targets(s)).toHaveLength(0);
    upAt(s, 100, ROW_MID_Y);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
  });

  it('Esc cancela: some a linha e soltar depois não edita nem limpa a seleção', () => {
    const s = setupApp();
    s.click(s.card('a'));
    startLink(s);
    moveTo(s, TABLE_B_X + 100, ROW_MID_Y);
    s.key(KEY.ESCAPE);
    expect(ghosts(s)).toHaveLength(0);
    expect(targets(s)).toHaveLength(0);
    upAt(s, TABLE_B_X + 100, ROW_MID_Y);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
    expect(s.lastSelection()).toEqual({ kind: ELEMENT_KIND.TABLE, name: 'a' });
  });

  it('arrastar da alça não move o cartão', () => {
    const s = setupApp();
    const before = s.card('a').attrs.transform;
    startLink(s);
    moveTo(s, TABLE_B_X + 100, ROW_MID_Y);
    upAt(s, TABLE_B_X + 100, ROW_MID_Y);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(s.card('a').attrs.transform).toBe(before);
    expect(s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT)).toHaveLength(0);
  });
});

describe('seleção por retângulo (marquee)', () => {
  const marquees = (s: App) => s.svg().byClass(CLS.MARQUEE);

  it('arrastar no fundo desenha o retângulo e seleciona o que ele toca', () => {
    const s = setupApp();
    s.ptr(EVENT.POINTER_DOWN, undefined, s.toScreen({ x: -20, y: -20 }));
    s.ptr(EVENT.POINTER_MOVE, s.svg(), s.toScreen({ x: 100, y: 100 }));
    expect(marquees(s)).toHaveLength(1);
    s.ptr(EVENT.POINTER_UP, s.svg(), s.toScreen({ x: 100, y: 100 }));
    expect(marquees(s)).toHaveLength(0);
    expect(s.card('a').classList.contains(CLS.SELECTED)).toBe(true);
    expect(s.card('b').classList.contains(CLS.SELECTED)).toBe(false);
    expect(s.lastSelection()).toEqual({ kind: ELEMENT_KIND.TABLE, name: 'a' });
  });

  it('pega tabelas e enums; Shift soma à seleção existente', () => {
    const s = setupApp();
    s.click(s.card('b'));
    s.ptr(EVENT.POINTER_DOWN, undefined, { ...s.toScreen({ x: -20, y: 250 }), shiftKey: true });
    s.ptr(EVENT.POINTER_MOVE, s.svg(), { ...s.toScreen({ x: 100, y: 320 }), shiftKey: true });
    s.ptr(EVENT.POINTER_UP, s.svg(), { ...s.toScreen({ x: 100, y: 320 }), shiftKey: true });
    expect(s.card('b').classList.contains(CLS.SELECTED)).toBe(true);
    expect(s.card('st').classList.contains(CLS.SELECTED)).toBe(true);
    expect(s.card('a').classList.contains(CLS.SELECTED)).toBe(false);
  });

  it('Esc cancela o retângulo', () => {
    const s = setupApp();
    s.ptr(EVENT.POINTER_DOWN, undefined, s.toScreen({ x: -20, y: -20 }));
    s.ptr(EVENT.POINTER_MOVE, s.svg(), s.toScreen({ x: 100, y: 100 }));
    s.key(KEY.ESCAPE);
    expect(marquees(s)).toHaveLength(0);
    s.ptr(EVENT.POINTER_UP, s.svg(), s.toScreen({ x: 100, y: 100 }));
    expect(s.card('a').classList.contains(CLS.SELECTED)).toBe(false);
  });

  it('retângulo, linha-fantasma, alças e botão + não vão para a imagem exportada', () => {
    const screenOnly = [CLS.MARQUEE, CLS.LINK_GHOST, CLS.PORT, CLS.ADD_COLUMN];
    for (const cls of screenOnly) {
      for (const rule of DIAGRAM_STYLE_RULES.filter((r) => r.includes(`.${cls}`))) {
        expect(EXPORT_OMITTED_RULE_MARKERS.some((m) => rule.includes(m)), rule).toBe(true);
      }
    }
  });
});

describe('cartão: adicionar coluna, renomear e borda de foco', () => {
  it('o botão + do cartão manda add_column da tabela e não arrasta', () => {
    const s = setupApp();
    const plus = s.card('a').byClass(CLS.ADD_COLUMN)[0];
    expect(plus.attrs[DATA.ADD_COLUMN]).toBe('a');
    s.click(plus.children[0]);
    const [patch] = s.sent(DIAGRAM_COMMAND.APPLY_PATCH);
    expect(patch.patch.new_text).toBe('\n// add_column a');
    expect(s.lastSelection()).toEqual({ kind: ELEMENT_KIND.TABLE, name: 'a' });
  });

  const editor = (s: App) => s.root.findAll((e) => e.tag === HTML_TAG.INPUT)[0];

  it('duplo clique abre o campo de nome; Enter grava rename_table', () => {
    const s = setupApp();
    s.svg().dispatch(EVENT.DBLCLICK, { target: s.card('a').children[0] });
    const input = editor(s);
    expect((input as any).value).toBe('a');
    (input as any).value = 'clientes';
    input.dispatch(EVENT.KEY_DOWN, { key: KEY.ENTER });
    expect(editor(s)).toBeUndefined();
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)[0].patch.new_text).toContain('Table clientes');
  });

  it('Esc fecha o campo sem editar; nome igual ou vazio também não edita', () => {
    const s = setupApp();
    s.svg().dispatch(EVENT.DBLCLICK, { target: s.card('a').children[0] });
    (editor(s) as any).value = 'outro';
    editor(s).dispatch(EVENT.KEY_DOWN, { key: KEY.ESCAPE });
    expect(editor(s)).toBeUndefined();
    s.svg().dispatch(EVENT.DBLCLICK, { target: s.card('a').children[0] });
    (editor(s) as any).value = '  ';
    editor(s).dispatch(EVENT.BLUR);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
  });

  it('mudar o viewport (zoom) fecha o campo de nome sem editar, mesmo com texto digitado', () => {
    const s = setupApp();
    s.svg().dispatch(EVENT.DBLCLICK, { target: s.card('a').children[0] });
    (editor(s) as any).value = 'clientes';
    s.app.runAction(ACTION_ID.ZOOM_IN);
    expect(editor(s)).toBeUndefined();
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
  });

  it('redesenhar a cena (documento atualizado) fecha o campo de nome sem editar', () => {
    const s = setupApp();
    s.svg().dispatch(EVENT.DBLCLICK, { target: s.card('a').children[0] });
    (editor(s) as any).value = 'clientes';
    s.dispatch({ type: DIAGRAM_EVENT.UPDATE, documentId: 'file:///a.dbml', version: 9, saved: true, title: 'a.dbml', source: HARNESS_SOURCE, layout: null });
    expect(editor(s)).toBeUndefined();
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
  });

  it('F2 renomeia a seleção; enum usa rename_enum', () => {
    const s = setupApp();
    s.click(s.card('st'));
    s.key(KEY.F2);
    (editor(s) as any).value = 'estado';
    editor(s).dispatch(EVENT.BLUR);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)[0].patch.new_text).toContain('Enum estado');
  });

  it('cartão selecionado ganha a borda de foco (--vscode-focusBorder via token)', () => {
    const rule = DIAGRAM_STYLE_RULES.find((r) => r.startsWith(`.${CLS.CARD}.${CLS.SELECTED} .${CLS.CARD_BODY}`));
    expect(rule).toContain(`stroke: var(${THEME_VAR.FOCUS})`);
    expect(THEME_TOKEN_MAP[THEME_TOKEN.FOCUS]).toBe('var(--vscode-focusBorder)');
  });
});
