//! Encrypted WebRTC signaling (`FRAME_SIGNAL = 0x85`) and ephemeral ECDSA P-256 Host identity.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::{Signer as _, Verifier as _};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::constants::{
    FRAME_ENCRYPTED_FLAG, FRAME_SIGNAL, FRAME_SIGNAL_ENCRYPTED, MAX_SIGNAL_FRAME_BYTES,
    P2P_SIG_DOMAIN_DIRECT_V1, P2P_SIG_DOMAIN_V1, P256_COMPRESSED_KEY_LEN, P256_SCALAR_LEN,
    P256_SIGNATURE_LEN, P256_UNCOMPRESSED_KEY_LEN, UPGRADE_ID_BYTES_LEN,
};
use crate::crypto::{NonceGenerator, RoomKey, fill_random};
use crate::error::CollabError;

const KEYGEN_MAX_ATTEMPTS: usize = 64;
const SHA256_DIGEST_LEN: usize = 32;

/// Reason reported in [`SignalMessage::Abort`] when a WebRTC upgrade is rejected or halted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbortReason {
    /// Target peer already has an upgrade in progress.
    Busy,
    /// P2P transport is disabled on the receiving peer or Host.
    Disabled,
    /// `MAX_RTC_PEERS` or `MAX_PENDING_UPGRADES` capacity limit reached.
    Limit,
    /// Internal timeout, SDP/ICE error, or transport failure.
    Error,
    /// Host ECDSA P-256 signature verification failed against `#h=`.
    BadSignature,
}

/// Encrypted WebRTC signaling payload carried exclusively inside `FRAME_SIGNAL` (`0x85`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SignalMessage {
    /// Guest -> Host SDP offer initiating an upgrade or ICE restart.
    Offer {
        /// Unique per-attempt identifier bound to the originating peer (anti-replay).
        upgrade_id: String,
        /// Full SDP offer string.
        sdp: String,
    },
    /// Host -> Guest SDP answer authenticated by an ECDSA P-256 signature.
    Answer {
        /// Matching upgrade identifier from [`SignalMessage::Offer`].
        upgrade_id: String,
        /// Full SDP answer string.
        sdp: String,
        /// Unpadded base64url 64-byte IEEE P1363 (`r || s`) ECDSA P-256 signature.
        sig: String,
    },
    /// Trickle ICE candidate exchanged between Guest and Host.
    Ice {
        /// Matching upgrade identifier.
        upgrade_id: String,
        /// ICE candidate attribute string.
        candidate: String,
        /// Optional media stream identification tag.
        #[serde(default)]
        sdp_mid: Option<String>,
        /// Optional zero-based m-line index.
        #[serde(default)]
        sdp_mline_index: Option<u16>,
    },
    /// Signals end of local trickle ICE candidate gathering.
    IceEnd {
        /// Matching upgrade identifier.
        upgrade_id: String,
    },
    /// Aborts an in-flight or rejected upgrade attempt.
    Abort {
        /// Matching upgrade identifier.
        upgrade_id: String,
        /// Machine-readable abort cause.
        reason: AbortReason,
    },
}

impl SignalMessage {
    /// Returns the `upgrade_id` carried by this signaling message.
    #[must_use]
    pub fn upgrade_id(&self) -> &str {
        match self {
            Self::Offer { upgrade_id, .. }
            | Self::Answer { upgrade_id, .. }
            | Self::Ice { upgrade_id, .. }
            | Self::IceEnd { upgrade_id }
            | Self::Abort { upgrade_id, .. } => upgrade_id,
        }
    }

