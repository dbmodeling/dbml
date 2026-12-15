import { describe, expect, it } from 'vitest';
import {
  dockFromArrowKey,
  effectiveCollapsed,
  isHorizontalDock,
  nearestEdge,
  parseRailHidden,
  parseRailSide,
  parseToolsDock,
  toggleRailHidden,
  usefulSpan,
} from '../src/workbench/bars-layout';
import { RAIL_BUTTON, RAIL_HIDEABLE, TOOLS_DOCK, TOOLS_ISLAND } from '../src/constants';

const area = { width: 1000, height: 600 };

describe('nearestEdge', () => {
  it('encaixa na borda mais próxima do ponteiro', () => {
    expect(nearestEdge({ x: 20, y: 300 }, area, TOOLS_DOCK.RIGHT)).toBe(TOOLS_DOCK.LEFT);
    expect(nearestEdge({ x: 980, y: 300 }, area, TOOLS_DOCK.LEFT)).toBe(TOOLS_DOCK.RIGHT);
    expect(nearestEdge({ x: 500, y: 10 }, area, TOOLS_DOCK.LEFT)).toBe(TOOLS_DOCK.TOP);
    expect(nearestEdge({ x: 500, y: 590 }, area, TOOLS_DOCK.LEFT)).toBe(TOOLS_DOCK.BOTTOM);
  });

  it('no empate vale a borda atual', () => {
    // centro exato: as quatro distâncias são 500/500/300/300; topo e base empatam
    expect(nearestEdge({ x: 500, y: 300 }, area, TOOLS_DOCK.BOTTOM)).toBe(TOOLS_DOCK.BOTTOM);
    expect(nearestEdge({ x: 500, y: 300 }, area, TOOLS_DOCK.TOP)).toBe(TOOLS_DOCK.TOP);
    // empate entre as quatro: vale a atual
    expect(nearestEdge({ x: 500, y: 500 }, { width: 1000, height: 1000 }, TOOLS_DOCK.RIGHT)).toBe(TOOLS_DOCK.RIGHT);
    // empate sem a borda atual: ordem estável (topo antes da base)
    expect(nearestEdge({ x: 500, y: 300 }, area, TOOLS_DOCK.LEFT)).toBe(TOOLS_DOCK.TOP);
  });

  it('ponteiro fora da área conta como além da borda (igual ao Desktop)', () => {
    expect(nearestEdge({ x: -50, y: 300 }, area, TOOLS_DOCK.RIGHT)).toBe(TOOLS_DOCK.LEFT);
    expect(nearestEdge({ x: 500, y: 900 }, area, TOOLS_DOCK.LEFT)).toBe(TOOLS_DOCK.BOTTOM);
    expect(nearestEdge({ x: -30, y: 20 }, area, TOOLS_DOCK.TOP)).toBe(TOOLS_DOCK.LEFT);
    expect(nearestEdge({ x: 1030, y: 580 }, area, TOOLS_DOCK.LEFT)).toBe(TOOLS_DOCK.RIGHT);
  });
});

describe('preferências de layout', () => {
  it('lê lado do rail e borda da ilha com padrão para valor inválido', () => {
    expect(parseRailSide('right')).toBe('right');
    expect(parseRailSide('left')).toBe('left');
    expect(parseRailSide('top')).toBe('left');
    expect(parseRailSide(undefined)).toBe('left');
    expect(parseToolsDock('bottom')).toBe('bottom');
    expect(parseToolsDock('top')).toBe('top');
    expect(parseToolsDock('diagonal')).toBe('left');
    expect(parseToolsDock(3)).toBe('left');
  });

  it('descarta ID desconhecido, palette e appearance em railHidden', () => {
    expect(parseRailHidden(['agent', 'futuro', 'palette', 'appearance', 'theme'])).toEqual(['agent', 'theme']);
    expect(parseRailHidden('agent')).toEqual([]);
    expect(parseRailHidden(undefined)).toEqual([]);
    expect(parseRailHidden([1, null, 'agent'])).toEqual(['agent']);
  });

  it('remove duplicados e mantém a ordem canônica do rail', () => {
    expect(parseRailHidden(['theme', 'files', 'theme'])).toEqual([RAIL_BUTTON.FILES, RAIL_BUTTON.THEME]);
  });

  it('alterna um botão ocultável e ignora os sempre visíveis', () => {
    expect(toggleRailHidden([], RAIL_BUTTON.AGENT)).toEqual(['agent']);
    expect(toggleRailHidden(['agent'], RAIL_BUTTON.AGENT)).toEqual([]);
    expect(toggleRailHidden([], RAIL_BUTTON.PALETTE)).toEqual([]);
    expect(toggleRailHidden([], RAIL_BUTTON.APPEARANCE)).toEqual([]);
    expect(RAIL_HIDEABLE).not.toContain(RAIL_BUTTON.PALETTE);
  });
});

