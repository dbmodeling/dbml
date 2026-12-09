/**
 * SDP compacto da sala direta sem servidor (D14, §5.1). Espelha `crates/collab/src/compact_sdp.rs`
 * byte a byte: serialização manual compatível com o `postcard` (varint LEB128, enums por índice),
 * template de reconstrução com CRLF, cifra AES-256-GCM (AAD `[0x05] ‖ room_id`) e base64url.
 *
 * Layout binário:
 * `version:u8 ice_ufrag:str ice_pwd:str mid:str fingerprint:[u8;32] setup:varint
 *  candidates:varint-len ( kind:varint ip:tag(0=v4,1=v6)+4|16B port:varint priority:varint )*`
 */

import { COLLAB_COMPACT_SDP, COLLAB_CRYPTO, COLLAB_FRAME, COLLAB_LIMITS, COLLAB_RTC } from './constants.js';
import {
  type CollabCipher,
  type HybridNonceGenerator,
  base64UrlDecode,
  base64UrlEncode,
  utf8Decode,
  utf8Encode,
} from './crypto.js';
import { verifyDirectOfferSignature } from './signal.js';

export type CandidateKind = 'host' | 'srflx' | 'prflx';
export type CompactSetup = 'actpass' | 'active' | 'passive';
export type SdpKind = 'offer' | 'answer';

export interface CompactCandidate {
  kind: CandidateKind;
  /** 4 bytes (IPv4) ou 16 bytes (IPv6). */
  ip: Uint8Array;
  port: number;
  priority: number;
}

export interface CompactSdp {
  version: number;
  iceUfrag: string;
  icePwd: string;
  mid: string;
  fingerprint: Uint8Array;
  setup: CompactSetup;
  candidates: CompactCandidate[];
}

/** Falha de parse, validação ou autenticação do SDP compacto. */
export class CompactSdpError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'CompactSdpError';
  }
}

const KIND_INDEX: Record<CandidateKind, number> = {
  host: COLLAB_COMPACT_SDP.KIND_HOST,
  srflx: COLLAB_COMPACT_SDP.KIND_SRFLX,
  prflx: COLLAB_COMPACT_SDP.KIND_PRFLX,
};
const KIND_BY_INDEX: readonly CandidateKind[] = ['host', 'srflx', 'prflx'];
const SETUP_INDEX: Record<CompactSetup, number> = {
  actpass: COLLAB_COMPACT_SDP.SETUP_ACTPASS,
  active: COLLAB_COMPACT_SDP.SETUP_ACTIVE,
  passive: COLLAB_COMPACT_SDP.SETUP_PASSIVE,
};
const SETUP_BY_INDEX: readonly CompactSetup[] = ['actpass', 'active', 'passive'];

const LINE = {
  CANDIDATE: 'a=candidate:',
  ICE_UFRAG: 'a=ice-ufrag:',
  ICE_PWD: 'a=ice-pwd:',
  FINGERPRINT: 'a=fingerprint:',
  SETUP: 'a=setup:',
  MID: 'a=mid:',
  MEDIA_PREFIX: 'm=',
  MEDIA_APPLICATION: 'm=application',
  DATACHANNEL: 'webrtc-datachannel',
} as const;
const CANDIDATE = {
  MIN_TOKENS: 8,
  IDX_COMPONENT: 1,
  IDX_PROTO: 2,
  IDX_PRIORITY: 3,
  IDX_IP: 4,
  IDX_PORT: 5,
  IDX_TYP: 6,
  IDX_TYPE: 7,
  COMPONENT_RTP: '1',
  PROTO_UDP: 'udp',
  TYP_KEYWORD: 'typ',
} as const;
const HEX_RADIX = 16;
const FINGERPRINT_SEPARATOR = ':';
const DECIMAL_RE = /^\d+$/;
const HEX_PAIR_RE = /^[0-9a-fA-F]{2}$/;
const IPV6_GROUP_RE = /^[0-9a-fA-F]{1,4}$/;
const OCTET_MAX = 255;
const BYTE_BITS = 8;
const BYTE_MASK = 0xff;
const IPV4_MAPPED_PREFIX_GROUPS = 5;
const IPV4_MAPPED_MARKER = 0xffff;

// ---- varint / postcard ----

class Writer {
  private readonly out: number[] = [];

  u8(value: number): void {
    this.out.push(value & BYTE_MASK);
  }

