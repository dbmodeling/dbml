/**
 * E2EE AES-256-GCM zero-knowledge, codec do link de convite `#room=...` e geração de credenciais.
 *
 * Usa `globalThis.crypto.subtle` quando existe (contextos seguros do navegador, Node 22 do
 * extension host) e cai para `@noble/ciphers` (`gcm(aes)`) em origens LAN HTTP sem TLS.
 * Sem DOM: roda no navegador, no webview e no extension host.
 */

import { gcm } from '@noble/ciphers/aes.js';
import {
  COLLAB_CAPABILITY,
  COLLAB_CRYPTO,
  COLLAB_DEFAULT_DISPLAY_NAME,
  COLLAB_FRAME,
  COLLAB_HASH_PARAM,
  COLLAB_INVITE_ERROR,
  COLLAB_LIMITS,
} from './constants.js';

const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder();
const strictTextDecoder = new TextDecoder(undefined, { fatal: true });

export interface ParsedInviteLink {
  baseUrl: string;
  roomId: string;
  token: string;
  key?: string;
  relay?: string;
  /** Chave pública ECDSA P-256 comprimida do Host (`#h=`) em base64url (opcional, D12). */
  hostKey?: string;
  /** Offer compacto cifrado da sala direta sem servidor (`#o=`, base64url). */
  offer?: string;
  /** Assinatura ECDSA P-256 do Host sobre o offer direto (`#os=`, base64url). */
  offerSig?: string;
}

export type InviteLinkErrorCode = (typeof COLLAB_INVITE_ERROR)[keyof typeof COLLAB_INVITE_ERROR];

/** Convite inválido; `code` permite à UI escolher a mensagem (ex.: `missing_key`). */
export class InviteLinkError extends Error {
  readonly code: InviteLinkErrorCode;
  constructor(code: InviteLinkErrorCode, message: string) {
    super(message);
    this.name = 'InviteLinkError';
    this.code = code;
  }
}

export class UnencryptedFrameRejectedError extends Error {
  readonly tag: number;
  constructor(tag: number) {
    super(`Unencrypted frame (0x${tag.toString(16)}) rejected while E2EE is active`);
    this.name = 'UnencryptedFrameRejectedError';
    this.tag = tag;
  }
}

export class DecryptFailedError extends Error {
  constructor() {
    super('Failed to decrypt or authenticate E2EE frame');
    this.name = 'DecryptFailedError';
  }
}

/** Encodes raw bytes as unpadded URL-safe Base64. */
export function base64UrlEncode(bytes: Uint8Array): string {
  let binary = '';
  for (let i = 0; i < bytes.length; i += 1) {
    binary += String.fromCharCode(bytes[i]);
  }
  return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/g, '');
}

/** Decodes an unpadded URL-safe Base64 string into raw bytes. */
export function base64UrlDecode(encoded: string): Uint8Array {
  const normalized = encoded.trim().replace(/-/g, '+').replace(/_/g, '/');
  const padLen = (4 - (normalized.length % 4)) % 4;
  const padded = normalized + '='.repeat(padLen);
  const binary = atob(padded);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    out[i] = binary.charCodeAt(i);
  }
  return out;
}

/** Builds the AES-256-GCM AAD: `[rawTag] || utf8(roomId)`. */
export function buildAad(rawTag: number, roomId: string): Uint8Array {
  const idBytes = textEncoder.encode(roomId);
  const aad = new Uint8Array(1 + idBytes.length);
  aad[0] = rawTag & COLLAB_CRYPTO.BYTE_MASK;
  aad.set(idBytes, 1);
  return aad;
}

/** Clamps a display name to at most 48 UTF-8 bytes without splitting code points. */
export function clampDisplayName(name: string): string {
  const trimmed = name.trim();
  if (!trimmed) return COLLAB_DEFAULT_DISPLAY_NAME;
  if (textEncoder.encode(trimmed).length <= COLLAB_LIMITS.MAX_DISPLAY_NAME_BYTES) {
    return trimmed;
  }
  let out = '';
  let byteLen = 0;
  for (const ch of trimmed) {
    const chBytes = textEncoder.encode(ch).length;
    if (byteLen + chBytes > COLLAB_LIMITS.MAX_DISPLAY_NAME_BYTES) break;
    out += ch;
    byteLen += chBytes;
  }
  return out || COLLAB_DEFAULT_DISPLAY_NAME;
}