    /// Validates required signaling fields (non-empty `upgrade_id` and SDP on offers/answers).
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidSignal`] if required fields are empty.
    pub fn validate(&self) -> Result<(), CollabError> {
        if self.upgrade_id().trim().is_empty() {
            return Err(CollabError::InvalidSignal("missing upgrade_id"));
        }
        match self {
            Self::Offer { sdp, .. } | Self::Answer { sdp, .. } if sdp.is_empty() => {
                Err(CollabError::InvalidSignal("missing SDP"))
            }
            _ => Ok(()),
        }
    }
}

/// Generates a 128-bit cryptographic random `upgrade_id` encoded as unpadded base64url.
///
/// # Errors
///
/// Returns [`CollabError::EntropyUnavailable`] if the OS RNG fails.
pub fn generate_upgrade_id() -> Result<String, CollabError> {
    let mut bytes = [0u8; UPGRADE_ID_BYTES_LEN];
    fill_random(&mut bytes)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Encrypts and frames a [`SignalMessage`] into `FRAME_SIGNAL | FRAME_ENCRYPTED_FLAG` (`0x85`).
///
/// # Errors
///
/// Returns [`CollabError::InvalidSignal`], [`CollabError::Serialization`],
/// [`CollabError::EncryptFailed`], or [`CollabError::FrameTooLarge`].
pub fn encode_signal_frame(
    msg: &SignalMessage,
    room_id: &str,
    key: &RoomKey,
    nonces: &NonceGenerator,
) -> Result<Vec<u8>, CollabError> {
    msg.validate()?;
    let payload = serde_json::to_vec(msg)?;
    let frame = key.encrypt_frame(FRAME_SIGNAL, room_id, &payload, nonces.next_nonce()?)?;
    if frame.len() > MAX_SIGNAL_FRAME_BYTES {
        return Err(CollabError::FrameTooLarge {
            actual: frame.len(),
            max: MAX_SIGNAL_FRAME_BYTES,
        });
    }
    Ok(frame)
}

/// Decodes and authenticates an encrypted `FRAME_SIGNAL` (`0x85`) wire frame.
///
/// Plaintext `0x05` frames are unconditionally rejected per protocol §6.1.
///
/// # Errors
///
/// Returns [`CollabError`] on empty, oversized, plaintext (`0x05`), wrong-tag, tampered,
/// or malformed signaling frames.
pub fn decode_signal_frame(
    frame: &[u8],
    room_id: &str,
    key: &RoomKey,
) -> Result<SignalMessage, CollabError> {
    let Some(&header) = frame.first() else {
        return Err(CollabError::InvalidFrameLength(0));
    };
    if header == FRAME_SIGNAL {
        return Err(CollabError::UnencryptedFrameRejected(header));
    }
    if header != FRAME_SIGNAL_ENCRYPTED {
        return Err(CollabError::InvalidFrameTag(header));
    }
    if frame.len() > MAX_SIGNAL_FRAME_BYTES {
        return Err(CollabError::FrameTooLarge {
            actual: frame.len(),
            max: MAX_SIGNAL_FRAME_BYTES,
        });
    }
    let (raw_tag, plaintext) = key.decrypt_frame(frame, room_id)?;
    if raw_tag != FRAME_SIGNAL {
        return Err(CollabError::InvalidFrameTag(raw_tag | FRAME_ENCRYPTED_FLAG));
    }
    let msg: SignalMessage = serde_json::from_slice(&plaintext)?;
    msg.validate()?;
    Ok(msg)
}

/// Ephemeral per-room Host ECDSA P-256 signing keypair (D12).
#[derive(Clone)]
pub struct HostIdentity {
    signing_key: SigningKey,
}

impl std::fmt::Debug for HostIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostIdentity([REDACTED])")
    }
}

impl HostIdentity {
    /// Generates a fresh ephemeral ECDSA P-256 identity from OS cryptographic entropy.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::EntropyUnavailable`] if the OS RNG fails or refuses to yield a
    /// valid scalar within [`KEYGEN_MAX_ATTEMPTS`] draws.
    pub fn generate() -> Result<Self, CollabError> {
        let mut scalar = [0u8; P256_SCALAR_LEN];
        for _ in 0..KEYGEN_MAX_ATTEMPTS {
            fill_random(&mut scalar)?;
            if let Ok(signing_key) = SigningKey::from_slice(&scalar) {
                return Ok(Self { signing_key });
            }
        }
        Err(CollabError::EntropyUnavailable(
            "failed to sample valid P-256 scalar".into(),
        ))
    }

    /// Reconstructs a [`HostIdentity`] from a raw 32-byte P-256 secret scalar.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidHostKey`] if `bytes` is zero or outside the curve order.
    pub fn from_bytes(bytes: &[u8; P256_SCALAR_LEN]) -> Result<Self, CollabError> {
        let signing_key = SigningKey::from_slice(bytes)
            .map_err(|e| CollabError::InvalidHostKey(e.to_string()))?;
        Ok(Self { signing_key })
    }

    /// Exports the 32-byte raw P-256 secret scalar.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; P256_SCALAR_LEN] {
        self.signing_key.to_bytes().into()
    }

    /// Returns the corresponding [`HostPublicKey`].
    #[must_use]
    pub fn public_key(&self) -> HostPublicKey {
        HostPublicKey {
            verifying_key: *self.signing_key.verifying_key(),
        }
    }

    /// Signs a relay-signaled WebRTC answer binding `(room_id, upgrade_id, guest_peer_id, answer_sdp)`.
    #[must_use]
    pub fn sign_answer(
        &self,
        room_id: &str,
        upgrade_id: &str,
        guest_peer_id: &str,
        answer_sdp: &str,
    ) -> String {
        let transcript = answer_transcript(room_id, upgrade_id, guest_peer_id, answer_sdp);
        let sig: Signature = self.signing_key.sign(&transcript);
        URL_SAFE_NO_PAD.encode(sig.to_bytes())
    }

    /// Signs a server-less direct room offer binding `(room_id, upgrade_id, compact_sdp)`.
    #[must_use]
    pub fn sign_direct_offer(&self, room_id: &str, upgrade_id: &str, compact_sdp: &[u8]) -> String {
        let transcript = direct_offer_transcript(room_id, upgrade_id, compact_sdp);
        let sig: Signature = self.signing_key.sign(&transcript);
        URL_SAFE_NO_PAD.encode(sig.to_bytes())
    }
}

