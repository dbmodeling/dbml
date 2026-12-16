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
        detail: schema::DetailConfig::default(),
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
fn invite_link_direct_offer_params_roundtrip_and_stay_compatible_with_legacy_links() {
    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES).to_base64url();
    let host_key = crate::signal::HostIdentity::generate()
        .expect("id")
        .public_key()
        .to_base64url();
    let link = InviteLink {
        base_url: String::new(),
        room_id: GOLDEN_ROOM_ID.into(),
        token: "abcdef1234567890".into(),
        key: Some(key),
        relay: None,
        host_key: Some(host_key),
        offer: Some("T2ZmZXItY2lmcmFkbw".into()),
        offer_sig: Some("U2lnbmF0dXJl".into()),
    };
    let url = link.to_url();
    assert!(url.contains("&o=T2ZmZXItY2lmcmFkbw&os=U2lnbmF0dXJl"));
    assert_eq!(InviteLink::parse(&url).expect("parse"), link);

    // Link antigo (sem `#o=`) continua válido e sem oferta direta.
    let legacy = InviteLink::parse(url.split("&o=").next().expect("head")).expect("legacy");
    assert!(legacy.offer.is_none() && legacy.offer_sig.is_none());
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
        host_key: None,
        offer: None,
        offer_sig: None,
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
        capabilities: Vec::new(),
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
fn export_layout_omits_expanded_group_without_color() {
    let doc = CollabDoc::with_client_id(7);
    let _ = doc.set_group_collapsed("core", true, ORIGIN_LOCAL);
    let _ = doc.set_group_collapsed("core", false, ORIGIN_LOCAL);
    let _ = doc.set_group_collapsed("solto", false, ORIGIN_LOCAL);
    let _ = doc.set_group_color("tinto", Some("#4eb068"), ORIGIN_LOCAL);
    let _ = doc.set_group_collapsed("tinto", false, ORIGIN_LOCAL);

    let snap = doc.export_layout();
    assert!(
        !snap.groups.contains_key("core"),
        "grupo vazio sai do sidecar"
    );
    assert!(!snap.groups.contains_key("solto"));
    assert_eq!(
        snap.groups.get("tinto"),
        Some(&GroupLayout {
            color: Some("#4eb068".into()),
            collapsed: false,
        })
    );
    let json = snap.to_json_pretty().expect("json");
    assert!(!json.contains("collapsed"), "collapsed:false não é gravado");
}

#[test]
fn collapsed_group_roundtrips_between_two_docs() {
    let host = CollabDoc::with_client_id(1);
    let guest = CollabDoc::with_client_id(2);
    let update = host.set_group_collapsed("core", true, ORIGIN_LOCAL);
    guest
        .apply_sync_update(&update)
        .expect("aplica update remoto");
    assert!(guest.export_layout().groups["core"].collapsed);

    let update = host.set_group_collapsed("core", false, ORIGIN_LOCAL);
    guest
        .apply_sync_update(&update)
        .expect("aplica update remoto");
    assert!(guest.export_layout().groups.is_empty());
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

// ---- Phase 2 (Task 2.2): capabilities, TransportSwitched, #h=, FRAME_FORWARDED, R6 ----

#[test]
fn client_hello_and_peer_info_capabilities_backwards_compatible_and_sanitized() {
    use crate::constants::{CAP_P2P_V1, MAX_CAPABILITIES, MAX_CAPABILITY_BYTES};
    use crate::protocol::{PeerInfo, sanitize_capabilities};

    // Legacy JSON without "capabilities" deserializes cleanly
    let legacy_hello_json =
        r#"{"type":"client_hello","protocol_version":1,"token":"t","display_name":"Ana"}"#;
    let legacy_hello: ControlMessage =
        serde_json::from_str(legacy_hello_json).expect("deserialize legacy hello");
    assert_eq!(
        legacy_hello,
        ControlMessage::ClientHello {
            protocol_version: PROTOCOL_VERSION,
            token: "t".into(),
            display_name: "Ana".into(),
            capabilities: Vec::new(),
        }
    );
    // Empty capabilities must be omitted during serialization
    let reserialized = serde_json::to_string(&legacy_hello).expect("serialize");
    assert!(!reserialized.contains("capabilities"));

    let legacy_peer: PeerInfo = serde_json::from_str(
        r##"{"peer_id":"peer-0","display_name":"Ana","color":"#589aed","role":"editor"}"##,
    )
    .expect("legacy peer");
    assert_eq!(legacy_peer.capabilities, Vec::<String>::new());
    assert!(
        !serde_json::to_string(&legacy_peer)
            .expect("ser")
            .contains("capabilities")
    );

    // With capabilities
    let p2p_peer = PeerInfo {
        peer_id: "host".into(),
        display_name: "Host".into(),
        color: "#589aed".into(),
        role: PeerRole::Host,
        capabilities: vec![CAP_P2P_V1.into()],
    };
    assert!(p2p_peer.has_capability(CAP_P2P_V1));
    assert!(
        serde_json::to_string(&p2p_peer)
            .expect("ser")
            .contains("p2p-v1")
    );

    // Sanitization & truncation limits
    let mut raw_caps = vec![
        "  ".into(),
        String::new(),
        format!(" {CAP_P2P_V1} "),
        CAP_P2P_V1.into(), // duplicate
        "x".repeat(MAX_CAPABILITY_BYTES + 10),
    ];
    for i in 0..MAX_CAPABILITIES + 5 {
        raw_caps.push(format!("cap-{i}"));
    }
    let clean = sanitize_capabilities(&raw_caps);
    assert_eq!(clean.len(), MAX_CAPABILITIES);
    assert_eq!(clean[0], CAP_P2P_V1);
    assert_eq!(clean[1].len(), MAX_CAPABILITY_BYTES);
    assert!(!clean.iter().any(String::is_empty));
}

#[test]
fn transport_switched_control_message_roundtrips() {
    use crate::protocol::TransportVia;

    for (via, expected_json) in [
        (
            TransportVia::Rtc,
            r#"{"type":"transport_switched","via":"rtc"}"#,
        ),
        (
            TransportVia::Ws,
            r#"{"type":"transport_switched","via":"ws"}"#,
        ),
    ] {
        let msg = ControlMessage::TransportSwitched { via };
        assert_eq!(serde_json::to_string(&msg).expect("json"), expected_json);
        let wire = encode_control_frame(&msg).expect("encode");
        assert_eq!(
            decode_frame(&wire, GOLDEN_ROOM_ID, None).expect("decode"),
            DecodedFrame::Control(msg)
        );
    }
}

#[test]
fn invite_link_with_and_without_host_key_hash_param() {
    use crate::signal::HostIdentity;

    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES).to_base64url();
    let host_id = HostIdentity::from_bytes(&[0x33; 32]).expect("id");
    let host_key_b64 = host_id.public_key().to_base64url();

    // Legacy link without #h=
    let legacy = InviteLink::parse(&format!(
        "https://example.com/#room={GOLDEN_ROOM_ID}&t=tok&k={key}"
    ))
    .expect("legacy");
    assert_eq!(legacy.host_key, None);
    assert_eq!(legacy.host_public_key().expect("none"), None);

    // P2P link with #h=
    let p2p_link = InviteLink {
        base_url: "https://example.com".into(),
        room_id: GOLDEN_ROOM_ID.into(),
        token: "tok".into(),
        key: Some(key),
        relay: Some("wss://relay.example.com/ws/room".into()),
        host_key: Some(host_key_b64.clone()),
        offer: None,
        offer_sig: None,
    };
    let url = p2p_link.to_url();
    assert!(url.contains(&format!("&h={host_key_b64}")));
    let parsed = InviteLink::parse(&url).expect("parse p2p");
    assert_eq!(parsed, p2p_link);
    assert_eq!(
        parsed.host_public_key().expect("pk"),
        Some(host_id.public_key())
    );

    // Malformed #h= must be rejected
    let bad_h = url.replace(&host_key_b64, "invalid_key");
    assert!(InviteLink::parse(&bad_h).is_err());
}