/** Constantes de campo da curva NIST P-256 (secp256r1): y² ≡ x³ - 3x + b (mod p). */
const P256_P = 0xffffffff00000001000000000000000000000000ffffffffffffffffffffffffn;
const P256_B = 0x5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604bn;
/** Como p ≡ 3 (mod 4), a raiz quadrada modular é y = rhs^((p + 1) / 4) mod p. */
const P256_SQRT_EXP = (P256_P + 1n) >> 2n;
const P256_COEFF_A = 3n;
const ZERO_N = 0n;
const ONE_N = 1n;
const BYTE_BITS_N = 8n;
const BYTE_MASK_N = 0xffn;
const P256_X_OFFSET = 1;
const P256_Y_OFFSET = 33;

function modPow(base: bigint, exp: bigint, mod: bigint): bigint {
  let result = ONE_N;
  let b = ((base % mod) + mod) % mod;
  let e = exp;
  while (e > ZERO_N) {
    if ((e & ONE_N) === ONE_N) {
      result = (result * b) % mod;
    }
    b = (b * b) % mod;
    e >>= ONE_N;
  }
  return result;
}

/**
 * Descomprime um ponto SEC1 comprimido NIST P-256 de 33 bytes (`0x02`/`0x03 || x`) para o
 * formato SEC1 descomprimido de 65 bytes (`0x04 || x || y`) aceito universalmente por
 * `crypto.subtle.importKey('raw', ...)` (Chrome, Firefox, Safari e Node 22; `docs/pesquisa/str0m.md` §8).
 */
export function decompressP256PublicKey(compressed: Uint8Array): Uint8Array {
  if (
    compressed.length !== COLLAB_CRYPTO.P256_COMPRESSED_KEY_LEN ||
    (compressed[0] !== COLLAB_CRYPTO.P256_SEC1_EVEN &&
      compressed[0] !== COLLAB_CRYPTO.P256_SEC1_ODD)
  ) {
    throw new Error('Invalid compressed P-256 SEC1 public key');
  }

  let x = ZERO_N;
  for (let i = P256_X_OFFSET; i < COLLAB_CRYPTO.P256_COMPRESSED_KEY_LEN; i += 1) {
    x = (x << BYTE_BITS_N) | BigInt(compressed[i]);
  }
  if (x >= P256_P) {
    throw new Error('P-256 x coordinate out of field range');
  }

  const rhs = (((x * x) % P256_P) * x - P256_COEFF_A * x + P256_B) % P256_P;
  const rhsPos = (rhs + P256_P) % P256_P;
  let y = modPow(rhsPos, P256_SQRT_EXP, P256_P);
  if ((y * y) % P256_P !== rhsPos) {
    throw new Error('Point is not on the P-256 curve');
  }

  const wantOdd = compressed[0] === COLLAB_CRYPTO.P256_SEC1_ODD ? ONE_N : ZERO_N;
  if ((y & ONE_N) !== wantOdd) {
    y = P256_P - y;
  }

  const out = new Uint8Array(COLLAB_CRYPTO.P256_UNCOMPRESSED_KEY_LEN);
  out[0] = COLLAB_CRYPTO.P256_SEC1_UNCOMPRESSED;
  out.set(compressed.subarray(P256_X_OFFSET, COLLAB_CRYPTO.P256_COMPRESSED_KEY_LEN), P256_X_OFFSET);
  for (let i = COLLAB_CRYPTO.P256_UNCOMPRESSED_KEY_LEN - 1; i >= P256_Y_OFFSET; i -= 1) {
    out[i] = Number(y & BYTE_MASK_N);
    y >>= BYTE_BITS_N;
  }
  return out;
}

/** Valida se `encoded` é uma chave pública P-256 comprimida (33 bytes) em base64url válida. */
export function isValidCompressedP256Base64Url(encoded: string): boolean {
  try {
    decompressP256PublicKey(base64UrlDecode(encoded));
    return true;
  } catch {
    return false;
  }
}