describe('ilha de ferramentas', () => {
  it('Shift+Setas escolhem a borda', () => {
    expect(dockFromArrowKey('ArrowLeft')).toBe(TOOLS_DOCK.LEFT);
    expect(dockFromArrowKey('ArrowRight')).toBe(TOOLS_DOCK.RIGHT);
    expect(dockFromArrowKey('ArrowUp')).toBe(TOOLS_DOCK.TOP);
    expect(dockFromArrowKey('ArrowDown')).toBe(TOOLS_DOCK.BOTTOM);
    expect(dockFromArrowKey('Enter')).toBeNull();
  });

  it('topo e base são horizontais', () => {
    expect(isHorizontalDock(TOOLS_DOCK.TOP)).toBe(true);
    expect(isHorizontalDock(TOOLS_DOCK.BOTTOM)).toBe(true);
    expect(isHorizontalDock(TOOLS_DOCK.LEFT)).toBe(false);
    expect(isHorizontalDock(TOOLS_DOCK.RIGHT)).toBe(false);
  });

  it('o espaço útil desconta folgas e reservas de cada borda', () => {
    const c = { width: 1000, height: 800 };
    expect(usefulSpan(c, TOOLS_DOCK.TOP)).toBe(1000 - 2 * TOOLS_ISLAND.EDGE_GAP_PX);
    expect(usefulSpan(c, TOOLS_DOCK.BOTTOM)).toBe(1000 - TOOLS_ISLAND.EDGE_GAP_PX - TOOLS_ISLAND.BOTTOM_RESERVE_PX);
    expect(usefulSpan(c, TOOLS_DOCK.LEFT)).toBe(800 - 2 * TOOLS_ISLAND.EDGE_GAP_PX);
    expect(usefulSpan(c, TOOLS_DOCK.RIGHT)).toBe(800 - TOOLS_ISLAND.EDGE_GAP_PX - TOOLS_ISLAND.RIGHT_RESERVE_BOTTOM_PX);
  });

  it('recolhe sozinha quando o espaço útil (não o total) é pequeno, sem mudar a preferência', () => {
    const minW = TOOLS_ISLAND.AUTO_COLLAPSE_BELOW_PX;
    const minH = TOOLS_ISLAND.AUTO_COLLAPSE_BELOW_HEIGHT_PX;
    const gap = TOOLS_ISLAND.EDGE_GAP_PX;
    // topo: largura total = mínimo + 2 folgas cabe; um pixel a menos não
    expect(effectiveCollapsed(false, { width: minW + 2 * gap, height: 900 }, TOOLS_DOCK.TOP)).toBe(false);
    expect(effectiveCollapsed(false, { width: minW + 2 * gap - 1, height: 900 }, TOOLS_DOCK.TOP)).toBe(true);
    // base: a reserva do zoom/minimapa também conta (a largura total sozinha enganaria)
    const bottomW = minW + gap + TOOLS_ISLAND.BOTTOM_RESERVE_PX;
    expect(effectiveCollapsed(false, { width: bottomW, height: 900 }, TOOLS_DOCK.BOTTOM)).toBe(false);
    expect(effectiveCollapsed(false, { width: bottomW - 1, height: 900 }, TOOLS_DOCK.BOTTOM)).toBe(true);
    expect(effectiveCollapsed(false, { width: minW + 2 * gap, height: 900 }, TOOLS_DOCK.BOTTOM)).toBe(true);
    // laterais: altura útil
    expect(effectiveCollapsed(false, { width: 300, height: minH + 2 * gap }, TOOLS_DOCK.LEFT)).toBe(false);
    expect(effectiveCollapsed(false, { width: 300, height: minH + 2 * gap - 1 }, TOOLS_DOCK.LEFT)).toBe(true);
    const rightH = minH + gap + TOOLS_ISLAND.RIGHT_RESERVE_BOTTOM_PX;
    expect(effectiveCollapsed(false, { width: 300, height: rightH }, TOOLS_DOCK.RIGHT)).toBe(false);
    expect(effectiveCollapsed(false, { width: 300, height: rightH - 1 }, TOOLS_DOCK.RIGHT)).toBe(true);
    // preferência vence; sem layout não recolhe
    expect(effectiveCollapsed(true, { width: 3000, height: 3000 }, TOOLS_DOCK.LEFT)).toBe(true);
    expect(effectiveCollapsed(false, { width: 0, height: 0 }, TOOLS_DOCK.TOP)).toBe(false);
  });

  it('a abertura temporária desfaz só o recolhimento automático', () => {
    const tiny = { width: 100, height: 100 };
    expect(effectiveCollapsed(false, tiny, TOOLS_DOCK.TOP, true)).toBe(false);
    expect(effectiveCollapsed(true, tiny, TOOLS_DOCK.TOP, true)).toBe(true);
  });
});