#[test]
fn forwarded_frame_roundtrips_and_enforces_envelope_rules() {
    use crate::constants::{FRAME_FORWARDED, MAX_FORWARDED_FRAME_BYTES, MAX_ROUTED_PEER_ID_BYTES};
    use crate::protocol::{decode_forwarded_frame, encode_forwarded_frame, max_bytes_for_tag};

    let inner = [FRAME_SYNC_UPDATE | 0x80, 0x01, 0x02];
    let wire = encode_forwarded_frame("peer-2", &inner).expect("encode forwarded");
    assert_eq!(wire[0], FRAME_FORWARDED);
    assert_eq!(wire[1], 6);
    let (origin, decoded_inner) = decode_forwarded_frame(&wire).expect("decode forwarded");
    assert_eq!(origin, "peer-2");
    assert_eq!(decoded_inner, inner);

    assert_eq!(
        max_bytes_for_tag(FRAME_FORWARDED).expect("max"),
        MAX_FORWARDED_FRAME_BYTES
    );

    // Rejects invalid origin_peer_id, nested envelopes, control, encrypted flag 0x87, signal
    assert!(encode_forwarded_frame("", &inner).is_err());
    assert!(encode_forwarded_frame(&"p".repeat(MAX_ROUTED_PEER_ID_BYTES + 1), &inner).is_err());
    assert!(encode_forwarded_frame("peer-2", &[FRAME_CONTROL, b'{']).is_err());
    assert!(encode_forwarded_frame("peer-2", &wire).is_err());
    assert!(encode_forwarded_frame("peer-2", &GOLDEN_ROUTED_FRAME).is_err());
    assert!(encode_forwarded_frame("peer-2", &[0x85, 0x01]).is_err());

    let mut encrypted_flag = wire.clone();
    encrypted_flag[0] = FRAME_FORWARDED | 0x80;
    assert!(decode_forwarded_frame(&encrypted_flag).is_err());
    assert!(decode_frame(&wire, GOLDEN_ROOM_ID, None).is_err());
}

#[test]
fn routed_validation_and_limits_allow_encrypted_signal_0x85_and_0x07_and_reject_plaintext_0x05() {
    use crate::constants::{
        FRAME_FORWARDED, FRAME_SIGNAL, FRAME_SIGNAL_ENCRYPTED, MAX_SIGNAL_FRAME_BYTES,
    };
    use crate::protocol::{
        decode_routed_frame, encode_forwarded_frame, encode_routed_frame, max_bytes_for_tag,
    };
    use crate::signal::{SignalMessage, encode_signal_frame};

    assert_eq!(
        max_bytes_for_tag(FRAME_SIGNAL).expect("signal max"),
        MAX_SIGNAL_FRAME_BYTES
    );

    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES);
    let nonces = NonceGenerator::from_parts(GOLDEN_SALT, GOLDEN_COUNTER);
    let sig_msg = SignalMessage::IceEnd {
        upgrade_id: "upg-1".into(),
    };
    let enc_signal = encode_signal_frame(&sig_msg, GOLDEN_ROOM_ID, &key, &nonces).expect("sig");
    assert_eq!(enc_signal[0], FRAME_SIGNAL_ENCRYPTED);

    // Encrypted 0x85 allowed inside FRAME_ROUTED
    let routed_sig = encode_routed_frame("peer-1", &enc_signal).expect("routed 0x85");
    let (target, inner) = decode_routed_frame(&routed_sig).expect("decode routed 0x85");
    assert_eq!(target, "peer-1");
    assert_eq!(inner, enc_signal.as_slice());

    // Plaintext 0x05 MUST be rejected in encode_routed_frame, decode_routed_frame, and decode_frame!
    let plain_signal = [FRAME_SIGNAL, b'{', b'}'];
    assert!(matches!(
        encode_routed_frame("peer-1", &plain_signal),
        Err(CollabError::UnencryptedFrameRejected(FRAME_SIGNAL))
    ));
    let mut forged_routed = vec![0x04, 0x06];
    forged_routed.extend_from_slice(b"peer-1");
    forged_routed.extend_from_slice(&plain_signal);
    assert!(matches!(
        decode_routed_frame(&forged_routed),
        Err(CollabError::UnencryptedFrameRejected(FRAME_SIGNAL))
    ));
    assert!(matches!(
        decode_frame(&plain_signal, GOLDEN_ROOM_ID, None),
        Err(CollabError::UnencryptedFrameRejected(FRAME_SIGNAL))
    ));

    // 0x07 allowed in max_bytes_for_tag and validate_routed_inner (while rejecting 0x87)
    let fwd = encode_forwarded_frame("peer-2", &[FRAME_SYNC_UPDATE | 0x80, 1, 2]).expect("fwd");
    let routed_fwd = encode_routed_frame("peer-1", &fwd).expect("routed 0x07");
    let (_, fwd_inner) = decode_routed_frame(&routed_fwd).expect("decode routed 0x07");
    assert_eq!(fwd_inner[0], FRAME_FORWARDED);

    let mut bad_fwd = fwd;
    bad_fwd[0] = FRAME_FORWARDED | 0x80;
    assert!(encode_routed_frame("peer-1", &bad_fwd).is_err());
}

// ---- Phase 2 (Task 2.6): Golden fixture v1 (`crates/collab/fixtures/golden-v1.json`) ----

#[derive(serde::Deserialize)]
struct GoldenFixtureV1 {
    version: u16,
    protocol_version: u16,
    e2ee: GoldenE2ee,
    routed: GoldenRouted,
    forwarded: GoldenForwarded,
    control: GoldenControl,
    invite_links: GoldenInviteLinks,
    p2p_signature: GoldenP2pSignature,
    signal: GoldenSignals,
    chunk: GoldenChunks,
}

