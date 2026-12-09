import { describe, expect, it } from 'vitest';
import golden from '../../../crates/collab/fixtures/golden-v1.json';
import chromeAnswer from '../../../crates/collab/fixtures/browser-sdp/chrome-answer.sdp?raw';
import chromeOffer from '../../../crates/collab/fixtures/browser-sdp/chrome-offer.sdp?raw';
import firefoxAnswer from '../../../crates/collab/fixtures/browser-sdp/firefox-answer.sdp?raw';
import firefoxOffer from '../../../crates/collab/fixtures/browser-sdp/firefox-offer.sdp?raw';
import safariAnswer from '../../../crates/collab/fixtures/browser-sdp/safari-answer.sdp?raw';
import safariOffer from '../../../crates/collab/fixtures/browser-sdp/safari-offer.sdp?raw';
import {
  COLLAB_COMPACT_SDP,
  COLLAB_HASH_PARAM,
  COLLAB_LIMITS,
  CollabCipher,
  CompactSdpError,
  HybridNonceGenerator,
  base64UrlDecode,
  buildInviteLink,
  compactFromSdp,
  compactToSdp,
  decodeCompactSdp,
  deriveDirectUpgradeId,
  encodeCompactSdp,
  formatIp,
  openCompactPayload,
  openDirectAnswerCode,
  openVerifiedDirectOffer,
  parseInviteLinkOrThrow,
  sealCompactPayload,
  sealDirectAnswerCode,
  sealedB64Len,
  trimCandidatesToBudget,
  type CompactSdp,
} from '../src/index.js';

const BROWSER_FIXTURES: Record<string, string> = {
  'chrome-offer': chromeOffer,
  'chrome-answer': chromeAnswer,
  'firefox-offer': firefoxOffer,
  'firefox-answer': firefoxAnswer,
  'safari-offer': safariOffer,
  'safari-answer': safariAnswer,
};

function fixture(name: string): string {
  return BROWSER_FIXTURES[name].replace(/\r\n/g, '\n').replace(/\n/g, '\r\n');
}

function fromHex(hex: string): Uint8Array {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i += 1) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return out;
}

