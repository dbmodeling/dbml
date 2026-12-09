//! Strict 16 KiB WebRTC `sync` `DataChannel` fragmentation and reassembly (`FRAME_CHUNK = 0x06`).

use crate::constants::{
    CHUNK_FLAG_FIRST, CHUNK_FLAG_LAST, CHUNK_FLAG_MID, FRAME_CHUNK, FRAME_CONTROL,
    FRAME_ENCRYPTED_FLAG, FRAME_FORWARDED, FRAME_ROUTED, FRAME_SIGNAL, FRAME_SYNC_UPDATE,
    MAX_SYNC_FRAME_BYTES, RTC_CHUNK_CONT_HEADER_BYTES, RTC_CHUNK_CONT_PAYLOAD_BYTES,
    RTC_CHUNK_FIRST_HEADER_BYTES, RTC_CHUNK_MAX_FRAME_BYTES, RTC_CHUNK_PAYLOAD_BYTES,
};
use crate::error::CollabError;
use crate::protocol::{PeerRole, max_bytes_for_tag};

/// Stateless helper namespace for chunking outbound WebRTC `sync` `DataChannel` frames.
#[derive(Debug, Clone, Copy, Default)]
pub struct Chunker;

impl Chunker {
    /// Splits `frame` into WebRTC `sync` `DataChannel` chunks when it exceeds
    /// [`RTC_CHUNK_MAX_FRAME_BYTES`].
    ///
    /// Frames fitting within [`RTC_CHUNK_MAX_FRAME_BYTES`] pass through raw (without `0x06`).
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidFrameLength`] if `frame` is empty or
    /// [`CollabError::FrameTooLarge`] if `frame.len() > MAX_SYNC_FRAME_BYTES`.
    pub fn chunk(frame: &[u8]) -> Result<Vec<Vec<u8>>, CollabError> {
        chunk_frame(frame)
    }
}

/// Splits `frame` into WebRTC `sync` `DataChannel` chunks when it exceeds
/// [`RTC_CHUNK_MAX_FRAME_BYTES`].
///
/// - Frames fitting within [`RTC_CHUNK_MAX_FRAME_BYTES`] are returned verbatim in a single-item
///   `Vec` without a `FRAME_CHUNK` (`0x06`) wrapper (§6.3).
/// - Larger frames are split into `FIRST`, zero or more `MID`, and `LAST` chunks, each at most
///   [`RTC_CHUNK_MAX_FRAME_BYTES`] bytes on the wire.
///
/// # Errors
///
/// Returns [`CollabError::InvalidFrameLength`] if `frame` is empty or
/// [`CollabError::FrameTooLarge`] if `frame.len() > MAX_SYNC_FRAME_BYTES`.
pub fn chunk_frame(frame: &[u8]) -> Result<Vec<Vec<u8>>, CollabError> {
    if frame.is_empty() {
        return Err(CollabError::InvalidFrameLength(0));
    }
    if frame.len() > MAX_SYNC_FRAME_BYTES {
        return Err(CollabError::FrameTooLarge {
            actual: frame.len(),
            max: MAX_SYNC_FRAME_BYTES,
        });
    }
    if frame.len() <= RTC_CHUNK_MAX_FRAME_BYTES {
        return Ok(vec![frame.to_vec()]);
    }

    let total_len = u32::try_from(frame.len()).map_err(|_| CollabError::FrameTooLarge {
        actual: frame.len(),
        max: MAX_SYNC_FRAME_BYTES,
    })?;

    let first_end = RTC_CHUNK_PAYLOAD_BYTES;
    let mut chunks =
        Vec::with_capacity(1 + (frame.len() - first_end).div_ceil(RTC_CHUNK_CONT_PAYLOAD_BYTES));

    let mut first = Vec::with_capacity(RTC_CHUNK_FIRST_HEADER_BYTES + first_end);
    first.push(FRAME_CHUNK);
    first.push(CHUNK_FLAG_FIRST);
    first.extend_from_slice(&total_len.to_be_bytes());
    first.extend_from_slice(&frame[..first_end]);
    chunks.push(first);

    let mut offset = first_end;
    while offset < frame.len() {
        let remaining = frame.len() - offset;
        let take = remaining.min(RTC_CHUNK_CONT_PAYLOAD_BYTES);
        let is_last = offset + take == frame.len();
        let flags = if is_last {
            CHUNK_FLAG_LAST
        } else {
            CHUNK_FLAG_MID
        };

        let mut chunk = Vec::with_capacity(RTC_CHUNK_CONT_HEADER_BYTES + take);
        chunk.push(FRAME_CHUNK);
        chunk.push(flags);
        chunk.extend_from_slice(&frame[offset..offset + take]);
        chunks.push(chunk);
        offset += take;
    }

    Ok(chunks)
}

#[derive(Debug)]
struct ActiveReassembly {
    total_len: usize,
    buf: Vec<u8>,
}

/// Incremental `FRAME_CHUNK` (`0x06`) reassembler for a single peer's `sync` `DataChannel` (§6.3).
///
/// Enforces strict state transitions, never pre-allocates `total_len` from untrusted headers,
/// and applies role/tag/size policy on the very first inner byte inside `FIRST` so blocked
/// frames (such as a `Viewer` sending `0x83`) accumulate zero bytes.
#[derive(Debug)]
pub struct Reassembler {
    budget_bytes: usize,
    active: Option<ActiveReassembly>,
}

impl Default for Reassembler {
    fn default() -> Self {
        Self::new()
    }
}

impl Reassembler {
    /// Creates a new [`Reassembler`] capped at [`MAX_SYNC_FRAME_BYTES`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            budget_bytes: MAX_SYNC_FRAME_BYTES,
            active: None,
        }
    }

    /// Creates a new [`Reassembler`] capped at `min(budget_bytes, MAX_SYNC_FRAME_BYTES)`.
    #[must_use]
    pub fn with_budget(budget_bytes: usize) -> Self {
        Self {
            budget_bytes: budget_bytes.min(MAX_SYNC_FRAME_BYTES),
            active: None,
        }
    }

    /// Returns `true` while waiting for `MID`/`LAST` fragments after a valid `FIRST`.
    #[must_use]
    pub const fn in_progress(&self) -> bool {
        self.active.is_some()
    }

    /// Returns the number of payload bytes currently buffered in an in-progress reassembly.
    #[must_use]
    pub fn buffered_bytes(&self) -> usize {
        self.active.as_ref().map_or(0, |a| a.buf.len())
    }

    /// Returns the underlying buffer allocation capacity (used to verify non-preallocation).
    #[cfg(test)]
    #[must_use]
    fn buffer_capacity(&self) -> usize {
        self.active.as_ref().map_or(0, |a| a.buf.capacity())
    }

    /// Discards any in-progress reassembly buffer.
    pub fn reset(&mut self) {
        self.active = None;
    }

    /// Processes a single incoming message from the `sync` `DataChannel` for `role`.
    ///
    /// - Raw frames (`frame[0] != FRAME_CHUNK`) are returned immediately when idle.
    /// - Valid `FIRST` / `MID` chunks return `Ok(None)`.
    /// - A valid `LAST` chunk returns `Ok(Some(reassembled_frame))`.
    ///
    /// Any protocol violation resets the in-progress state and returns an error so the caller
    /// can close the RTC link with `chunk_protocol` and fall back to WebSocket.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::ChunkProtocolError`], [`CollabError::ReadOnlyViewer`],
    /// [`CollabError::UnencryptedFrameRejected`], [`CollabError::InvalidFrameTag`],
    /// [`CollabError::FrameTooLarge`], or [`CollabError::InvalidFrameLength`].
    pub fn push(&mut self, frame: &[u8], role: PeerRole) -> Result<Option<Vec<u8>>, CollabError> {
        let Some(&tag) = frame.first() else {
            self.active = None;
            return Err(CollabError::InvalidFrameLength(0));
        };
        if frame.len() > RTC_CHUNK_MAX_FRAME_BYTES {
            self.active = None;
            return Err(CollabError::FrameTooLarge {
                actual: frame.len(),
                max: RTC_CHUNK_MAX_FRAME_BYTES,
            });
        }
        if tag != FRAME_CHUNK {
            if self.active.is_some() {
                self.active = None;
                return Err(CollabError::ChunkProtocolError(
                    "un-chunked frame arrived during active reassembly",
                ));
            }
            return Ok(Some(frame.to_vec()));
        }

        let Some(&flags) = frame.get(1) else {
            self.active = None;
            return Err(CollabError::ChunkProtocolError("truncated chunk header"));
        };

        match flags {
            CHUNK_FLAG_FIRST => self.push_first(frame, role).map(|()| None),
            CHUNK_FLAG_MID => self.push_mid(frame).map(|()| None),
            CHUNK_FLAG_LAST => self.push_last(frame).map(Some),
            _ if flags == (CHUNK_FLAG_FIRST | CHUNK_FLAG_LAST) => {
                self.active = None;
                Err(CollabError::ChunkProtocolError(
                    "FIRST|LAST flags together are forbidden",
                ))
            }
            _ => {
                self.active = None;
                Err(CollabError::ChunkProtocolError("unknown chunk flags"))
            }
        }
    }

    fn push_first(&mut self, frame: &[u8], role: PeerRole) -> Result<(), CollabError> {
        if self.active.is_some() {
            self.active = None;
            return Err(CollabError::ChunkProtocolError(
                "FIRST received while reassembly is already active",
            ));
        }
        if frame.len() <= RTC_CHUNK_FIRST_HEADER_BYTES {
            return Err(CollabError::ChunkProtocolError(
                "FIRST chunk missing total_len or inner tag byte",
            ));
        }

        let len_bytes: [u8; 4] = [frame[2], frame[3], frame[4], frame[5]];
        let total_len = u32::from_be_bytes(len_bytes) as usize;
        if total_len == 0 {
            return Err(CollabError::ChunkProtocolError("zero total_len"));
        }
        if total_len > MAX_SYNC_FRAME_BYTES {
            return Err(CollabError::ChunkProtocolError(
                "total_len exceeds MAX_SYNC_FRAME_BYTES",
            ));
        }
        if total_len > self.budget_bytes {
            return Err(CollabError::ChunkProtocolError(
                "total_len exceeds peer reassembly budget",
            ));
        }

        let payload = &frame[RTC_CHUNK_FIRST_HEADER_BYTES..];
        if payload.len() > total_len {
            return Err(CollabError::ChunkProtocolError(
                "FIRST payload exceeds declared total_len",
            ));
        }

        // Enforce role, tag, and per-tag size cap on FIRST before allocating any buffer.
        check_first_inner_policy(payload[0], total_len, role)?;

        // Grow incrementally from the received chunk only; NEVER pre-allocate `total_len`.
        let mut buf = Vec::new();
        buf.extend_from_slice(payload);
        self.active = Some(ActiveReassembly { total_len, buf });
        Ok(())
    }

    fn push_mid(&mut self, frame: &[u8]) -> Result<(), CollabError> {
        let Some(state) = self.active.as_mut() else {
            return Err(CollabError::ChunkProtocolError("MID without active FIRST"));
        };
        let payload = &frame[RTC_CHUNK_CONT_HEADER_BYTES..];
        if payload.is_empty() {
            self.active = None;
            return Err(CollabError::ChunkProtocolError("empty MID chunk"));
        }
        let next_len = state.buf.len().saturating_add(payload.len());
        if next_len > state.total_len || next_len > self.budget_bytes {
            self.active = None;
            return Err(CollabError::ChunkProtocolError(
                "accumulated chunk bytes exceed total_len",
            ));
        }
        state.buf.extend_from_slice(payload);
        Ok(())
    }

    fn push_last(&mut self, frame: &[u8]) -> Result<Vec<u8>, CollabError> {
        let Some(mut state) = self.active.take() else {
            return Err(CollabError::ChunkProtocolError("LAST without active FIRST"));
        };
        let payload = &frame[RTC_CHUNK_CONT_HEADER_BYTES..];
        let final_len = state.buf.len().saturating_add(payload.len());
        if final_len != state.total_len || final_len > self.budget_bytes {
            return Err(CollabError::ChunkProtocolError(
                "final reassembled size does not match total_len",
            ));
        }
        state.buf.extend_from_slice(payload);
        Ok(state.buf)
    }
}

