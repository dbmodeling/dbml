/**
 * Canvas 2D world-space overlay renderer for remote peer cursors (LERP) and table selection/drag halos.
 */

import { COLLAB_LIMITS } from './constants';
import type { RemotePeerState } from '../../collab-protocol/src/index';

export interface TableBounds {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface CameraTransform {
  panX: number;
  panY: number;
  zoom: number;
}

interface SmoothedCursor {
  x: number;
  y: number;
}

/**
 * Maintains LERP-smoothed world coordinates for remote peer cursors and draws
 * cursors + 2px table halos directly onto the 2D canvas context.
 */
export class CollabOverlayRenderer {
  private readonly smoothed = new Map<string, SmoothedCursor>();

  /**
   * Draws all remote peer table halos and interpolated world-space cursors.
   * Returns `true` if any cursor is still converging and needs another animation frame.
   */
  draw(
    ctx: CanvasRenderingContext2D,
    peers: readonly RemotePeerState[],
    camera: CameraTransform,
    tableBounds: ReadonlyMap<string, TableBounds>,
  ): boolean {
    if (peers.length === 0) {
      this.smoothed.clear();
      return false;
    }

    const activeIds = new Set<string>();
    let needsMoreFrames = false;

    ctx.save();
    for (const peer of peers) {
      const aw = peer.awareness;
      if (!aw) continue;
      activeIds.add(peer.info.peer_id);

      const haloTable = aw.dragging_table ?? aw.selected_table;
      if (haloTable) {
        const bounds = tableBounds.get(haloTable);
        if (bounds) {
          drawTableHalo(ctx, bounds, camera, peer.info.color, peer.info.display_name);
        }
      }

      if (aw.cursor && Number.isFinite(aw.cursor.x) && Number.isFinite(aw.cursor.y)) {
        const prev = this.smoothed.get(peer.info.peer_id);
        let cx = aw.cursor.x;
        let cy = aw.cursor.y;
        if (prev) {
          cx = prev.x + (aw.cursor.x - prev.x) * COLLAB_LIMITS.CURSOR_LERP_FACTOR;
          cy = prev.y + (aw.cursor.y - prev.y) * COLLAB_LIMITS.CURSOR_LERP_FACTOR;
          if (Math.hypot(aw.cursor.x - cx, aw.cursor.y - cy) > 0.5) {
            needsMoreFrames = true;
          }
        }
        this.smoothed.set(peer.info.peer_id, { x: cx, y: cy });
        drawRemoteCursor(ctx, cx, cy, camera, peer.info.color, peer.info.display_name);
      }
    }
    ctx.restore();

    for (const id of this.smoothed.keys()) {
      if (!activeIds.has(id)) {
        this.smoothed.delete(id);
      }
    }

    return needsMoreFrames;
  }
}

function drawTableHalo(
  ctx: CanvasRenderingContext2D,
  bounds: TableBounds,
  camera: CameraTransform,
  color: string,
  displayName: string,
): void {
  const sx = bounds.x * camera.zoom + camera.panX;
  const sy = bounds.y * camera.zoom + camera.panY;
  const sw = bounds.w * camera.zoom;
  const sh = bounds.h * camera.zoom;

  ctx.save();
  ctx.strokeStyle = color;
  ctx.lineWidth = 2;
  ctx.beginPath();
  ctx.roundRect(sx - 3, sy - 3, sw + 6, sh + 6, 12);
  ctx.stroke();

  // Peer name tag above top-right corner of the table card
  ctx.font = '600 11px Geist, system-ui, sans-serif';
  const label = displayName.slice(0, 20);
  const textW = ctx.measureText(label).width;
  const pillW = textW + 12;
  const pillH = 18;
  const pillX = sx + sw - pillW;
  const pillY = sy - pillH - 6;

  ctx.fillStyle = color;
  ctx.beginPath();
  ctx.roundRect(pillX, pillY, pillW, pillH, 9);
  ctx.fill();

  ctx.fillStyle = '#ffffff';
  ctx.textBaseline = 'middle';
  ctx.fillText(label, pillX + 6, pillY + pillH / 2);
  ctx.restore();
}

function drawRemoteCursor(
  ctx: CanvasRenderingContext2D,
  worldX: number,
  worldY: number,
  camera: CameraTransform,
  color: string,
  displayName: string,
): void {
  const sx = worldX * camera.zoom + camera.panX;
  const sy = worldY * camera.zoom + camera.panY;

  ctx.save();
  ctx.translate(sx, sy);

  // Pointer arrow
  ctx.fillStyle = color;
  ctx.strokeStyle = '#ffffff';
  ctx.lineWidth = 1.5;
  ctx.beginPath();
  ctx.moveTo(0, 0);
  ctx.lineTo(0, 15);
  ctx.lineTo(4.5, 11.5);
  ctx.lineTo(10.5, 11.5);
  ctx.closePath();
  ctx.fill();
  ctx.stroke();

  // Colored name pill
  ctx.font = '600 11px Geist, system-ui, sans-serif';
  const label = displayName.slice(0, 20);
  const textW = ctx.measureText(label).width;
  const pillW = textW + 12;
  const pillH = 20;
  const pillX = 10;
  const pillY = 12;

  ctx.fillStyle = color;
  ctx.beginPath();
  ctx.roundRect(pillX, pillY, pillW, pillH, 10);
  ctx.fill();

  ctx.fillStyle = '#ffffff';
  ctx.textBaseline = 'middle';
  ctx.fillText(label, pillX + 6, pillY + pillH / 2);
  ctx.restore();
}