  bytes(value: Uint8Array): void {
    for (const b of value) this.out.push(b);
  }

  varint(value: number): void {
    let rest = value;
    while (rest > COLLAB_COMPACT_SDP.VARINT_PAYLOAD_MASK) {
      this.out.push((rest % (COLLAB_COMPACT_SDP.VARINT_PAYLOAD_MASK + 1)) | COLLAB_COMPACT_SDP.VARINT_CONTINUE_BIT);
      rest = Math.floor(rest / (COLLAB_COMPACT_SDP.VARINT_PAYLOAD_MASK + 1));
    }
    this.out.push(rest);
  }

  str(value: string): void {
    const bytes = utf8Encode(value);
    this.varint(bytes.length);
    this.bytes(bytes);
  }

  finish(): Uint8Array {
    return Uint8Array.from(this.out);
  }
}

class Reader {
  private pos = 0;

  constructor(private readonly data: Uint8Array) {}

  u8(): number {
    if (this.pos >= this.data.length) throw new CompactSdpError('malformed postcard payload');
    return this.data[this.pos++];
  }

  bytes(len: number): Uint8Array {
    if (len < 0 || this.pos + len > this.data.length) {
      throw new CompactSdpError('malformed postcard payload');
    }
    const slice = this.data.slice(this.pos, this.pos + len);
    this.pos += len;
    return slice;
  }

  varint(maxValue: number): number {
    let result = 0;
    let multiplier = 1;
    for (let i = 0; i < COLLAB_COMPACT_SDP.VARINT_U32_MAX_BYTES; i += 1) {
      const byte = this.u8();
      result += (byte & COLLAB_COMPACT_SDP.VARINT_PAYLOAD_MASK) * multiplier;
      if ((byte & COLLAB_COMPACT_SDP.VARINT_CONTINUE_BIT) === 0) {
        if (result > maxValue) throw new CompactSdpError('varint out of range');
        return result;
      }
      multiplier *= COLLAB_COMPACT_SDP.VARINT_PAYLOAD_MASK + 1;
    }
    throw new CompactSdpError('varint too long');
  }

  str(maxBytes: number): string {
    const len = this.varint(maxBytes);
    try {
      return utf8Decode(this.bytes(len));
    } catch {
      throw new CompactSdpError('malformed postcard payload');
    }
  }

  assertEnd(): void {
    if (this.pos !== this.data.length) throw new CompactSdpError('trailing bytes');
  }
}

function validateToken(value: string, maxBytes: number): void {
  const bytes = utf8Encode(value);
  const ok =
    bytes.length > 0 &&
    bytes.length <= maxBytes &&
    bytes.every((b) => b > 0x20 && b < 0x7f);
  if (!ok) throw new CompactSdpError('invalid ICE/mid token');
}

export function validateCompactSdp(sdp: CompactSdp): void {
  if (sdp.version !== COLLAB_COMPACT_SDP.VERSION) throw new CompactSdpError('unsupported version');
  validateToken(sdp.iceUfrag, COLLAB_COMPACT_SDP.MAX_ICE_FIELD_BYTES);
  validateToken(sdp.icePwd, COLLAB_COMPACT_SDP.MAX_ICE_FIELD_BYTES);
  validateToken(sdp.mid, COLLAB_COMPACT_SDP.MAX_MID_BYTES);
  if (sdp.fingerprint.length !== COLLAB_COMPACT_SDP.FINGERPRINT_LEN) {
    throw new CompactSdpError('invalid fingerprint length');
  }
  if (sdp.candidates.length > COLLAB_LIMITS.MAX_COMPACT_CANDIDATES) {
    throw new CompactSdpError('too many candidates');
  }
  for (const c of sdp.candidates) {
    if (c.port === 0) throw new CompactSdpError('candidate port is zero');
    if (c.ip.length !== COLLAB_COMPACT_SDP.IPV4_LEN && c.ip.length !== COLLAB_COMPACT_SDP.IPV6_LEN) {
      throw new CompactSdpError('invalid candidate address');
    }
  }
}

