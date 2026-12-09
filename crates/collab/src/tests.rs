use std::collections::BTreeMap;

use crate::constants::{
    FRAME_AWARENESS, FRAME_CONTROL, FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE, ORIGIN_LOCAL,
    PROTOCOL_VERSION,
};
use crate::crypto::{NonceGenerator, RoomKey, constant_time_eq, sha256_hex};
use crate::doc::{CollabDoc, GroupLayout, SidecarLayoutSnapshot, TablePos};
use crate::error::CollabError;
use crate::protocol::{
    ControlMessage, DecodedFrame, InviteLink, PeerAwareness, PeerCursor, PeerRole, PeerViewport,
    clamp_display_name, decode_frame, encode_awareness_frame, encode_control_frame,
    encode_data_frame,
};

/// Golden E2EE test vector shared with `packages/collab-protocol/test/collab.test.ts`.
pub const GOLDEN_KEY_BYTES: [u8; 32] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
    0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f,
];
pub const GOLDEN_NONCE: [u8; 12] = [
    0xaa, 0xbb, 0xcc, 0xdd, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07,
];
pub const GOLDEN_ROOM_ID: &str = "room_golden_01";
pub const GOLDEN_PLAINTEXT: &[u8] = b"// Usu\xc3\xa1rio padr\xc3\xa3o \xf0\x9f\x9a\x80";

#[test]
fn room_key_base64url_roundtrip() {
    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES);
    let encoded = key.to_base64url();
    assert_eq!(encoded.len(), 43);
    let decoded = RoomKey::from_base64url(&encoded).expect("valid key");
    assert_eq!(decoded, key);
    assert!(matches!(
        RoomKey::from_base64url("too_short"),
        Err(CollabError::InvalidKey(_))
    ));
}

#[test]
fn e2ee_encrypt_decrypt_tamper_and_downgrade_rejection() {
    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES);
    let encrypted = key
        .encrypt_frame(
            FRAME_SYNC_UPDATE,
            GOLDEN_ROOM_ID,
            GOLDEN_PLAINTEXT,
            GOLDEN_NONCE,
        )
        .expect("encrypt");

    assert_eq!(encrypted[0], FRAME_SYNC_UPDATE | 0x80);
    let (raw_tag, plaintext) = key
        .decrypt_frame(&encrypted, GOLDEN_ROOM_ID)
        .expect("decrypt");
    assert_eq!(raw_tag, FRAME_SYNC_UPDATE);
    assert_eq!(plaintext, GOLDEN_PLAINTEXT);

    // Tampering with ciphertext fails authentication
    let mut tampered = encrypted.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;
    assert!(matches!(
        key.decrypt_frame(&tampered, GOLDEN_ROOM_ID),
        Err(CollabError::DecryptFailed)
    ));

    // Re-tagging 0x83 -> 0x80 fails AAD verification
    let mut retagged = encrypted.clone();
    retagged[0] = FRAME_SYNC_STEP1 | 0x80;
    assert!(matches!(
        key.decrypt_frame(&retagged, GOLDEN_ROOM_ID),
        Err(CollabError::DecryptFailed)
    ));

    // Cross-room replay fails AAD verification
    assert!(matches!(
        key.decrypt_frame(&encrypted, "other_room"),
        Err(CollabError::DecryptFailed)
    ));

    // Plaintext downgrade is rejected when RoomKey is active
    let mut plaintext_frame = vec![FRAME_SYNC_UPDATE];
    plaintext_frame.extend_from_slice(GOLDEN_PLAINTEXT);
    assert!(matches!(
        decode_frame(&plaintext_frame, GOLDEN_ROOM_ID, Some(&key)),
        Err(CollabError::UnencryptedFrameRejected(FRAME_SYNC_UPDATE))
    ));
}

