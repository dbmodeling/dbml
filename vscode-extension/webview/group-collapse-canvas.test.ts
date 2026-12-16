import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ACTION_ID, DIAGRAM_COMMAND, DIAGRAM_EVENT, ELEMENT_KIND } from '../shared/protocol.js';
import { CLS, CONTEXT_MENU, DATA, EVENT, GROUP_COLLAPSE_TEXT_EN, KEY, NODE_KIND, VIEW } from './constants.js';
import { boundsOfTableOrBlock } from './scene-model.js';
import type { FakeElement } from './test/fakeDom.js';
import { setupApp } from './test/appHarness.js';
import { loadRealParser } from './test/loadParser.js';

const parser = loadRealParser();

/** `orders` e `items` no grupo `sales`; duas relações do grupo para `users`, uma interna. */
const SOURCE = [
  'Table users {',
  '  id int [pk]',
  '}',
  'Table orders {',
  '  id int [pk]',
  '  user_id int',
  '  item_id int',
  '}',
  'Table items {',
  '  id int [pk]',
  '  user_id int',
  '}',
  'Table loose {',
  '  id int [pk]',
  '}',
  'Ref: orders.user_id > users.id',
  'Ref: items.user_id > users.id',
  'Ref: orders.item_id > items.id',
  'TableGroup sales {',
  '  orders',
  '  items',
  '}',
  '',
].join('\n');

const POSITIONS = {
  users: { x: 0, y: 0 },
  orders: { x: 400, y: 0 },
  items: { x: 400, y: 300 },
  loose: { x: 0, y: 600 },
};
const COLLAPSED = { tables: POSITIONS, groups: { sales: { collapsed: true } } };
const EXPANDED = { tables: POSITIONS };

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

type App = ReturnType<typeof setupApp>;
const boot = (layout: unknown = COLLAPSED, source = SOURCE): App => setupApp(source, { layout, parser });
const blocks = (s: App): FakeElement[] => s.svg().findAll((el) => el.attrs[DATA.KIND] === NODE_KIND.BLOCK);
const block = (s: App): FakeElement => blocks(s)[0];
const cardNames = (s: App): string[] => s.svg().byClass(CLS.CARD).map((c) => c.attrs[DATA.NAME]);
const toggles = (s: App): FakeElement[] => s.svg().findAll((el) => el.attrs[DATA.GROUP_TOGGLE] !== undefined);
const lastLayout = (s: App) => {
  vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
  return s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT).at(-1)!.layout;
};
const shiftK = (s: App) => s.key('K', { shiftKey: true });
const undo = (s: App) => s.key(KEY.Z, { ctrlKey: true });
const redo = (s: App) => s.key(KEY.Z, { ctrlKey: true, shiftKey: true });

