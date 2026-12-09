/**
 * Sinalização WebRTC cifrada (`FRAME_SIGNAL = 0x85`) e verificação ECDSA P-256 do Host (`#h=`).
 *
 * Safari rejeita chaves SEC1 comprimidas de 33 bytes em `crypto.subtle.importKey('raw', ...)`,
 * portanto `decompressP256PublicKey` sempre descomprime para 65 bytes (`0x04 || x || y`) com
 * `BigInt` antes da importação no WebCrypto (ver `docs/pesquisa/str0m.md` §8).
 */

import {
  COLLAB_CRYPTO,
  COLLAB_FRAME,
  COLLAB_LIMITS,
  COLLAB_RTC,
} from './constants.js';
import {
  CollabCipher,
  HybridNonceGenerator,
  UnencryptedFrameRejectedError,
  base64UrlDecode,
  base64UrlEncode,
  decompressP256PublicKey,
  randomBytes,
  utf8Decode,
  utf8Encode,
} from './crypto.js';

export { decompressP256PublicKey, isValidCompressedP256Base64Url } from './crypto.js';

export type AbortReason =
  | typeof COLLAB_RTC.ABORT_BUSY
  | typeof COLLAB_RTC.ABORT_DISABLED
  | typeof COLLAB_RTC.ABORT_LIMIT
  | typeof COLLAB_RTC.ABORT_ERROR
  | typeof COLLAB_RTC.ABORT_BAD_SIGNATURE;

const VALID_ABORT_REASONS: ReadonlySet<string> = new Set([
  COLLAB_RTC.ABORT_BUSY,
  COLLAB_RTC.ABORT_DISABLED,
  COLLAB_RTC.ABORT_LIMIT,
  COLLAB_RTC.ABORT_ERROR,
  COLLAB_RTC.ABORT_BAD_SIGNATURE,
]);

export type SignalMessage =
  | { kind: 'offer'; upgrade_id: string; sdp: string }
  | { kind: 'answer'; upgrade_id: string; sdp: string; sig: string }
  | {
      kind: 'ice';
      upgrade_id: string;
      candidate: string;
      sdp_mid: string | null;
      sdp_mline_index: number | null;
    }
  | { kind: 'ice_end'; upgrade_id: string }
  | { kind: 'abort'; upgrade_id: string; reason: AbortReason };

export class SignalFrameError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'SignalFrameError';
  }
}

function concatBytes(parts: readonly Uint8Array[]): Uint8Array {
  let total = 0;
  for (const part of parts) total += part.length;
  const out = new Uint8Array(total);
  let offset = 0;
  for (const part of parts) {
    out.set(part, offset);
    offset += part.length;
  }
  return out;
}

async function sha256Bytes(data: Uint8Array): Promise<Uint8Array> {
  const digest = await globalThis.crypto.subtle.digest(
    COLLAB_CRYPTO.TOKEN_HASH_ALGORITHM,
    new Uint8Array(data),
  );
  return new Uint8Array(digest);
}

async function verifyP256Transcript(
  hostKeyB64Url: string,
  transcript: Uint8Array,
  sigB64Url: string,
): Promise<boolean> {
  try {
    const compressed = base64UrlDecode(hostKeyB64Url);
    const uncompressed = decompressP256PublicKey(compressed);
    const rawSig = base64UrlDecode(sigB64Url);
    if (rawSig.length !== COLLAB_CRYPTO.P256_SIGNATURE_LEN) {
      return false;
    }

    const cryptoKey = await globalThis.crypto.subtle.importKey(
      COLLAB_CRYPTO.RAW_KEY_FORMAT,
      new Uint8Array(uncompressed),
      { name: COLLAB_CRYPTO.ECDSA_ALGORITHM, namedCurve: COLLAB_CRYPTO.P256_CURVE },
      false,
      ['verify'],
    );
    return await globalThis.crypto.subtle.verify(
      { name: COLLAB_CRYPTO.ECDSA_ALGORITHM, hash: COLLAB_CRYPTO.TOKEN_HASH_ALGORITHM },
      cryptoKey,
      new Uint8Array(rawSig),
      new Uint8Array(transcript),
    );
  } catch {
    return false;
  }
}

/**
 * Verifica a assinatura ECDSA P-256 da `answer` do Host (D12):
 * `"dbml-p2p-v1" || room_id || upgrade_id || guest_peer_id || SHA-256(answer_sdp)`.
 */
export async function verifyHostAnswerSignature(
  hostKeyB64Url: string,
  roomId: string,
  upgradeId: string,
  guestPeerId: string,
  answerSdp: string,
  sigB64Url: string,
): Promise<boolean> {
  const sdpHash = await sha256Bytes(utf8Encode(answerSdp));
  const transcript = concatBytes([
    utf8Encode(COLLAB_CRYPTO.P2P_SIG_DOMAIN_V1),
    utf8Encode(roomId),
    utf8Encode(upgradeId),
    utf8Encode(guestPeerId),
    sdpHash,
  ]);
  return verifyP256Transcript(hostKeyB64Url, transcript, sigB64Url);
}

/**
 * Verifica a assinatura ECDSA P-256 de um offer da sala direta (§5.1):
 * `"dbml-p2p-direct-v1" || room_id || upgrade_id || SHA-256(compact_sdp)`.
 */
export async function verifyDirectOfferSignature(
  hostKeyB64Url: string,
  roomId: string,
  upgradeId: string,
  compactSdp: Uint8Array,
  sigB64Url: string,
): Promise<boolean> {
  const sdpHash = await sha256Bytes(compactSdp);
  const transcript = concatBytes([
    utf8Encode(COLLAB_CRYPTO.P2P_SIG_DOMAIN_DIRECT_V1),
    utf8Encode(roomId),
    utf8Encode(upgradeId),
    sdpHash,
  ]);
  return verifyP256Transcript(hostKeyB64Url, transcript, sigB64Url);
}