#[test]
fn split_tag_enforces_sync_step1_only_on_tag_0x00() {
    let doc = CollabDoc::with_client_id(42);
    let update_payload = doc.apply_text_patch(0, 0, "Table users { id int }", ORIGIN_LOCAL);
    let nonces = NonceGenerator::from_parts([1, 2, 3, 4, 5, 6, 7, 8], 0);

    // Putting a SyncMessage::Update inside FRAME_SYNC_STEP1 must be rejected!
    let mis_tagged = encode_data_frame(
        FRAME_SYNC_STEP1,
        GOLDEN_ROOM_ID,
        &update_payload,
        None,
        &nonces,
    )
    .expect("encode");
    assert!(matches!(
        decode_frame(&mis_tagged, GOLDEN_ROOM_ID, None),
        Err(CollabError::UnexpectedSyncMessage(FRAME_SYNC_STEP1))
    ));

    // Valid SyncStep1 succeeds
    let step1_payload = doc.encode_sync_step1();
    let valid_step1 = encode_data_frame(
        FRAME_SYNC_STEP1,
        GOLDEN_ROOM_ID,
        &step1_payload,
        None,
        &nonces,
    )
    .expect("encode");
    assert!(matches!(
        decode_frame(&valid_step1, GOLDEN_ROOM_ID, None),
        Ok(DecodedFrame::SyncStep1(_))
    ));
}

#[test]
fn concurrent_schema_pos_and_color_edits_converge() {
    let initial = SidecarLayoutSnapshot {
        tables: BTreeMap::from([("users".to_string(), TablePos { x: 10.0, y: 20.0 })]),
        colors: BTreeMap::new(),
        groups: BTreeMap::new(),
    };
    let host = CollabDoc::from_initial(
        "Table users {\n  id int\n}\nTable orders {\n  id int\n}\n",
        &initial,
    )
    .expect("seed host");
    let peer = CollabDoc::new_empty().expect("empty peer");

    // Initial hydration: Host-only seeding invariant (zero duplication)
    let peer_step1 = peer.encode_sync_step1();
    let host_step2 = host.handle_sync_step1(&peer_step1).expect("step2");
    peer.apply_sync_update(&host_step2).expect("apply step2");
    assert_eq!(peer.dbml_text(), host.dbml_text());

    // Concurrent edits: Host drags users, Peer colors users & edits orders
    let host_drag = host
        .set_table_pos("users", 250.5, 140.25, ORIGIN_LOCAL)
        .expect("pos");
    let peer_color = peer.set_table_color("users", Some("#589aed"), ORIGIN_LOCAL);
    let orders_idx =
        peer.dbml_text().find("  id int\n}\n").expect("orders body") + "  id int\n".len();
    let peer_text = peer.apply_text_patch(orders_idx, orders_idx, "  total int\n", ORIGIN_LOCAL);

    // Cross-apply updates
    host.apply_sync_update(&peer_color).expect("apply color");
    host.apply_sync_update(&peer_text).expect("apply text");
    peer.apply_sync_update(&host_drag).expect("apply drag");

    assert_eq!(host.dbml_text(), peer.dbml_text());
    assert_eq!(host.export_layout(), peer.export_layout());
    let exported = host.export_layout();
    assert_eq!(
        exported.tables.get("users"),
        Some(&TablePos {
            x: 250.5,
            y: 140.25
        })
    );
    assert_eq!(
        exported.colors.get("users").map(String::as_str),
        Some("#589aed")
    );
}

#[test]
fn multibyte_utf8_patch_and_external_diff_preserve_text() {
    let doc = CollabDoc::with_client_id(101);
    let initial = "// Usuário padrão 🚀\nTable users {\n  id int\n}\n";
    let _ = doc.apply_text_patch(0, 0, initial, ORIGIN_LOCAL);

    let updated = "// Usuário padrão 🚀\nTable users {\n  id int [pk]\n  email varchar\n}\n";
    let diff_update = doc.sync_external_source(updated).expect("diff produced");
    assert_eq!(doc.dbml_text(), updated);

    // Replaying diff onto a peer produces identical UTF-8 text
    let peer = CollabDoc::with_client_id(202);
    let step1 = peer.encode_sync_step1();
    let step2 = doc.handle_sync_step1(&step1).expect("step2");
    peer.apply_sync_update(&step2).expect("apply");
    assert_eq!(peer.dbml_text(), updated);
    assert_ne!(diff_update.len(), 0);
}