#[derive(serde::Deserialize)]
struct GoldenE2ee {
    room_id: String,
    key_hex: String,
    key_b64: String,
    salt_hex: String,
    counter: u32,
    nonce_hex: String,
    plaintext_utf8: String,
    encrypted_sync_update_hex: String,
}

#[derive(serde::Deserialize)]
struct GoldenRouted {
    peer_id: String,
    inner_hex: String,
    wire_hex: String,
}

#[derive(serde::Deserialize)]
struct GoldenForwarded {
    origin_peer_id: String,
    inner_hex: String,
    wire_hex: String,
}

#[derive(serde::Deserialize)]
struct GoldenControlWire {
    json: serde_json::Value,
    wire_hex: String,
}

#[derive(serde::Deserialize)]
struct GoldenControl {
    client_hello_p2p: GoldenControlWire,
    client_hello_legacy: GoldenControlWire,
    peer_info_p2p: serde_json::Value,
    peer_info_legacy: serde_json::Value,
    transport_switched_rtc: GoldenControlWire,
    transport_switched_ws: GoldenControlWire,
}

#[derive(serde::Deserialize)]
struct GoldenInviteVector {
    url: String,
    room_id: String,
    token: String,
    key: String,
    relay: Option<String>,
    host_key: Option<String>,
}

#[derive(serde::Deserialize)]
struct GoldenInviteLinks {
    legacy: GoldenInviteVector,
    p2p: GoldenInviteVector,
}

#[derive(serde::Deserialize)]
struct GoldenAnswerSig {
    room_id: String,
    upgrade_id: String,
    guest_peer_id: String,
    answer_sdp: String,
    sig_hex: String,
    sig_b64: String,
}

#[derive(serde::Deserialize)]
struct GoldenDirectOfferSig {
    room_id: String,
    upgrade_id: String,
    compact_sdp_hex: String,
    sig_hex: String,
    sig_b64: String,
}

#[derive(serde::Deserialize)]
struct GoldenP2pSignature {
    host_secret_key_hex: String,
    host_public_key_compressed_hex: String,
    host_public_key_compressed_b64: String,
    host_public_key_uncompressed_hex: String,
    answer: GoldenAnswerSig,
    direct_offer: GoldenDirectOfferSig,
}

#[derive(serde::Deserialize)]
struct GoldenSignalCase {
    nonce_counter: u32,
    message: crate::signal::SignalMessage,
    wire_hex: String,
}

#[derive(serde::Deserialize)]
struct GoldenSignals {
    offer: GoldenSignalCase,
    answer: GoldenSignalCase,
    ice: GoldenSignalCase,
    ice_end: GoldenSignalCase,
    abort_bad_signature: GoldenSignalCase,
}

#[derive(serde::Deserialize)]
struct GoldenChunkCase {
    frame_b64: String,
    chunks_b64: Vec<String>,
}

#[derive(serde::Deserialize)]
struct GoldenChunks {
    raw_small: GoldenChunkCase,
    two_chunks: GoldenChunkCase,
    three_chunks: GoldenChunkCase,
}

#[test]
fn golden_v1_fixture_verifies_all_vectors() {
    let raw = include_str!("../fixtures/golden-v1.json");
    let fixture: GoldenFixtureV1 = serde_json::from_str(raw).expect("parse golden-v1.json");
    assert_eq!(fixture.version, 1);
    assert_eq!(fixture.protocol_version, PROTOCOL_VERSION);

    verify_golden_e2ee_and_envelopes(&fixture);
    verify_golden_control_and_invites(&fixture);
    verify_golden_p2p_signatures(&fixture);
    verify_golden_signal_and_chunks(&fixture);
}

fn verify_golden_e2ee_and_envelopes(fixture: &GoldenFixtureV1) {
    use crate::crypto::nonce_from_parts;
    use crate::protocol::{
        decode_forwarded_frame, decode_routed_frame, encode_forwarded_frame, encode_routed_frame,
    };

    let key_bytes: [u8; 32] = from_hex(&fixture.e2ee.key_hex)
        .try_into()
        .expect("32-byte key");
    let key = RoomKey::from_bytes(key_bytes);
    assert_eq!(key.to_base64url(), fixture.e2ee.key_b64);
    let salt: [u8; 8] = from_hex(&fixture.e2ee.salt_hex)
        .try_into()
        .expect("8-byte salt");
    let nonce = nonce_from_parts(salt, fixture.e2ee.counter);
    assert_eq!(to_hex(&nonce), fixture.e2ee.nonce_hex);
    let enc = key
        .encrypt_frame(
            FRAME_SYNC_UPDATE,
            &fixture.e2ee.room_id,
            fixture.e2ee.plaintext_utf8.as_bytes(),
            nonce,
        )
        .expect("encrypt");
    assert_eq!(to_hex(&enc), fixture.e2ee.encrypted_sync_update_hex);
    let (tag, dec_plain) = key
        .decrypt_frame(
            &from_hex(&fixture.e2ee.encrypted_sync_update_hex),
            &fixture.e2ee.room_id,
        )
        .expect("decrypt");
    assert_eq!(tag, FRAME_SYNC_UPDATE);
    assert_eq!(dec_plain, fixture.e2ee.plaintext_utf8.as_bytes());

    let routed_inner = from_hex(&fixture.routed.inner_hex);
    let routed_wire =
        encode_routed_frame(&fixture.routed.peer_id, &routed_inner).expect("encode routed");
    assert_eq!(to_hex(&routed_wire), fixture.routed.wire_hex);
    let routed_raw = from_hex(&fixture.routed.wire_hex);
    let (r_peer, r_inner) = decode_routed_frame(&routed_raw).expect("decode routed");
    assert_eq!(r_peer, fixture.routed.peer_id);
    assert_eq!(r_inner, routed_inner);

    let fwd_inner = from_hex(&fixture.forwarded.inner_hex);
    let fwd_wire =
        encode_forwarded_frame(&fixture.forwarded.origin_peer_id, &fwd_inner).expect("encode fwd");
    assert_eq!(fwd_wire[0], crate::constants::FRAME_FORWARDED);
    assert_eq!(to_hex(&fwd_wire), fixture.forwarded.wire_hex);
    let fwd_raw = from_hex(&fixture.forwarded.wire_hex);
    let (f_peer, f_inner) = decode_forwarded_frame(&fwd_raw).expect("decode fwd");
    assert_eq!(f_peer, fixture.forwarded.origin_peer_id);
    assert_eq!(f_inner, fwd_inner);
}