/** Serializa em `postcard` (compatível byte a byte com `CompactSdp::to_postcard`). */
export function encodeCompactSdp(sdp: CompactSdp): Uint8Array {
  validateCompactSdp(sdp);
  const w = new Writer();
  w.u8(sdp.version);
  w.str(sdp.iceUfrag);
  w.str(sdp.icePwd);
  w.str(sdp.mid);
  w.bytes(sdp.fingerprint);
  w.varint(SETUP_INDEX[sdp.setup]);
  w.varint(sdp.candidates.length);
  for (const c of sdp.candidates) {
    w.varint(KIND_INDEX[c.kind]);
    w.varint(
      c.ip.length === COLLAB_COMPACT_SDP.IPV4_LEN
        ? COLLAB_COMPACT_SDP.IP_V4_TAG
        : COLLAB_COMPACT_SDP.IP_V6_TAG,
    );
    w.bytes(c.ip);
    w.varint(c.port);
    w.varint(c.priority);
  }
  return w.finish();
}

/** Decodifica `postcard`, recusando bytes sobrando e campos inválidos. */
export function decodeCompactSdp(bytes: Uint8Array): CompactSdp {
  const r = new Reader(bytes);
  const version = r.u8();
  const iceUfrag = r.str(COLLAB_COMPACT_SDP.MAX_ICE_FIELD_BYTES);
  const icePwd = r.str(COLLAB_COMPACT_SDP.MAX_ICE_FIELD_BYTES);
  const mid = r.str(COLLAB_COMPACT_SDP.MAX_MID_BYTES);
  const fingerprint = r.bytes(COLLAB_COMPACT_SDP.FINGERPRINT_LEN);
  const setup = SETUP_BY_INDEX[r.varint(SETUP_BY_INDEX.length - 1)];
  const count = r.varint(COLLAB_LIMITS.MAX_COMPACT_CANDIDATES);
  const candidates: CompactCandidate[] = [];
  for (let i = 0; i < count; i += 1) {
    const kind = KIND_BY_INDEX[r.varint(KIND_BY_INDEX.length - 1)];
    const tag = r.varint(COLLAB_COMPACT_SDP.IP_V6_TAG);
    const ip = r.bytes(
      tag === COLLAB_COMPACT_SDP.IP_V4_TAG
        ? COLLAB_COMPACT_SDP.IPV4_LEN
        : COLLAB_COMPACT_SDP.IPV6_LEN,
    );
    const port = r.varint(COLLAB_COMPACT_SDP.U16_MAX);
    const priority = r.varint(COLLAB_COMPACT_SDP.U32_MAX);
    candidates.push({ kind, ip, port, priority });
  }
  r.assertEnd();
  const sdp: CompactSdp = { version, iceUfrag, icePwd, mid, fingerprint, setup, candidates };
  validateCompactSdp(sdp);
  return sdp;
}

// ---- IP text <-> bytes ----

function parseIpv4(text: string): Uint8Array | null {
  const parts = text.split('.');
  if (parts.length !== COLLAB_COMPACT_SDP.IPV4_LEN) return null;
  const out = new Uint8Array(COLLAB_COMPACT_SDP.IPV4_LEN);
  for (let i = 0; i < parts.length; i += 1) {
    const p = parts[i];
    if (!DECIMAL_RE.test(p) || (p.length > 1 && p.startsWith('0'))) return null;
    const n = Number(p);
    if (n > OCTET_MAX) return null;
    out[i] = n;
  }
  return out;
}

function parseIpv6(text: string): Uint8Array | null {
  if (text.includes('%')) return null;
  const halves = text.split('::');
  if (halves.length > 2) return null;
  const parseSide = (side: string): number[] | null => {
    if (side === '') return [];
    const groups: number[] = [];
    const tokens = side.split(':');
    for (let i = 0; i < tokens.length; i += 1) {
      const tok = tokens[i];
      if (i === tokens.length - 1 && tok.includes('.')) {
        const v4 = parseIpv4(tok);
        if (!v4) return null;
        groups.push((v4[0] << BYTE_BITS) | v4[1], (v4[2] << BYTE_BITS) | v4[3]);
      } else {
        if (!IPV6_GROUP_RE.test(tok)) return null;
        groups.push(parseInt(tok, HEX_RADIX));
      }
    }
    return groups;
  };
  const head = parseSide(halves[0]);
  const tail = halves.length === 2 ? parseSide(halves[1]) : [];
  if (!head || !tail) return null;
  let groups: number[];
  if (halves.length === 2) {
    const fill = COLLAB_COMPACT_SDP.IPV6_GROUPS - head.length - tail.length;
    if (fill < 1) return null;
    groups = [...head, ...new Array<number>(fill).fill(0), ...tail];
  } else {
    groups = head;
  }
  if (groups.length !== COLLAB_COMPACT_SDP.IPV6_GROUPS) return null;
  const out = new Uint8Array(COLLAB_COMPACT_SDP.IPV6_LEN);
  groups.forEach((g, i) => {
    out[i * 2] = g >> BYTE_BITS;
    out[i * 2 + 1] = g & BYTE_MASK;
  });
  return out;
}