/** Sanitiza, trunca e deduplica capacidades anunciadas em `ClientHello` / `PeerInfo`. */
export function sanitizeCapabilities(caps: readonly string[] | undefined): string[] {
  if (!caps || caps.length === 0) return [];
  const out: string[] = [];
  for (const raw of caps) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    let capped = trimmed;
    if (textEncoder.encode(trimmed).length > COLLAB_CAPABILITY.MAX_CAPABILITY_BYTES) {
      let acc = '';
      let byteLen = 0;
      for (const ch of trimmed) {
        const chBytes = textEncoder.encode(ch).length;
        if (byteLen + chBytes > COLLAB_CAPABILITY.MAX_CAPABILITY_BYTES) break;
        acc += ch;
        byteLen += chBytes;
      }
      capped = acc;
    }
    if (!capped || out.includes(capped)) continue;
    out.push(capped);
    if (out.length >= COLLAB_CAPABILITY.MAX_CAPABILITIES) break;
  }
  return out;
}

/** Formats an invite URL carrying all secrets strictly in the `#hash` fragment. */
export function buildInviteLink(link: ParsedInviteLink): string {
  const parts = [
    `${COLLAB_HASH_PARAM.ROOM}=${link.roomId}`,
    `${COLLAB_HASH_PARAM.TOKEN}=${link.token}`,
  ];
  if (link.key) {
    parts.push(`${COLLAB_HASH_PARAM.KEY}=${link.key}`);
  }
  if (link.relay) {
    parts.push(`${COLLAB_HASH_PARAM.RELAY}=${encodeURIComponent(link.relay)}`);
  }
  if (link.hostKey) {
    parts.push(`${COLLAB_HASH_PARAM.HOST_KEY}=${link.hostKey}`);
  }
  if (link.offer) {
    parts.push(`${COLLAB_HASH_PARAM.OFFER}=${link.offer}`);
  }
  if (link.offerSig) {
    parts.push(`${COLLAB_HASH_PARAM.OFFER_SIG}=${link.offerSig}`);
  }
  const frag = parts.join('&');
  if (!link.baseUrl) return `#${frag}`;
  return `${link.baseUrl.replace(/\/+$/, '')}#${frag}`;
}

/**
 * Lê um convite (URL completa `http://host:3000/#room=...` ou fragmento `#room=...`) e lança
 * [`InviteLinkError`] com `code` quando falta `room`, `t` ou `k`, ou quando `k` não é uma chave de
 * 256 bits. Clientes recusam convite sem `k`: sem chave não há E2EE (espelha `InviteLink::parse`).
 */
export function parseInviteLinkOrThrow(input: string): ParsedInviteLink & { key: string } {
  const trimmed = input.trim();
  if (!trimmed) throw new InviteLinkError(COLLAB_INVITE_ERROR.EMPTY, 'Empty invite link');
  const hashIdx = trimmed.indexOf('#');
  const baseUrl = hashIdx >= 0 ? trimmed.slice(0, hashIdx) : '';
  const fragment = hashIdx >= 0 ? trimmed.slice(hashIdx + 1) : trimmed;

  const params = new Map<string, string>();
  for (const pair of fragment.split('&')) {
    if (!pair) continue;
    const eq = pair.indexOf('=');
    if (eq <= 0) continue;
    params.set(pair.slice(0, eq), pair.slice(eq + 1));
  }

  const roomId = params.get(COLLAB_HASH_PARAM.ROOM);
  if (!roomId) throw new InviteLinkError(COLLAB_INVITE_ERROR.MISSING_ROOM, "Invite link is missing 'room'");
  const token = params.get(COLLAB_HASH_PARAM.TOKEN);
  if (!token) throw new InviteLinkError(COLLAB_INVITE_ERROR.MISSING_TOKEN, "Invite link is missing 't' token");
  const key = params.get(COLLAB_HASH_PARAM.KEY);
  if (!key) {
    throw new InviteLinkError(COLLAB_INVITE_ERROR.MISSING_KEY, "Invite link is missing 'k' encryption key");
  }
  let keyLen = -1;
  try {
    keyLen = base64UrlDecode(key).length;
  } catch {
    // tratado abaixo
  }
  if (keyLen !== COLLAB_CRYPTO.KEY_LEN) {
    throw new InviteLinkError(COLLAB_INVITE_ERROR.INVALID_KEY, "Invite link 'k' is not a 256-bit key");
  }

  const rawRelay = params.get(COLLAB_HASH_PARAM.RELAY);
  let relay: string | undefined;
  try {
    relay = rawRelay ? decodeURIComponent(rawRelay) : undefined;
  } catch {
    relay = rawRelay;
  }

  const rawHostKey = params.get(COLLAB_HASH_PARAM.HOST_KEY)?.trim();
  let hostKey: string | undefined;
  if (rawHostKey) {
    if (!isValidCompressedP256Base64Url(rawHostKey)) {
      throw new InviteLinkError(
        COLLAB_INVITE_ERROR.INVALID_HOST_KEY,
        "Invite link 'h' is not a valid compressed P-256 public key",
      );
    }
    hostKey = rawHostKey;
  }

  const offer = params.get(COLLAB_HASH_PARAM.OFFER)?.trim() || undefined;
  const offerSig = params.get(COLLAB_HASH_PARAM.OFFER_SIG)?.trim() || undefined;

  return { baseUrl, roomId, token, key, relay, hostKey, offer, offerSig };
}