#[test]
fn non_finite_coordinates_are_rejected() {
    let doc = CollabDoc::with_client_id(7);
    assert!(matches!(
        doc.set_table_pos("users", f64::NAN, 10.0, ORIGIN_LOCAL),
        Err(CollabError::NonFiniteCoordinate(_))
    ));
    assert!(matches!(
        doc.set_table_pos("users", 10.0, f64::INFINITY, ORIGIN_LOCAL),
        Err(CollabError::NonFiniteCoordinate(_))
    ));

    let bad_awareness = PeerAwareness {
        peer_id: "p1".into(),
        display_name: "Alice".into(),
        color: "#589aed".into(),
        role: PeerRole::Editor,
        seq: 1,
        cursor: Some(PeerCursor {
            x: f64::NAN,
            y: 0.0,
        }),
        selected_table: None,
        dragging_table: None,
        viewport: Some(PeerViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 0.0,
        }),
    };
    let nonces = NonceGenerator::from_parts([9; 8], 0);
    assert!(matches!(
        encode_awareness_frame(&bad_awareness, GOLDEN_ROOM_ID, None, &nonces),
        Err(CollabError::NonFiniteCoordinate(_))
    ));
}

#[test]
fn invite_link_and_control_frame_roundtrip() {
    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES).to_base64url();
    let link = InviteLink {
        base_url: "http://192.168.1.42:3000".into(),
        room_id: GOLDEN_ROOM_ID.into(),
        token: "abcdef1234567890".into(),
        key: Some(key.clone()),
        relay: Some("wss://relay.example.com/ws/room".into()),
    };
    let url = link.to_url();
    assert!(url.contains("#room=room_golden_01&t=abcdef1234567890&k="));
    assert!(!url.contains('?'));

    let parsed = InviteLink::parse(&url).expect("parse invite");
    assert_eq!(parsed, link);

    let hello = ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: "tok".into(),
        display_name: clamp_display_name("🚀".repeat(20).as_str()),
    };
    let frame = encode_control_frame(&hello).expect("encode control");
    assert_eq!(frame[0], FRAME_CONTROL);
    let decoded = decode_frame(&frame, GOLDEN_ROOM_ID, None).expect("decode control");
    assert_eq!(decoded, DecodedFrame::Control(hello));
}

#[test]
fn awareness_encrypted_roundtrip_and_helpers() {
    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES);
    let nonces = NonceGenerator::from_parts([0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88], 5);
    let awareness = PeerAwareness {
        peer_id: "peer-1".into(),
        display_name: clamp_display_name("  Alice  "),
        color: "#00b1ba".into(),
        role: PeerRole::Viewer,
        seq: 42,
        cursor: Some(PeerCursor { x: 120.5, y: -40.0 }),
        selected_table: Some("users".into()),
        dragging_table: None,
        viewport: Some(PeerViewport {
            pan_x: 10.0,
            pan_y: 20.0,
            zoom: 1.25,
        }),
    };
    let frame = encode_awareness_frame(&awareness, GOLDEN_ROOM_ID, Some(&key), &nonces)
        .expect("encode awareness");
    assert_eq!(frame[0], FRAME_AWARENESS | 0x80);
    let decoded = decode_frame(&frame, GOLDEN_ROOM_ID, Some(&key)).expect("decode awareness");
    assert_eq!(decoded, DecodedFrame::Awareness(awareness));

    assert!(constant_time_eq(b"secret", b"secret"));
    assert!(!constant_time_eq(b"secret", b"secrex"));
    assert_eq!(
        sha256_hex("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn export_layout_is_deterministic_btreemap_with_groups() {
    let doc = CollabDoc::with_client_id(99);
    let _ = doc
        .set_table_pos("zebra", 1.0, 2.0, ORIGIN_LOCAL)
        .expect("z");
    let _ = doc
        .set_table_pos("alpha", 3.0, 4.0, ORIGIN_LOCAL)
        .expect("a");
    let _ = doc.set_group_color("core", Some("#4eb068"), ORIGIN_LOCAL);
    let _ = doc.set_group_collapsed("core", true, ORIGIN_LOCAL);

    let snap = doc.export_layout();
    let keys: Vec<&String> = snap.tables.keys().collect();
    assert_eq!(keys, vec!["alpha", "zebra"]);
    assert_eq!(
        snap.groups.get("core"),
        Some(&GroupLayout {
            color: Some("#4eb068".into()),
            collapsed: true,
        })
    );
    let json = snap.to_json_pretty().expect("json");
    let parsed = SidecarLayoutSnapshot::from_json_str(&json).expect("parse");
    assert_eq!(parsed, snap);
}

#[test]
fn golden_interop_vectors_match_expected_bytes() {
    // 1. Golden AES-256-GCM encrypted frame
    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES);
    let encrypted = key
        .encrypt_frame(
            FRAME_SYNC_UPDATE,
            GOLDEN_ROOM_ID,
            GOLDEN_PLAINTEXT,
            GOLDEN_NONCE,
        )
        .expect("golden encrypt");
    // Expected length: 1 header + 12 nonce + 25 plaintext + 16 GCM tag = 54 bytes
    assert_eq!(encrypted.len(), 1 + 12 + GOLDEN_PLAINTEXT.len() + 16);

    // 2. Golden yrs SyncMessage::Update with deterministic client_id = 1337
    let doc = CollabDoc::with_client_id(1337);
    let text_update = doc.apply_text_patch(
        0,
        0,
        "// Usuário padrão 🚀\nTable users { id int }",
        ORIGIN_LOCAL,
    );
    let pos_update = doc
        .set_table_pos("users", 120.5, 80.25, ORIGIN_LOCAL)
        .expect("pos");
    let color_update = doc.set_table_color("users", Some("#589aed"), ORIGIN_LOCAL);

    // Verify full roundtrip into a second doc
    let peer = CollabDoc::with_client_id(2000);
    peer.apply_sync_update(&text_update).expect("apply text");
    peer.apply_sync_update(&pos_update).expect("apply pos");
    peer.apply_sync_update(&color_update).expect("apply color");
    assert_eq!(
        peer.dbml_text(),
        "// Usuário padrão 🚀\nTable users { id int }"
    );
    assert_eq!(
        peer.export_layout().tables.get("users"),
        Some(&TablePos { x: 120.5, y: 80.25 })
    );
}

