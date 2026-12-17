/** Padrões de abertura do diagrama (#251/#252): minimapa por limiar, modo estreito e área livre da tabela nova. */
import { describe, expect, it } from 'vitest';
import { FREE_SPOT, VIEW_DEFAULTS } from '../src/constants';
import {
  effectiveMinimap,
  findFreeSpot,
  isNarrowWidth,
  minimapOpenByDefault,
  screenBoxToWorld,
  type Box,
} from '../src/view-defaults';

const CARD = { w: 260, h: 104 };
const OPTS = { gap: FREE_SPOT.GAP, maxRing: FREE_SPOT.MAX_RING };

function overlaps(a: Box, b: Box): boolean {
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}

describe('minimapa por limiar de tabelas', () => {
  it('diagrama pequeno (o exemplo tem 8 tabelas) abre sem minimapa', () => {
    expect(minimapOpenByDefault(8)).toBe(false);
    expect(minimapOpenByDefault(VIEW_DEFAULTS.MINIMAP_AUTO_MIN_TABLES - 1)).toBe(false);
  });

  it('diagrama a partir do limiar abre com minimapa', () => {
    expect(minimapOpenByDefault(VIEW_DEFAULTS.MINIMAP_AUTO_MIN_TABLES)).toBe(true);
  });

  it('escolha do usuário vence o limiar', () => {
    expect(effectiveMinimap(true, 1)).toBe(true);
    expect(effectiveMinimap(false, 100)).toBe(false);
    expect(effectiveMinimap(null, 8)).toBe(false);
    expect(effectiveMinimap(null, 40)).toBe(true);
  });
});

describe('modo estreito', () => {
  it('abaixo do limiar é estreito; largura desconhecida (0) não é', () => {
    expect(isNarrowWidth(500)).toBe(true);
    expect(isNarrowWidth(VIEW_DEFAULTS.NARROW_MAX_WIDTH_PX - 1)).toBe(true);
    expect(isNarrowWidth(VIEW_DEFAULTS.NARROW_MAX_WIDTH_PX)).toBe(false);
    expect(isNarrowWidth(1440)).toBe(false);
    expect(isNarrowWidth(0)).toBe(false);
  });
});

describe('área livre para a tabela nova', () => {
  it('ponto desejado livre fica onde está', () => {
    expect(findFreeSpot({ x: 0, y: 0 }, CARD, [], OPTS)).toEqual({ x: 0, y: 0 });
  });

  it('desvia de uma tabela no ponto desejado', () => {
    const table = { x: 0, y: 0, w: 260, h: 140 };
    const p = findFreeSpot({ x: 10, y: 10 }, CARD, [table], OPTS);
    expect(overlaps({ ...p, ...CARD }, table)).toBe(false);
  });

  it('desvia do retângulo da Legenda e do Minimapa e fica na parte visível', () => {
    const visible = { x: 0, y: 0, w: 1200, h: 700 };
    const legend = { x: 900, y: 400, w: 300, h: 300 };
    const minimap = { x: 300, y: 250, w: 600, h: 400 };
    const p = findFreeSpot({ x: 470, y: 290 }, CARD, [legend, minimap], { ...OPTS, visible });
    const box = { ...p, ...CARD };
    expect(overlaps(box, legend)).toBe(false);
    expect(overlaps(box, minimap)).toBe(false);
    expect(box.x).toBeGreaterThanOrEqual(visible.x);
    expect(box.y).toBeGreaterThanOrEqual(visible.y);
    expect(box.x + box.w).toBeLessThanOrEqual(visible.x + visible.w);
    expect(box.y + box.h).toBeLessThanOrEqual(visible.y + visible.h);
  });

  it('prefere a parte visível a um ponto livre fora dela', () => {
    const visible = { x: 0, y: 0, w: 900, h: 600 };
    // tudo ocupado em volta do centro, exceto a coluna da esquerda (dentro da vista)
    const block = { x: 340, y: 0, w: 560, h: 600 };
    const p = findFreeSpot({ x: 330, y: 250 }, CARD, [block], { ...OPTS, visible });
    const box = { ...p, ...CARD };
    expect(overlaps(box, block)).toBe(false);
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.w).toBeLessThanOrEqual(900);
  });

  it('sem lugar livre na vista, aceita um ponto livre fora dela', () => {
    const visible = { x: 0, y: 0, w: 300, h: 200 };
    const block = { x: -40, y: -40, w: 380, h: 280 };
    const p = findFreeSpot({ x: 0, y: 0 }, CARD, [block], { ...OPTS, visible });
    expect(overlaps({ ...p, ...CARD }, block)).toBe(false);
  });

  it('converte o retângulo de um painel (px da tela) para o mundo', () => {
    expect(screenBoxToWorld({ x: 100, y: 50, w: 200, h: 100 }, { x: 20, y: 10 }, 2)).toEqual({ x: 40, y: 20, w: 100, h: 50 });
  });

  it('arredondamento direcional mantém candidato fracionário fora do obstáculo e dentro da vista', () => {
    const visible = { x: 0.4, y: 0.4, w: 700, h: 500 };
    const obs = { x: 300.6, y: 100.6, w: 260, h: 140 };
    const p = findFreeSpot({ x: 310, y: 110 }, CARD, [obs], { ...OPTS, visible });
    const box = { ...p, ...CARD };
    expect(overlaps(box, obs)).toBe(false);
    expect(box.x).toBeGreaterThanOrEqual(visible.x);
    expect(box.y).toBeGreaterThanOrEqual(visible.y);
    expect(box.x + box.w).toBeLessThanOrEqual(visible.x + visible.w);
    expect(box.y + box.h).toBeLessThanOrEqual(visible.y + visible.h);
  });

  it('ignora coordenadas não finitas (NaN/Infinity) e tamanho não positivo sem produzir NaN', () => {
    expect(findFreeSpot({ x: Number.NaN, y: Number.POSITIVE_INFINITY }, CARD, [], OPTS)).toEqual({ x: 0, y: 0 });
    expect(findFreeSpot({ x: 10, y: 20 }, { w: 0, h: 100 }, [], OPTS)).toEqual({ x: 10, y: 20 });
    expect(findFreeSpot({ x: 10, y: 20 }, { w: Number.NaN, h: 100 }, [], OPTS)).toEqual({ x: 10, y: 20 });
    const badObs = { x: Number.NaN, y: 0, w: 100, h: 100 };
    const p = findFreeSpot({ x: 10, y: 20 }, CARD, [badObs], {
      ...OPTS,
      visible: { x: Number.NaN, y: 0, w: 500, h: 500 },
    });
    expect(Number.isFinite(p.x)).toBe(true);
    expect(Number.isFinite(p.y)).toBe(true);
  });
});
