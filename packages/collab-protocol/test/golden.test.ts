import { describe, expect, it } from 'vitest';
import golden from '../../../crates/collab/fixtures/golden-v1.json';
import {
  COLLAB_CHUNK_FLAG,
  COLLAB_FRAME,
  COLLAB_INVITE_ERROR,
  COLLAB_LIMITS,
  ChunkProtocolError,
  Chunker,
  CollabCipher,
  HybridNonceGenerator,
  InviteLinkError,
  Reassembler,
  UnencryptedFrameRejectedError,
  base64UrlDecode,
  buildInviteLink,
  decodeForwardedFrame,
  decodeRoutedFrame,
  decodeSignalFrame,
  decompressP256PublicKey,
  encodeControlFrame,
  encodeForwardedFrame,
  encodeRoutedFrame,
  encodeSignalFrame,
  nonceFromParts,
  parseInviteLinkOrThrow,
  utf8Encode,
  verifyDirectOfferSignature,
  verifyHostAnswerSignature,
  type ControlMessage,
  type SignalMessage,
} from '../src/index.js';

function fromHex(hex: string): Uint8Array {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i += 1) {
    out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

function toHex(bytes: Uint8Array): string {
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

describe('Golden Fixture Rust <-> TypeScript (crates/collab/fixtures/golden-v1.json)', () => {
  it('verifies E2EE AES-256-GCM & nonce vectors (Subtle + Noble fallback)', async () => {
    const e2ee = golden.e2ee;
    const keyBytes = fromHex(e2ee.key_hex);
    const saltBytes = fromHex(e2ee.salt_hex);
    const expectedNonce = fromHex(e2ee.nonce_hex);
    const expectedWire = fromHex(e2ee.encrypted_sync_update_hex);
    const plaintext = utf8Encode(e2ee.plaintext_utf8);

    expect(base64UrlDecode(e2ee.key_b64)).toEqual(keyBytes);
    const nonce = nonceFromParts(saltBytes, e2ee.counter);
    expect(nonce).toEqual(expectedNonce);

    for (const forceFallback of [false, true]) {
      const cipher = CollabCipher.fromBase64Url(e2ee.key_b64, { forceFallback });
      const encrypted = await cipher.encryptFrame(
        COLLAB_FRAME.SYNC_UPDATE,
        e2ee.room_id,
        plaintext,
        nonce,
      );
      expect(toHex(encrypted)).toBe(e2ee.encrypted_sync_update_hex);

      const decrypted = await cipher.decryptFrame(expectedWire, e2ee.room_id);
      expect(decrypted.rawTag).toBe(COLLAB_FRAME.SYNC_UPDATE);
      expect(decrypted.plaintext).toEqual(plaintext);
    }
  });

  it('verifies FRAME_ROUTED (0x04) and FRAME_FORWARDED (0x07) golden vectors', () => {
    const routedWire = encodeRoutedFrame(golden.routed.peer_id, fromHex(golden.routed.inner_hex));
    expect(toHex(routedWire)).toBe(golden.routed.wire_hex);
    const decodedRouted = decodeRoutedFrame(fromHex(golden.routed.wire_hex));
    expect(decodedRouted).not.toBeNull();
    expect(decodedRouted?.peerId).toBe(golden.routed.peer_id);
    expect(toHex(decodedRouted!.inner)).toBe(golden.routed.inner_hex);

    const forwardedWire = encodeForwardedFrame(
      golden.forwarded.origin_peer_id,
      fromHex(golden.forwarded.inner_hex),
    );
    expect(toHex(forwardedWire)).toBe(golden.forwarded.wire_hex);
    const decodedFwd = decodeForwardedFrame(fromHex(golden.forwarded.wire_hex));
    expect(decodedFwd).not.toBeNull();
    expect(decodedFwd?.originPeerId).toBe(golden.forwarded.origin_peer_id);
    expect(toHex(decodedFwd!.inner)).toBe(golden.forwarded.inner_hex);

    // Encrypted 0x87 and control inner are rejected
    const encryptedFwd = forwardedWire.slice();
    encryptedFwd[0] = COLLAB_FRAME.FORWARDED | COLLAB_FRAME.ENCRYPTED_FLAG;
    expect(decodeForwardedFrame(encryptedFwd)).toBeNull();
    expect(() => encodeForwardedFrame('peer-1', new Uint8Array([COLLAB_FRAME.CONTROL, 0x7b]))).toThrow();
  });

  it('verifies ControlMessage golden vectors (legacy, p2p capabilities, TransportSwitched)', () => {
    const legacyHello: ControlMessage = {
      type: 'client_hello',
      protocol_version: golden.control.client_hello_legacy.json.protocol_version,
      token: golden.control.client_hello_legacy.json.token,
      display_name: golden.control.client_hello_legacy.json.display_name,
    };
    expect(toHex(encodeControlFrame(legacyHello))).toBe(golden.control.client_hello_legacy.wire_hex);

    const p2pHello: ControlMessage = {
      type: 'client_hello',
      protocol_version: golden.control.client_hello_p2p.json.protocol_version,
      token: golden.control.client_hello_p2p.json.token,
      display_name: golden.control.client_hello_p2p.json.display_name,
      capabilities: golden.control.client_hello_p2p.json.capabilities,
    };
    expect(toHex(encodeControlFrame(p2pHello))).toBe(golden.control.client_hello_p2p.wire_hex);

    const switchedRtc: ControlMessage = { type: 'transport_switched', via: 'rtc' };
    expect(toHex(encodeControlFrame(switchedRtc))).toBe(
      golden.control.transport_switched_rtc.wire_hex,
    );

    const switchedWs: ControlMessage = { type: 'transport_switched', via: 'ws' };
    expect(toHex(encodeControlFrame(switchedWs))).toBe(
      golden.control.transport_switched_ws.wire_hex,
    );
  });

  it('verifies InviteLink golden vectors with and without #h=', () => {
    const legacy = golden.invite_links.legacy;
    const parsedLegacy = parseInviteLinkOrThrow(legacy.url);
    expect(parsedLegacy.roomId).toBe(legacy.room_id);
    expect(parsedLegacy.token).toBe(legacy.token);
    expect(parsedLegacy.key).toBe(legacy.key);
    expect(parsedLegacy.relay).toBe(legacy.relay);
    expect(parsedLegacy.hostKey).toBeUndefined();
    expect(buildInviteLink(parsedLegacy)).toBe(legacy.url);

    const p2p = golden.invite_links.p2p;
    const parsedP2p = parseInviteLinkOrThrow(p2p.url);
    expect(parsedP2p.roomId).toBe(p2p.room_id);
    expect(parsedP2p.token).toBe(p2p.token);
    expect(parsedP2p.key).toBe(p2p.key);
    expect(parsedP2p.relay).toBe(p2p.relay);
    expect(parsedP2p.hostKey).toBe(p2p.host_key);
    expect(buildInviteLink(parsedP2p)).toBe(p2p.url);

    // Malformed #h= is rejected with INVALID_HOST_KEY
    try {
      parseInviteLinkOrThrow(`${legacy.url}&h=not-a-valid-p256-key`);
      expect.unreachable('should reject invalid #h=');
    } catch (err) {
      expect(err).toBeInstanceOf(InviteLinkError);
      expect((err as InviteLinkError).code).toBe(COLLAB_INVITE_ERROR.INVALID_HOST_KEY);
    }
  });

  it('verifies P-256 SEC1 decompression and ECDSA signatures (answer + direct offer)', async () => {
    const p2pSig = golden.p2p_signature;
    const compressed = base64UrlDecode(p2pSig.host_public_key_compressed_b64);
    expect(toHex(compressed)).toBe(p2pSig.host_public_key_compressed_hex);

    const uncompressed = decompressP256PublicKey(compressed);
    expect(toHex(uncompressed)).toBe(p2pSig.host_public_key_uncompressed_hex);

    // Relay-signaled answer verification
    const ans = p2pSig.answer;
    expect(
      await verifyHostAnswerSignature(
        p2pSig.host_public_key_compressed_b64,
        ans.room_id,
        ans.upgrade_id,
        ans.guest_peer_id,
        ans.answer_sdp,
        ans.sig_b64,
      ),
    ).toBe(true);

    // Tampering any bound field MUST return false
    expect(
      await verifyHostAnswerSignature(
        p2pSig.host_public_key_compressed_b64,
        'wrong-room',
        ans.upgrade_id,
        ans.guest_peer_id,
        ans.answer_sdp,
        ans.sig_b64,
      ),
    ).toBe(false);
    expect(
      await verifyHostAnswerSignature(
        p2pSig.host_public_key_compressed_b64,
        ans.room_id,
        'wrong-upgrade',
        ans.guest_peer_id,
        ans.answer_sdp,
        ans.sig_b64,
      ),
    ).toBe(false);
    expect(
      await verifyHostAnswerSignature(
        p2pSig.host_public_key_compressed_b64,
        ans.room_id,
        ans.upgrade_id,
        'peer-999',
        ans.answer_sdp,
        ans.sig_b64,
      ),
    ).toBe(false);
    expect(
      await verifyHostAnswerSignature(
        p2pSig.host_public_key_compressed_b64,
        ans.room_id,
        ans.upgrade_id,
        ans.guest_peer_id,
        `${ans.answer_sdp}a=tampered\r\n`,
        ans.sig_b64,
      ),
    ).toBe(false);

    // Direct offer signature verification
    const direct = p2pSig.direct_offer;
    const compactSdp = fromHex(direct.compact_sdp_hex);
    expect(
      await verifyDirectOfferSignature(
        p2pSig.host_public_key_compressed_b64,
        direct.room_id,
        direct.upgrade_id,
        compactSdp,
        direct.sig_b64,
      ),
    ).toBe(true);
    expect(
      await verifyDirectOfferSignature(
        p2pSig.host_public_key_compressed_b64,
        direct.room_id,
        direct.upgrade_id,
        fromHex('deadbeef0000'),
        direct.sig_b64,
      ),
    ).toBe(false);
  });

  it('verifies encrypted FRAME_SIGNAL (0x85) golden vectors and rejects plaintext 0x05', async () => {
    const cipher = CollabCipher.fromBase64Url(golden.e2ee.key_b64);
    const roomId = golden.e2ee.room_id;
    const salt = fromHex(golden.e2ee.salt_hex);

    for (const key of ['offer', 'answer', 'ice', 'ice_end', 'abort_bad_signature'] as const) {
      const vec = golden.signal[key];
      const wire = fromHex(vec.wire_hex);
      expect(wire[0]).toBe(COLLAB_FRAME.SIGNAL_ENCRYPTED);

      const decoded = await decodeSignalFrame(wire, roomId, cipher);
      expect(decoded).toEqual(vec.message);

      // Re-encode with the same nonce and verify it decodes back identically
      const nonces = new HybridNonceGenerator(salt, vec.nonce_counter);
      const reencoded = await encodeSignalFrame(vec.message as SignalMessage, roomId, cipher, nonces);
      expect(reencoded[0]).toBe(COLLAB_FRAME.SIGNAL_ENCRYPTED);
      expect(await decodeSignalFrame(reencoded, roomId, cipher)).toEqual(vec.message);
    }

    // Plaintext 0x05 MUST be rejected
    const plainBytes = utf8Encode(JSON.stringify(golden.signal.offer.message));
    const plainFrame = new Uint8Array(1 + plainBytes.length);
    plainFrame[0] = COLLAB_FRAME.SIGNAL;
    plainFrame.set(plainBytes, 1);
    await expect(decodeSignalFrame(plainFrame, roomId, cipher)).rejects.toThrow(
      UnencryptedFrameRejectedError,
    );

    // Routed envelope accepts 0x85 and rejects plaintext 0x05
    const validSignalWire = fromHex(golden.signal.offer.wire_hex);
    expect(decodeRoutedFrame(encodeRoutedFrame('host', validSignalWire))?.inner).toEqual(
      validSignalWire,
    );
    expect(() => encodeRoutedFrame('host', plainFrame)).toThrow();
  });

  it('verifies FRAME_CHUNK (0x06) golden vectors and enforces all §6.3 reassembly rules', () => {
    for (const key of ['raw_small', 'two_chunks', 'three_chunks'] as const) {
      const vec = golden.chunk[key];
      const frame = base64UrlDecode(vec.frame_b64);
      const expectedChunks = (vec.chunks_b64 as string[]).map(base64UrlDecode);

      const actualChunks = Chunker.chunk(frame);
      expect(actualChunks.length).toBe(expectedChunks.length);
      for (let i = 0; i < expectedChunks.length; i += 1) {
        expect(actualChunks[i]).toEqual(expectedChunks[i]);
      }

      const reassembler = new Reassembler();
      let assembled: Uint8Array | null = null;
      for (let i = 0; i < expectedChunks.length; i += 1) {
        const res = reassembler.push(expectedChunks[i], 'editor');
        if (i + 1 < expectedChunks.length) {
          expect(res).toBeNull();
          expect(reassembler.inProgress()).toBe(true);
        } else {
          assembled = res;
        }
      }
      expect(assembled).toEqual(frame);
      expect(reassembler.inProgress()).toBe(false);
    }

    // §6.3 protocol violations
    const r = new Reassembler();

    // FIRST|LAST forbidden
    const firstLast = new Uint8Array([COLLAB_FRAME.CHUNK, COLLAB_CHUNK_FLAG.FIRST_LAST, 0, 0, 0, 4, 0x83, 1, 2, 3]);
    expect(() => r.push(firstLast, 'editor')).toThrow(ChunkProtocolError);

    // Orphan MID / LAST
    expect(() => r.push(new Uint8Array([COLLAB_FRAME.CHUNK, COLLAB_CHUNK_FLAG.MID, 1, 2]), 'editor')).toThrow(ChunkProtocolError);
    expect(() => r.push(new Uint8Array([COLLAB_FRAME.CHUNK, COLLAB_CHUNK_FLAG.LAST, 1, 2]), 'editor')).toThrow(ChunkProtocolError);

    // Nested FIRST
    const firstValid = new Uint8Array([COLLAB_FRAME.CHUNK, COLLAB_CHUNK_FLAG.FIRST, 0, 0, 0, 10, 0x83, 1, 2, 3, 4]);
    expect(r.push(firstValid, 'editor')).toBeNull();
    expect(() => r.push(firstValid, 'editor')).toThrow(ChunkProtocolError);
    expect(r.inProgress()).toBe(false);

    // total_len > MAX_SYNC_FRAME_BYTES
    const overMax = new Uint8Array(7);
    overMax[0] = COLLAB_FRAME.CHUNK;
    overMax[1] = COLLAB_CHUNK_FLAG.FIRST;
    new DataView(overMax.buffer).setUint32(2, COLLAB_LIMITS.MAX_SYNC_FRAME_BYTES + 1, false);
    overMax[6] = COLLAB_FRAME.SYNC_STEP1;
    expect(() => r.push(overMax, 'editor')).toThrow(ChunkProtocolError);

    // LAST length mismatch
    expect(r.push(firstValid, 'editor')).toBeNull();
    expect(() => r.push(new Uint8Array([COLLAB_FRAME.CHUNK, COLLAB_CHUNK_FLAG.LAST, 9, 9]), 'editor')).toThrow(ChunkProtocolError);
    expect(r.inProgress()).toBe(false);

    // Viewer sending 0x83 rejected on FIRST with zero buffering
    expect(() => r.push(firstValid, 'viewer')).toThrow(ChunkProtocolError);
    expect(r.bufferedBytes()).toBe(0);
    expect(r.inProgress()).toBe(false);
  });
});