describe.skipIf(!parser)('grupos recolhidos no canvas do webview (núcleo Wasm real)', () => {
  it('sidecar recolhido: bloco com nome e "2 tables", tabelas do grupo fora do canvas', () => {
    const s = boot();
    expect(blocks(s)).toHaveLength(1);
    expect(block(s).attrs[DATA.NAME]).toBe('sales');
    expect(block(s).textContent).toContain('sales');
    expect(block(s).textContent).toContain(GROUP_COLLAPSE_TEXT_EN.tables(2));
    expect(block(s).attrs['aria-label']).toBe(GROUP_COLLAPSE_TEXT_EN.blockLabel('sales', 2));
    expect(block(s).attrs.tabindex).toBe('0');
    expect(cardNames(s).sort()).toEqual(['loose', 'users']);
  });

  it('relações do grupo para o mesmo destino viram uma ligação com contador; a interna some', () => {
    const s = boot();
    const links = s.svg().byClass(CLS.GROUPED_LINK);
    expect(links).toHaveLength(1);
    expect(links[0].byClass(CLS.LINK_COUNTER_TEXT)[0].textContent).toBe('2');
    expect(s.svg().byClass(CLS.EDGE)).toHaveLength(0);
  });

  it('com uma relação só, a ligação do bloco mantém o desenho normal, com a cardinalidade em cada ponta (D5)', () => {
    const s = boot(COLLAPSED, SOURCE.replace('TableGroup sales', 'Ref: loose.id > orders.id\nTableGroup sales'));
    const links = s.svg().byClass(CLS.GROUPED_LINK);
    const single = links.find((l) => l.byClass(CLS.LINK_COUNTER).length === 0)!;
    const labels = single.byClass(CLS.EDGE_LABEL);
    expect(labels.map((l) => l.textContent).sort()).toEqual(['1', 'N']);
    // `N` fica na ponta de `loose` (y = 600), `1` na do bloco (y = 0).
    const many = labels.find((l) => l.textContent === 'N')!;
    const one = labels.find((l) => l.textContent === '1')!;
    expect(Number(many.attrs.y)).toBeGreaterThan(Number(one.attrs.y));
    // A ligação com contador continua sem cardinalidade.
    const grouped = links.find((l) => l.byClass(CLS.LINK_COUNTER).length > 0)!;
    expect(grouped.byClass(CLS.EDGE_LABEL)).toHaveLength(0);
  });

  it('Shift+K na tabela recolhe o grupo, a seleção passa ao bloco e Ctrl+Z / Ctrl+Shift+Z são um passo', () => {
    const s = boot(EXPANDED);
    expect(blocks(s)).toHaveLength(0);
    s.click(s.card('orders'));
    expect(shiftK(s).defaultPrevented).toBe(true);
    expect(blocks(s)).toHaveLength(1);
    expect(block(s).classList.contains(CLS.SELECTED)).toBe(true);
    expect(lastLayout(s).groups).toEqual({ sales: { collapsed: true } });

    expect(undo(s).defaultPrevented).toBe(true);
    expect(blocks(s)).toHaveLength(0);
    expect(cardNames(s)).toContain('orders');
    expect(redo(s).defaultPrevented).toBe(true);
    expect(blocks(s)).toHaveLength(1);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
  });

  it('recolher todos e expandir todos: cada um é um passo de desfazer', () => {
    const s = boot(EXPANDED);
    s.app.runAction(ACTION_ID.COLLAPSE_ALL_GROUPS);
    expect(blocks(s)).toHaveLength(1);
    s.app.runAction(ACTION_ID.EXPAND_ALL_GROUPS);
    expect(blocks(s)).toHaveLength(0);
    undo(s);
    expect(blocks(s)).toHaveLength(1);
    undo(s);
    expect(blocks(s)).toHaveLength(0);
  });

  it('Enter no bloco selecionado expande; duplo clique no bloco também', () => {
    const s = boot();
    s.click(block(s));
    expect(s.key(KEY.ENTER).defaultPrevented).toBe(true);
    expect(blocks(s)).toHaveLength(0);

    // Expandir devolve a seleção às tabelas do grupo: Shift+K recolhe de novo.
    expect(s.card('orders').classList.contains(CLS.SELECTED)).toBe(true);
    expect(s.card('items').classList.contains(CLS.SELECTED)).toBe(true);
    shiftK(s);
    expect(blocks(s)).toHaveLength(1);
    s.svg().dispatch(EVENT.DBLCLICK, { target: block(s) });
    expect(blocks(s)).toHaveLength(0);
  });

  it('o botão da etiqueta do grupo recolhe e o do bloco expande', () => {
    const s = boot(EXPANDED);
    const frameToggle = toggles(s).find((t) => t.attrs[DATA.GROUP_TOGGLE] === 'sales')!;
    s.ptr(EVENT.POINTER_DOWN, frameToggle);
    expect(blocks(s)).toHaveLength(1);
    const blockToggle = block(s).findAll((el) => el.attrs[DATA.GROUP_TOGGLE] === 'sales')[0];
    expect(blockToggle).toBeDefined();
    s.ptr(EVENT.POINTER_DOWN, blockToggle);
    expect(blocks(s)).toHaveLength(0);
  });

  it('arrastar o bloco 200 px move todas as tabelas escondidas com o mesmo arranjo', () => {
    const s = boot();
    const start = s.toScreen({ x: 410, y: 10 });
    const end = s.toScreen({ x: 610, y: 10 });
    s.ptr(EVENT.POINTER_DOWN, block(s), start);
    s.ptr(EVENT.POINTER_MOVE, block(s), end);
    s.ptr(EVENT.POINTER_UP, block(s), end);
    const tables = lastLayout(s).tables;
    expect(tables.orders).toMatchObject({ x: 600, y: 0 });
    expect(tables.items).toMatchObject({ x: 600, y: 300 });
    expect(tables.users).toMatchObject({ x: 0, y: 0 });
    expect(blocks(s)).toHaveLength(1);
  });

  it('Alt+seta no bloco move as tabelas escondidas (um passo de desfazer); Enter no bloco com foco expande', () => {
    const s = boot();
    s.click(block(s));
    s.key(KEY.ARROW_RIGHT, { altKey: true });
    expect(lastLayout(s).tables.items).toMatchObject({ x: 408, y: 300 });
    undo(s);
    expect(lastLayout(s).tables.items).toMatchObject({ x: 400, y: 300 });

    s.key(KEY.ESCAPE);
    block(s).focus();
    expect(s.key(KEY.ENTER).defaultPrevented).toBe(true);
    expect(blocks(s)).toHaveLength(0);
  });

  it('Excluir e Copiar nunca alcançam tabelas escondidas; Ctrl+A só pega as visíveis', () => {
    const s = boot();
    s.click(block(s));
    s.key(KEY.DELETE);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
    expect(s.clip('copy').written).toEqual({});

    s.key(KEY.A, { ctrlKey: true });
    const copied = s.clip('copy').written['text/plain'];
    expect(copied).toContain('users');
    expect(copied).not.toContain('orders');
    expect(copied).not.toContain('items');
  });

  it('o retângulo de seleção seleciona o bloco, não as tabelas escondidas', () => {
    const s = boot();
    const a = s.toScreen({ x: 350, y: -50 });
    const b = s.toScreen({ x: 700, y: 200 });
    s.ptr(EVENT.POINTER_DOWN, undefined, a);
    s.ptr(EVENT.POINTER_MOVE, undefined, b);
    s.ptr(EVENT.POINTER_UP, undefined, b);
    expect(block(s).classList.contains(CLS.SELECTED)).toBe(true);
    s.key(KEY.DELETE);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
  });

  it('navegar até tabela escondida (reveal) expande o grupo antes de selecionar', () => {
    const s = boot();
    s.dispatch({ type: DIAGRAM_EVENT.REVEAL, kind: ELEMENT_KIND.TABLE, name: 'orders' });
    expect(blocks(s)).toHaveLength(0);
    expect(s.card('orders').classList.contains(CLS.SELECTED)).toBe(true);
    undo(s);
    expect(blocks(s)).toHaveLength(1);
  });

  it('tabela criada em (ou movida para) um grupo recolhido expande o grupo', () => {
    const s = boot();
    const next = SOURCE.replace('  items\n}', '  items\n  loose\n}');
    s.dispatch({ type: DIAGRAM_EVENT.UPDATE, documentId: 'file:///a.dbml', version: 4, saved: false, title: 'a.dbml', source: next, layout: COLLAPSED });
    expect(blocks(s)).toHaveLength(0);
    expect(cardNames(s)).toContain('loose');
  });

  it('soltar uma relação no bloco é recusado, com dica para expandir', () => {
    const s = boot();
    const port = s.card('users').findAll((el) => el.attrs[DATA.PORT] !== undefined)[0];
    const at = s.toScreen({ x: 450, y: 40 });
    s.ptr(EVENT.POINTER_DOWN, port, s.toScreen({ x: 260, y: 50 }));
    s.ptr(EVENT.POINTER_MOVE, block(s), at);
    s.ptr(EVENT.POINTER_UP, block(s), at);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
    expect(s.root.byClass(CLS.NOTICE)[0]?.textContent).toBe(GROUP_COLLAPSE_TEXT_EN.LINK_ON_BLOCK);
  });

  it('modo Foco: o bloco vizinho fica aceso, o que está longe esmaece', () => {
    const s = boot();
    s.click(s.card('users'));
    s.app.runAction(ACTION_ID.FOCUS_MODE);
    expect(block(s).classList.contains(CLS.DIMMED)).toBe(false);
    expect(s.card('loose').classList.contains(CLS.DIMMED)).toBe(true);
    expect(s.svg().byClass(CLS.GROUPED_LINK)[0].classList.contains(CLS.DIMMED)).toBe(false);
  });

  it('menu de contexto: seção própria para o bloco e "recolher todos" no fundo quando há grupos', () => {
    const s = boot();
    s.svg().dispatch(EVENT.CONTEXT_MENU, { target: block(s), button: 2 });
    expect(JSON.parse(s.svg().attrs[CONTEXT_MENU.ATTR])[CONTEXT_MENU.SECTION_KEY]).toBe(CONTEXT_MENU.SECTION.BLOCK);
    s.svg().dispatch(EVENT.CONTEXT_MENU, { target: s.svg(), button: 2 });
    const canvas = JSON.parse(s.svg().attrs[CONTEXT_MENU.ATTR]);
    expect(canvas[CONTEXT_MENU.SECTION_KEY]).toBe(CONTEXT_MENU.SECTION.CANVAS);
    expect(canvas[CONTEXT_MENU.HAS_GROUPS_KEY]).toBe(true);
  });

  it('export SVG sai como na tela: bloco e ligação agrupada', async () => {
    const s = boot();
    s.dispatch({ type: DIAGRAM_EVENT.EXPORT_REQUEST, id: 7, format: 'svg' });
    await vi.runAllTimersAsync();
    const data = s.sent(DIAGRAM_COMMAND.EXPORT_DATA).at(-1)!.data as string;
    expect(data).toContain(CLS.BLOCK);
    expect(data).toContain(CLS.GROUPED_LINK);
    expect(data).toContain(GROUP_COLLAPSE_TEXT_EN.tables(2));
    expect(data).not.toContain(CLS.GROUP_TOGGLE);
  });

  it('presença da sala: tabela escondida aponta para o retângulo do bloco', () => {
    const s = boot();
    s.dispatch({ type: DIAGRAM_EVENT.REVEAL, kind: ELEMENT_KIND.TABLE, name: 'users' });
    const model = (s.app as unknown as { view: { scene: Parameters<typeof boundsOfTableOrBlock>[0] } }).view.scene;
    const rect = boundsOfTableOrBlock(model, 'orders');
    expect(rect).toMatchObject({ x: 400, y: 0 });
    expect(boundsOfTableOrBlock(model, 'users')).toMatchObject({ x: 0, y: 0 });
  });

  it('Enter só expande blocos quando o foco está no canvas (nunca em botão da barra)', () => {
    const s = boot();
    s.click(block(s));
    const toolbarBtn = s.root.children[1].findAll((el) => el.tag === 'button')[0];
    expect(toolbarBtn).toBeDefined();
    toolbarBtn.focus();
    const onBtn = s.key(KEY.ENTER, { target: toolbarBtn });
    expect(onBtn.defaultPrevented).toBe(false);
    expect(blocks(s)).toHaveLength(1);

    block(s).focus();
    const onBlock = s.key(KEY.ENTER, { target: block(s) });
    expect(onBlock.defaultPrevented).toBe(true);
    expect(blocks(s)).toHaveLength(0);
  });

  it('recolher com a moldura do grupo selecionada transfere a seleção de GROUP para BLOCK', () => {
    const s = boot(EXPANDED);
    const groupFrame = s.svg().findAll((el) => el.attrs[DATA.KIND] === NODE_KIND.GROUP)[0];
    expect(groupFrame).toBeDefined();
    s.click(groupFrame);
    expect(groupFrame.classList.contains(CLS.SELECTED)).toBe(true);
    shiftK(s);
    expect(blocks(s)).toHaveLength(1);
    expect(block(s).classList.contains(CLS.SELECTED)).toBe(true);
  });

  it('nome inexistente no TableGroup não expande grupo recolhido; criar a tabela depois expande', () => {
    const s = boot();
    const withGhost = SOURCE.replace('  items\n}', '  items\n  ghost\n}');
    s.dispatch({
      type: DIAGRAM_EVENT.UPDATE,
      documentId: 'file:///a.dbml',
      version: 4,
      saved: false,
      title: 'a.dbml',
      source: withGhost,
      layout: COLLAPSED,
    });
    expect(blocks(s)).toHaveLength(1);

    const withGhostTable = withGhost + 'Table ghost {\n  id int [pk]\n}\n';
    s.dispatch({
      type: DIAGRAM_EVENT.UPDATE,
      documentId: 'file:///a.dbml',
      version: 5,
      saved: false,
      title: 'a.dbml',
      source: withGhostTable,
      layout: COLLAPSED,
    });
    expect(blocks(s)).toHaveLength(0);
    expect(cardNames(s)).toContain('ghost');
  });

  it('undo em sala ao vivo restaura só os grupos que o passo mudou', () => {
    const twoGroups = SOURCE + 'TableGroup auth {\n  users\n}\n';
    const s = boot(EXPANDED, twoGroups);
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_STATE, active: true, role: 'editor', readOnly: false, following: null, peers: [] });
    // usuário local recolhe `sales`
    const salesToggle = toggles(s).find((t) => t.attrs[DATA.GROUP_TOGGLE] === 'sales')!;
    s.ptr(EVENT.POINTER_DOWN, salesToggle);
    expect(blocks(s).map((b) => b.attrs[DATA.NAME])).toEqual(['sales']);
    // peer remoto recolhe `auth`
    s.dispatch({
      type: DIAGRAM_EVENT.COLLAB_LAYOUT,
      tables: POSITIONS,
      groups: { sales: { collapsed: true }, auth: { collapsed: true } },
    });
    expect(blocks(s).map((b) => b.attrs[DATA.NAME]).sort()).toEqual(['auth', 'sales']);
    // undo local expande só `sales`, mantendo `auth` recolhido
    undo(s);
    expect(blocks(s).map((b) => b.attrs[DATA.NAME])).toEqual(['auth']);
    // redo volta a recolher só `sales`, sem mexer em `auth`
    redo(s);
    expect(blocks(s).map((b) => b.attrs[DATA.NAME]).sort()).toEqual(['auth', 'sales']);
  });
});
