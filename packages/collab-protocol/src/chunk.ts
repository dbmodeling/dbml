/**
 * Fragmentação e remontagem estrita de 16 KiB no DataChannel `sync` (`FRAME_CHUNK = 0x06`).
 * Espelha `crates/collab/src/chunk.rs` (§6.3 do design).
 */

import {
  COLLAB_CHUNK_FLAG,
  COLLAB_FRAME,
  COLLAB_LIMITS,
} from './constants.js';
import { maxBytesForTag } from './crypto.js';
import type { PeerRole } from './client.js';

const TOTAL_LEN_OFFSET = 2;

export class ChunkProtocolError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ChunkProtocolError';
  }
}

/**
 * Divide `frame` em fragmentos `FRAME_CHUNK` (`0x06`) de até `RTC_CHUNK_MAX_FRAME_BYTES` (16 KiB)
 * quando excede o limite. Frames que cabem em 16 KiB passam crus, sem cabeçalho `0x06` (§6.3).
 */
export function chunkFrame(frame: Uint8Array): Uint8Array[] {
  if (frame.length === 0) {
    throw new ChunkProtocolError('Empty frame cannot be chunked');
  }
  if (frame.length > COLLAB_LIMITS.MAX_SYNC_FRAME_BYTES) {
    throw new ChunkProtocolError(
      `Frame exceeds MAX_SYNC_FRAME_BYTES (${frame.length} > ${COLLAB_LIMITS.MAX_SYNC_FRAME_BYTES})`,
    );
  }
  if (frame.length <= COLLAB_LIMITS.RTC_CHUNK_MAX_FRAME_BYTES) {
    return [frame.slice()];
  }

  const chunks: Uint8Array[] = [];
  const firstEnd = COLLAB_LIMITS.RTC_CHUNK_PAYLOAD_BYTES;

  const first = new Uint8Array(COLLAB_LIMITS.RTC_CHUNK_FIRST_HEADER_BYTES + firstEnd);
  first[0] = COLLAB_FRAME.CHUNK;
  first[1] = COLLAB_CHUNK_FLAG.FIRST;
  new DataView(first.buffer, first.byteOffset, first.byteLength).setUint32(
    TOTAL_LEN_OFFSET,
    frame.length,
    false,
  );
  first.set(frame.subarray(0, firstEnd), COLLAB_LIMITS.RTC_CHUNK_FIRST_HEADER_BYTES);
  chunks.push(first);

  let offset = firstEnd;
  while (offset < frame.length) {
    const remaining = frame.length - offset;
    const take = Math.min(remaining, COLLAB_LIMITS.RTC_CHUNK_CONT_PAYLOAD_BYTES);
    const isLast = offset + take === frame.length;
    const flags = isLast ? COLLAB_CHUNK_FLAG.LAST : COLLAB_CHUNK_FLAG.MID;

    const chunk = new Uint8Array(COLLAB_LIMITS.RTC_CHUNK_CONT_HEADER_BYTES + take);
    chunk[0] = COLLAB_FRAME.CHUNK;
    chunk[1] = flags;
    chunk.set(frame.subarray(offset, offset + take), COLLAB_LIMITS.RTC_CHUNK_CONT_HEADER_BYTES);
    chunks.push(chunk);
    offset += take;
  }

  return chunks;
}

/** Namespace auxiliar sem estado (espelha `collab::Chunker`). */
export const Chunker = {
  chunk: chunkFrame,
} as const;

interface ActiveReassembly {
  totalLen: number;
  accumulated: number;
  parts: Uint8Array[];
}

function checkFirstInnerPolicy(firstByte: number, totalLen: number, role: PeerRole): void {
  const isEncrypted = (firstByte & COLLAB_FRAME.ENCRYPTED_FLAG) !== 0;
  const rawTag = firstByte & ~COLLAB_FRAME.ENCRYPTED_FLAG;

  if (
    rawTag === COLLAB_FRAME.CHUNK ||
    rawTag === COLLAB_FRAME.ROUTED ||
    rawTag === COLLAB_FRAME.FORWARDED
  ) {
    throw new ChunkProtocolError('Forbidden inner frame tag in FIRST chunk');
  }
  if (rawTag === COLLAB_FRAME.SIGNAL && !isEncrypted) {
    throw new ChunkProtocolError('Unencrypted SIGNAL frame rejected in FIRST chunk');
  }
  if (rawTag === COLLAB_FRAME.CONTROL && isEncrypted) {
    throw new ChunkProtocolError('Encrypted CONTROL frame rejected in FIRST chunk');
  }
  if (rawTag === COLLAB_FRAME.SYNC_UPDATE && role === 'viewer') {
    throw new ChunkProtocolError('Read-only viewer cannot send SYNC_UPDATE');
  }
  const maxBytes = maxBytesForTag(rawTag);
  if (maxBytes === null) {
    throw new ChunkProtocolError(`Unknown inner frame tag: 0x${firstByte.toString(16)}`);
  }
  if (totalLen > maxBytes) {
    throw new ChunkProtocolError(
      `Declared total_len (${totalLen}) exceeds tag limit (${maxBytes})`,
    );
  }
}

/**
 * Remontador incremental de `FRAME_CHUNK` (`0x06`) para um DataChannel `sync` (§6.3).
 *
 * - Nunca pré-aloca `total_len` (cresce por fragmento recebido).
 * - Aplica política de papel, tag e tamanho no primeiro byte interno já no `FIRST`.
 * - Qualquer violação limpa o estado interno e lança [`ChunkProtocolError`] para que o
 *   transporte feche o link RTC com `chunk_protocol` e acione fallback para WS.
 */