/** Como [`parseInviteLinkOrThrow`], mas devolve `null` em qualquer convite inválido (inclusive sem `k`). */
export function parseInviteLink(input: string): ParsedInviteLink | null {
  try {
    return parseInviteLinkOrThrow(input);
  } catch {
    return null;
  }
}

/** Monta o nonce `[sal 8B || contador u32 BE]` (exposto para vetores golden e testes). */
export function nonceFromParts(salt: Uint8Array, counter: number): Uint8Array {
  if (salt.length !== COLLAB_CRYPTO.NONCE_SALT_LEN) {
    throw new RangeError(`Expected ${COLLAB_CRYPTO.NONCE_SALT_LEN}-byte nonce salt, got ${salt.length}`);
  }
  if (!Number.isInteger(counter) || counter < 0 || counter > COLLAB_CRYPTO.NONCE_COUNTER_MAX) {
    throw new RangeError('nonce counter out of u32 range');
  }
  const nonce = new Uint8Array(COLLAB_CRYPTO.NONCE_LEN);
  nonce.set(salt, 0);
  new DataView(nonce.buffer, nonce.byteOffset, nonce.byteLength).setUint32(
    COLLAB_CRYPTO.NONCE_SALT_LEN,
    counter,
    false,
  );
  return nonce;
}

/**
 * Gerador de nonce híbrido de 96 bits por remetente: `[8B sal aleatório || 4B contador u32 BE]`
 * (espelha `collab::NonceGenerator`). Ao esgotar o contador, sorteia sal novo e recomeça do zero.
 */
export class HybridNonceGenerator {
  private salt: Uint8Array;
  /** Próximo contador; `null` = esgotado (sortear sal novo antes de usar). */
  private next: number | null;

  constructor(salt?: Uint8Array, initialCounter = 0) {
    if (salt) {
      if (salt.length !== COLLAB_CRYPTO.NONCE_SALT_LEN) {
        throw new RangeError(`Expected ${COLLAB_CRYPTO.NONCE_SALT_LEN}-byte nonce salt, got ${salt.length}`);
      }
      this.salt = salt.slice();
    } else {
      this.salt = randomBytes(COLLAB_CRYPTO.NONCE_SALT_LEN);
    }
    this.next = initialCounter;
  }

  nextNonce(): Uint8Array {
    let counter = this.next;
    if (counter === null) {
      this.salt = randomBytes(COLLAB_CRYPTO.NONCE_SALT_LEN);
      counter = 0;
    }
    const nonce = nonceFromParts(this.salt, counter);
    this.next = counter < COLLAB_CRYPTO.NONCE_COUNTER_MAX ? counter + 1 : null;
    return nonce;
  }
}

/**
 * Cifra AES-256-GCM de frames com dois backends:
 * - `globalThis.crypto.subtle` (contextos seguros e Node 22);
 * - `@noble/ciphers` `gcm(aes)` em JS puro (LAN HTTP sem TLS).
 */