/// Public ECDSA P-256 verifying key pinned in `#h=` invite link fragments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostPublicKey {
    verifying_key: VerifyingKey,
}

impl HostPublicKey {
    /// Parses a strictly 33-byte compressed SEC1 P-256 public key (`0x02` or `0x03 || x`).
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidHostKey`] if length is not 33 bytes or the point is invalid.
    pub fn from_compressed_bytes(bytes: &[u8]) -> Result<Self, CollabError> {
        if bytes.len() != P256_COMPRESSED_KEY_LEN {
            return Err(CollabError::InvalidHostKey(format!(
                "expected {P256_COMPRESSED_KEY_LEN} compressed SEC1 bytes, got {}",
                bytes.len()
            )));
        }
        Self::from_sec1_bytes(bytes)
    }

    /// Parses a SEC1-encoded P-256 public key (either 33-byte compressed or 65-byte uncompressed).
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidHostKey`] if SEC1 decoding fails.
    pub fn from_sec1_bytes(bytes: &[u8]) -> Result<Self, CollabError> {
        let verifying_key = VerifyingKey::from_sec1_bytes(bytes)
            .map_err(|e| CollabError::InvalidHostKey(e.to_string()))?;
        Ok(Self { verifying_key })
    }

    /// Encodes the public key as a 33-byte compressed SEC1 point (`0x02`/`0x03 || x`).
    #[must_use]
    pub fn to_compressed_bytes(&self) -> [u8; P256_COMPRESSED_KEY_LEN] {
        let point = self.verifying_key.to_sec1_point(true);
        let mut out = [0u8; P256_COMPRESSED_KEY_LEN];
        out.copy_from_slice(point.as_bytes());
        out
    }

    /// Encodes the public key as a 65-byte uncompressed SEC1 point (`0x04 || x || y`).
    #[must_use]
    pub fn to_uncompressed_bytes(&self) -> [u8; P256_UNCOMPRESSED_KEY_LEN] {
        let point = self.verifying_key.to_sec1_point(false);
        let mut out = [0u8; P256_UNCOMPRESSED_KEY_LEN];
        out.copy_from_slice(point.as_bytes());
        out
    }

    /// Encodes the compressed 33-byte public key as unpadded base64url (44 chars) for `#h=`.
    #[must_use]
    pub fn to_base64url(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.to_compressed_bytes())
    }

    /// Decodes a compressed `#h=` base64url public key.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidHostKey`] if Base64url or compressed SEC1 decoding fails.
    pub fn from_base64url(encoded: &str) -> Result<Self, CollabError> {
        let decoded = URL_SAFE_NO_PAD
            .decode(encoded.trim())
            .map_err(|e| CollabError::InvalidHostKey(e.to_string()))?;
        Self::from_compressed_bytes(&decoded)
    }

    /// Verifies a relay-signaled answer signature against `"dbml-p2p-v1" || room_id || upgrade_id || guest_peer_id || SHA-256(answer_sdp)`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidSignature`] if signature decoding or verification fails.
    pub fn verify_answer(
        &self,
        room_id: &str,
        upgrade_id: &str,
        guest_peer_id: &str,
        answer_sdp: &str,
        sig_b64: &str,
    ) -> Result<(), CollabError> {
        let transcript = answer_transcript(room_id, upgrade_id, guest_peer_id, answer_sdp);
        self.verify_raw_signature(&transcript, sig_b64)
    }

    /// Verifies a direct-room offer signature against `"dbml-p2p-direct-v1" || room_id || upgrade_id || SHA-256(compact_sdp)`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidSignature`] if signature decoding or verification fails.
    pub fn verify_direct_offer(
        &self,
        room_id: &str,
        upgrade_id: &str,
        compact_sdp: &[u8],
        sig_b64: &str,
    ) -> Result<(), CollabError> {
        let transcript = direct_offer_transcript(room_id, upgrade_id, compact_sdp);
        self.verify_raw_signature(&transcript, sig_b64)
    }

    fn verify_raw_signature(&self, msg: &[u8], sig_b64: &str) -> Result<(), CollabError> {
        let raw = URL_SAFE_NO_PAD
            .decode(sig_b64.trim())
            .map_err(|_| CollabError::InvalidSignature)?;
        if raw.len() != P256_SIGNATURE_LEN {
            return Err(CollabError::InvalidSignature);
        }
        let sig = Signature::from_slice(&raw).map_err(|_| CollabError::InvalidSignature)?;
        self.verifying_key
            .verify(msg, &sig)
            .map_err(|_| CollabError::InvalidSignature)
    }
}