function parseIp(text: string): Uint8Array | null {
  return text.includes(':') ? parseIpv6(text) : parseIpv4(text);
}

/** Formata como `Ipv6Addr`/`Ipv4Addr` do Rust (RFC 5952 + `::ffff:a.b.c.d`). */
export function formatIp(ip: Uint8Array): string {
  if (ip.length === COLLAB_COMPACT_SDP.IPV4_LEN) return Array.from(ip).join('.');
  const groups: number[] = [];
  for (let i = 0; i < COLLAB_COMPACT_SDP.IPV6_GROUPS; i += 1) {
    groups.push((ip[i * 2] << BYTE_BITS) | ip[i * 2 + 1]);
  }
  const mapped =
    groups.slice(0, IPV4_MAPPED_PREFIX_GROUPS).every((g) => g === 0) &&
    groups[IPV4_MAPPED_PREFIX_GROUPS] === IPV4_MAPPED_MARKER;
  if (mapped) {
    const tail = `${ip[12]}.${ip[13]}.${ip[14]}.${ip[15]}`;
    return `::ffff:${tail}`;
  }
  let bestStart = -1;
  let bestLen = 0;
  for (let i = 0; i < groups.length; ) {
    if (groups[i] !== 0) {
      i += 1;
      continue;
    }
    let j = i;
    while (j < groups.length && groups[j] === 0) j += 1;
    if (j - i > bestLen) {
      bestStart = i;
      bestLen = j - i;
    }
    i = j;
  }
  const hex = (g: number) => g.toString(HEX_RADIX);
  if (bestLen < 2) return groups.map(hex).join(':');
  const left = groups.slice(0, bestStart).map(hex).join(':');
  const right = groups.slice(bestStart + bestLen).map(hex).join(':');
  return `${left}::${right}`;
}

// ---- SDP completo <-> compacto ----

function parseFingerprint(value: string): Uint8Array {
  const [algo = '', hex = ''] = value.trim().split(/\s+/);
  if (algo.toLowerCase() !== COLLAB_COMPACT_SDP.FINGERPRINT_ALGO) {
    throw new CompactSdpError('fingerprint must be sha-256');
  }
  const pairs = hex.split(FINGERPRINT_SEPARATOR);
  if (pairs.length > COLLAB_COMPACT_SDP.FINGERPRINT_LEN) {
    throw new CompactSdpError('fingerprint too long');
  }
  const out = new Uint8Array(COLLAB_COMPACT_SDP.FINGERPRINT_LEN);
  pairs.forEach((p, i) => {
    if (!HEX_PAIR_RE.test(p)) throw new CompactSdpError('malformed fingerprint');
    out[i] = parseInt(p, HEX_RADIX);
  });
  if (pairs.length !== COLLAB_COMPACT_SDP.FINGERPRINT_LEN) {
    throw new CompactSdpError('fingerprint too short');
  }
  return out;
}

function parseSetup(value: string): CompactSetup {
  if (value === 'actpass' || value === 'active' || value === 'passive') return value;
  throw new CompactSdpError('unsupported setup value');
}

function parseCandidateLine(rest: string): CompactCandidate | null {
  const t = rest.trim().split(/\s+/);
  if (t.length < CANDIDATE.MIN_TOKENS) return null;
  if (
    t[CANDIDATE.IDX_COMPONENT] !== CANDIDATE.COMPONENT_RTP ||
    t[CANDIDATE.IDX_PROTO].toLowerCase() !== CANDIDATE.PROTO_UDP ||
    t[CANDIDATE.IDX_TYP] !== CANDIDATE.TYP_KEYWORD
  ) {
    return null;
  }
  const priorityText = t[CANDIDATE.IDX_PRIORITY];
  const portText = t[CANDIDATE.IDX_PORT];
  if (!DECIMAL_RE.test(priorityText) || !DECIMAL_RE.test(portText)) return null;
  const priority = Number(priorityText);
  const port = Number(portText);
  if (priority > COLLAB_COMPACT_SDP.U32_MAX || port > COLLAB_COMPACT_SDP.U16_MAX || port === 0) {
    return null;
  }
  const ip = parseIp(t[CANDIDATE.IDX_IP]);
  const typeIdx = (KIND_BY_INDEX as readonly string[]).indexOf(t[CANDIDATE.IDX_TYPE]);
  if (!ip || typeIdx < 0) return null;
  return { kind: KIND_BY_INDEX[typeIdx], ip, port, priority };
}