export class CollabCipher {
  private readonly rawKey: Uint8Array;
  private readonly forceFallback: boolean;
  private subtleKeyPromise: SubtleKeyPromise | null = null;

  constructor(rawKey: Uint8Array, options?: { forceFallback?: boolean }) {
    if (rawKey.length !== COLLAB_CRYPTO.KEY_LEN) {
      throw new Error(`Expected ${COLLAB_CRYPTO.KEY_LEN}-byte AES-256 key, got ${rawKey.length}`);
    }
    this.rawKey = rawKey.slice();
    this.forceFallback = Boolean(options?.forceFallback);
  }

  static fromBase64Url(encoded: string, options?: { forceFallback?: boolean }): CollabCipher {
    return new CollabCipher(base64UrlDecode(encoded), options);
  }

  usesSubtle(): boolean {
    return (
      !this.forceFallback &&
      typeof globalThis.crypto !== 'undefined' &&
      typeof globalThis.crypto.subtle !== 'undefined'
    );
  }

  async encryptFrame(
    rawTag: number,
    roomId: string,
    plaintext: Uint8Array,
    nonce: Uint8Array,
  ): Promise<Uint8Array> {
    const aad = buildAad(rawTag, roomId);
    const ciphertext = this.usesSubtle()
      ? await this.encryptSubtle(plaintext, nonce, aad)
      : this.encryptNoble(plaintext, nonce, aad);

    const frame = new Uint8Array(1 + COLLAB_CRYPTO.NONCE_LEN + ciphertext.length);
    frame[0] = (rawTag | COLLAB_FRAME.ENCRYPTED_FLAG) & COLLAB_CRYPTO.BYTE_MASK;
    frame.set(nonce, 1);
    frame.set(ciphertext, 1 + COLLAB_CRYPTO.NONCE_LEN);
    return frame;
  }

  async decryptFrame(
    frame: Uint8Array,
    roomId: string,
  ): Promise<{ rawTag: number; plaintext: Uint8Array }> {
    if (frame.length === 0) {
      throw new DecryptFailedError();
    }
    const header = frame[0];
    if ((header & COLLAB_FRAME.ENCRYPTED_FLAG) === 0) {
      throw new UnencryptedFrameRejectedError(header);
    }
    if (frame.length < COLLAB_CRYPTO.MIN_ENCRYPTED_FRAME_LEN) {
      throw new DecryptFailedError();
    }
    const rawTag = header & ~COLLAB_FRAME.ENCRYPTED_FLAG;
    const nonce = frame.subarray(1, 1 + COLLAB_CRYPTO.NONCE_LEN);
    const ciphertext = frame.subarray(1 + COLLAB_CRYPTO.NONCE_LEN);
    const aad = buildAad(rawTag, roomId);

    const plaintext = this.usesSubtle()
      ? await this.decryptSubtle(ciphertext, nonce, aad)
      : this.decryptNoble(ciphertext, nonce, aad);

    return { rawTag, plaintext };
  }

  private getSubtleKey(): SubtleKeyPromise {
    if (!this.subtleKeyPromise) {
      const keyBuf = new Uint8Array(this.rawKey).buffer;
      this.subtleKeyPromise = globalThis.crypto.subtle.importKey(
        COLLAB_CRYPTO.RAW_KEY_FORMAT,
        keyBuf,
        { name: COLLAB_CRYPTO.AES_GCM_ALGORITHM },
        false,
        ['encrypt', 'decrypt'],
      );
    }
    return this.subtleKeyPromise;
  }

  private async encryptSubtle(
    plaintext: Uint8Array,
    nonce: Uint8Array,
    aad: Uint8Array,
  ): Promise<Uint8Array> {
    const key = await this.getSubtleKey();
    const encrypted = await globalThis.crypto.subtle.encrypt(
      {
        name: COLLAB_CRYPTO.AES_GCM_ALGORITHM,
        iv: new Uint8Array(nonce),
        additionalData: new Uint8Array(aad),
        tagLength: COLLAB_CRYPTO.GCM_TAG_LEN * COLLAB_CRYPTO.BITS_PER_BYTE,
      },
      key,
      new Uint8Array(plaintext),
    );
    return new Uint8Array(encrypted);
  }