/** Gera um `upgrade_id` aleatório de 128 bits em base64url sem padding. */
export function generateUpgradeId(): string {
  return base64UrlEncode(randomBytes(COLLAB_CRYPTO.UPGRADE_ID_BYTES_LEN));
}

function validateSignalMessage(raw: unknown): SignalMessage {
  if (typeof raw !== 'object' || raw === null) {
    throw new SignalFrameError('Invalid signal payload');
  }
  const obj = raw as Record<string, unknown>;
  if (typeof obj.upgrade_id !== 'string' || obj.upgrade_id.trim().length === 0) {
    throw new SignalFrameError('missing upgrade_id');
  }

  switch (obj.kind) {
    case 'offer':
      if (typeof obj.sdp !== 'string' || obj.sdp.length === 0) {
        throw new SignalFrameError('missing SDP');
      }
      return { kind: 'offer', upgrade_id: obj.upgrade_id, sdp: obj.sdp };
    case 'answer':
      if (typeof obj.sdp !== 'string' || obj.sdp.length === 0) {
        throw new SignalFrameError('missing SDP');
      }
      if (typeof obj.sig !== 'string') {
        throw new SignalFrameError('missing sig');
      }
      return { kind: 'answer', upgrade_id: obj.upgrade_id, sdp: obj.sdp, sig: obj.sig };
    case 'ice': {
      if (typeof obj.candidate !== 'string') {
        throw new SignalFrameError('missing candidate');
      }
      const sdpMid = obj.sdp_mid === undefined ? null : obj.sdp_mid;
      const sdpMlineIndex = obj.sdp_mline_index === undefined ? null : obj.sdp_mline_index;
      if (sdpMid !== null && typeof sdpMid !== 'string') {
        throw new SignalFrameError('invalid sdp_mid');
      }
      if (
        sdpMlineIndex !== null &&
        (typeof sdpMlineIndex !== 'number' || !Number.isInteger(sdpMlineIndex) || sdpMlineIndex < 0)
      ) {
        throw new SignalFrameError('invalid sdp_mline_index');
      }
      return {
        kind: 'ice',
        upgrade_id: obj.upgrade_id,
        candidate: obj.candidate,
        sdp_mid: sdpMid,
        sdp_mline_index: sdpMlineIndex,
      };
    }
    case 'ice_end':
      return { kind: 'ice_end', upgrade_id: obj.upgrade_id };
    case 'abort':
      if (typeof obj.reason !== 'string' || !VALID_ABORT_REASONS.has(obj.reason)) {
        throw new SignalFrameError('invalid abort reason');
      }
      return { kind: 'abort', upgrade_id: obj.upgrade_id, reason: obj.reason as AbortReason };
    default:
      throw new SignalFrameError('unknown signal kind');
  }
}

/**
 * Cifra e serializa uma [`SignalMessage`] em `FRAME_SIGNAL | ENCRYPTED_FLAG` (`0x85`).
 */
export async function encodeSignalFrame(
  msg: SignalMessage,
  roomId: string,
  cipher: CollabCipher,
  nonces: HybridNonceGenerator,
): Promise<Uint8Array> {
  const validated = validateSignalMessage(msg);
  const payload = utf8Encode(JSON.stringify(validated));
  const frame = await cipher.encryptFrame(
    COLLAB_FRAME.SIGNAL,
    roomId,
    payload,
    nonces.nextNonce(),
  );
  if (frame.length > COLLAB_LIMITS.MAX_SIGNAL_FRAME_BYTES) {
    throw new SignalFrameError(
      `Signal frame exceeds MAX_SIGNAL_FRAME_BYTES (${frame.length} > ${COLLAB_LIMITS.MAX_SIGNAL_FRAME_BYTES})`,
    );
  }
  return frame;
}

/**
 * Decodifica e autentica um frame `FRAME_SIGNAL` cifrado (`0x85`).
 * Rejeita incondicionalmente `0x05` em claro (§6.1).
 */
export async function decodeSignalFrame(
  frame: Uint8Array,
  roomId: string,
  cipher: CollabCipher,
): Promise<SignalMessage> {
  if (frame.length === 0) {
    throw new SignalFrameError('Empty signal frame');
  }
  const header = frame[0];
  if (header === COLLAB_FRAME.SIGNAL) {
    throw new UnencryptedFrameRejectedError(header);
  }
  if (header !== COLLAB_FRAME.SIGNAL_ENCRYPTED) {
    throw new SignalFrameError(`Invalid signal frame tag: 0x${header.toString(16)}`);
  }
  if (frame.length > COLLAB_LIMITS.MAX_SIGNAL_FRAME_BYTES) {
    throw new SignalFrameError(
      `Signal frame exceeds MAX_SIGNAL_FRAME_BYTES (${frame.length} > ${COLLAB_LIMITS.MAX_SIGNAL_FRAME_BYTES})`,
    );
  }
  const { rawTag, plaintext } = await cipher.decryptFrame(frame, roomId);
  if (rawTag !== COLLAB_FRAME.SIGNAL) {
    throw new SignalFrameError(`Unexpected decrypted tag: 0x${rawTag.toString(16)}`);
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(utf8Decode(plaintext));
  } catch {
    throw new SignalFrameError('Malformed JSON inside signal frame');
  }
  return validateSignalMessage(parsed);
}
