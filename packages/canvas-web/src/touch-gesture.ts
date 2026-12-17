/**
 * Câmera por toque (#252), pura: um dedo move (pan), dois dedos fazem pinça (zoom + pan em volta
 * do ponto médio). O ponto do mundo sob o meio dos dedos continua sob ele.
 */

export interface TouchPoint {
  x: number;
  y: number;
}

export interface Camera {
  zoom: number;
  pan: TouchPoint;
}

export function panCamera(cam: Camera, from: TouchPoint, to: TouchPoint): Camera {
  return { zoom: cam.zoom, pan: { x: cam.pan.x + to.x - from.x, y: cam.pan.y + to.y - from.y } };
}

const mid = (a: TouchPoint, b: TouchPoint): TouchPoint => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
const dist = (a: TouchPoint, b: TouchPoint): number => Math.hypot(a.x - b.x, a.y - b.y);

export function pinchCamera(
  cam: Camera,
  before: readonly [TouchPoint, TouchPoint],
  after: readonly [TouchPoint, TouchPoint],
  limits: { min: number; max: number },
): Camera {
  const d0 = dist(before[0], before[1]);
  const d1 = dist(after[0], after[1]);
  const factor = d0 > 0 && d1 > 0 ? d1 / d0 : 1;
  const zoom = Math.min(Math.max(cam.zoom * factor, limits.min), limits.max);
  const k = zoom / cam.zoom;
  const m0 = mid(before[0], before[1]);
  const m1 = mid(after[0], after[1]);
  return { zoom, pan: { x: m1.x - (m0.x - cam.pan.x) * k, y: m1.y - (m0.y - cam.pan.y) * k } };
}