  private async decryptSubtle(
    ciphertext: Uint8Array,
    nonce: Uint8Array,
    aad: Uint8Array,
  ): Promise<Uint8Array> {
    try {
      const key = await this.getSubtleKey();
      const decrypted = await globalThis.crypto.subtle.decrypt(
        {
          name: COLLAB_CRYPTO.AES_GCM_ALGORITHM,
          iv: new Uint8Array(nonce),
          additionalData: new Uint8Array(aad),
          tagLength: COLLAB_CRYPTO.GCM_TAG_LEN * COLLAB_CRYPTO.BITS_PER_BYTE,
        },
        key,
        new Uint8Array(ciphertext),
      );
      return new Uint8Array(decrypted);
    } catch {
      throw new DecryptFailedError();
    }
  }

  private encryptNoble(plaintext: Uint8Array, nonce: Uint8Array, aad: Uint8Array): Uint8Array {
    return gcm(this.rawKey, nonce, aad).encrypt(plaintext);
  }

  private decryptNoble(ciphertext: Uint8Array, nonce: Uint8Array, aad: Uint8Array): Uint8Array {
    try {
      return gcm(this.rawKey, nonce, aad).decrypt(ciphertext);
    } catch {
      throw new DecryptFailedError();
    }
  }
}

/** Limite de bytes por tag crua (espelha `collab::max_bytes_for_tag`); `null` se desconhecida. */
export function maxBytesForTag(rawTag: number): number | null {
  switch (rawTag) {
    case COLLAB_FRAME.SYNC_STEP1:
    case COLLAB_FRAME.SYNC_UPDATE:
      return COLLAB_LIMITS.MAX_SYNC_FRAME_BYTES;
    case COLLAB_FRAME.AWARENESS:
      return COLLAB_LIMITS.MAX_AWARENESS_FRAME_BYTES;
    case COLLAB_FRAME.CONTROL:
      return COLLAB_LIMITS.MAX_CONTROL_FRAME_BYTES;
    case COLLAB_FRAME.ROUTED:
      return COLLAB_LIMITS.MAX_ROUTED_FRAME_BYTES;
    case COLLAB_FRAME.SIGNAL:
      return COLLAB_LIMITS.MAX_SIGNAL_FRAME_BYTES;
    case COLLAB_FRAME.FORWARDED:
      return COLLAB_LIMITS.MAX_FORWARDED_FRAME_BYTES;
    default:
      return null;
  }
}

/** Interno válido para `FRAME_FORWARDED`: apenas sync ou awareness dentro do limite da tag. */
function isValidForwardedInner(inner: Uint8Array): boolean {
  if (inner.length === 0) return false;
  const rawTag = inner[0] & ~COLLAB_FRAME.ENCRYPTED_FLAG;
  if (
    rawTag !== COLLAB_FRAME.SYNC_STEP1 &&
    rawTag !== COLLAB_FRAME.SYNC_UPDATE &&
    rawTag !== COLLAB_FRAME.AWARENESS
  ) {
    return false;
  }
  const max = maxBytesForTag(rawTag);
  return max !== null && inner.length <= max;
}

/** Interno válido para `FRAME_ROUTED`: sync, awareness, sinal cifrado (`0x85`) ou forwarded (`0x07`). */
function isValidRoutedInner(inner: Uint8Array): boolean {
  if (inner.length === 0) return false;
  const header = inner[0];
  const isEncrypted = (header & COLLAB_FRAME.ENCRYPTED_FLAG) !== 0;
  const rawTag = header & ~COLLAB_FRAME.ENCRYPTED_FLAG;
  if (
    rawTag === COLLAB_FRAME.ROUTED ||
    rawTag === COLLAB_FRAME.CONTROL ||
    rawTag === COLLAB_FRAME.CHUNK
  ) {
    return false;
  }
  if (rawTag === COLLAB_FRAME.SIGNAL && !isEncrypted) {
    return false;
  }
  if (rawTag === COLLAB_FRAME.FORWARDED) {
    return !isEncrypted && decodeForwardedFrame(inner) !== null;
  }
  const max = maxBytesForTag(rawTag);
  return max !== null && inner.length <= max;
}

