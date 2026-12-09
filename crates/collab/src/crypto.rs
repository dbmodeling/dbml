//! Zero-knowledge `AES-256-GCM` E2EE framing, hybrid nonces, and token/hash helpers.

use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

use crate::constants::{
    FRAME_ENCRYPTED_FLAG, MIN_ENCRYPTED_FRAME_LEN, NONCE_COUNTER_LEN, NONCE_LEN, NONCE_SALT_LEN,
    ROOM_ID_BYTES_LEN, ROOM_KEY_LEN, TOKEN_BYTES_LEN,
};
use crate::error::CollabError;

/// 256-bit room encryption key carried exclusively in URL `#k=<base64url>` fragments.
#[derive(Clone, PartialEq, Eq)]
pub struct RoomKey([u8; ROOM_KEY_LEN]);

impl std::fmt::Debug for RoomKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RoomKey([REDACTED])")
    }
}

impl RoomKey {
    /// Generates a fresh 256-bit room key from OS cryptographic entropy.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::EntropyUnavailable`] if the OS RNG fails.
    pub fn generate() -> Result<Self, CollabError> {
        let mut bytes = [0u8; ROOM_KEY_LEN];
        fill_random(&mut bytes)?;
        Ok(Self(bytes))
    }

    /// Constructs a `RoomKey` directly from raw 32-byte material.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; ROOM_KEY_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the raw 32-byte key material.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; ROOM_KEY_LEN] {
        &self.0
    }

    /// Encodes the key as unpadded URL-safe Base64 (43 characters).
    #[must_use]
    pub fn to_base64url(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    /// Parses an unpadded URL-safe Base64 string into a 32-byte [`RoomKey`].
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidKey`] if decoding fails or the decoded length is not 32 bytes.
    pub fn from_base64url(encoded: &str) -> Result<Self, CollabError> {
        let decoded = URL_SAFE_NO_PAD
            .decode(encoded.trim())
            .map_err(|e| CollabError::InvalidKey(e.to_string()))?;
        let bytes: [u8; ROOM_KEY_LEN] = decoded.try_into().map_err(|v: Vec<u8>| {
            CollabError::InvalidKey(format!("expected {ROOM_KEY_LEN} bytes, got {}", v.len()))
        })?;
        Ok(Self(bytes))
    }

    /// Encrypts `plaintext` with `AES-256-GCM` using `nonce` and AAD `[raw_tag] || room_id`.
    ///
    /// Returns the complete encrypted wire frame:
    /// `[raw_tag | 0x80][nonce (12B)][ciphertext || gcm_tag (N + 16B)]`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::EncryptFailed`] if cipher sealing fails.
    pub fn encrypt_frame(
        &self,
        raw_tag: u8,
        room_id: &str,
        plaintext: &[u8],
        nonce: [u8; NONCE_LEN],
    ) -> Result<Vec<u8>, CollabError> {
        let cipher = Aes256Gcm::new((&self.0).into());
        let aad = build_aad(raw_tag, room_id);
        let ciphertext = cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| CollabError::EncryptFailed)?;

        let mut frame = Vec::with_capacity(1 + NONCE_LEN + ciphertext.len());
        frame.push(raw_tag | FRAME_ENCRYPTED_FLAG);
        frame.extend_from_slice(&nonce);
        frame.extend_from_slice(&ciphertext);
        Ok(frame)
    }

    /// Decrypts an encrypted wire frame (`header & 0x80 != 0`) and returns `(raw_tag, plaintext)`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidFrameLength`] if the frame is truncated or
    /// [`CollabError::DecryptFailed`] if authentication fails.
    pub fn decrypt_frame(&self, frame: &[u8], room_id: &str) -> Result<(u8, Vec<u8>), CollabError> {
        if frame.len() < MIN_ENCRYPTED_FRAME_LEN {
            return Err(CollabError::InvalidFrameLength(frame.len()));
        }
        let header = frame[0];
        if (header & FRAME_ENCRYPTED_FLAG) == 0 {
            return Err(CollabError::UnencryptedFrameRejected(header));
        }
        let raw_tag = header & !FRAME_ENCRYPTED_FLAG;
        let nonce_slice = &frame[1..=NONCE_LEN];
        let ciphertext = &frame[1 + NONCE_LEN..];
        let aad = build_aad(raw_tag, room_id);

        let cipher = Aes256Gcm::new((&self.0).into());
        let plaintext = cipher
            .decrypt(
                Nonce::from_slice(nonce_slice),
                Payload {
                    msg: ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| CollabError::DecryptFailed)?;

        Ok((raw_tag, plaintext))
    }
}