function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((v, i) => v === b[i]);
}

/** Extrai os campos variáveis de um SDP completo (Chrome, Firefox, Safari ou `str0m`). */
export function compactFromSdp(sdp: string): CompactSdp {
  let ufrag: string | undefined;
  let pwd: string | undefined;
  let mid: string | undefined;
  let fingerprint: Uint8Array | undefined;
  let setup: CompactSetup | undefined;
  let candidates: CompactCandidate[] = [];
  let mediaSections = 0;

  for (const raw of sdp.split(/\r?\n/)) {
    const line = raw.trim();
    if (line.startsWith(LINE.MEDIA_PREFIX)) {
      const isDatachannel =
        line.startsWith(LINE.MEDIA_APPLICATION) && line.slice(LINE.MEDIA_PREFIX.length).includes(LINE.DATACHANNEL);
      if (!isDatachannel) throw new CompactSdpError('only a webrtc-datachannel m-line is supported');
      mediaSections += 1;
    } else if (line.startsWith(LINE.ICE_UFRAG)) {
      ufrag ??= line.slice(LINE.ICE_UFRAG.length).trim();
    } else if (line.startsWith(LINE.ICE_PWD)) {
      pwd ??= line.slice(LINE.ICE_PWD.length).trim();
    } else if (line.startsWith(LINE.MID)) {
      mid ??= line.slice(LINE.MID.length).trim();
    } else if (line.startsWith(LINE.FINGERPRINT)) {
      fingerprint ??= parseFingerprint(line.slice(LINE.FINGERPRINT.length));
    } else if (line.startsWith(LINE.SETUP)) {
      setup ??= parseSetup(line.slice(LINE.SETUP.length).trim());
    } else if (line.startsWith(LINE.CANDIDATE)) {
      const cand = parseCandidateLine(line.slice(LINE.CANDIDATE.length));
      if (cand) candidates.push(cand);
    }
  }

  if (mediaSections !== 1) {
    throw new CompactSdpError('expected exactly one webrtc-datachannel m-line');
  }
  candidates = [...candidates].sort((a, b) => b.priority - a.priority);
  const unique: CompactCandidate[] = [];
  for (const c of candidates) {
    if (!unique.some((u) => sameBytes(u.ip, c.ip) && u.port === c.port)) unique.push(c);
  }
  unique.length = Math.min(unique.length, COLLAB_LIMITS.MAX_COMPACT_CANDIDATES);

  if (ufrag === undefined) throw new CompactSdpError('missing ice-ufrag');
  if (pwd === undefined) throw new CompactSdpError('missing ice-pwd');
  if (mid === undefined) throw new CompactSdpError('missing mid');
  if (fingerprint === undefined) throw new CompactSdpError('missing fingerprint');
  if (setup === undefined) throw new CompactSdpError('missing setup');
  const compact: CompactSdp = {
    version: COLLAB_COMPACT_SDP.VERSION,
    iceUfrag: ufrag,
    icePwd: pwd,
    mid,
    fingerprint,
    setup,
    candidates: unique,
  };
  validateCompactSdp(compact);
  return compact;
}

function formatFingerprint(fp: Uint8Array): string {
  return Array.from(fp, (b) => b.toString(HEX_RADIX).toUpperCase().padStart(2, '0')).join(
    FINGERPRINT_SEPARATOR,
  );
}

function candidateLine(index: number, c: CompactCandidate): string {
  const ip = formatIp(c.ip);
  let line =
    `${LINE.CANDIDATE}${index + 1} ${CANDIDATE.COMPONENT_RTP} ${CANDIDATE.PROTO_UDP} ` +
    `${c.priority} ${ip} ${c.port} ${CANDIDATE.TYP_KEYWORD} ${c.kind}`;
  if (c.kind !== 'host') {
    const raddr =
      c.ip.length === COLLAB_COMPACT_SDP.IPV4_LEN
        ? COLLAB_COMPACT_SDP.CONCEALED_RADDR_V4
        : COLLAB_COMPACT_SDP.CONCEALED_RADDR_V6;
    line += ` raddr ${raddr} rport 0`;
  }
  return line;
}