function isValidRoutedPeerIdLen(len: number): boolean {
  return len >= 1 && len <= COLLAB_LIMITS.MAX_ROUTED_PEER_ID_BYTES;
}

/**
 * Envelopa `inner` (frame completo, já cifrado) num `FRAME_ROUTED` (espelha
 * `collab::encode_routed_frame`). Cliente→servidor o `peerId` é o DESTINO.
 */
export function encodeRoutedFrame(peerId: string, inner: Uint8Array): Uint8Array {
  const id = textEncoder.encode(peerId);
  if (!isValidRoutedPeerIdLen(id.length)) {
    throw new RangeError('invalid routed peer_id length');
  }
  if (!isValidRoutedInner(inner)) {
    throw new RangeError('invalid routed inner frame');
  }
  const frame = new Uint8Array(COLLAB_LIMITS.ROUTED_HEADER_LEN + id.length + inner.length);
  frame[0] = COLLAB_FRAME.ROUTED;
  frame[1] = id.length;
  frame.set(id, COLLAB_LIMITS.ROUTED_HEADER_LEN);
  frame.set(inner, COLLAB_LIMITS.ROUTED_HEADER_LEN + id.length);
  return frame;
}

/**
 * Desembrulha um `FRAME_ROUTED` (espelha `collab::decode_routed_frame`). Servidor→cliente o
 * `peerId` é a ORIGEM. Devolve `null` para envelopes malformados.
 */
export function decodeRoutedFrame(frame: Uint8Array): { peerId: string; inner: Uint8Array } | null {
  if (
    frame.length < COLLAB_LIMITS.ROUTED_HEADER_LEN ||
    frame.length > COLLAB_LIMITS.MAX_ROUTED_FRAME_BYTES ||
    frame[0] !== COLLAB_FRAME.ROUTED
  ) {
    return null;
  }
  const idLen = frame[1];
  const idEnd = COLLAB_LIMITS.ROUTED_HEADER_LEN + idLen;
  if (!isValidRoutedPeerIdLen(idLen) || frame.length < idEnd) return null;
  const inner = frame.subarray(idEnd);
  if (!isValidRoutedInner(inner)) return null;
  try {
    const peerId = strictTextDecoder.decode(frame.subarray(COLLAB_LIMITS.ROUTED_HEADER_LEN, idEnd));
    return { peerId, inner };
  } catch {
    return null;
  }
}

/**
 * Envelopa `inner` (sync ou awareness encaminhado pelo Host) num `FRAME_FORWARDED` (`0x07`).
 * Espelha `collab::encode_forwarded_frame`.
 */
export function encodeForwardedFrame(originPeerId: string, inner: Uint8Array): Uint8Array {
  const id = textEncoder.encode(originPeerId);
  if (!isValidRoutedPeerIdLen(id.length)) {
    throw new RangeError('invalid forwarded origin_peer_id length');
  }
  if (!isValidForwardedInner(inner)) {
    throw new RangeError('invalid forwarded inner frame');
  }
  const frame = new Uint8Array(COLLAB_LIMITS.FORWARDED_HEADER_LEN + id.length + inner.length);
  frame[0] = COLLAB_FRAME.FORWARDED;
  frame[1] = id.length;
  frame.set(id, COLLAB_LIMITS.FORWARDED_HEADER_LEN);
  frame.set(inner, COLLAB_LIMITS.FORWARDED_HEADER_LEN + id.length);
  return frame;
}

/**
 * Desembrulha um `FRAME_FORWARDED` (`0x07`) em `{ originPeerId, inner }`.
 * Espelha `collab::decode_forwarded_frame`. Devolve `null` para envelopes malformados.
 */