fn verify_golden_control_and_invites(fixture: &GoldenFixtureV1) {
    use crate::protocol::PeerInfo;

    for case in [
        &fixture.control.client_hello_p2p,
        &fixture.control.client_hello_legacy,
        &fixture.control.transport_switched_rtc,
        &fixture.control.transport_switched_ws,
    ] {
        let msg: ControlMessage =
            serde_json::from_value(case.json.clone()).expect("control from json");
        let wire = encode_control_frame(&msg).expect("encode control");
        assert_eq!(to_hex(&wire), case.wire_hex);
        assert_eq!(
            decode_frame(&from_hex(&case.wire_hex), &fixture.e2ee.room_id, None).expect("dec"),
            DecodedFrame::Control(msg)
        );
    }
    let p2p_peer: PeerInfo =
        serde_json::from_value(fixture.control.peer_info_p2p.clone()).expect("p2p peer");
    assert_eq!(
        serde_json::to_value(&p2p_peer).expect("val"),
        fixture.control.peer_info_p2p
    );
    let legacy_peer: PeerInfo =
        serde_json::from_value(fixture.control.peer_info_legacy.clone()).expect("legacy peer");
    assert_eq!(
        serde_json::to_value(&legacy_peer).expect("val"),
        fixture.control.peer_info_legacy
    );

    for inv in [&fixture.invite_links.legacy, &fixture.invite_links.p2p] {
        let parsed = InviteLink::parse(&inv.url).expect("parse invite");
        assert_eq!(parsed.room_id, inv.room_id);
        assert_eq!(parsed.token, inv.token);
        assert_eq!(parsed.key.as_deref(), Some(inv.key.as_str()));
        assert_eq!(parsed.relay, inv.relay);
        assert_eq!(parsed.host_key, inv.host_key);
        assert_eq!(parsed.to_url(), inv.url);
    }
}

fn verify_golden_p2p_signatures(fixture: &GoldenFixtureV1) {
    use crate::signal::{HostIdentity, HostPublicKey, verify_answer, verify_direct_offer};
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    let sk_bytes: [u8; 32] = from_hex(&fixture.p2p_signature.host_secret_key_hex)
        .try_into()
        .expect("32-byte sk");
    let identity = HostIdentity::from_bytes(&sk_bytes).expect("host identity");
    let pk_compressed = identity.public_key();
    assert_eq!(
        to_hex(&pk_compressed.to_compressed_bytes()),
        fixture.p2p_signature.host_public_key_compressed_hex
    );
    assert_eq!(
        pk_compressed.to_base64url(),
        fixture.p2p_signature.host_public_key_compressed_b64
    );
    assert_eq!(
        to_hex(&pk_compressed.to_uncompressed_bytes()),
        fixture.p2p_signature.host_public_key_uncompressed_hex
    );

    let pk_from_h =
        HostPublicKey::from_base64url(&fixture.p2p_signature.host_public_key_compressed_b64)
            .expect("from #h=");
    let pk_from_uncomp = HostPublicKey::from_sec1_bytes(&from_hex(
        &fixture.p2p_signature.host_public_key_uncompressed_hex,
    ))
    .expect("from uncompressed");
    assert_eq!(pk_from_h, pk_compressed);
    assert_eq!(pk_from_uncomp, pk_compressed);

    let ans = &fixture.p2p_signature.answer;
    let produced_sig = identity.sign_answer(
        &ans.room_id,
        &ans.upgrade_id,
        &ans.guest_peer_id,
        &ans.answer_sdp,
    );
    assert_eq!(produced_sig, ans.sig_b64);
    assert_eq!(
        to_hex(&URL_SAFE_NO_PAD.decode(&produced_sig).expect("b64")),
        ans.sig_hex
    );
    verify_answer(
        &pk_from_h,
        &ans.room_id,
        &ans.upgrade_id,
        &ans.guest_peer_id,
        &ans.answer_sdp,
        &ans.sig_b64,
    )
    .expect("verify answer compressed");
    verify_answer(
        &pk_from_uncomp,
        &ans.room_id,
        &ans.upgrade_id,
        &ans.guest_peer_id,
        &ans.answer_sdp,
        &ans.sig_b64,
    )
    .expect("verify answer uncompressed");

    let dir = &fixture.p2p_signature.direct_offer;
    let compact_sdp = from_hex(&dir.compact_sdp_hex);
    let produced_dir_sig = identity.sign_direct_offer(&dir.room_id, &dir.upgrade_id, &compact_sdp);
    assert_eq!(produced_dir_sig, dir.sig_b64);
    assert_eq!(
        to_hex(&URL_SAFE_NO_PAD.decode(&produced_dir_sig).expect("b64")),
        dir.sig_hex
    );
    verify_direct_offer(
        &pk_from_h,
        &dir.room_id,
        &dir.upgrade_id,
        &compact_sdp,
        &dir.sig_b64,
    )
    .expect("verify direct offer");
}

fn verify_golden_signal_and_chunks(fixture: &GoldenFixtureV1) {
    use crate::chunk::{Reassembler, chunk_frame};
    use crate::constants::FRAME_SIGNAL_ENCRYPTED;
    use crate::signal::{decode_signal_frame, encode_signal_frame};
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    let key_bytes: [u8; 32] = from_hex(&fixture.e2ee.key_hex)
        .try_into()
        .expect("32-byte key");
    let key = RoomKey::from_bytes(key_bytes);
    let salt: [u8; 8] = from_hex(&fixture.e2ee.salt_hex)
        .try_into()
        .expect("8-byte salt");

    for sig_case in [
        &fixture.signal.offer,
        &fixture.signal.answer,
        &fixture.signal.ice,
        &fixture.signal.ice_end,
        &fixture.signal.abort_bad_signature,
    ] {
        let nonces = NonceGenerator::from_parts(salt, sig_case.nonce_counter);
        let wire = encode_signal_frame(&sig_case.message, &fixture.e2ee.room_id, &key, &nonces)
            .expect("encode signal");
        assert_eq!(wire[0], FRAME_SIGNAL_ENCRYPTED);
        assert_eq!(to_hex(&wire), sig_case.wire_hex);
        let decoded =
            decode_signal_frame(&from_hex(&sig_case.wire_hex), &fixture.e2ee.room_id, &key)
                .expect("decode signal");
        assert_eq!(decoded, sig_case.message);
        assert_eq!(
            decode_frame(&wire, &fixture.e2ee.room_id, Some(&key)).expect("decode_frame sig"),
            DecodedFrame::Signal(sig_case.message.clone())
        );
    }

    for chunk_case in [
        &fixture.chunk.raw_small,
        &fixture.chunk.two_chunks,
        &fixture.chunk.three_chunks,
    ] {
        let raw_frame = URL_SAFE_NO_PAD
            .decode(&chunk_case.frame_b64)
            .expect("decode frame_b64");
        let expected_chunks: Vec<Vec<u8>> = chunk_case
            .chunks_b64
            .iter()
            .map(|c| URL_SAFE_NO_PAD.decode(c).expect("decode chunk_b64"))
            .collect();
        let produced_chunks = chunk_frame(&raw_frame).expect("chunk_frame");
        assert_eq!(produced_chunks, expected_chunks);

        let mut reassembler = Reassembler::new();
        let mut out = None;
        for (idx, chunk) in expected_chunks.iter().enumerate() {
            let res = reassembler
                .push(chunk, PeerRole::Editor)
                .expect("reassemble chunk");
            if idx + 1 < expected_chunks.len() {
                assert!(res.is_none());
            } else {
                out = res;
            }
        }
        assert_eq!(out, Some(raw_frame));
    }
}