/** Reconstrói o SDP completo (CRLF, `a=setup` coerente com `kind`, `a=end-of-candidates`). */
export function compactToSdp(compact: CompactSdp, kind: SdpKind): string {
  validateCompactSdp(compact);
  if (kind === 'offer' && compact.setup !== 'actpass') {
    throw new CompactSdpError('offer must use setup:actpass');
  }
  if (kind === 'answer' && compact.setup === 'actpass') {
    throw new CompactSdpError('answer must use setup:active or setup:passive');
  }
  const lines = [
    'v=0',
    COLLAB_COMPACT_SDP.ORIGIN_LINE,
    's=-',
    't=0 0',
    `a=group:BUNDLE ${compact.mid}`,
    COLLAB_COMPACT_SDP.MEDIA_LINE,
    COLLAB_COMPACT_SDP.CONNECTION_LINE,
    ...compact.candidates.map((c, i) => candidateLine(i, c)),
    COLLAB_COMPACT_SDP.END_OF_CANDIDATES,
    `${LINE.ICE_UFRAG}${compact.iceUfrag}`,
    `${LINE.ICE_PWD}${compact.icePwd}`,
    `${LINE.FINGERPRINT}${COLLAB_COMPACT_SDP.FINGERPRINT_ALGO} ${formatFingerprint(compact.fingerprint)}`,
    `${LINE.SETUP}${compact.setup}`,
    `${LINE.MID}${compact.mid}`,
    `a=sctp-port:${COLLAB_COMPACT_SDP.SCTP_PORT}`,
    `a=max-message-size:${COLLAB_COMPACT_SDP.MAX_MESSAGE_SIZE}`,
  ];
  return lines.map((l) => `${l}${COLLAB_COMPACT_SDP.CRLF}`).join('');
}

/** Comprimento base64url (sem padding) de um frame cifrado com `plaintextLen` bytes de texto claro. */
export function sealedB64Len(plaintextLen: number): number {
  const wire = COLLAB_CRYPTO.MIN_ENCRYPTED_FRAME_LEN + plaintextLen;
  return Math.floor(
    (wire * COLLAB_COMPACT_SDP.BASE64_BITS_PER_CHAR_NUM + COLLAB_COMPACT_SDP.BASE64_UNPADDED_ROUNDING) /
      COLLAB_COMPACT_SDP.BASE64_BITS_PER_CHAR_DEN,
  );
}

/**
 * Espelha `CompactSdp::trim_candidates_to_budget` (Rust): ordena por prioridade decrescente e
 * descarta os de menor prioridade até o SDP cifrado caber em `MAX_COMPACT_SDP_B64_CHARS`, sem nunca
 * zerar a lista. `prefixLen` são os bytes extras do texto claro (ex.: `upgrade_id` da answer).
 */
export function trimCandidatesToBudget(compact: CompactSdp, prefixLen: number): CompactSdp {
  const candidates = [...compact.candidates].sort((a, b) => b.priority - a.priority);
  while (candidates.length > 1) {
    const bytes = encodeCompactSdp({ ...compact, candidates });
    if (sealedB64Len(bytes.length + prefixLen) <= COLLAB_LIMITS.MAX_COMPACT_SDP_B64_CHARS) break;
    candidates.pop();
  }
  return { ...compact, candidates };
}

// ---- cifra, upgrade_id, convite e resposta ----

/** Cifra `plaintext` como frame `0x85` (AAD `[0x05] ‖ room_id`) em base64url. */
export async function sealCompactPayload(
  plaintext: Uint8Array,
  roomId: string,
  cipher: CollabCipher,
  nonces: HybridNonceGenerator,
): Promise<string> {
  const frame = await cipher.encryptFrame(COLLAB_FRAME.SIGNAL, roomId, plaintext, nonces.nextNonce());
  const encoded = base64UrlEncode(frame);
  if (encoded.length > COLLAB_COMPACT_SDP.HARD_B64_CHARS) {
    throw new CompactSdpError('sealed payload too large');
  }
  return encoded;
}

