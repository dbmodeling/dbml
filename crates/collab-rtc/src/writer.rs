//! Bounded WebRTC `DataChannel` writer (`PeerSink`), SCTP `buffered_amount` backpressure,
//! 16 KiB `FRAME_CHUNK` fragmentation, and role-enforced reassembly.

use std::collections::VecDeque;

use collab::chunk::{Reassembler, chunk_frame};
use collab::constants::{
    FRAME_AWARENESS, FRAME_ENCRYPTED_FLAG, FRAME_ROUTED, MAX_AWARENESS_FRAME_BYTES,
    REASON_RTC_CHUNK_PROTOCOL, RTC_BUFFERED_HIGH_WATER, RTC_BUFFERED_LOW_WATER,
};
use collab::hub::{FrameReliability, OutboundFrame, PeerSink, SinkError};
use collab::{CollabError, PeerRole, decode_routed_frame};
use str0m::Rtc;
use str0m::channel::ChannelId;

use crate::constants::{PRESENCE_CHANNEL_LABEL, SYNC_CHANNEL_LABEL};
use crate::error::CollabRtcError;

/// Non-blocking WebRTC [`PeerSink`] backed by a bounded Tokio `mpsc` channel.
///
/// Unreliable frames (`FrameReliability::Unreliable`, i.e., awareness) drop silently when the
/// bounded queue is full instead of tearing down the RTC link; reliable frames return
/// [`SinkError::Full`] so [`collab::hub::CollabHub`] falls back cleanly to WebSocket without
/// emitting close code `4008`.
#[derive(Debug)]
pub struct RtcWriter {
    tx: tokio::sync::mpsc::Sender<OutboundFrame>,
}

impl RtcWriter {
    /// Creates a new bounded [`RtcWriter`] / receiver pair with capacity `capacity`.
    #[must_use]
    pub fn channel(capacity: usize) -> (Self, tokio::sync::mpsc::Receiver<OutboundFrame>) {
        let (tx, rx) = tokio::sync::mpsc::channel(capacity);
        (Self { tx }, rx)
    }
}

impl PeerSink for RtcWriter {
    fn try_send(&mut self, frame: OutboundFrame) -> Result<(), SinkError> {
        let is_unreliable = matches!(
            frame,
            OutboundFrame::Binary {
                reliability: FrameReliability::Unreliable,
                ..
            }
        );
        self.tx
            .try_send(frame)
            .map_err(|err| match err {
                tokio::sync::mpsc::error::TrySendError::Full(_) => SinkError::Full,
                tokio::sync::mpsc::error::TrySendError::Closed(_) => SinkError::Closed,
            })
            .or_else(|err| {
                if err == SinkError::Full && is_unreliable {
                    Ok(())
                } else {
                    Err(err)
                }
            })
    }
}

/// Shared `"sync"` + `"presence"` `DataChannel` state machine for a single `str0m::Rtc` peer.
///
/// Enforces:
/// - `buffered_amount` high/low water backpressure on `"sync"`
/// - 16 KiB `FRAME_CHUNK` (`0x06`) fragmentation for large reliable frames
/// - Incremental `Reassembler` validation with the peer's [`PeerRole`] (blocking Viewer `0x83`
///   immediately on `FIRST`)
/// - Unchunked awareness-only delivery over `"presence"` (`ordered: false, maxRetransmits: 0`)
#[derive(Debug)]
pub struct DataChannelPipe {
    sync_cid: Option<ChannelId>,
    presence_cid: Option<ChannelId>,
    sync_chunks: VecDeque<Vec<u8>>,
    sync_paused: bool,
    reassembler: Reassembler,
    role: PeerRole,
}

impl DataChannelPipe {
    /// Creates a new [`DataChannelPipe`] enforcing `role` on inbound `"sync"` frames.
    #[must_use]
    pub const fn new(role: PeerRole) -> Self {
        Self {
            sync_cid: None,
            presence_cid: None,
            sync_chunks: VecDeque::new(),
            sync_paused: false,
            reassembler: Reassembler::new(),
            role,
        }
    }

    /// Updates the [`PeerRole`] enforced by the inbound [`Reassembler`].
    pub const fn set_role(&mut self, role: PeerRole) {
        self.role = role;
    }