/// Signs a relay-signaled answer using `identity`.
#[must_use]
pub fn sign_answer(
    identity: &HostIdentity,
    room_id: &str,
    upgrade_id: &str,
    guest_peer_id: &str,
    answer_sdp: &str,
) -> String {
    identity.sign_answer(room_id, upgrade_id, guest_peer_id, answer_sdp)
}

/// Verifies a relay-signaled answer signature against `public_key`.
///
/// # Errors
///
/// Returns [`CollabError::InvalidSignature`] if the signature is malformed or does not match.
pub fn verify_answer(
    public_key: &HostPublicKey,
    room_id: &str,
    upgrade_id: &str,
    guest_peer_id: &str,
    answer_sdp: &str,
    sig_b64: &str,
) -> Result<(), CollabError> {
    public_key.verify_answer(room_id, upgrade_id, guest_peer_id, answer_sdp, sig_b64)
}

/// Signs a direct-room compact SDP offer using `identity`.
#[must_use]
pub fn sign_direct_offer(
    identity: &HostIdentity,
    room_id: &str,
    upgrade_id: &str,
    compact_sdp: &[u8],
) -> String {
    identity.sign_direct_offer(room_id, upgrade_id, compact_sdp)
}

/// Verifies a direct-room compact SDP offer signature against `public_key`.
///
/// # Errors
///
/// Returns [`CollabError::InvalidSignature`] if the signature is malformed or does not match.
pub fn verify_direct_offer(
    public_key: &HostPublicKey,
    room_id: &str,
    upgrade_id: &str,
    compact_sdp: &[u8],
    sig_b64: &str,
) -> Result<(), CollabError> {
    public_key.verify_direct_offer(room_id, upgrade_id, compact_sdp, sig_b64)
}

fn answer_transcript(
    room_id: &str,
    upgrade_id: &str,
    guest_peer_id: &str,
    answer_sdp: &str,
) -> Vec<u8> {
    let sdp_hash = Sha256::digest(answer_sdp.as_bytes());
    let mut out = Vec::with_capacity(
        P2P_SIG_DOMAIN_V1.len()
            + room_id.len()
            + upgrade_id.len()
            + guest_peer_id.len()
            + SHA256_DIGEST_LEN,
    );
    out.extend_from_slice(P2P_SIG_DOMAIN_V1.as_bytes());
    out.extend_from_slice(room_id.as_bytes());
    out.extend_from_slice(upgrade_id.as_bytes());
    out.extend_from_slice(guest_peer_id.as_bytes());
    out.extend_from_slice(&sdp_hash);
    out
}