// ---- Fase 6A.1: vetor golden do SDP compacto (`golden-v1.json` → `compact_sdp`) ----

const GOLDEN_COMPACT_OFFER_NONCE_COUNTER: u32 = 40;
const GOLDEN_COMPACT_ANSWER_NONCE_COUNTER: u32 = 41;

#[derive(serde::Deserialize)]
struct GoldenCompactSdp {
    room_id: String,
    key_hex: String,
    salt_hex: String,
    host_secret_key_hex: String,
    offer: GoldenCompactOffer,
    answer: GoldenCompactAnswer,
}

#[derive(serde::Deserialize)]
struct GoldenCompactOffer {
    input_sdp: String,
    compact_hex: String,
    reconstructed_sdp: String,
    upgrade_id: String,
    nonce_counter: u32,
    sealed_b64: String,
    sig_b64: String,
    sealed_b64_len: usize,
}

#[derive(serde::Deserialize)]
struct GoldenCompactAnswer {
    input_sdp: String,
    compact_hex: String,
    reconstructed_sdp: String,
    upgrade_id: String,
    nonce_counter: u32,
    code: String,
}

fn golden_compact_inputs() -> (RoomKey, [u8; 8], crate::signal::HostIdentity) {
    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES);
    let identity = crate::signal::HostIdentity::from_bytes(&[0x42; 32]).expect("identity");
    (
        key,
        [0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8],
        identity,
    )
}

fn crlf_fixture(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// Regenera o bloco `compact_sdp` do `golden-v1.json`:
/// `cargo test -p collab --offline print_compact_sdp_golden -- --ignored --nocapture`.
#[test]
#[ignore = "gerador manual do vetor golden; a verificação roda em golden_v1_compact_sdp_vectors"]
fn print_compact_sdp_golden() {
    use crate::compact_sdp::{CompactSdp, DirectAnswer, DirectOffer, SdpKind};

    let (key, salt, identity) = golden_compact_inputs();
    let offer_sdp = crlf_fixture(include_str!("../fixtures/browser-sdp/chrome-offer.sdp"));
    let answer_sdp = crlf_fixture(include_str!("../fixtures/browser-sdp/firefox-answer.sdp"));

    let offer = CompactSdp::from_sdp(&offer_sdp).expect("offer");
    let offer_bytes = offer.to_postcard().expect("bytes");
    let offer_nonces = NonceGenerator::from_parts(salt, GOLDEN_COMPACT_OFFER_NONCE_COUNTER);
    let direct =
        DirectOffer::seal(&offer, &identity, GOLDEN_ROOM_ID, &key, &offer_nonces).expect("seal");

    let answer = CompactSdp::from_sdp(&answer_sdp).expect("answer");
    let answer_bytes = answer.to_postcard().expect("bytes");
    let answer_nonces = NonceGenerator::from_parts(salt, GOLDEN_COMPACT_ANSWER_NONCE_COUNTER);
    let code = DirectAnswer {
        upgrade_id: direct.upgrade_id.clone(),
        sdp: answer.clone(),
    }
    .seal_code(GOLDEN_ROOM_ID, &key, &answer_nonces)
    .expect("code");

    let json = serde_json::json!({
        "room_id": GOLDEN_ROOM_ID,
        "key_hex": to_hex(key.as_bytes()),
        "salt_hex": to_hex(&salt),
        "host_secret_key_hex": to_hex(&[0x42u8; 32]),
        "offer": {
            "input_sdp": offer_sdp,
            "compact_hex": to_hex(&offer_bytes),
            "reconstructed_sdp": offer.to_sdp(SdpKind::Offer).expect("sdp"),
            "upgrade_id": direct.upgrade_id,
            "nonce_counter": GOLDEN_COMPACT_OFFER_NONCE_COUNTER,
            "sealed_b64": direct.sealed_b64,
            "sig_b64": direct.sig_b64,
            "sealed_b64_len": direct.sealed_b64.len(),
        },
        "answer": {
            "input_sdp": answer_sdp,
            "compact_hex": to_hex(&answer_bytes),
            "reconstructed_sdp": answer.to_sdp(SdpKind::Answer).expect("sdp"),
            "upgrade_id": direct.upgrade_id,
            "nonce_counter": GOLDEN_COMPACT_ANSWER_NONCE_COUNTER,
            "code": code,
        },
    });
    println!("{}", serde_json::to_string_pretty(&json).expect("json"));
}

#[test]
fn golden_v1_compact_sdp_vectors() {
    use crate::compact_sdp::{CompactSdp, DirectAnswer, DirectOffer, SdpKind};

    let raw: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/golden-v1.json")).expect("parse");
    let golden: GoldenCompactSdp =
        serde_json::from_value(raw["compact_sdp"].clone()).expect("compact_sdp block");
    let (key, salt, identity) = golden_compact_inputs();
    assert_eq!(golden.room_id, GOLDEN_ROOM_ID);
    assert_eq!(golden.key_hex, to_hex(key.as_bytes()));
    assert_eq!(golden.salt_hex, to_hex(&salt));
    assert_eq!(golden.host_secret_key_hex, to_hex(&[0x42u8; 32]));

    // Offer: SDP de navegador -> compacto -> SDP reconstruído -> cifra/assinatura determinísticas.
    let offer = CompactSdp::from_sdp(&golden.offer.input_sdp).expect("offer");
    let offer_bytes = offer.to_postcard().expect("bytes");
    assert_eq!(to_hex(&offer_bytes), golden.offer.compact_hex);
    assert_eq!(
        CompactSdp::from_postcard(&from_hex(&golden.offer.compact_hex)).expect("decode"),
        offer
    );
    assert_eq!(
        offer.to_sdp(SdpKind::Offer).expect("sdp"),
        golden.offer.reconstructed_sdp
    );
    let nonces = NonceGenerator::from_parts(salt, golden.offer.nonce_counter);
    let direct = DirectOffer::seal(&offer, &identity, GOLDEN_ROOM_ID, &key, &nonces).expect("seal");
    assert_eq!(direct.upgrade_id, golden.offer.upgrade_id);
    assert_eq!(direct.sealed_b64, golden.offer.sealed_b64);
    assert_eq!(direct.sig_b64, golden.offer.sig_b64);
    assert_eq!(direct.sealed_b64.len(), golden.offer.sealed_b64_len);
    assert!(direct.sealed_b64.len() <= crate::constants::MAX_COMPACT_SDP_B64_CHARS);
    DirectOffer::open_verified(
        &golden.offer.sealed_b64,
        &golden.offer.sig_b64,
        GOLDEN_ROOM_ID,
        &key,
        &identity.public_key(),
    )
    .expect("open verified");

    // Answer.
    let answer = CompactSdp::from_sdp(&golden.answer.input_sdp).expect("answer");
    assert_eq!(
        to_hex(&answer.to_postcard().expect("bytes")),
        golden.answer.compact_hex
    );
    assert_eq!(
        answer.to_sdp(SdpKind::Answer).expect("sdp"),
        golden.answer.reconstructed_sdp
    );
    let nonces = NonceGenerator::from_parts(salt, golden.answer.nonce_counter);
    let code = DirectAnswer {
        upgrade_id: golden.answer.upgrade_id.clone(),
        sdp: answer.clone(),
    }
    .seal_code(GOLDEN_ROOM_ID, &key, &nonces)
    .expect("code");
    assert_eq!(code, golden.answer.code);
    let opened = DirectAnswer::open_code(&golden.answer.code, GOLDEN_ROOM_ID, &key).expect("open");
    assert_eq!(opened.sdp, answer);
    assert_eq!(opened.upgrade_id, golden.offer.upgrade_id);
}

// ---- Ticket 16 (M9): isolamento de conexões salvas e origem no collab ----

const FORBIDDEN_CONNECTION_KEYS: &[&str] = &[
    "connection_id",
    "password_saved",
    "target_bind",
    "saved_connections",
    "host",
    "db_host",
    "port",
    "database",
    "user",
    "username",
    "password",
    "password_hash",
    "password_bind",
    "origin",
    "doc_origin",
    "source_connection",
    "connection_string",
    "trust_server_certificate",
    "dialect",
    "tls",
    "schemas",
    "keychain_available",
];

const FORBIDDEN_RAW_TOKENS: &[&str] = &[
    "connection_id",
    "password_saved",
    "target_bind",
    "saved_connections",
    "doc_origin",
    "source_connection",
    "connection_string",
    "trust_server_certificate",
    "password_bind",
    "keychain_available",
    "db_host",
    "db_user",
    "db_password",
];

fn assert_no_forbidden_json_keys(val: &serde_json::Value, ctx: &str) {
    match val {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                assert!(
                    !FORBIDDEN_CONNECTION_KEYS.contains(&lower.as_str()),
                    "{ctx}: forbidden saved-connection/origin key `{k}` found in serialized JSON: {val}"
                );
                assert_no_forbidden_json_keys(v, ctx);
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                assert_no_forbidden_json_keys(item, ctx);
            }
        }
        _ => {}
    }
}