export function decodeForwardedFrame(
  frame: Uint8Array,
): { originPeerId: string; inner: Uint8Array } | null {
  if (
    frame.length < COLLAB_LIMITS.FORWARDED_HEADER_LEN ||
    frame.length > COLLAB_LIMITS.MAX_FORWARDED_FRAME_BYTES ||
    frame[0] !== COLLAB_FRAME.FORWARDED
  ) {
    return null;
  }
  const idLen = frame[1];
  const idEnd = COLLAB_LIMITS.FORWARDED_HEADER_LEN + idLen;
  if (!isValidRoutedPeerIdLen(idLen) || frame.length < idEnd) return null;
  const inner = frame.subarray(idEnd);
  if (!isValidForwardedInner(inner)) return null;
  try {
    const originPeerId = strictTextDecoder.decode(
      frame.subarray(COLLAB_LIMITS.FORWARDED_HEADER_LEN, idEnd),
    );
    return { originPeerId, inner };
  } catch {
    return null;
  }
}

export function utf8Encode(value: string): Uint8Array {
  return textEncoder.encode(value);
}

export function utf8Decode(bytes: Uint8Array): string {
  return textDecoder.decode(bytes);
}

type SubtleKeyPromise = ReturnType<typeof globalThis.crypto.subtle.importKey>;

function fillRandomBytes(dest: Uint8Array): void {
  if (typeof globalThis.crypto !== 'undefined' && typeof globalThis.crypto.getRandomValues === 'function') {
    globalThis.crypto.getRandomValues(dest);
    return;
  }
  throw new Error('Fonte de aleatoriedade criptográfica indisponível (globalThis.crypto)');
}

function toHex(bytes: Uint8Array): string {
  return Array.from(bytes, (b) => b.toString(COLLAB_CRYPTO.HEX_RADIX).padStart(COLLAB_CRYPTO.HEX_BYTE_LEN, COLLAB_CRYPTO.HEX_PAD_CHAR)).join('');
}

/** Bytes aleatórios do SO (`globalThis.crypto.getRandomValues`). */
export function randomBytes(len: number): Uint8Array {
  const out = new Uint8Array(len);
  fillRandomBytes(out);
  return out;
}

/** Token de 128 bits em hex minúsculo (espelha `collab::generate_random_token`). */
export function generateRandomToken(): string {
  return toHex(randomBytes(COLLAB_CRYPTO.TOKEN_BYTES_LEN));
}

/** Id de sala de 96 bits em Base64 URL-safe (espelha `collab::generate_room_id`). */
export function generateRoomId(): string {
  return base64UrlEncode(randomBytes(COLLAB_CRYPTO.ROOM_ID_BYTES_LEN));
}

/** Chave AES-256 nova, já em Base64 URL-safe (`#k=`). */
export function generateRoomKey(): string {
  return base64UrlEncode(randomBytes(COLLAB_CRYPTO.KEY_LEN));
}

/** SHA-256 em hex minúsculo (espelha `collab::sha256_hex`; o relay guarda só estes hashes). */
export async function sha256Hex(input: string): Promise<string> {
  const digest = await globalThis.crypto.subtle.digest(COLLAB_CRYPTO.TOKEN_HASH_ALGORITHM, textEncoder.encode(input));
  return toHex(new Uint8Array(digest));
}

/** Credenciais de uma sala nova hospedada por este cliente. */
export interface RoomCredentials {
  roomId: string;
  hostToken: string;
  editorToken: string;
  viewerToken: string;
  key: string;
}

export function generateRoomCredentials(): RoomCredentials {
  return {
    roomId: generateRoomId(),
    hostToken: generateRandomToken(),
    editorToken: generateRandomToken(),
    viewerToken: generateRandomToken(),
    key: generateRoomKey(),
  };
}

/** Corpo do `POST /api/relay/rooms` (só hashes: o relay nunca vê os tokens). */
export interface RelayRoomRegistration {
  room_id: string;
  host_token_hash: string;
  editor_token_hash: string;
  viewer_token_hash: string;
}

export async function buildRelayRegistration(creds: RoomCredentials): Promise<RelayRoomRegistration> {
  const [host, editor, viewer] = await Promise.all([
    sha256Hex(creds.hostToken),
    sha256Hex(creds.editorToken),
    sha256Hex(creds.viewerToken),
  ]);
  return { room_id: creds.roomId, host_token_hash: host, editor_token_hash: editor, viewer_token_hash: viewer };
}