fn direct_offer_transcript(room_id: &str, upgrade_id: &str, compact_sdp: &[u8]) -> Vec<u8> {
    let sdp_hash = Sha256::digest(compact_sdp);
    let mut out = Vec::with_capacity(
        P2P_SIG_DOMAIN_DIRECT_V1.len() + room_id.len() + upgrade_id.len() + SHA256_DIGEST_LEN,
    );
    out.extend_from_slice(P2P_SIG_DOMAIN_DIRECT_V1.as_bytes());
    out.extend_from_slice(room_id.as_bytes());
    out.extend_from_slice(upgrade_id.as_bytes());
    out.extend_from_slice(&sdp_hash);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{
        FRAME_ENCRYPTED_FLAG, FRAME_SIGNAL, MAX_SIGNAL_FRAME_BYTES, P256_COMPRESSED_KEY_LEN,
        P256_SIGNATURE_LEN, P256_UNCOMPRESSED_KEY_LEN,
    };
    use crate::crypto::{NonceGenerator, RoomKey};
    use crate::error::CollabError;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use proptest::prelude::*;

    #[test]
    fn signal_message_matches_wire_json_schema() {
        let offer = SignalMessage::Offer {
            upgrade_id: "upg-1".into(),
            sdp: "v=0...".into(),
        };
        let offer_val: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&offer).expect("json")).expect("parse");
        assert_eq!(
            offer_val,
            serde_json::json!({
                "kind": "offer",
                "upgrade_id": "upg-1",
                "sdp": "v=0..."
            })
        );

        let answer = SignalMessage::Answer {
            upgrade_id: "upg-1".into(),
            sdp: "v=0...".into(),
            sig: "c2ln".into(),
        };
        let answer_val: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&answer).expect("json")).expect("parse");
        assert_eq!(
            answer_val,
            serde_json::json!({
                "kind": "answer",
                "upgrade_id": "upg-1",
                "sdp": "v=0...",
                "sig": "c2ln"
            })
        );

        let ice = SignalMessage::Ice {
            upgrade_id: "upg-1".into(),
            candidate: "candidate:1 1 UDP 2122252543 192.168.1.2 50000 typ host".into(),
            sdp_mid: None,
            sdp_mline_index: Some(0),
        };
        let ice_val: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&ice).expect("json")).expect("parse");
        assert_eq!(
            ice_val,
            serde_json::json!({
                "kind": "ice",
                "upgrade_id": "upg-1",
                "candidate": "candidate:1 1 UDP 2122252543 192.168.1.2 50000 typ host",
                "sdp_mid": null,
                "sdp_mline_index": 0
            })
        );

        let ice_end = SignalMessage::IceEnd {
            upgrade_id: "upg-1".into(),
        };
        assert_eq!(
            serde_json::to_value(&ice_end).expect("val"),
            serde_json::json!({ "kind": "ice_end", "upgrade_id": "upg-1" })
        );

        for (reason, expected) in [
            (AbortReason::Busy, "busy"),
            (AbortReason::Disabled, "disabled"),
            (AbortReason::Limit, "limit"),
            (AbortReason::Error, "error"),
            (AbortReason::BadSignature, "bad_signature"),
        ] {
            let abort = SignalMessage::Abort {
                upgrade_id: "upg-1".into(),
                reason,
            };
            assert_eq!(
                serde_json::to_value(&abort).expect("val"),
                serde_json::json!({
                    "kind": "abort",
                    "upgrade_id": "upg-1",
                    "reason": expected
                })
            );
        }
    }

    #[test]
    fn signal_frame_always_encrypted_and_rejects_plaintext_0x05_and_oversized() {
        let key = RoomKey::from_bytes([0x11; 32]);
        let nonces = NonceGenerator::from_parts([0x22; 8], 1);
        let msg = SignalMessage::Offer {
            upgrade_id: generate_upgrade_id().expect("id"),
            sdp: "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\n".into(),
        };

        let wire = encode_signal_frame(&msg, "room-1", &key, &nonces).expect("encode");
        assert_eq!(wire[0], FRAME_SIGNAL | FRAME_ENCRYPTED_FLAG);
        assert_eq!(
            decode_signal_frame(&wire, "room-1", &key).expect("decode"),
            msg
        );

        // Plaintext 0x05 MUST be rejected
        let mut plain = vec![FRAME_SIGNAL];
        plain.extend_from_slice(&serde_json::to_vec(&msg).expect("json"));
        assert!(matches!(
            decode_signal_frame(&plain, "room-1", &key),
            Err(CollabError::UnencryptedFrameRejected(FRAME_SIGNAL))
        ));

        // Wrong room AAD rejected
        assert!(matches!(
            decode_signal_frame(&wire, "wrong-room", &key),
            Err(CollabError::DecryptFailed)
        ));

        // Oversized signal frame rejected on encode and decode
        let huge = SignalMessage::Offer {
            upgrade_id: "upg-big".into(),
            sdp: "x".repeat(MAX_SIGNAL_FRAME_BYTES),
        };
        assert!(matches!(
            encode_signal_frame(&huge, "room-1", &key, &nonces),
            Err(CollabError::FrameTooLarge { .. })
        ));
    }

    #[test]
    fn host_identity_compressed_uncompressed_and_answer_signature_roundtrip() {
        let secret = [0x42u8; 32];
        let host = HostIdentity::from_bytes(&secret).expect("host id");
        let pk = host.public_key();

        let compressed = pk.to_compressed_bytes();
        assert_eq!(compressed.len(), P256_COMPRESSED_KEY_LEN);
        assert!(compressed[0] == 0x02 || compressed[0] == 0x03);

        let uncompressed = pk.to_uncompressed_bytes();
        assert_eq!(uncompressed.len(), P256_UNCOMPRESSED_KEY_LEN);
        assert_eq!(uncompressed[0], 0x04);

        let b64 = pk.to_base64url();
        assert_eq!(b64.len(), 44);
        assert_eq!(HostPublicKey::from_base64url(&b64).expect("from b64"), pk);
        assert_eq!(
            HostPublicKey::from_sec1_bytes(&uncompressed).expect("from uncompressed"),
            pk
        );
        assert!(HostPublicKey::from_compressed_bytes(&uncompressed).is_err());

        let sig = sign_answer(&host, "room-9", "upg-7", "peer-2", "v=0\r\nanswer\r\n");
        let raw_sig = URL_SAFE_NO_PAD.decode(&sig).expect("b64 sig");
        assert_eq!(raw_sig.len(), P256_SIGNATURE_LEN);

        // Verify with compressed key and key loaded from uncompressed bytes
        verify_answer(&pk, "room-9", "upg-7", "peer-2", "v=0\r\nanswer\r\n", &sig)
            .expect("valid sig");
        let pk_uncomp = HostPublicKey::from_sec1_bytes(&uncompressed).expect("pk");
        verify_answer(
            &pk_uncomp,
            "room-9",
            "upg-7",
            "peer-2",
            "v=0\r\nanswer\r\n",
            &sig,
        )
        .expect("valid sig from uncompressed");

        // Binding checks: tampering any field MUST fail verification
        assert!(
            verify_answer(
                &pk,
                "other-room",
                "upg-7",
                "peer-2",
                "v=0\r\nanswer\r\n",
                &sig
            )
            .is_err()
        );
        assert!(
            verify_answer(
                &pk,
                "room-9",
                "other-upg",
                "peer-2",
                "v=0\r\nanswer\r\n",
                &sig
            )
            .is_err()
        );
        assert!(
            verify_answer(&pk, "room-9", "upg-7", "peer-3", "v=0\r\nanswer\r\n", &sig).is_err()
        );
        assert!(
            verify_answer(
                &pk,
                "room-9",
                "upg-7",
                "peer-2",
                "v=0\r\ntampered\r\n",
                &sig
            )
            .is_err()
        );

        // Direct offer signature domain separation
        let direct_sig = sign_direct_offer(&host, "room-9", "upg-8", b"compact-sdp-bytes");
        verify_direct_offer(&pk, "room-9", "upg-8", b"compact-sdp-bytes", &direct_sig)
            .expect("valid direct sig");
        assert!(verify_direct_offer(&pk, "room-9", "upg-8", b"other-bytes", &direct_sig).is_err());
        // Cross-domain replay must fail
        assert!(
            verify_answer(&pk, "room-9", "upg-8", "", "compact-sdp-bytes", &direct_sig).is_err()
        );
    }

    #[test]
    fn host_identity_generate_produces_valid_keypair() {
        let host = HostIdentity::generate().expect("generate");
        let sig = host.sign_answer("r", "u", "p", "sdp");
        host.public_key()
            .verify_answer("r", "u", "p", "sdp", &sig)
            .expect("verify generated");
        let bytes = host.to_bytes();
        let restored = HostIdentity::from_bytes(&bytes).expect("restore");
        assert_eq!(restored.public_key(), host.public_key());
        assert!(format!("{host:?}").contains("REDACTED"));
    }

    proptest! {
        #[test]
        fn decode_signal_frame_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
            let key = RoomKey::from_bytes([0x11; 32]);
            let _ = decode_signal_frame(&bytes, "room-1", &key);
        }

        #[test]
        fn host_public_key_decode_never_panics_on_arbitrary_input(s in ".*") {
            let _ = HostPublicKey::from_base64url(&s);
        }
    }
}