fn check_first_inner_policy(
    first_byte: u8,
    total_len: usize,
    role: PeerRole,
) -> Result<(), CollabError> {
    let is_encrypted = (first_byte & FRAME_ENCRYPTED_FLAG) != 0;
    let raw_tag = first_byte & !FRAME_ENCRYPTED_FLAG;

    if matches!(raw_tag, FRAME_CHUNK | FRAME_ROUTED | FRAME_FORWARDED) {
        return Err(CollabError::ChunkProtocolError(
            "forbidden inner frame tag in FIRST chunk",
        ));
    }
    if raw_tag == FRAME_SIGNAL && !is_encrypted {
        return Err(CollabError::UnencryptedFrameRejected(first_byte));
    }
    if raw_tag == FRAME_CONTROL && is_encrypted {
        return Err(CollabError::InvalidFrameTag(first_byte));
    }
    if raw_tag == FRAME_SYNC_UPDATE && !role.can_edit() {
        return Err(CollabError::ReadOnlyViewer);
    }
    let max_bytes = max_bytes_for_tag(raw_tag)?;
    if total_len > max_bytes {
        return Err(CollabError::FrameTooLarge {
            actual: total_len,
            max: max_bytes,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{
        CHUNK_FLAG_FIRST, CHUNK_FLAG_LAST, CHUNK_FLAG_MID, FRAME_AWARENESS, FRAME_CHUNK,
        FRAME_CONTROL, FRAME_ENCRYPTED_FLAG, FRAME_SIGNAL, FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE,
        MAX_SYNC_FRAME_BYTES, RTC_CHUNK_CONT_HEADER_BYTES, RTC_CHUNK_CONT_PAYLOAD_BYTES,
        RTC_CHUNK_FIRST_HEADER_BYTES, RTC_CHUNK_MAX_FRAME_BYTES, RTC_CHUNK_PAYLOAD_BYTES,
    };
    use crate::error::CollabError;
    use crate::protocol::PeerRole;
    use proptest::prelude::*;

    #[test]
    fn small_frame_passes_through_raw_without_chunk_wrapper() {
        let mut raw = vec![FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG; RTC_CHUNK_MAX_FRAME_BYTES];
        raw[0] = FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG;

        let chunks = chunk_frame(&raw).expect("chunk");
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0], raw);
        assert_ne!(chunks[0][0], FRAME_CHUNK);

        let mut reassembler = Reassembler::new();
        assert_eq!(
            reassembler
                .push(&chunks[0], PeerRole::Editor)
                .expect("push"),
            Some(raw)
        );
        assert!(!reassembler.in_progress());
    }

    #[test]
    fn large_1_5_mib_frame_chunks_and_reassembles_byte_for_byte() {
        let len: usize = 1_572_864; // 1.5 MiB (spec scenario)
        let mut payload: Vec<u8> = (0..len)
            .map(|i| u8::try_from((i * 31 + 7) & 0xff).expect("masked u8"))
            .collect();
        payload[0] = FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG;

        let chunks = chunk_frame(&payload).expect("chunk 1.5 MiB");
        assert!(chunks.len() > 2);
        assert_eq!(chunks[0][0], FRAME_CHUNK);
        assert_eq!(chunks[0][1], CHUNK_FLAG_FIRST);
        assert_eq!(chunks[0].len(), RTC_CHUNK_MAX_FRAME_BYTES);
        for mid in &chunks[1..chunks.len() - 1] {
            assert_eq!(mid[0], FRAME_CHUNK);
            assert_eq!(mid[1], CHUNK_FLAG_MID);
            assert_eq!(mid.len(), RTC_CHUNK_MAX_FRAME_BYTES);
        }
        let last = chunks.last().expect("last");
        assert_eq!(last[0], FRAME_CHUNK);
        assert_eq!(last[1], CHUNK_FLAG_LAST);
        assert!(last.len() <= RTC_CHUNK_MAX_FRAME_BYTES);

        let mut reassembler = Reassembler::new();
        for chunk in &chunks[..chunks.len() - 1] {
            assert_eq!(
                reassembler
                    .push(chunk, PeerRole::Editor)
                    .expect("push chunk"),
                None
            );
            assert!(reassembler.in_progress());
        }
        let assembled = reassembler
            .push(last, PeerRole::Editor)
            .expect("push last")
            .expect("complete frame");
        assert_eq!(assembled, payload);
        assert!(!reassembler.in_progress());
    }

    #[test]
    fn rejects_first_or_last_combinations_and_missing_states() {
        let mut r = Reassembler::new();

        // FIRST|LAST combined is forbidden
        let mut first_last = vec![FRAME_CHUNK, CHUNK_FLAG_FIRST | CHUNK_FLAG_LAST];
        first_last.extend_from_slice(&10u32.to_be_bytes());
        first_last.extend_from_slice(&[FRAME_SYNC_STEP1; 10]);
        assert!(matches!(
            r.push(&first_last, PeerRole::Editor),
            Err(CollabError::ChunkProtocolError(_))
        ));
        assert!(!r.in_progress());

        // MID without FIRST
        assert!(matches!(
            r.push(&[FRAME_CHUNK, CHUNK_FLAG_MID, 1, 2, 3], PeerRole::Editor),
            Err(CollabError::ChunkProtocolError(_))
        ));

        // LAST without FIRST
        assert!(matches!(
            r.push(&[FRAME_CHUNK, CHUNK_FLAG_LAST, 1, 2, 3], PeerRole::Editor),
            Err(CollabError::ChunkProtocolError(_))
        ));

        // FIRST with zero total_len
        let mut zero_len = vec![FRAME_CHUNK, CHUNK_FLAG_FIRST];
        zero_len.extend_from_slice(&0u32.to_be_bytes());
        zero_len.push(FRAME_SYNC_STEP1);
        assert!(matches!(
            r.push(&zero_len, PeerRole::Editor),
            Err(CollabError::ChunkProtocolError(_))
        ));

        // FIRST with total_len > MAX_SYNC_FRAME_BYTES
        let mut too_big = vec![FRAME_CHUNK, CHUNK_FLAG_FIRST];
        let over_max = u32::try_from(MAX_SYNC_FRAME_BYTES).expect("u32") + 1;
        too_big.extend_from_slice(&over_max.to_be_bytes());
        too_big.push(FRAME_SYNC_STEP1);
        assert!(matches!(
            r.push(&too_big, PeerRole::Editor),
            Err(CollabError::ChunkProtocolError(_))
        ));
        assert_eq!(r.buffered_bytes(), 0);
    }

    #[test]
    fn rejects_first_during_active_reassembly_and_length_mismatches() {
        let mut r = Reassembler::new();
        let mut first = vec![FRAME_CHUNK, CHUNK_FLAG_FIRST];
        first.extend_from_slice(&20u32.to_be_bytes());
        first.extend_from_slice(&[FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG; 10]);

        assert_eq!(r.push(&first, PeerRole::Editor).expect("first"), None);
        assert_eq!(r.buffered_bytes(), 10);

        // Second FIRST during active reassembly MUST fail and clear state
        assert!(matches!(
            r.push(&first, PeerRole::Editor),
            Err(CollabError::ChunkProtocolError(_))
        ));
        assert!(!r.in_progress());
        assert_eq!(r.buffered_bytes(), 0);

        // Accumulated > total_len on MID
        assert_eq!(r.push(&first, PeerRole::Editor).expect("first"), None);
        let mut over_mid = vec![FRAME_CHUNK, CHUNK_FLAG_MID];
        over_mid.extend_from_slice(&[1u8; 11]);
        assert!(matches!(
            r.push(&over_mid, PeerRole::Editor),
            Err(CollabError::ChunkProtocolError(_))
        ));
        assert!(!r.in_progress());

        // Accumulated != total_len on LAST (underflow and overflow)
        assert_eq!(r.push(&first, PeerRole::Editor).expect("first"), None);
        let mut short_last = vec![FRAME_CHUNK, CHUNK_FLAG_LAST];
        short_last.extend_from_slice(&[1u8; 5]); // 10 + 5 != 20
        assert!(matches!(
            r.push(&short_last, PeerRole::Editor),
            Err(CollabError::ChunkProtocolError(_))
        ));
        assert!(!r.in_progress());
    }

    #[test]
    fn viewer_0x83_is_rejected_on_first_with_zero_buffering_and_no_preallocation() {
        let mut r = Reassembler::new();
        let max_u32 = u32::try_from(MAX_SYNC_FRAME_BYTES).expect("u32");
        let mut viewer_attack = vec![FRAME_CHUNK, CHUNK_FLAG_FIRST];
        viewer_attack.extend_from_slice(&max_u32.to_be_bytes());
        viewer_attack.push(FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG);
        viewer_attack.extend_from_slice(&[0xaa; 100]);

        assert!(matches!(
            r.push(&viewer_attack, PeerRole::Viewer),
            Err(CollabError::ReadOnlyViewer)
        ));
        assert!(!r.in_progress());
        assert_eq!(r.buffered_bytes(), 0);

        // Awareness/Control tag claiming 100 KiB total_len is also rejected immediately on FIRST
        let mut oversized_awareness = vec![FRAME_CHUNK, CHUNK_FLAG_FIRST];
        oversized_awareness.extend_from_slice(&(100_000u32).to_be_bytes());
        oversized_awareness.push(FRAME_AWARENESS | FRAME_ENCRYPTED_FLAG);
        assert!(matches!(
            r.push(&oversized_awareness, PeerRole::Editor),
            Err(CollabError::FrameTooLarge { .. })
        ));
        assert_eq!(r.buffered_bytes(), 0);

        // Plaintext 0x05 inside FIRST rejected immediately
        let mut plain_sig = vec![FRAME_CHUNK, CHUNK_FLAG_FIRST];
        plain_sig.extend_from_slice(&(100u32).to_be_bytes());
        plain_sig.push(FRAME_SIGNAL);
        assert!(matches!(
            r.push(&plain_sig, PeerRole::Editor),
            Err(CollabError::UnencryptedFrameRejected(FRAME_SIGNAL))
        ));
        assert_eq!(r.buffered_bytes(), 0);

        // Valid Editor FIRST claiming 2 MiB does NOT pre-allocate 2 MiB; only buffers chunk payload
        let mut big_claim = vec![FRAME_CHUNK, CHUNK_FLAG_FIRST];
        big_claim.extend_from_slice(&max_u32.to_be_bytes());
        big_claim.push(FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG);
        big_claim.extend_from_slice(&[0x55; 15]);
        assert_eq!(r.push(&big_claim, PeerRole::Editor).expect("first"), None);
        assert_eq!(r.buffered_bytes(), 16);
        assert!(r.buffer_capacity() < 1024);
    }

    #[test]
    fn exact_boundary_sizes_for_chunk_counts() {
        assert_eq!(
            RTC_CHUNK_FIRST_HEADER_BYTES + RTC_CHUNK_PAYLOAD_BYTES,
            RTC_CHUNK_MAX_FRAME_BYTES
        );
        assert_eq!(
            RTC_CHUNK_CONT_HEADER_BYTES + RTC_CHUNK_CONT_PAYLOAD_BYTES,
            RTC_CHUNK_MAX_FRAME_BYTES
        );

        // MAX + 1 -> 2 chunks (FIRST + LAST)
        let mut over_one =
            vec![FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG; RTC_CHUNK_MAX_FRAME_BYTES + 1];
        over_one[0] = FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG;
        let c2 = chunk_frame(&over_one).expect("2 chunks");
        assert_eq!(c2.len(), 2);

        // FIRST + LAST capacity + 1 -> 3 chunks (FIRST + MID + LAST)
        let threshold_3 = RTC_CHUNK_PAYLOAD_BYTES + RTC_CHUNK_CONT_PAYLOAD_BYTES + 1;
        let mut over_two = vec![FRAME_SYNC_STEP1 | FRAME_ENCRYPTED_FLAG; threshold_3];
        over_two[0] = FRAME_SYNC_STEP1 | FRAME_ENCRYPTED_FLAG;
        let c3 = chunk_frame(&over_two).expect("3 chunks");
        assert_eq!(c3.len(), 3);
        assert_eq!(c3[1][1], CHUNK_FLAG_MID);
        assert_eq!(c3[2][1], CHUNK_FLAG_LAST);

        // Control frame within MAX_CONTROL_FRAME_BYTES goes raw
        let ctrl = vec![FRAME_CONTROL; 256];
        assert_eq!(chunk_frame(&ctrl).expect("ctrl").len(), 1);
    }

    proptest! {
        #[test]
        fn reassembler_never_panics_on_arbitrary_mutated_byte_streams(
            frames in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..512), 0..24),
            is_viewer in any::<bool>(),
        ) {
            let role = if is_viewer { PeerRole::Viewer } else { PeerRole::Editor };
            let mut r = Reassembler::new();
            for frame in frames {
                let _ = r.push(&frame, role);
            }
        }

        #[test]
        fn reassembler_is_exact_inverse_of_chunk_frame(
            tag in prop_oneof![
                Just(FRAME_SYNC_STEP1),
                Just(FRAME_SYNC_STEP1 | FRAME_ENCRYPTED_FLAG),
                Just(FRAME_SYNC_UPDATE),
                Just(FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG),
            ],
            body in prop::collection::vec(any::<u8>(), 1..60_000),
        ) {
            let mut payload = Vec::with_capacity(1 + body.len());
            payload.push(tag);
            payload.extend_from_slice(&body);

            let chunks = chunk_frame(&payload).expect("chunk");
            let mut r = Reassembler::new();
            let mut out = None;
            for (i, chunk) in chunks.iter().enumerate() {
                assert!(chunk.len() <= RTC_CHUNK_MAX_FRAME_BYTES);
                let res = r.push(chunk, PeerRole::Editor).expect("valid chunk");
                if i + 1 < chunks.len() {
                    assert!(res.is_none());
                } else {
                    out = res;
                }
            }
            assert_eq!(out, Some(payload));
            assert!(!r.in_progress());
        }
    }
}