fn assert_json_keys_subset(val: &serde_json::Value, allowed: &[&str], ctx: &str) {
    if let serde_json::Value::Object(map) = val {
        for (k, v) in map {
            assert!(
                allowed.contains(&k.as_str()),
                "{ctx}: unexpected key `{k}` outside protocol allowlist: {val}"
            );
            if v.is_object() {
                assert_json_keys_subset(v, allowed, ctx);
            }
        }
    }
}

fn assert_no_forbidden_raw_tokens(bytes: &[u8], ctx: &str) {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    for token in FORBIDDEN_RAW_TOKENS {
        assert!(
            !text.contains(token),
            "{ctx}: forbidden token `{token}` found in serialized payload"
        );
    }
}

#[test]
fn collab_doc_and_sidecar_never_serialize_connection_or_origin_fields() {
    let polluted_sidecar = r##"{
        "tables": { "users": { "x": 12.5, "y": 40.0 } },
        "colors": { "users": "#f97316" },
        "groups": { "core": { "color": "#22c55e", "collapsed": true } },
        "connection_id": "conn_prod_1",
        "password_saved": true,
        "target_bind": "deadbeef",
        "saved_connections": [{ "host": "prod.db.internal", "user": "admin" }],
        "host": "prod.db.internal",
        "port": 5432,
        "database": "app_prod",
        "user": "admin",
        "password": "s3cr3t-password",
        "origin": "saved"
    }"##;
    let snapshot = SidecarLayoutSnapshot::from_json_str(polluted_sidecar).expect("parse sidecar");
    let clean_json = snapshot.to_json_pretty().expect("pretty sidecar");
    let parsed: serde_json::Value = serde_json::from_str(&clean_json).expect("json value");
    assert_no_forbidden_json_keys(&parsed, "SidecarLayoutSnapshot");
    assert_no_forbidden_raw_tokens(clean_json.as_bytes(), "SidecarLayoutSnapshot");

    let doc = CollabDoc::from_initial("Table users {\n  id int [pk]\n}\n", &snapshot)
        .expect("seed CollabDoc");
    let patch_upd = doc.apply_text_patch(0, 0, "// model\n", ORIGIN_LOCAL);
    let pos_upd = doc
        .set_table_pos("orders", 100.0, 200.0, ORIGIN_LOCAL)
        .expect("pos");
    let color_upd = doc.set_table_color("orders", Some("#3b82f6"), ORIGIN_LOCAL);
    let grp_color_upd = doc.set_group_color("core", Some("#ef4444"), ORIGIN_LOCAL);
    let grp_col_upd = doc.set_group_collapsed("core", false, ORIGIN_LOCAL);

    let guest = CollabDoc::with_client_id(99);
    let step1 = guest.encode_sync_step1();
    let step2 = doc.handle_sync_step1(&step1).expect("sync step2");

    let nonces = NonceGenerator::from_parts([7; 8], 1);
    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES);

    for (label, payload, tag) in [
        ("sync_step1", step1.as_slice(), FRAME_SYNC_STEP1),
        ("sync_step2", step2.as_slice(), FRAME_SYNC_UPDATE),
        ("patch_upd", patch_upd.as_slice(), FRAME_SYNC_UPDATE),
        ("pos_upd", pos_upd.as_slice(), FRAME_SYNC_UPDATE),
        ("color_upd", color_upd.as_slice(), FRAME_SYNC_UPDATE),
        ("grp_color_upd", grp_color_upd.as_slice(), FRAME_SYNC_UPDATE),
        ("grp_col_upd", grp_col_upd.as_slice(), FRAME_SYNC_UPDATE),
    ] {
        assert_no_forbidden_raw_tokens(payload, label);
        let plain_frame =
            encode_data_frame(tag, GOLDEN_ROOM_ID, payload, None, &nonces).expect("plain frame");
        assert_no_forbidden_raw_tokens(&plain_frame, label);
        let enc_frame = encode_data_frame(tag, GOLDEN_ROOM_ID, payload, Some(&key), &nonces)
            .expect("enc frame");
        if tag == FRAME_SYNC_UPDATE {
            let DecodedFrame::SyncUpdate(decoded) =
                decode_frame(&enc_frame, GOLDEN_ROOM_ID, Some(&key)).expect("decode")
            else {
                panic!("expected SyncUpdate");
            };
            assert_no_forbidden_raw_tokens(&decoded, label);
        }
    }

    guest.apply_sync_update(&step2).expect("hydrate guest");
    let exported = guest.export_layout();
    let exported_json = exported.to_json_pretty().expect("exported json");
    let exported_val: serde_json::Value =
        serde_json::from_str(&exported_json).expect("exported json val");
    assert_no_forbidden_json_keys(&exported_val, "hydrated SidecarLayoutSnapshot");
    assert_no_forbidden_raw_tokens(exported_json.as_bytes(), "hydrated SidecarLayoutSnapshot");
}