// ---- Envelope roteado (`FRAME_ROUTED`) ----

/// Vetor golden do envelope roteado compartilhado com `packages/collab-protocol/test/collab.test.ts`.
pub const GOLDEN_ROUTED_PEER_ID: &str = "peer-1";
pub const GOLDEN_ROUTED_INNER: [u8; 3] = [0x83, 0x01, 0x02];
pub const GOLDEN_ROUTED_FRAME: [u8; 11] = [
    0x04, 0x06, 0x70, 0x65, 0x65, 0x72, 0x2d, 0x31, 0x83, 0x01, 0x02,
];

#[test]
fn routed_frame_matches_golden_vector_and_roundtrips() {
    let frame = crate::protocol::encode_routed_frame(GOLDEN_ROUTED_PEER_ID, &GOLDEN_ROUTED_INNER)
        .expect("encode routed");
    assert_eq!(frame, GOLDEN_ROUTED_FRAME);
    let (peer_id, inner) = crate::protocol::decode_routed_frame(&frame).expect("decode routed");
    assert_eq!(peer_id, GOLDEN_ROUTED_PEER_ID);
    assert_eq!(inner, GOLDEN_ROUTED_INNER);
}

#[test]
fn routed_frame_rejects_invalid_peer_ids_and_inner_tags() {
    use crate::constants::{FRAME_ROUTED, MAX_ROUTED_PEER_ID_BYTES};
    use crate::protocol::{decode_routed_frame, encode_routed_frame};

    let inner = [FRAME_SYNC_STEP1, 0x00];
    assert!(encode_routed_frame("", &inner).is_err());
    let long_id = "p".repeat(MAX_ROUTED_PEER_ID_BYTES + 1);
    assert!(encode_routed_frame(&long_id, &inner).is_err());
    let max_id = "p".repeat(MAX_ROUTED_PEER_ID_BYTES);
    assert!(encode_routed_frame(&max_id, &inner).is_ok());

    // Interno não pode ser controle, outro envelope roteado, nem vazio.
    assert!(encode_routed_frame("peer-1", &[FRAME_CONTROL, b'{']).is_err());
    assert!(encode_routed_frame("peer-1", &GOLDEN_ROUTED_FRAME).is_err());
    assert!(encode_routed_frame("peer-1", &[]).is_err());

    // Envelope nunca leva a flag de criptografia.
    let mut encrypted_flag = GOLDEN_ROUTED_FRAME.to_vec();
    encrypted_flag[0] = FRAME_ROUTED | crate::constants::FRAME_ENCRYPTED_FLAG;
    assert!(decode_routed_frame(&encrypted_flag).is_err());

    // Comprimento declarado maior que o buffer, id vazio e UTF-8 inválido.
    assert!(decode_routed_frame(&[FRAME_ROUTED, 0x09, b'a']).is_err());
    assert!(decode_routed_frame(&[FRAME_ROUTED, 0x00, FRAME_SYNC_STEP1]).is_err());
    assert!(decode_routed_frame(&[FRAME_ROUTED, 0x01, 0xff, FRAME_SYNC_STEP1]).is_err());
    // Sem frame interno.
    assert!(decode_routed_frame(&[FRAME_ROUTED, 0x01, b'a']).is_err());
}