/** Decifra e autentica um payload compacto cifrado. */
export async function openCompactPayload(
  sealedB64: string,
  roomId: string,
  cipher: CollabCipher,
): Promise<Uint8Array> {
  const trimmed = sealedB64.trim();
  if (trimmed.length > COLLAB_COMPACT_SDP.HARD_B64_CHARS) {
    throw new CompactSdpError('sealed payload too large');
  }
  let frame: Uint8Array;
  try {
    frame = base64UrlDecode(trimmed);
  } catch {
    throw new CompactSdpError('invalid base64url');
  }
  const { rawTag, plaintext } = await cipher.decryptFrame(frame, roomId);
  if (rawTag !== COLLAB_FRAME.SIGNAL) throw new CompactSdpError('unexpected sealed frame tag');
  return plaintext;
}

/** `upgrade_id` do convite: base64url dos primeiros 16 bytes do `SHA-256` do offer compacto. */
export async function deriveDirectUpgradeId(compactBytes: Uint8Array): Promise<string> {
  const digest = new Uint8Array(await globalThis.crypto.subtle.digest('SHA-256', new Uint8Array(compactBytes)));
  return base64UrlEncode(digest.slice(0, COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN));
}

/**
 * Abre o offer cifrado de `#o=` e verifica a assinatura de `#os=` com a chave `#h=` **antes** de
 * devolver o compacto (o convidado só gera a answer depois disso).
 */
export async function openVerifiedDirectOffer(
  sealedB64: string,
  sigB64: string,
  roomId: string,
  cipher: CollabCipher,
  hostKeyB64: string,
): Promise<{ upgradeId: string; compact: CompactSdp }> {
  const bytes = await openCompactPayload(sealedB64, roomId, cipher);
  const upgradeId = await deriveDirectUpgradeId(bytes);
  const valid = await verifyDirectOfferSignature(hostKeyB64, roomId, upgradeId, bytes, sigB64);
  if (!valid) throw new CompactSdpError('invalid host signature');
  const compact = decodeCompactSdp(bytes);
  if (compact.setup !== 'actpass') throw new CompactSdpError('offer must use setup:actpass');
  return { upgradeId, compact };
}

function decodeUpgradeId(upgradeId: string): Uint8Array {
  let raw: Uint8Array;
  try {
    raw = base64UrlDecode(upgradeId);
  } catch {
    throw new CompactSdpError('invalid upgrade_id');
  }
  if (raw.length !== COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN) {
    throw new CompactSdpError('invalid upgrade_id');
  }
  return raw;
}

/** Monta o código `dbml-answer:<base64url>` (autenticado pelo AES-GCM da sala). */
export async function sealDirectAnswerCode(
  upgradeId: string,
  compact: CompactSdp,
  roomId: string,
  cipher: CollabCipher,
  nonces: HybridNonceGenerator,
): Promise<string> {
  if (compact.setup === 'actpass') {
    throw new CompactSdpError('answer must use setup:active or setup:passive');
  }
  const idBytes = decodeUpgradeId(upgradeId);
  const body = encodeCompactSdp(compact);
  const plaintext = new Uint8Array(idBytes.length + body.length);
  plaintext.set(idBytes, 0);
  plaintext.set(body, idBytes.length);
  const sealed = await sealCompactPayload(plaintext, roomId, cipher, nonces);
  return `${COLLAB_RTC.DIRECT_ANSWER_PREFIX}${sealed}`;
}

/** Abre um código `dbml-answer:<base64url>`. */
export async function openDirectAnswerCode(
  code: string,
  roomId: string,
  cipher: CollabCipher,
): Promise<{ upgradeId: string; compact: CompactSdp }> {
  const trimmed = code.trim();
  if (!trimmed.startsWith(COLLAB_RTC.DIRECT_ANSWER_PREFIX)) {
    throw new CompactSdpError('missing answer prefix');
  }
  const plaintext = await openCompactPayload(
    trimmed.slice(COLLAB_RTC.DIRECT_ANSWER_PREFIX.length),
    roomId,
    cipher,
  );
  if (plaintext.length <= COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN) {
    throw new CompactSdpError('answer payload too short');
  }
  const upgradeId = base64UrlEncode(plaintext.slice(0, COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN));
  const compact = decodeCompactSdp(plaintext.slice(COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN));
  if (compact.setup === 'actpass') {
    throw new CompactSdpError('answer must use setup:active or setup:passive');
  }
  return { upgradeId, compact };
}