export class Reassembler {
  private readonly budgetBytes: number;
  private active: ActiveReassembly | null = null;

  constructor(budgetBytes: number = COLLAB_LIMITS.MAX_SYNC_FRAME_BYTES) {
    this.budgetBytes = Math.min(budgetBytes, COLLAB_LIMITS.MAX_SYNC_FRAME_BYTES);
  }

  inProgress(): boolean {
    return this.active !== null;
  }

  bufferedBytes(): number {
    return this.active ? this.active.accumulated : 0;
  }

  reset(): void {
    this.active = null;
  }

  /**
   * Processa uma mensagem recebida no DataChannel `sync`.
   * - Frame cru (`tag !== 0x06`) quando ocioso → devolve imediatamente.
   * - `FIRST` / `MID` válidos → devolve `null`.
   * - `LAST` válido → devolve o frame remontado completo.
   */
  push(frame: Uint8Array, role: PeerRole = 'editor'): Uint8Array | null {
    if (frame.length === 0) {
      this.active = null;
      throw new ChunkProtocolError('Empty message on sync DataChannel');
    }
    if (frame.length > COLLAB_LIMITS.RTC_CHUNK_MAX_FRAME_BYTES) {
      this.active = null;
      throw new ChunkProtocolError(
        `Chunk exceeds RTC_CHUNK_MAX_FRAME_BYTES (${frame.length} > ${COLLAB_LIMITS.RTC_CHUNK_MAX_FRAME_BYTES})`,
      );
    }

    const tag = frame[0];
    if (tag !== COLLAB_FRAME.CHUNK) {
      if (this.active !== null) {
        this.active = null;
        throw new ChunkProtocolError('Un-chunked frame arrived during active reassembly');
      }
      return frame.slice();
    }

    if (frame.length < COLLAB_LIMITS.RTC_CHUNK_CONT_HEADER_BYTES) {
      this.active = null;
      throw new ChunkProtocolError('Truncated chunk header');
    }

    const flags = frame[1];
    switch (flags) {
      case COLLAB_CHUNK_FLAG.FIRST:
        this.pushFirst(frame, role);
        return null;
      case COLLAB_CHUNK_FLAG.MID:
        this.pushMid(frame);
        return null;
      case COLLAB_CHUNK_FLAG.LAST:
        return this.pushLast(frame);
      case COLLAB_CHUNK_FLAG.FIRST_LAST:
        this.active = null;
        throw new ChunkProtocolError('FIRST|LAST flags together are forbidden');
      default:
        this.active = null;
        throw new ChunkProtocolError(`Unknown chunk flags: 0x${flags.toString(16)}`);
    }
  }

  private pushFirst(frame: Uint8Array, role: PeerRole): void {
    if (this.active !== null) {
      this.active = null;
      throw new ChunkProtocolError('FIRST received while reassembly is already active');
    }
    if (frame.length <= COLLAB_LIMITS.RTC_CHUNK_FIRST_HEADER_BYTES) {
      throw new ChunkProtocolError('FIRST chunk missing total_len or inner tag byte');
    }

    const totalLen = new DataView(frame.buffer, frame.byteOffset, frame.byteLength).getUint32(
      TOTAL_LEN_OFFSET,
      false,
    );
    if (totalLen === 0) {
      throw new ChunkProtocolError('zero total_len');
    }
    if (totalLen > COLLAB_LIMITS.MAX_SYNC_FRAME_BYTES) {
      throw new ChunkProtocolError('total_len exceeds MAX_SYNC_FRAME_BYTES');
    }
    if (totalLen > this.budgetBytes) {
      throw new ChunkProtocolError('total_len exceeds peer reassembly budget');
    }

    const payload = frame.subarray(COLLAB_LIMITS.RTC_CHUNK_FIRST_HEADER_BYTES);
    if (payload.length > totalLen) {
      throw new ChunkProtocolError('FIRST payload exceeds declared total_len');
    }

    checkFirstInnerPolicy(payload[0], totalLen, role);

    // Crescimento incremental: nunca pré-aloca `totalLen`.
    const copy = payload.slice();
    this.active = {
      totalLen,
      accumulated: copy.length,
      parts: [copy],
    };
  }

  private pushMid(frame: Uint8Array): void {
    if (this.active === null) {
      throw new ChunkProtocolError('MID without active FIRST');
    }
    const payload = frame.subarray(COLLAB_LIMITS.RTC_CHUNK_CONT_HEADER_BYTES);
    if (payload.length === 0) {
      this.active = null;
      throw new ChunkProtocolError('empty MID chunk');
    }
    const nextLen = this.active.accumulated + payload.length;
    if (nextLen > this.active.totalLen || nextLen > this.budgetBytes) {
      this.active = null;
      throw new ChunkProtocolError('accumulated chunk bytes exceed total_len');
    }
    this.active.parts.push(payload.slice());
    this.active.accumulated = nextLen;
  }

  private pushLast(frame: Uint8Array): Uint8Array {
    if (this.active === null) {
      throw new ChunkProtocolError('LAST without active FIRST');
    }
    const state = this.active;
    this.active = null;

    const payload = frame.subarray(COLLAB_LIMITS.RTC_CHUNK_CONT_HEADER_BYTES);
    const finalLen = state.accumulated + payload.length;
    if (finalLen !== state.totalLen || finalLen > this.budgetBytes) {
      throw new ChunkProtocolError('final reassembled size does not match total_len');
    }

    const out = new Uint8Array(finalLen);
    let offset = 0;
    for (const part of state.parts) {
      out.set(part, offset);
      offset += part.length;
    }
    out.set(payload, offset);
    return out;
  }
}