#[test]
fn decode_frame_rejects_routed_envelope_and_size_limit_covers_overhead() {
    use crate::constants::{
        FRAME_ROUTED, MAX_ROUTED_FRAME_BYTES, MAX_ROUTED_PEER_ID_BYTES, MAX_SYNC_FRAME_BYTES,
    };
    assert!(decode_frame(&GOLDEN_ROUTED_FRAME, GOLDEN_ROOM_ID, None).is_err());
    assert_eq!(
        crate::protocol::max_bytes_for_tag(FRAME_ROUTED).expect("routed limit"),
        MAX_ROUTED_FRAME_BYTES
    );
    assert_eq!(
        MAX_ROUTED_FRAME_BYTES,
        MAX_SYNC_FRAME_BYTES + 2 + MAX_ROUTED_PEER_ID_BYTES
    );
}

// ---- Nonce `[8B sal || 4B contador u32 BE]` e vetor golden fixo (C2) ----

/// Sal fixo do vetor golden (compartilhado com `packages/collab-protocol/test/collab.test.ts`).
pub const GOLDEN_SALT: [u8; 8] = [0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8];
/// Contador fixo do vetor golden.
pub const GOLDEN_COUNTER: u32 = 7;
/// Frame cifrado completo esperado para `FRAME_SYNC_UPDATE` + `GOLDEN_*` (hex minúsculo).
pub const GOLDEN_FRAME_HEX: &str = "83a1a2a3a4a5a6a7a800000007e798a54ea0876d0395a2252cecfb68a983e27c47e63c942b7871d3930794cdeec9f01405fe69b314";

fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut acc, b| {
        let _ = write!(acc, "{b:02x}");
        acc
    })
}

fn from_hex(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect()
}

#[test]
fn nonce_layout_is_eight_byte_salt_then_u32_be_counter() {
    use crate::constants::{NONCE_COUNTER_LEN, NONCE_LEN, NONCE_SALT_LEN};
    use crate::crypto::nonce_from_parts;
    assert_eq!(NONCE_SALT_LEN, 8);
    assert_eq!(NONCE_COUNTER_LEN, 4);
    assert_eq!(NONCE_SALT_LEN + NONCE_COUNTER_LEN, NONCE_LEN);

    let expected = [
        0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0x00, 0x00, 0x00, 0x07,
    ];
    assert_eq!(nonce_from_parts(GOLDEN_SALT, GOLDEN_COUNTER), expected);

    let nonces = NonceGenerator::from_parts(GOLDEN_SALT, GOLDEN_COUNTER);
    assert_eq!(nonces.next_nonce().expect("nonce"), expected);
    let second = nonces.next_nonce().expect("nonce");
    assert_eq!(&second[..NONCE_SALT_LEN], &GOLDEN_SALT);
    assert_eq!(&second[NONCE_SALT_LEN..], &[0, 0, 0, 8]);
}