/// Gerador de nonce híbrido de 96 bits por remetente: `[8B sal aleatório || 4B contador u32 BE]`.
///
/// Quando o contador de 32 bits esgota, sorteia um sal novo e recomeça do zero, então um mesmo
/// `(sal, contador)` nunca se repete sob a mesma chave.
#[derive(Debug)]
pub struct NonceGenerator {
    state: Mutex<NonceState>,
}

#[derive(Debug)]
struct NonceState {
    salt: [u8; NONCE_SALT_LEN],
    /// Próximo contador; `None` = contador esgotado (sortear sal novo antes de usar).
    next: Option<u32>,
}

impl NonceGenerator {
    /// Creates a new generator with a fresh 8-byte random sender salt.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::EntropyUnavailable`] if the OS RNG fails.
    pub fn new() -> Result<Self, CollabError> {
        let mut salt = [0u8; NONCE_SALT_LEN];
        fill_random(&mut salt)?;
        Ok(Self::from_parts(salt, 0))
    }

    /// Creates a deterministic generator for test vectors only.
    #[must_use]
    pub const fn from_parts(salt: [u8; NONCE_SALT_LEN], initial_counter: u32) -> Self {
        Self {
            state: Mutex::new(NonceState {
                salt,
                next: Some(initial_counter),
            }),
        }
    }

    /// Produces the next unique 12-byte hybrid nonce.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::EntropyUnavailable`] if the counter is exhausted and the OS RNG
    /// fails to provide a fresh salt.
    pub fn next_nonce(&self) -> Result<[u8; NONCE_LEN], CollabError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let counter = if let Some(counter) = state.next {
            counter
        } else {
            let mut salt = [0u8; NONCE_SALT_LEN];
            fill_random(&mut salt)?;
            state.salt = salt;
            0
        };
        state.next = counter.checked_add(1);
        Ok(nonce_from_parts(state.salt, counter))
    }
}

// O layout do nonce precisa fechar exatamente 96 bits com um contador `u32`.
const _: () = assert!(NONCE_SALT_LEN + NONCE_COUNTER_LEN == NONCE_LEN);
const _: () = assert!(NONCE_COUNTER_LEN == size_of::<u32>());

/// Monta o nonce `[sal || contador u32 BE]` (exposto para vetores golden e testes).
#[must_use]
pub fn nonce_from_parts(salt: [u8; NONCE_SALT_LEN], counter: u32) -> [u8; NONCE_LEN] {
    let mut nonce = [0u8; NONCE_LEN];
    nonce[..NONCE_SALT_LEN].copy_from_slice(&salt);
    nonce[NONCE_SALT_LEN..].copy_from_slice(&counter.to_be_bytes());
    nonce
}

/// Builds the `AES-256-GCM` Additional Authenticated Data: `[raw_tag] || room_id.as_bytes()`.
#[must_use]
pub fn build_aad(raw_tag: u8, room_id: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(1 + room_id.len());
    aad.push(raw_tag);
    aad.extend_from_slice(room_id.as_bytes());
    aad
}

/// Constant-time byte-slice comparison to prevent timing side-channels on token checks.
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Computes the lowercase hex-encoded SHA-256 digest of `input`.
#[must_use]
pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Generates a 128-bit cryptographic random token encoded as lowercase hex (32 chars).
///
/// # Errors
///
/// Returns [`CollabError::EntropyUnavailable`] if the OS RNG fails.
pub fn generate_random_token() -> Result<String, CollabError> {
    let mut bytes = [0u8; TOKEN_BYTES_LEN];
    fill_random(&mut bytes)?;
    let mut out = String::with_capacity(TOKEN_BYTES_LEN * 2);
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    Ok(out)
}

/// Generates a 96-bit URL-safe Base64 room identifier (16 characters).
///
/// # Errors
///
/// Returns [`CollabError::EntropyUnavailable`] if the OS RNG fails.
pub fn generate_room_id() -> Result<String, CollabError> {
    let mut bytes = [0u8; ROOM_ID_BYTES_LEN];
    fill_random(&mut bytes)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Generates a 32-bit JS-safe random `client_id` (`1..=u32::MAX`) for `yrs::Doc`.
///
/// # Errors
///
/// Returns [`CollabError::EntropyUnavailable`] if the OS RNG fails.
pub fn generate_js_safe_client_id() -> Result<u64, CollabError> {
    let mut bytes = [0u8; 4];
    fill_random(&mut bytes)?;
    let raw = u32::from_be_bytes(bytes);
    // Avoid 0 so client_id is always non-zero and strictly <= u32::MAX (< Number.MAX_SAFE_INTEGER).
    Ok(u64::from(raw.max(1)))
}

pub(crate) fn fill_random(dest: &mut [u8]) -> Result<(), CollabError> {
    getrandom::fill(dest).map_err(|e| CollabError::EntropyUnavailable(e.to_string()))
}
