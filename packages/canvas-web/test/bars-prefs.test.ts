// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from 'vitest';
import { loadPrefs } from '../src/workbench/prefs-store';

const KEY = 'dbmodeling.prefs';

beforeEach(() => localStorage.clear());

describe('preferências do layout das barras', () => {
  it('arquivo antigo sem as chaves usa os padrões', () => {
    localStorage.setItem(KEY, JSON.stringify({ mode: 'light', uiScale: 1.15 }));
    const prefs = loadPrefs();
    expect(prefs.mode).toBe('light');
    expect(prefs.railSide).toBe('left');
    expect(prefs.toolsDock).toBe('left');
    expect(prefs.toolsCollapsed).toBe(false);
    expect(prefs.railHidden).toEqual([]);
  });

  it('lê o que foi salvo (roundtrip)', () => {
    localStorage.setItem(
      KEY,
      JSON.stringify({ railSide: 'right', toolsDock: 'bottom', toolsCollapsed: true, railHidden: ['import', 'agent'] }),
    );
    const prefs = loadPrefs();
    expect(prefs).toMatchObject({ railSide: 'right', toolsDock: 'bottom', toolsCollapsed: true, railHidden: ['import', 'agent'] });
    localStorage.setItem(KEY, JSON.stringify(prefs));
    expect(loadPrefs()).toMatchObject({ railSide: 'right', toolsDock: 'bottom', toolsCollapsed: true, railHidden: ['import', 'agent'] });
  });

  it('descarta valores inválidos e mantém o resto', () => {
    localStorage.setItem(
      KEY,
      JSON.stringify({
        railSide: 'middle',
        toolsDock: 'diagonal',
        toolsCollapsed: 'sim',
        railHidden: ['palette', 'appearance', 'id-do-futuro', 'theme'],
        mode: 'light',
      }),
    );
    const prefs = loadPrefs();
    expect(prefs.railSide).toBe('left');
    expect(prefs.toolsDock).toBe('left');
    expect(prefs.toolsCollapsed).toBe(false);
    expect(prefs.railHidden).toEqual(['theme']);
    expect(prefs.mode).toBe('light');
  });
});
