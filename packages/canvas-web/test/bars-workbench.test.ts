// @vitest-environment jsdom
/** Barras configuráveis na Web: rail (lado, botões, export e tema), ilha de ferramentas e menu Exibir → Aparência. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ActionId } from '../src/actions';
import { BARS_ACT, RAIL_BUTTON, TOOLS_ISLAND } from '../src/constants';
import { fakeTransport, frame, installDomStubs, mount, partsOf } from './helpers/harness';

const PREFS_KEY = 'dbmodeling.prefs';
const savedPrefs = () => JSON.parse(localStorage.getItem(PREFS_KEY) || '{}');

beforeEach(() => {
  installDomStubs();
  document.body.innerHTML = '';
  localStorage.clear();
  localStorage.setItem(PREFS_KEY, JSON.stringify({ lang: 'pt-BR' }));
});
afterEach(() => vi.unstubAllGlobals());

async function loaded() {
  const transport = fakeTransport();
  const mounted = mount(transport);
  transport.update('Table users { id int [pk] }', undefined, { saved: true });
  await frame();
  return { ...mounted, transport };
}

type Mounted = Awaited<ReturnType<typeof loaded>>;

async function run(m: Mounted, id: ActionId) {
  m.workbench.runAction(id);
  await frame();
}

const rail = (root: HTMLElement) => root.querySelector('#rail-left') as HTMLElement;
const tools = (root: HTMLElement) => root.querySelector('#tools') as HTMLElement;
const railActs = (root: HTMLElement) => [...rail(root).querySelectorAll<HTMLElement>('[data-act]')].map((b) => b.dataset.act);
const click = (el: Element | null) => el?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
const grip = (root: HTMLElement) => tools(root).querySelector(`[data-act="${TOOLS_ISLAND.GRIP_ACT}"]`) as HTMLElement;

describe('ações da titlebar no rail', () => {
  it('a titlebar perde exportar e tema; o rail ganha os quatro após Importar e acima de Aparência', async () => {
    const { root } = await loaded();
    const bar = root.querySelector('#titlebar') as HTMLElement;
    for (const act of ['ExportDbml', 'menu:export-code', 'menu:export-image', 'ToggleTheme']) {
      expect(bar.querySelector(`[data-act="${act}"]`)).toBeNull();
    }
    expect(railActs(root)).toEqual([
      'ShowFiles', 'ShowSchema', 'ShowConnections', 'ShowProblems', 'ToggleEditor', 'ToggleDiff', 'ConnectDatabase', 'ImportSqlDdl',
      'ExportDbml', 'menu:export-code', 'menu:export-image', 'ToggleAgentPanel',
      'ToggleTheme', 'menu:appearance', 'ShowShortcuts', 'OpenPalette',
    ]);
    const children = [...rail(root).children];
    const importIdx = children.findIndex((c) => (c as HTMLElement).dataset.act === 'ImportSqlDdl');
    expect(children[importIdx + 1].classList.contains('rdiv')).toBe(true);
    expect((children[importIdx + 2] as HTMLElement).dataset.act).toBe('ExportDbml');
  });

  it('Exportar imagem no rail abre o menu de formatos', async () => {
    const { root } = await loaded();
    click(rail(root).querySelector('[data-act="menu:export-image"]'));
    const menu = root.querySelector('.menu.image-menu') as HTMLElement;
    expect(menu).not.toBeNull();
    expect(menu.querySelectorAll('[data-act^="Export"]')).toHaveLength(3);
  });

  it('o alvo do tour é o botão Exportar DBML do rail (ou o rail inteiro se ele estiver oculto)', async () => {
    const m = await loaded();
    expect(m.root.querySelector('[data-tour~="export-btn"]')).toBe(rail(m.root).querySelector('[data-act="ExportDbml"]'));
    await run(m, 'RailToggleExportDbml');
    expect(m.root.querySelector('[data-tour~="export-btn"]')).toBe(rail(m.root));
    expect(rail(m.root).getAttribute('data-tour')).toContain('rail');
  });

  it('a titlebar não tem mais o menu de overflow (ficaria vazio)', async () => {
    const { root } = await loaded();
    expect(root.querySelector('[data-act="menu:overflow"]')).toBeNull();
  });

  it('o divisor some quando os três botões de exportação estão ocultos', async () => {
    const m = await loaded();
    expect(rail(m.root).querySelector('.rdiv')).not.toBeNull();
    for (const id of ['RailToggleExportDbml', 'RailToggleExportCode', 'RailToggleExportImage'] as const) await run(m, id);
    expect(rail(m.root).querySelector('.rdiv')).toBeNull();
  });
});

describe('lado do rail', () => {
  it('Rail: mover para a direita espelha a ordem e salva a preferência', async () => {
    const m = await loaded();
    const wb = m.root.querySelector('.wb') as HTMLElement;
    const main = m.root.querySelector('.main') as HTMLElement;
    expect(wb.dataset.railSide).toBe('left');
    expect(main.firstElementChild).toBe(rail(m.root));
    await run(m, 'RailMoveRight');
    expect(wb.dataset.railSide).toBe('right');
    expect(wb.classList.contains('rail-right')).toBe(true);
    expect(savedPrefs().railSide).toBe('right');
    expect(m.workbench.source).toBe('Table users { id int [pk] }');
    expect(m.transport.patches).toHaveLength(0);
    await run(m, 'RailMoveLeft');
    expect(wb.classList.contains('rail-right')).toBe(false);
    expect(savedPrefs().railSide).toBe('left');
  });

  it('não entra no undo do documento', async () => {
    const m = await loaded();
    const before = m.workbench.undoStack.length;
    await run(m, 'RailMoveRight');
    await run(m, 'ToolsDockBottom');
    await run(m, 'RailToggleAgent');
    expect(m.workbench.undoStack.length).toBe(before);
  });
});

describe('visibilidade dos botões do rail', () => {
  it('oculta e reexibe na posição original, sem tirar o atalho', async () => {
    const m = await loaded();
    await run(m, 'RailToggleAgent');
    expect(railActs(m.root)).not.toContain('ToggleAgentPanel');
    expect(savedPrefs().railHidden).toEqual([RAIL_BUTTON.AGENT]);
    // a ação do botão oculto continua acessível pela paleta/atalho
    expect(m.workbench.paletteItems().some((i) => i.id === 'ToggleAgentPanel')).toBe(true);
    await run(m, 'RailToggleAgent');
    const acts = railActs(m.root);
    expect(acts[acts.indexOf('menu:export-image') + 1]).toBe('ToggleAgentPanel');
    expect(savedPrefs().railHidden).toEqual([]);
  });

  it('Paleta e Aparência nunca saem do rail', async () => {
    const m = await loaded();
    for (const id of ['RailToggleFiles', 'RailToggleSchema', 'RailToggleProblems', 'RailToggleEditor', 'RailToggleDiff',
      'RailToggleConnect', 'RailToggleImport', 'RailToggleExportDbml', 'RailToggleExportCode', 'RailToggleExportImage',
      'RailToggleAgent', 'RailToggleTheme', 'RailToggleShortcuts'] as const) await run(m, id);
    expect(railActs(m.root)).toEqual(['menu:appearance', 'OpenPalette']);
  });
});

describe('ilha de ferramentas', () => {
  it('encaixa em cada borda com a orientação certa e salva', async () => {
    const m = await loaded();
    expect(tools(m.root).dataset.dock).toBe('left');
    expect(tools(m.root).dataset.orientation).toBe('vertical');
    for (const [id, dock, orientation] of [
      ['ToolsDockTop', 'top', 'horizontal'],
      ['ToolsDockBottom', 'bottom', 'horizontal'],
      ['ToolsDockRight', 'right', 'vertical'],
      ['ToolsDockLeft', 'left', 'vertical'],
    ] as const) {
      await run(m, id);
      expect(tools(m.root).dataset.dock).toBe(dock);
      expect(tools(m.root).dataset.orientation).toBe(orientation);
      expect(tools(m.root).getAttribute('aria-orientation')).toBe(orientation);
      expect(savedPrefs().toolsDock).toBe(dock);
    }
  });

  it('recolhe a um botão com a ferramenta ativa e expande ao clicar', async () => {
    const m = await loaded();
    await run(m, 'ToolsToggleCollapsed');
    expect(tools(m.root).dataset.collapsed).toBe('true');
    expect(savedPrefs().toolsCollapsed).toBe(true);
    const buttons = tools(m.root).querySelectorAll('button');
    expect(buttons).toHaveLength(1);
    expect(buttons[0].getAttribute('aria-expanded')).toBe('false');
    click(buttons[0]);
    await frame();
    expect(tools(m.root).dataset.collapsed).toBe('false');
    expect(tools(m.root).querySelectorAll('button').length).toBeGreaterThan(5);
    expect(savedPrefs().toolsCollapsed).toBe(false);
  });

  it('com a ilha recolhida, o atalho T ainda cria tabela', async () => {
    const m = await loaded();
    await run(m, 'ToolsToggleCollapsed');
    const spy = vi.spyOn(partsOf(m.workbench).doc, 'dispatch');
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 't' }));
    expect(spy).toHaveBeenCalledWith({ action: 'add_table', payload: {} });
  });

  it('duplo clique na alça recolhe', async () => {
    const m = await loaded();
    grip(m.root).dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    await frame();
    expect(tools(m.root).dataset.collapsed).toBe('true');
  });

  it('Shift+Setas na alça mudam a borda e Enter recolhe', async () => {
    const m = await loaded();
    grip(m.root).focus();
    grip(m.root).dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', shiftKey: true, bubbles: true }));
    await frame();
    expect(tools(m.root).dataset.dock).toBe('right');
    grip(m.root).dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', shiftKey: true, bubbles: true }));
    await frame();
    expect(tools(m.root).dataset.dock).toBe('top');
    expect(document.activeElement).toBe(grip(m.root));
    grip(m.root).dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await frame();
    expect(tools(m.root).dataset.collapsed).toBe('true');
  });

  describe('arrasto da alça', () => {
    const stubSurface = (root: HTMLElement) => {
      (root.querySelector('#surface') as HTMLElement).getBoundingClientRect = () =>
        ({ left: 100, top: 50, right: 1100, bottom: 650, width: 1000, height: 600, x: 100, y: 50, toJSON() {} }) as DOMRect;
    };
    const pointer = (type: string, x: number, y: number) =>
      new MouseEvent(type, { clientX: x, clientY: y, button: 0, bubbles: true });

    it('solta perto do topo: encaixa no topo e salva', async () => {
      const m = await loaded();
      stubSurface(m.root);
      grip(m.root).dispatchEvent(pointer('pointerdown', 110, 300));
      window.dispatchEvent(pointer('pointermove', 600, 60));
      expect(m.root.querySelector(`#${TOOLS_ISLAND.PREVIEW_ID}`)).not.toBeNull();
      expect(m.root.querySelectorAll(`.${TOOLS_ISLAND.ZONE_CLASS}`)).toHaveLength(4);
      window.dispatchEvent(pointer('pointerup', 600, 60));
      await frame();
      expect(tools(m.root).dataset.dock).toBe('top');
      expect(savedPrefs().toolsDock).toBe('top');
      expect(m.root.querySelector(`#${TOOLS_ISLAND.PREVIEW_ID}`)).toBeNull();
      expect(m.root.querySelector(`.${TOOLS_ISLAND.ZONE_CLASS}`)).toBeNull();
    });

    it('Esc cancela sem mudar nada', async () => {
      const m = await loaded();
      stubSurface(m.root);
      grip(m.root).dispatchEvent(pointer('pointerdown', 110, 300));
      window.dispatchEvent(pointer('pointermove', 600, 640));
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
      window.dispatchEvent(pointer('pointerup', 600, 640));
      await frame();
      expect(tools(m.root).dataset.dock).toBe('left');
      expect(savedPrefs().toolsDock).toBeUndefined();
      expect(m.root.querySelector(`#${TOOLS_ISLAND.PREVIEW_ID}`)).toBeNull();
    });

    it('clique sem arrastar (abaixo do limiar) não faz nada', async () => {
      const m = await loaded();
      stubSurface(m.root);
      grip(m.root).dispatchEvent(pointer('pointerdown', 110, 300));
      window.dispatchEvent(pointer('pointermove', 110 + TOOLS_ISLAND.DRAG_THRESHOLD_PX - 1, 300));
      window.dispatchEvent(pointer('pointerup', 110, 300));
      await frame();
      expect(tools(m.root).dataset.dock).toBe('left');
      expect(tools(m.root).dataset.collapsed).toBe('false');
    });
  });

  describe('canvas pequeno', () => {
    const stubSize = (root: HTMLElement, width: number, height = 800) => {
      (root.querySelector('#surface') as HTMLElement).getBoundingClientRect = () =>
        ({ left: 0, top: 0, right: width, bottom: height, width, height, x: 0, y: 0, toJSON() {} }) as DOMRect;
    };
    const small = TOOLS_ISLAND.AUTO_COLLAPSE_BELOW_PX; // útil < mínimo em topo e base

    it('preferência recolhida + canvas pequeno: expandir grava false e abre já no primeiro clique', async () => {
      localStorage.setItem(PREFS_KEY, JSON.stringify({ lang: 'pt-BR', toolsDock: 'top', toolsCollapsed: true }));
      const m = await loaded();
      stubSize(m.root, small);
      await run(m, 'RailMoveLeft'); // força um novo render com o tamanho simulado
      await run(m, 'RailMoveRight');
      expect(tools(m.root).dataset.collapsed).toBe('true');
      click(tools(m.root).querySelector('button'));
      await frame();
      expect(savedPrefs().toolsCollapsed).toBe(false);
      expect(tools(m.root).dataset.collapsed).toBe('false');
    });

    it('recolhida só por falta de espaço: o clique abre sem gravar a preferência', async () => {
      const m = await loaded();
      stubSize(m.root, small);
      await run(m, 'ToolsDockTop');
      expect(tools(m.root).dataset.collapsed).toBe('true');
      click(tools(m.root).querySelector('button'));
      await frame();
      expect(tools(m.root).dataset.collapsed).toBe('false');
      expect(savedPrefs().toolsCollapsed).toBe(false);
    });

    it('mudar a borda zera a abertura temporária', async () => {
      const m = await loaded();
      stubSize(m.root, small);
      await run(m, 'ToolsDockTop');
      click(tools(m.root).querySelector('button'));
      await frame();
      expect(tools(m.root).dataset.collapsed).toBe('false');
      await run(m, 'ToolsDockBottom');
      expect(tools(m.root).dataset.collapsed).toBe('true');
    });
  });

  it('a alça é um botão focável com nome acessível', async () => {
    const { root } = await loaded();
    expect(grip(root).tagName).toBe('BUTTON');
    expect(grip(root).getAttribute('aria-label')).toBeTruthy();
  });
});

describe('comandos e menu Exibir → Aparência', () => {
  it('os comandos aparecem na paleta no grupo Exibir', async () => {
    const m = await loaded();
    const labels = m.workbench.paletteItems().map((i) => i.label);
    for (const label of [
      'Rail: mover para a esquerda',
      'Rail: mover para a direita',
      'Ferramentas: mover para a esquerda',
      'Ferramentas: mover para a direita',
      'Ferramentas: mover para o topo',
      'Ferramentas: mover para a base',
      'Ferramentas: recolher/expandir',
      'Rail: mostrar/ocultar Agente ACP',
      'Rail: mostrar/ocultar Exportar DBML',
      'Layout: restaurar padrão',
    ]) {
      expect(labels, label).toContain(label);
    }
  });

  const openAppearance = async (m: Mounted) => {
    click(m.root.querySelector('[data-act="menu:main"]'));
    click(m.root.querySelector('[data-act="menu-sub"][data-sub="Exibir"]'));
    const first = m.root.querySelectorAll('.menus .menu')[1].querySelector('.mi') as HTMLElement;
    expect(first.dataset.act).toBe(BARS_ACT.OPEN_MENU);
    click(first);
  };

  it('Aparência é o primeiro item de Exibir e mostra o estado atual marcado', async () => {
    const m = await loaded();
    await run(m, 'ToolsDockBottom');
    await openAppearance(m);
    click(m.root.querySelector(`[data-act="${BARS_ACT.OPEN_SUB}"][data-sub3="tools-dock"]`));
    const checked = (act: string) => m.root.querySelector(`[data-act="${act}"]`)?.getAttribute('aria-checked');
    expect(checked('ToolsDockBottom')).toBe('true');
    expect(checked('ToolsDockTop')).toBe('false');
    expect(checked('ToolsDockLeft')).toBe('false');
    expect(checked('ToolsDockRight')).toBe('false');
  });

  it('escolher uma opção aplica, salva e mantém o menu aberto refletindo a mudança', async () => {
    const m = await loaded();
    await openAppearance(m);
    click(m.root.querySelector(`[data-act="${BARS_ACT.OPEN_SUB}"][data-sub3="rail-side"]`));
    click(m.root.querySelector('[data-act="RailMoveRight"]'));
    await frame();
    expect(savedPrefs().railSide).toBe('right');
    expect(m.root.querySelector('[data-act="RailMoveRight"]')?.getAttribute('aria-checked')).toBe('true');
    expect(m.root.querySelector('[data-act="RailMoveLeft"]')?.getAttribute('aria-checked')).toBe('false');
  });

  it('"Recolher ferramentas" é uma caixa marcável que reflete a paleta', async () => {
    const m = await loaded();
    await run(m, 'ToolsToggleCollapsed');
    await openAppearance(m);
    const box = m.root.querySelector('[data-act="ToolsToggleCollapsed"][role="menuitemcheckbox"]') as HTMLElement;
    expect(box.getAttribute('aria-checked')).toBe('true');
  });

  it('lista os botões do rail; Paleta e Aparência ficam marcados e desabilitados', async () => {
    const m = await loaded();
    await run(m, 'RailToggleAgent');
    await openAppearance(m);
    click(m.root.querySelector(`[data-act="${BARS_ACT.OPEN_SUB}"][data-sub3="rail-buttons"]`));
    const agent = m.root.querySelector('[data-act="RailToggleAgent"]') as HTMLElement;
    expect(agent.getAttribute('aria-checked')).toBe('false');
    const files = m.root.querySelector('[data-act="RailToggleFiles"]') as HTMLElement;
    expect(files.getAttribute('aria-checked')).toBe('true');
    for (const id of [RAIL_BUTTON.PALETTE, RAIL_BUTTON.APPEARANCE]) {
      const fixed = m.root.querySelector(`[data-rail-fixed="${id}"]`) as HTMLButtonElement;
      expect(fixed.disabled).toBe(true);
      expect(fixed.getAttribute('aria-checked')).toBe('true');
      expect(fixed.textContent).toContain('sempre visível');
    }
  });

  it('Layout: restaurar padrão volta tudo ao padrão', async () => {
    const m = await loaded();
    await run(m, 'RailMoveRight');
    await run(m, 'ToolsDockBottom');
    await run(m, 'ToolsToggleCollapsed');
    await run(m, 'RailToggleImport');
    await run(m, 'RestoreBarsLayout');
    expect(savedPrefs()).toMatchObject({ railSide: 'left', toolsDock: 'left', toolsCollapsed: false, railHidden: [] });
    expect(railActs(m.root)).toContain('ImportSqlDdl');
    expect(tools(m.root).dataset.dock).toBe('left');
    expect(tools(m.root).dataset.collapsed).toBe('false');
  });
});

describe('persistência', () => {
  it('abre com o layout salvo', async () => {
    localStorage.setItem(
      PREFS_KEY,
      JSON.stringify({ lang: 'pt-BR', railSide: 'right', toolsDock: 'bottom', railHidden: ['import'] }),
    );
    const { root } = await loaded();
    expect((root.querySelector('.wb') as HTMLElement).classList.contains('rail-right')).toBe(true);
    expect(tools(root).dataset.dock).toBe('bottom');
    expect(railActs(root)).not.toContain('ImportSqlDdl');
  });
});