    /// Returns the `"sync"` `ChannelId` once opened.
    #[must_use]
    pub const fn sync_channel_id(&self) -> Option<ChannelId> {
        self.sync_cid
    }

    /// Returns the `"presence"` `ChannelId` once opened.
    #[must_use]
    pub const fn presence_channel_id(&self) -> Option<ChannelId> {
        self.presence_cid
    }

    /// Returns `true` when both `"sync"` and `"presence"` channels are open.
    #[must_use]
    pub const fn both_open(&self) -> bool {
        self.sync_cid.is_some() && self.presence_cid.is_some()
    }

    /// Returns `true` if outbound `"sync"` drain is currently paused due to `buffered_amount >= RTC_BUFFERED_HIGH_WATER`.
    #[must_use]
    pub const fn is_sync_paused(&self) -> bool {
        self.sync_paused
    }

    /// Returns `true` when the pipe is open, unpaused, and has no partially flushed chunk queue,
    /// meaning the actor can pop the next [`OutboundFrame`] from the peer's bounded `mpsc`.
    #[must_use]
    pub fn ready_for_next_frame(&self) -> bool {
        self.both_open() && !self.sync_paused && self.sync_chunks.is_empty()
    }

    /// Returns `true` if `sync_chunks` still holds fragments waiting to be flushed once unpaused.
    #[must_use]
    pub fn has_pending_chunks(&self) -> bool {
        !self.sync_chunks.is_empty()
    }

    /// Records an opened channel (`"sync"` or `"presence"`), configures `buffered_amount_low_threshold`
    /// on `"sync"`, and returns `true` when both channels are now open.
    pub fn on_channel_open(&mut self, rtc: &mut Rtc, id: ChannelId, label: &str) -> bool {
        match label {
            SYNC_CHANNEL_LABEL => {
                self.sync_cid = Some(id);
                if let Some(mut ch) = rtc.channel(id) {
                    ch.set_buffered_amount_low_threshold(RTC_BUFFERED_LOW_WATER);
                }
            }
            PRESENCE_CHANNEL_LABEL => {
                self.presence_cid = Some(id);
            }
            _ => {}
        }
        self.both_open()
    }

    /// Clears `sync_cid` / `presence_cid` if `id` matches, returning `true` when a tracked channel closed.
    pub fn on_channel_close(&mut self, id: ChannelId) -> bool {
        if self.sync_cid == Some(id) {
            self.sync_cid = None;
            self.sync_chunks.clear();
            self.reassembler.reset();
            return true;
        }
        if self.presence_cid == Some(id) {
            self.presence_cid = None;
            return true;
        }
        false
    }

    /// Handles `Event::ChannelBufferedAmountLow(id)` by resuming `"sync"` flushing when `id == sync_cid`.
    pub fn on_buffered_amount_low(&mut self, id: ChannelId) {
        if self.sync_cid == Some(id) {
            self.sync_paused = false;
        }
    }

    /// Refreshes `sync_paused` directly from `Channel::buffered_amount` after `handle_input` / `poll_output`.
    pub fn refresh_backpressure(&mut self, rtc: &mut Rtc) {
        let Some(cid) = self.sync_cid else {
            return;
        };
        let Some(mut ch) = rtc.channel(cid) else {
            return;
        };
        let buffered = ch.buffered_amount();
        if buffered >= RTC_BUFFERED_HIGH_WATER {
            self.sync_paused = true;
        } else if buffered <= RTC_BUFFERED_LOW_WATER {
            self.sync_paused = false;
        }
    }

    /// Routes an outbound wire frame over `"sync"` (fragmented if `> 16 KiB`) or `"presence"`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Collab`] if chunking fails, [`CollabRtcError::ChannelClosed`] if the
    /// `"sync"` channel is closed, or [`CollabRtcError::Rtc`] on fatal SCTP errors.
    pub fn send_frame(
        &mut self,
        rtc: &mut Rtc,
        bytes: &[u8],
        reliability: FrameReliability,
    ) -> Result<(), CollabRtcError> {
        match reliability {
            FrameReliability::Unreliable => {
                if !is_valid_presence_frame(bytes) {
                    return Ok(());
                }
                if let Some(cid) = self.presence_cid
                    && let Some(mut ch) = rtc.channel(cid)
                {
                    let _ = ch.write(true, bytes);
                }
                Ok(())
            }
            FrameReliability::Reliable => {
                let chunks = chunk_frame(bytes)?;
                self.sync_chunks.extend(chunks);
                self.flush_pending_chunks(rtc)
            }
        }
    }

