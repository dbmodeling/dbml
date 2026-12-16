import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT } from '../shared/protocol.js';
import { VIEW } from './constants.js';
import { setupApp } from './test/appHarness.js';

const SOURCE = 'Table a {}\nTable b {}\nTableGroup core { a b }\nTableGroup vazio { }';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const lastLayout = (s: ReturnType<typeof setupApp>) => s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT).at(-1)!.layout;

describe('grupos recolhidos no webview (estado de sessão)', () => {
  it('sidecar com collapsed true abre o grupo recolhido; false e entradas fantasma não contam', () => {
    const s = setupApp(SOURCE, { layout: { groups: { core: { collapsed: true }, off: { collapsed: false }, fantasma: { collapsed: true } } } });
    expect([...s.app.collapsedGroups()]).toEqual(['core']);
  });

  it('recolher e expandir gravam só o sidecar e nunca emitem apply_patch', () => {
    const s = setupApp(SOURCE, { layout: { groups: { core: { color: '#111111' } } } });
    expect(s.app.setGroupCollapsed('core', true)).toBe(true);
    expect(s.app.setGroupCollapsed('core', true)).toBe(false);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(lastLayout(s).groups).toEqual({ core: { color: '#111111', collapsed: true } });

    expect(s.app.setGroupCollapsed('core', false)).toBe(true);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(lastLayout(s).groups).toEqual({ core: { color: '#111111' } });
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
    expect(s.app.document?.source).toBe(SOURCE);
  });

  it('sem cor, expandir remove a entrada e a chave groups', () => {
    const s = setupApp(SOURCE);
    s.app.setGroupCollapsed('core', true);
    s.app.setGroupCollapsed('core', false);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(lastLayout(s)).not.toHaveProperty('groups');
  });

  it('grupo inexistente ou vazio é ignorado ao recolher', () => {
    const s = setupApp(SOURCE);
    expect(s.app.setGroupCollapsed('fantasma', true)).toBe(false);
    expect(s.app.setGroupCollapsed('vazio', true)).toBe(false);
    expect([...s.app.collapsedGroups()]).toEqual([]);
  });

  it('renomear o grupo no texto leva o recolhimento junto', () => {
    const s = setupApp(SOURCE, { layout: { groups: { core: { collapsed: true } } } });
    s.dispatch({ type: DIAGRAM_EVENT.EXTERNAL_CHANGE, documentId: 'file:///a.dbml', version: 4, saved: true, title: 'a.dbml', source: SOURCE.replace('TableGroup core', 'TableGroup novo') });
    expect([...s.app.collapsedGroups()]).toEqual(['novo']);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(lastLayout(s).groups).toEqual({ novo: { collapsed: true } });
  });

  it('o estado dos grupos que chega da sala entra no sidecar em memória', () => {
    const s = setupApp(SOURCE);
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_LAYOUT, tables: {}, groups: { core: { collapsed: true } } });
    expect([...s.app.collapsedGroups()]).toEqual(['core']);
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_LAYOUT, tables: {}, groups: {} });
    expect([...s.app.collapsedGroups()]).toEqual([]);
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_LAYOUT, tables: {} });
    expect([...s.app.collapsedGroups()]).toEqual([]);
  });
});