#[test]
fn awareness_control_and_invite_never_serialize_connection_or_origin_fields() {
    const AWARENESS_ALLOWLIST: &[&str] = &[
        "peer_id",
        "display_name",
        "color",
        "role",
        "seq",
        "cursor",
        "x",
        "y",
        "selected_table",
        "dragging_table",
        "viewport",
        "pan_x",
        "pan_y",
        "zoom",
    ];
    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES);
    let nonces = NonceGenerator::from_parts([8; 8], 1);

    for role in [PeerRole::Host, PeerRole::Editor, PeerRole::Viewer] {
        let awareness = PeerAwareness {
            peer_id: "peer-1".to_string(),
            display_name: clamp_display_name("Alice"),
            color: "#f97316".to_string(),
            role,
            seq: 42,
            cursor: Some(PeerCursor { x: 10.0, y: 20.0 }),
            selected_table: Some("users".to_string()),
            dragging_table: Some("orders".to_string()),
            viewport: Some(PeerViewport {
                pan_x: 100.0,
                pan_y: -50.0,
                zoom: 1.25,
            }),
        };
        let val = serde_json::to_value(&awareness).expect("awareness json");
        assert_no_forbidden_json_keys(&val, "PeerAwareness");
        assert_json_keys_subset(&val, AWARENESS_ALLOWLIST, "PeerAwareness");

        let frame = encode_awareness_frame(&awareness, GOLDEN_ROOM_ID, Some(&key), &nonces)
            .expect("encode awareness");
        let DecodedFrame::Awareness(decoded) =
            decode_frame(&frame, GOLDEN_ROOM_ID, Some(&key)).expect("decode awareness")
        else {
            panic!("expected Awareness");
        };
        let decoded_val = serde_json::to_value(&decoded).expect("decoded awareness json");
        assert_no_forbidden_json_keys(&decoded_val, "decoded PeerAwareness");
        assert_json_keys_subset(&decoded_val, AWARENESS_ALLOWLIST, "decoded PeerAwareness");
    }

    let peer = crate::protocol::PeerInfo {
        peer_id: "peer-1".to_string(),
        display_name: "Bob".to_string(),
        color: "#3b82f6".to_string(),
        role: PeerRole::Editor,
        capabilities: vec![crate::constants::CAP_P2P_V1.to_string()],
    };
    let controls = [
        ControlMessage::ClientHello {
            protocol_version: PROTOCOL_VERSION,
            token: "tok-secret".to_string(),
            display_name: "Bob".to_string(),
            capabilities: vec![crate::constants::CAP_P2P_V1.to_string()],
        },
        ControlMessage::Welcome {
            peer_id: "peer-1".to_string(),
            role: PeerRole::Editor,
            color: "#3b82f6".to_string(),
            room_id: GOLDEN_ROOM_ID.to_string(),
            peers: vec![peer.clone()],
            host_connected: true,
        },
        ControlMessage::PeerJoined { peer },
        ControlMessage::PeerLeft {
            peer_id: "peer-1".to_string(),
        },
        ControlMessage::HostDisconnected,
        ControlMessage::HostReconnected,
        ControlMessage::TransportSwitched {
            via: crate::protocol::TransportVia::Rtc,
        },
        ControlMessage::RoomClosed {
            reason: "Host stopped".to_string(),
        },
        ControlMessage::Error {
            code: "unauthorized".to_string(),
            message: "Invalid token".to_string(),
        },
    ];
    for msg in &controls {
        let val = serde_json::to_value(msg).expect("control json");
        assert_no_forbidden_json_keys(&val, "ControlMessage");
        let frame = encode_control_frame(msg).expect("encode control");
        assert_no_forbidden_raw_tokens(&frame, "ControlMessage frame");
    }

    let invite = InviteLink {
        base_url: "http://127.0.0.1:4100".to_string(),
        room_id: GOLDEN_ROOM_ID.to_string(),
        token: "tok-editor".to_string(),
        key: Some(key.to_base64url()),
        relay: Some("wss://relay.example.com".to_string()),
        host_key: Some("hostpub".to_string()),
        offer: Some("sealedoffer".to_string()),
        offer_sig: Some("sig".to_string()),
    };
    assert_no_forbidden_raw_tokens(invite.to_url().as_bytes(), "InviteLink::to_url");
}

#[test]
fn signal_and_compact_sdp_never_serialize_connection_or_origin_fields() {
    use crate::compact_sdp::{
        CandidateKind, CompactCandidate, CompactIp, CompactSdp, CompactSetup, DirectAnswer,
        DirectOffer, SdpKind,
    };
    use crate::signal::{
        AbortReason, HostIdentity, SignalMessage, decode_signal_frame, encode_signal_frame,
    };
    use std::net::Ipv4Addr;

    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES);
    let nonces = NonceGenerator::from_parts([9; 8], 1);
    let signals = [
        SignalMessage::Offer {
            upgrade_id: "upg-1".to_string(),
            sdp: "v=0\r\n".to_string(),
        },
        SignalMessage::Answer {
            upgrade_id: "upg-1".to_string(),
            sdp: "v=0\r\n".to_string(),
            sig: "sig-b64".to_string(),
        },
        SignalMessage::Ice {
            upgrade_id: "upg-1".to_string(),
            candidate: "candidate:1 1 udp 2130706431 127.0.0.1 5000 typ host".to_string(),
            sdp_mid: Some("0".to_string()),
            sdp_mline_index: Some(0),
        },
        SignalMessage::IceEnd {
            upgrade_id: "upg-1".to_string(),
        },
        SignalMessage::Abort {
            upgrade_id: "upg-1".to_string(),
            reason: AbortReason::Busy,
        },
    ];
    for sig in &signals {
        let val = serde_json::to_value(sig).expect("signal json");
        assert_no_forbidden_json_keys(&val, "SignalMessage");
        let frame = encode_signal_frame(sig, GOLDEN_ROOM_ID, &key, &nonces).expect("encode signal");
        let decoded = decode_signal_frame(&frame, GOLDEN_ROOM_ID, &key).expect("decode signal");
        let decoded_val = serde_json::to_value(&decoded).expect("decoded signal json");
        assert_no_forbidden_json_keys(&decoded_val, "decoded SignalMessage");
    }

    let compact = CompactSdp {
        version: crate::constants::COMPACT_SDP_VERSION,
        ice_ufrag: "ufrag".to_string(),
        ice_pwd: "icepasswordsecretvalue".to_string(),
        mid: "0".to_string(),
        fingerprint: [0x11; 32],
        setup: CompactSetup::Actpass,
        candidates: vec![CompactCandidate {
            kind: CandidateKind::Host,
            ip: CompactIp::V4(Ipv4Addr::LOCALHOST.octets()),
            port: 5000,
            priority: 1000,
        }],
    };
    assert_no_forbidden_raw_tokens(
        &compact.to_postcard().expect("postcard"),
        "CompactSdp postcard",
    );
    assert_no_forbidden_raw_tokens(
        compact.to_sdp(SdpKind::Offer).expect("sdp").as_bytes(),
        "CompactSdp::to_sdp",
    );
    let identity = HostIdentity::from_bytes(&[0x42; 32]).expect("identity");
    let direct_offer =
        DirectOffer::seal(&compact, &identity, GOLDEN_ROOM_ID, &key, &nonces).expect("seal offer");
    assert_no_forbidden_raw_tokens(
        direct_offer.sealed_b64.as_bytes(),
        "DirectOffer::sealed_b64",
    );
    let answer_sdp = CompactSdp {
        setup: CompactSetup::Active,
        ..compact
    };
    let answer_code = DirectAnswer {
        upgrade_id: direct_offer.upgrade_id,
        sdp: answer_sdp,
    }
    .seal_code(GOLDEN_ROOM_ID, &key, &nonces)
    .expect("seal answer");
    assert_no_forbidden_raw_tokens(answer_code.as_bytes(), "DirectAnswer::seal_code");
}

