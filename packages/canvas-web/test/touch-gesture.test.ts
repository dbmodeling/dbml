/** Pan e zoom por toque (#252): matemática pura da câmera. */
import { describe, expect, it } from 'vitest';
import { panCamera, pinchCamera } from '../src/touch-gesture';

const LIMITS = { min: 0.1, max: 4 };

describe('gestos de toque', () => {
  it('um dedo move a câmera pelo deslocamento', () => {
    expect(panCamera({ zoom: 1, pan: { x: 10, y: 20 } }, { x: 0, y: 0 }, { x: 15, y: -5 })).toEqual({ zoom: 1, pan: { x: 25, y: 15 } });
  });

  it('pinça afastando dobra o zoom e mantém o ponto do mundo sob o meio dos dedos', () => {
    const cam = { zoom: 1, pan: { x: 0, y: 0 } };
    const before: [{ x: number; y: number }, { x: number; y: number }] = [{ x: 90, y: 100 }, { x: 110, y: 100 }];
    const after: [{ x: number; y: number }, { x: number; y: number }] = [{ x: 80, y: 100 }, { x: 120, y: 100 }];
    const next = pinchCamera(cam, before, after, LIMITS);
    expect(next.zoom).toBeCloseTo(2);
    // mundo (100,100) continua em (100,100) na tela
    expect(100 * next.zoom + next.pan.x).toBeCloseTo(100);
    expect(100 * next.zoom + next.pan.y).toBeCloseTo(100);
  });

  it('pinça arrastando os dois dedos também move a câmera', () => {
    const cam = { zoom: 1, pan: { x: 0, y: 0 } };
    const next = pinchCamera(cam, [{ x: 0, y: 0 }, { x: 10, y: 0 }], [{ x: 20, y: 30 }, { x: 30, y: 30 }], LIMITS);
    expect(next.zoom).toBeCloseTo(1);
    expect(next.pan).toEqual({ x: 20, y: 30 });
  });

  it('o zoom respeita os limites', () => {
    const cam = { zoom: 3, pan: { x: 0, y: 0 } };
    const next = pinchCamera(cam, [{ x: 0, y: 0 }, { x: 10, y: 0 }], [{ x: 0, y: 0 }, { x: 100, y: 0 }], LIMITS);
    expect(next.zoom).toBe(LIMITS.max);
  });

  it('dedos no mesmo ponto não dividem por zero', () => {
    const cam = { zoom: 1, pan: { x: 5, y: 5 } };
    const next = pinchCamera(cam, [{ x: 0, y: 0 }, { x: 0, y: 0 }], [{ x: 10, y: 0 }, { x: 10, y: 0 }], LIMITS);
    expect(next.zoom).toBe(1);
  });
});