    /// Flushes queued `"sync"` chunks into `rtc` while `buffered_amount < RTC_BUFFERED_HIGH_WATER`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::ChannelClosed`] if `"sync"` is unavailable or [`CollabRtcError::Rtc`]
    /// if `Channel::write` fails.
    pub fn flush_pending_chunks(&mut self, rtc: &mut Rtc) -> Result<(), CollabRtcError> {
        if self.sync_paused {
            return Ok(());
        }
        let Some(cid) = self.sync_cid else {
            return Err(CollabRtcError::ChannelClosed);
        };

        while let Some(chunk) = self.sync_chunks.pop_front() {
            let Some(mut ch) = rtc.channel(cid) else {
                self.sync_chunks.push_front(chunk);
                return Err(CollabRtcError::ChannelClosed);
            };
            if ch.buffered_amount() >= RTC_BUFFERED_HIGH_WATER {
                self.sync_chunks.push_front(chunk);
                self.sync_paused = true;
                break;
            }
            if !ch.write(true, &chunk)? {
                self.sync_chunks.push_front(chunk);
                self.sync_paused = true;
                break;
            }
            if ch.buffered_amount() >= RTC_BUFFERED_HIGH_WATER {
                self.sync_paused = true;
                break;
            }
        }

        Ok(())
    }

    /// Processes a single incoming `Event::ChannelData` message from `"sync"` or `"presence"`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::ChunkProtocol`] if `Reassembler` rejects a malformed or disallowed
    /// `FRAME_CHUNK` stream on `"sync"`, signaling the caller to close the RTC link with `chunk_protocol`.
    pub fn handle_channel_data(
        &mut self,
        id: ChannelId,
        data: &[u8],
    ) -> Result<Option<Vec<u8>>, CollabRtcError> {
        if self.sync_cid == Some(id) {
            return self
                .reassembler
                .push(data, self.role)
                .map_err(|err| CollabRtcError::ChunkProtocol(chunk_error_reason(&err)));
        }

        if self.presence_cid == Some(id) {
            if !is_valid_presence_frame(data) {
                return Ok(None);
            }
            return Ok(Some(data.to_vec()));
        }

        Ok(None)
    }

    /// Resets channel state and any partial reassembly buffers.
    pub fn reset(&mut self) {
        self.sync_cid = None;
        self.presence_cid = None;
        self.sync_chunks.clear();
        self.sync_paused = false;
        self.reassembler.reset();
    }
}

fn is_valid_presence_frame(data: &[u8]) -> bool {
    let Some(&header) = data.first() else {
        return false;
    };
    if header == FRAME_ROUTED {
        let Ok((_, inner)) = decode_routed_frame(data) else {
            return false;
        };
        let Some(&inner_header) = inner.first() else {
            return false;
        };
        return (inner_header & !FRAME_ENCRYPTED_FLAG) == FRAME_AWARENESS
            && inner.len() <= MAX_AWARENESS_FRAME_BYTES;
    }
    (header & !FRAME_ENCRYPTED_FLAG) == FRAME_AWARENESS && data.len() <= MAX_AWARENESS_FRAME_BYTES
}

const fn chunk_error_reason(err: &CollabError) -> &'static str {
    match err {
        CollabError::ChunkProtocolError(msg) => msg,
        CollabError::ReadOnlyViewer => "viewer update rejected in FIRST chunk",
        CollabError::UnencryptedFrameRejected(_) => "unencrypted signaling frame in chunk",
        CollabError::InvalidFrameTag(_) => "invalid inner frame tag in chunk",
        CollabError::FrameTooLarge { .. } => "chunk or declared total_len too large",
        CollabError::InvalidFrameLength(_) => "empty chunk frame",
        _ => REASON_RTC_CHUNK_PROTOCOL,
    }
}