#[test]
fn nonce_counter_exhaustion_rotates_salt_and_restarts_counter() {
    use crate::constants::NONCE_SALT_LEN;
    let nonces = NonceGenerator::from_parts(GOLDEN_SALT, u32::MAX);
    let last = nonces.next_nonce().expect("nonce");
    assert_eq!(&last[..NONCE_SALT_LEN], &GOLDEN_SALT);
    assert_eq!(&last[NONCE_SALT_LEN..], &[0xff, 0xff, 0xff, 0xff]);

    let rotated = nonces.next_nonce().expect("nonce");
    assert_ne!(&rotated[..NONCE_SALT_LEN], &GOLDEN_SALT, "sal novo");
    assert_eq!(&rotated[NONCE_SALT_LEN..], &[0, 0, 0, 0]);
    let next = nonces.next_nonce().expect("nonce");
    assert_eq!(&next[..NONCE_SALT_LEN], &rotated[..NONCE_SALT_LEN]);
    assert_eq!(&next[NONCE_SALT_LEN..], &[0, 0, 0, 1]);
}

#[test]
fn golden_encrypted_frame_matches_fixed_hex_both_ways() {
    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES);
    let nonce = crate::crypto::nonce_from_parts(GOLDEN_SALT, GOLDEN_COUNTER);
    let frame = key
        .encrypt_frame(FRAME_SYNC_UPDATE, GOLDEN_ROOM_ID, GOLDEN_PLAINTEXT, nonce)
        .expect("encrypt");
    assert_eq!(to_hex(&frame), GOLDEN_FRAME_HEX);

    let (raw_tag, plaintext) = key
        .decrypt_frame(&from_hex(GOLDEN_FRAME_HEX), GOLDEN_ROOM_ID)
        .expect("decrypt golden");
    assert_eq!(raw_tag, FRAME_SYNC_UPDATE);
    assert_eq!(plaintext, GOLDEN_PLAINTEXT);
}

// ---- Convite exige `k` (C4) ----

#[test]
fn invite_link_without_key_is_rejected() {
    let missing = InviteLink::parse("http://h:3000/#room=r1&t=tok");
    assert!(
        matches!(missing, Err(CollabError::InvalidInviteLink(ref m)) if m.contains("'k'")),
        "{missing:?}"
    );
    assert!(matches!(
        InviteLink::parse("#room=r1&t=tok&k="),
        Err(CollabError::InvalidInviteLink(_))
    ));
    assert!(InviteLink::parse("#room=r1&t=tok&k=curta").is_err());
}

// ---- Hidratação só no SyncStep2 ----

#[test]
fn apply_sync_message_reports_step2_vs_update() {
    use crate::doc::AppliedSync;
    let host = CollabDoc::from_initial("Table a {}", &SidecarLayoutSnapshot::default()).unwrap();
    let peer = CollabDoc::with_client_id(77);
    let step2 = host
        .handle_sync_step1(&peer.encode_sync_step1())
        .expect("step2");
    let update = host.apply_text_patch(0, 0, "// x\n", ORIGIN_LOCAL);
    assert_eq!(
        peer.apply_sync_message(&update).expect("update"),
        AppliedSync::Update
    );
    assert_eq!(
        peer.apply_sync_message(&step2).expect("step2"),
        AppliedSync::Step2
    );
    assert_eq!(peer.dbml_text(), "// x\nTable a {}");
    assert!(peer.apply_sync_message(&peer.encode_sync_step1()).is_err());
}

// ---- EOL normalizado para LF no Y.Text ----

#[test]
fn from_initial_and_external_source_normalize_crlf_to_lf() {
    let doc = CollabDoc::from_initial(
        "Table a {\r\n  id int\r\n}\rRef x\r\n",
        &SidecarLayoutSnapshot::default(),
    )
    .unwrap();
    assert_eq!(doc.dbml_text(), "Table a {\n  id int\n}\nRef x\n");
    // mesmo conteúdo só com CRLF: nada muda
    assert!(
        doc.sync_external_source("Table a {\r\n  id int\r\n}\r\nRef x\r\n")
            .is_none()
    );
    assert!(
        doc.sync_external_source("Table a {\r\n  id int\r\n  n text\r\n}\r\nRef x\r\n")
            .is_some()
    );
    assert_eq!(doc.dbml_text(), "Table a {\n  id int\n  n text\n}\nRef x\n");
    assert_eq!(crate::doc::normalize_eol("a\r\nb\rc\n"), "a\nb\nc\n");
}