#[test]
fn hub_frames_never_serialize_connection_or_origin_fields() {
    use crate::hub::{CollabHub, HostHubConfig, OutboundFrame, PeerSink, SinkError};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Instant;

    #[derive(Clone, Default)]
    struct CaptureSink(Rc<RefCell<Vec<Vec<u8>>>>);
    impl PeerSink for CaptureSink {
        fn try_send(&mut self, frame: OutboundFrame) -> Result<(), SinkError> {
            if let OutboundFrame::Binary { bytes, .. } = frame {
                self.0.borrow_mut().push(bytes);
            }
            Ok(())
        }
    }

    let key = RoomKey::from_bytes(GOLDEN_KEY_BYTES);
    let nonces = NonceGenerator::from_parts([9; 8], 1);
    let doc = CollabDoc::from_initial(
        "Table accounts {\n  id int [pk]\n}\n",
        &SidecarLayoutSnapshot {
            tables: BTreeMap::from([("accounts".to_string(), TablePos { x: 1.0, y: 2.0 })]),
            colors: BTreeMap::new(),
            groups: BTreeMap::new(),
            detail: schema::DetailConfig::default(),
        },
    )
    .expect("doc");
    let tokens = crate::hub::RoomTokenHashes::from_plaintext("h", "e", "v");
    let now = Instant::now();
    let hub_nonces = NonceGenerator::from_parts([10; 8], 1);
    let mut hub = CollabHub::new_host(
        HostHubConfig::desktop(GOLDEN_ROOM_ID, "Host"),
        doc,
        key.clone(),
        hub_nonces,
        now,
    );
    let sink = CaptureSink::default();
    let hello = encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: "e".to_string(),
        display_name: "Ed".to_string(),
        capabilities: vec![crate::constants::CAP_P2P_V1.to_string()],
    })
    .expect("hello");
    let join = hub
        .admit_direct_link(
            &hello,
            &tokens,
            now,
            now,
            CaptureSink::default(),
            sink.clone(),
        )
        .expect("admit");
    let peer_id = join.reply.peer_info.peer_id;

    let guest_doc = CollabDoc::with_client_id(55);
    let step1_frame = encode_data_frame(
        FRAME_SYNC_STEP1,
        GOLDEN_ROOM_ID,
        &guest_doc.encode_sync_step1(),
        Some(&key),
        &nonces,
    )
    .expect("step1");
    let _ = hub.inbound_rtc_frame(&peer_id, &step1_frame, now);

    let aw_frame = encode_awareness_frame(
        &PeerAwareness {
            peer_id,
            display_name: "Ed".to_string(),
            color: "#3b82f6".to_string(),
            role: PeerRole::Editor,
            seq: 1,
            cursor: Some(PeerCursor { x: 5.0, y: 6.0 }),
            selected_table: None,
            dragging_table: None,
            viewport: None,
        },
        GOLDEN_ROOM_ID,
        Some(&key),
        &nonces,
    )
    .expect("aw");
    let _ = hub.inbound_rtc_frame("peer-1", &aw_frame, now);

    for raw in sink.0.borrow().iter() {
        let decoded = decode_frame(raw, GOLDEN_ROOM_ID, Some(&key)).expect("decode hub frame");
        match decoded {
            DecodedFrame::Control(msg) => {
                let val = serde_json::to_value(&msg).expect("ctrl json");
                assert_no_forbidden_json_keys(&val, "CollabHub ControlMessage");
            }
            DecodedFrame::Awareness(aw) => {
                let val = serde_json::to_value(&aw).expect("aw json");
                assert_no_forbidden_json_keys(&val, "CollabHub PeerAwareness");
            }
            DecodedFrame::SyncStep1(bytes) | DecodedFrame::SyncUpdate(bytes) => {
                assert_no_forbidden_raw_tokens(&bytes, "CollabHub Sync payload");
            }
            DecodedFrame::Signal(sig) => {
                let val = serde_json::to_value(&sig).expect("sig json");
                assert_no_forbidden_json_keys(&val, "CollabHub SignalMessage");
            }
        }
    }
}

#[test]
fn detail_config_syncs_and_normalizes_between_peers() {
    let mut initial = SidecarLayoutSnapshot::default();
    initial.detail.default = schema::DetailLevel::Keys;
    initial
        .detail
        .tables
        .insert("users".to_string(), schema::DetailLevel::Header);
    initial
        .detail
        .tables
        .insert("orders".to_string(), schema::DetailLevel::Keys); // redundant with default

    let host = CollabDoc::from_initial(
        "Table users { id int }\nTable orders { id int }\n",
        &initial,
    )
    .expect("seed host");
    let peer = CollabDoc::new_empty().expect("empty peer");

    let step1 = peer.encode_sync_step1();
    let step2 = host.handle_sync_step1(&step1).expect("step2");
    peer.apply_sync_update(&step2).expect("apply step2");

    let peer_layout = peer.export_layout();
    assert_eq!(peer_layout.detail.default, schema::DetailLevel::Keys);
    assert_eq!(
        peer_layout.detail.tables,
        BTreeMap::from([("users".to_string(), schema::DetailLevel::Header)])
    );

    let upd1 = host.set_detail_default(Some(schema::DetailLevel::Header), ORIGIN_LOCAL);
    let upd2 = peer.set_table_detail("orders", Some(schema::DetailLevel::Full), ORIGIN_LOCAL);
    peer.apply_sync_update(&upd1).expect("apply upd1");
    host.apply_sync_update(&upd2).expect("apply upd2");

    let host_final = host.export_layout();
    let peer_final = peer.export_layout();
    assert_eq!(host_final.detail, peer_final.detail);
    assert_eq!(host_final.detail.default, schema::DetailLevel::Header);
    // "users" matched new default (Header) so normalize() drops it; "orders" stays Full.
    assert_eq!(
        host_final.detail.tables,
        BTreeMap::from([("orders".to_string(), schema::DetailLevel::Full)])
    );
}