function toHex(bytes: Uint8Array): string {
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

const vec = golden.compact_sdp;
const HOST_KEY_B64 = golden.p2p_signature.host_public_key_compressed_b64;

describe('SDP compacto (Rust <-> TS)', () => {
  it('reproduz o vetor golden do offer: SDP -> compacto -> SDP reconstruído', async () => {
    const compact = compactFromSdp(vec.offer.input_sdp);
    expect(toHex(encodeCompactSdp(compact))).toBe(vec.offer.compact_hex);
    expect(decodeCompactSdp(fromHex(vec.offer.compact_hex))).toEqual(compact);
    expect(compactToSdp(compact, 'offer')).toBe(vec.offer.reconstructed_sdp);
    expect(vec.offer.sealed_b64_len).toBeLessThanOrEqual(320);
  });

  it('reproduz o vetor golden da answer e o código dbml-answer', async () => {
    const compact = compactFromSdp(vec.answer.input_sdp);
    expect(toHex(encodeCompactSdp(compact))).toBe(vec.answer.compact_hex);
    expect(compactToSdp(compact, 'answer')).toBe(vec.answer.reconstructed_sdp);

    const cipher = CollabCipher.fromBase64Url(golden.e2ee.key_b64);
    const salt = fromHex(vec.salt_hex);
    const code = await sealDirectAnswerCode(
      vec.answer.upgrade_id,
      compact,
      vec.room_id,
      cipher,
      new HybridNonceGenerator(salt, vec.answer.nonce_counter),
    );
    expect(code).toBe(vec.answer.code);
    const opened = await openDirectAnswerCode(vec.answer.code, vec.room_id, cipher);
    expect(opened.upgradeId).toBe(vec.offer.upgrade_id);
    expect(opened.compact).toEqual(compact);
  });

  it('cifra o offer igual ao Rust, deriva o upgrade_id e verifica a assinatura do Host', async () => {
    const cipher = CollabCipher.fromBase64Url(golden.e2ee.key_b64);
    const bytes = fromHex(vec.offer.compact_hex);
    expect(await deriveDirectUpgradeId(bytes)).toBe(vec.offer.upgrade_id);
    for (const forceFallback of [false, true]) {
      const c = CollabCipher.fromBase64Url(golden.e2ee.key_b64, { forceFallback });
      const sealed = await sealCompactPayload(
        bytes,
        vec.room_id,
        c,
        new HybridNonceGenerator(fromHex(vec.salt_hex), vec.offer.nonce_counter),
      );
      expect(sealed).toBe(vec.offer.sealed_b64);
    }
    expect(toHex(await openCompactPayload(vec.offer.sealed_b64, vec.room_id, cipher))).toBe(
      vec.offer.compact_hex,
    );

    const ok = await openVerifiedDirectOffer(
      vec.offer.sealed_b64,
      vec.offer.sig_b64,
      vec.room_id,
      cipher,
      HOST_KEY_B64,
    );
    expect(ok.upgradeId).toBe(vec.offer.upgrade_id);
    expect(ok.compact.setup).toBe('actpass');
  });

  it('recusa offer adulterado, assinatura trocada, sala errada e chave de outro Host', async () => {
    const cipher = CollabCipher.fromBase64Url(golden.e2ee.key_b64);
    const args = [vec.offer.sealed_b64, vec.offer.sig_b64, vec.room_id, cipher, HOST_KEY_B64] as const;
    const swapped = vec.offer.sealed_b64.replace(/.$/, (ch) => (ch === 'A' ? 'B' : 'A'));
    await expect(openVerifiedDirectOffer(swapped, args[1], args[2], args[3], args[4])).rejects.toThrow();
    const badSig = vec.offer.sig_b64.replace(/.$/, (ch) => (ch === 'A' ? 'B' : 'A'));
    await expect(openVerifiedDirectOffer(args[0], badSig, args[2], args[3], args[4])).rejects.toThrow(
      CompactSdpError,
    );
    await expect(openVerifiedDirectOffer(args[0], args[1], 'outra-sala', args[3], args[4])).rejects.toThrow();
    // Chave pública de outro Host: usa a chave do vetor de answer com outra identidade.
    const otherKey = await generateHostKeyB64();
    await expect(openVerifiedDirectOffer(args[0], args[1], args[2], args[3], otherKey)).rejects.toThrow(
      CompactSdpError,
    );
  });

  it('parseia os SDPs dos três navegadores e reconstrói SDP reaceito pelo parser', () => {
    for (const name of Object.keys(BROWSER_FIXTURES)) {
      const kind = name.endsWith('offer') ? 'offer' : 'answer';
      const compact = compactFromSdp(fixture(name));
      expect(compact.mid).toBe('0');
      expect(compact.candidates.length).toBeGreaterThan(0);
      const rebuilt = compactToSdp(compact, kind);
      expect(rebuilt.endsWith('\r\n')).toBe(true);
      expect(rebuilt.replace(/\r\n/g, '')).not.toContain('\n');
      expect(compactFromSdp(rebuilt)).toEqual(compact);
      expect(() => compactToSdp(compact, kind === 'offer' ? 'answer' : 'offer')).toThrow(CompactSdpError);
    }
    // mDNS (.local) e TCP descartados no Chrome.
    expect(compactFromSdp(fixture('chrome-offer')).candidates).toHaveLength(2);
  });

  it('rejeita perfis fora do DataChannel, fingerprint não-SHA-256 e payload com sobras', () => {
    const chrome = fixture('chrome-offer');
    expect(() => compactFromSdp(chrome.replace('webrtc-datachannel', 'RTP/AVP 0'))).toThrow(CompactSdpError);
    expect(() => compactFromSdp(chrome.replace('sha-256', 'sha-1'))).toThrow(CompactSdpError);
    expect(() => compactFromSdp('')).toThrow(CompactSdpError);
    const bytes = encodeCompactSdp(compactFromSdp(chrome));
    expect(() => decodeCompactSdp(new Uint8Array([...bytes, 0]))).toThrow(CompactSdpError);
    expect(() => decodeCompactSdp(bytes.slice(0, bytes.length - 1))).toThrow(CompactSdpError);
  });

  it('formata IPv6 como o Rust (RFC 5952)', () => {
    const v6 = (groups: number[]) => {
      const out = new Uint8Array(COLLAB_COMPACT_SDP.IPV6_LEN);
      groups.forEach((g, i) => {
        out[i * 2] = g >> 8;
        out[i * 2 + 1] = g & 0xff;
      });
      return out;
    };
    expect(formatIp(v6([0x2001, 0xdb8, 0, 0, 0, 0, 0, 1]))).toBe('2001:db8::1');
    expect(formatIp(v6([0, 0, 0, 0, 0, 0, 0, 1]))).toBe('::1');
    expect(formatIp(v6([0, 0, 0, 0, 0, 0, 0, 0]))).toBe('::');
    expect(formatIp(v6([1, 0, 2, 0, 0, 3, 0, 4]))).toBe('1:0:2::3:0:4');
    expect(formatIp(v6([1, 0, 0, 2, 0, 0, 3, 4]))).toBe('1::2:0:0:3:4');
    expect(formatIp(v6([0, 0, 0, 0, 0, 0xffff, 0xc000, 0x0201]))).toBe('::ffff:192.0.2.1');
    expect(formatIp(new Uint8Array([10, 0, 0, 1]))).toBe('10.0.0.1');
  });

  it('nunca lança erro fora de CompactSdpError com entrada mutada', () => {
    const bytes = encodeCompactSdp(compactFromSdp(vec.offer.input_sdp));
    let seed = 0x1234_5678;
    const next = () => {
      seed = (Math.imul(seed, 1_103_515_245) + 12_345) >>> 0;
      return seed;
    };
    for (let i = 0; i < 400; i += 1) {
      const mutated = bytes.slice();
      const flips = 1 + (next() % 4);
      for (let f = 0; f < flips; f += 1) mutated[next() % mutated.length] ^= (next() % 255) + 1;
      try {
        decodeCompactSdp(mutated);
      } catch (err) {
        expect(err).toBeInstanceOf(CompactSdpError);
      }
    }
  });

  it('InviteLink carrega #o= e #os= e continua compatível com links antigos', () => {
    const base = golden.invite_links.p2p.url;
    const link = parseInviteLinkOrThrow(`${base}&${COLLAB_HASH_PARAM.OFFER}=AAAA&${COLLAB_HASH_PARAM.OFFER_SIG}=BBBB`);
    expect(link.offer).toBe('AAAA');
    expect(link.offerSig).toBe('BBBB');
    expect(buildInviteLink(link)).toBe(`${base}&o=AAAA&os=BBBB`);
    const legacy = parseInviteLinkOrThrow(golden.invite_links.legacy.url);
    expect(legacy.offer).toBeUndefined();
    expect(legacy.offerSig).toBeUndefined();
    expect(base64UrlDecode(vec.offer.upgrade_id)).toHaveLength(COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN);
  });
});

describe('orçamento de candidatos (espelha trim_candidates_to_budget do Rust)', () => {
  const ipv6 = (n: number): Uint8Array => Uint8Array.from({ length: 16 }, (_, i) => (i === 15 ? n : 0x20));
  const many = (count: number): CompactSdp => ({
    ...compactFromSdp(vec.answer.input_sdp),
    candidates: Array.from({ length: count }, (_, i) => ({
      kind: 'srflx' as const,
      ip: ipv6(i + 1),
      port: 40000 + i,
      priority: 1000 + i,
    })),
  });

  it('descarta os de menor prioridade até a answer cifrada caber em 320 chars', async () => {
    const full = many(COLLAB_LIMITS.MAX_COMPACT_CANDIDATES);
    expect(sealedB64Len(encodeCompactSdp(full).length + COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN)).toBeGreaterThan(
      COLLAB_LIMITS.MAX_COMPACT_SDP_B64_CHARS,
    );
    const trimmed = trimCandidatesToBudget(full, COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN);
    expect(trimmed.candidates.length).toBeGreaterThan(0);
    expect(trimmed.candidates.length).toBeLessThan(full.candidates.length);
    // Ficam os de maior prioridade, em ordem decrescente.
    const priorities = trimmed.candidates.map((c) => c.priority);
    expect(priorities).toEqual([...priorities].sort((a, b) => b - a));
    expect(Math.min(...priorities)).toBeGreaterThan(1000 + (full.candidates.length - trimmed.candidates.length) - 1);

    const cipher = CollabCipher.fromBase64Url(golden.e2ee.key_b64);
    const code = await sealDirectAnswerCode(
      vec.answer.upgrade_id,
      trimmed,
      vec.room_id,
      cipher,
      new HybridNonceGenerator(fromHex(vec.salt_hex), vec.answer.nonce_counter),
    );
    const sealed = code.slice(code.indexOf(':') + 1);
    expect(sealed.length).toBeLessThanOrEqual(COLLAB_LIMITS.MAX_COMPACT_SDP_B64_CHARS);
    expect(sealed.length).toBe(
      sealedB64Len(encodeCompactSdp(trimmed).length + COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN),
    );
  });

  it('não mexe no que já cabe e nunca zera a lista', () => {
    const small = many(1);
    expect(trimCandidatesToBudget(small, COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN)).toEqual(small);
    const huge = { ...many(2), iceUfrag: 'u'.repeat(COLLAB_COMPACT_SDP.MAX_ICE_FIELD_BYTES) };
    expect(trimCandidatesToBudget(huge, COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN).candidates).toHaveLength(1);
  });
});

async function generateHostKeyB64(): Promise<string> {
  const pair = await globalThis.crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, [
    'sign',
    'verify',
  ]);
  const raw = new Uint8Array(await globalThis.crypto.subtle.exportKey('raw', pair.publicKey));
  const compressed = new Uint8Array(33);
  compressed[0] = 0x02 | (raw[64] & 1);
  compressed.set(raw.slice(1, 33), 1);
  return btoa(String.fromCharCode(...compressed))
    .replace(/\+/g, '-')
    .replace(/\//g, '_')
    .replace(/=+$/g, '');
}

export type { CompactSdp };
