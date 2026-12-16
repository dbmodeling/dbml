//! Transport-agnostic `yrs` CRDT document wrapper with flat root `Y.Map`s and byte-offset patching.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use similar::{ChangeTag, TextDiff};
use yrs::sync::SyncMessage;
use yrs::updates::decoder::Decode as _;
use yrs::updates::encoder::Encode as _;
use yrs::{
    Any, Doc, GetString, Map, MapRef, OffsetKind, Options, ReadTxn, Text, TextRef, Transact, Update,
};

use crate::constants::{
    DOC_MAP_LAYOUT_GROUPS, DOC_MAP_LAYOUT_TABLES, DOC_TEXT_DBML, KEY_DETAIL_DEFAULT,
    KEY_PREFIX_COLLAPSED, KEY_PREFIX_COLOR, KEY_PREFIX_DETAIL, KEY_PREFIX_POS,
    ORIGIN_EXTERNAL_DISK, ORIGIN_LOCAL, ORIGIN_REMOTE,
};
use crate::crypto::generate_js_safe_client_id;
use crate::error::CollabError;

/// 2D world position stored in `.dbml.layout.json`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TablePos {
    /// Horizontal world coordinate.
    pub x: f64,
    /// Vertical world coordinate.
    pub y: f64,
}

/// Visual metadata for a table group stored in `.dbml.layout.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupLayout {
    /// Optional hex color override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Whether the group is collapsed on the canvas.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
}

/// Deterministic `BTreeMap`-backed snapshot of `.dbml.layout.json` visual metadata.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SidecarLayoutSnapshot {
    /// Table positions (`table_key -> { x, y }`).
    #[serde(default)]
    pub tables: BTreeMap<String, TablePos>,
    /// Table color overrides (`table_key -> "#rrggbb"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
    /// Group visual metadata (`group_key -> { color, collapsed }`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<String, GroupLayout>,
    /// Card detail level configuration (diagram default + per-table overrides).
    #[serde(default, skip_serializing_if = "schema::DetailConfig::is_empty")]
    pub detail: schema::DetailConfig,
}

impl SidecarLayoutSnapshot {
    /// Parses a `.dbml.layout.json` string into a [`SidecarLayoutSnapshot`].
    ///
    /// Unknown top-level keys (like `viewport` or `edges`) are ignored during CRDT seeding.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Serialization`] if `json` is malformed.
    pub fn from_json_str(json: &str) -> Result<Self, CollabError> {
        Ok(serde_json::from_str(json)?)
    }

    /// Serializes the layout snapshot with deterministic sorted keys (`BTreeMap`).
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::Serialization`] if JSON formatting fails.
    pub fn to_json_pretty(&self) -> Result<String, CollabError> {
        Ok(serde_json::to_string_pretty(self)?)
    }
}

/// Qual mensagem de sincronização foi aplicada por [`CollabDoc::apply_sync_message`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppliedSync {
    /// Resposta `SyncStep2` ao nosso `SyncStep1`: o documento está hidratado.
    Step2,
    /// `Update` incremental (pode chegar antes do `SyncStep2`).
    Update,
}

/// Normaliza fins de linha para LF (`CRLF` e `CR` isolado viram `\n`).
///
/// O `Y.Text` da sala guarda sempre LF: assim Desktop, Web e VS Code convergem byte a byte e o
/// Host passa a gravar o `.dbml` com LF.
#[must_use]
pub fn normalize_eol(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// Yjs v1 wire-compatible CRDT document for `.dbml` source text and flat layout maps.
pub struct CollabDoc {
    doc: Doc,
    dbml: TextRef,
    layout_tables: MapRef,
    layout_groups: MapRef,
}

impl CollabDoc {
    /// Creates an empty `CollabDoc` with `OffsetKind::Bytes`, a 32-bit JS-safe `client_id`,
    /// and `skip_gc: false`.
    ///
    /// Joining peers MUST use this constructor and hydrate solely via `SyncStep1`/`SyncStep2`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::EntropyUnavailable`] if OS entropy fails.
    pub fn new_empty() -> Result<Self, CollabError> {
        let client_id = generate_js_safe_client_id()?;
        Ok(Self::from_client_id(client_id))
    }

    /// Creates an empty `CollabDoc` with an explicit 32-bit `client_id` (useful for deterministic tests).
    #[must_use]
    pub fn with_client_id(client_id: u32) -> Self {
        Self::from_client_id(u64::from(client_id.max(1)))
    }

    fn from_client_id(client_id: u64) -> Self {
        let options = Options {
            client_id,
            offset_kind: OffsetKind::Bytes,
            skip_gc: false,
            ..Options::default()
        };
        let doc = Doc::with_options(options);
        let dbml = doc.get_or_insert_text(DOC_TEXT_DBML);
        let layout_tables = doc.get_or_insert_map(DOC_MAP_LAYOUT_TABLES);
        let layout_groups = doc.get_or_insert_map(DOC_MAP_LAYOUT_GROUPS);
        Self {
            doc,
            dbml,
            layout_tables,
            layout_groups,
        }
    }

    /// Seeds a new `CollabDoc` from initial disk state.
    ///
    /// **Host-Only Seeding Invariant:** Only the room `Host` should call this constructor.
    ///
    /// O texto é semeado com EOL normalizado para LF ([`normalize_eol`]).
    ///
    /// # Errors
    ///
    /// Returns an error if OS entropy fails or initial coordinates are non-finite.
    pub fn from_initial(
        initial_dbml: &str,
        initial_layout: &SidecarLayoutSnapshot,
    ) -> Result<Self, CollabError> {
        let collab = Self::new_empty()?;
        collab.seed_initial(initial_dbml, initial_layout)?;
        Ok(collab)
    }

    fn seed_initial(
        &self,
        initial_dbml: &str,
        initial_layout: &SidecarLayoutSnapshot,
    ) -> Result<(), CollabError> {
        let initial_dbml = normalize_eol(initial_dbml);
        let mut txn = self.doc.transact_mut_with(ORIGIN_LOCAL);
        if !initial_dbml.is_empty() {
            self.dbml.insert(&mut txn, 0, &initial_dbml);
        }
        for (table_key, pos) in &initial_layout.tables {
            validate_finite_pos(pos.x, pos.y)?;
            let key = format!("{KEY_PREFIX_POS}{table_key}");
            self.layout_tables
                .insert(&mut txn, key, pos_to_any(pos.x, pos.y));
        }
        for (table_key, color) in &initial_layout.colors {
            let key = format!("{KEY_PREFIX_COLOR}{table_key}");
            self.layout_tables.insert(&mut txn, key, color.as_str());
        }
        if !initial_layout.detail.default.is_full() {
            self.layout_tables.insert(
                &mut txn,
                KEY_DETAIL_DEFAULT,
                initial_layout.detail.default.as_str(),
            );
        }
        for (table_key, level) in &initial_layout.detail.tables {
            if *level != initial_layout.detail.default {
                let key = format!("{KEY_PREFIX_DETAIL}{table_key}");
                self.layout_tables.insert(&mut txn, key, level.as_str());
            }
        }
        for (group_key, group) in &initial_layout.groups {
            if let Some(color) = &group.color {
                let key = format!("{KEY_PREFIX_COLOR}{group_key}");
                self.layout_groups.insert(&mut txn, key, color.as_str());
            }
            if group.collapsed {
                let key = format!("{KEY_PREFIX_COLLAPSED}{group_key}");
                self.layout_groups.insert(&mut txn, key, true);
            }
        }
        Ok(())
    }

    /// Returns the current canonical `.dbml` source text.
    #[must_use]
    pub fn dbml_text(&self) -> String {
        let txn = self.doc.transact();
        self.dbml.get_string(&txn)
    }

    /// Applies a UTF-8 byte-offset patch (e.g. from `dbml-edit`) to `Y.Text("dbml")`
    /// and returns a raw `lib0` `SyncMessage::Update` payload.
    #[must_use]
    pub fn apply_text_patch(
        &self,
        start_byte: usize,
        end_byte: usize,
        new_text: &str,
        origin: &str,
    ) -> Vec<u8> {
        let current = self.dbml_text();
        let (start, end) = clamp_byte_range(&current, start_byte, end_byte);

        let mut txn = self.doc.transact_mut_with(origin);
        let len_to_remove = end.saturating_sub(start);
        if len_to_remove > 0 {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "DBML documents are bounded well below 4 GiB"
            )]
            self.dbml
                .remove_range(&mut txn, start as u32, len_to_remove as u32);
        }
        if !new_text.is_empty() {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "DBML documents are bounded well below 4 GiB"
            )]
            self.dbml.insert(&mut txn, start as u32, new_text);
        }
        encode_txn_update(&txn)
    }

    /// Computes a line-based Myers diff (`similar`) from the current CRDT text to `new_dbml`,
    /// applies the minimal deltas in a single [`ORIGIN_EXTERNAL_DISK`] transaction, and returns
    /// the raw `lib0` `SyncMessage::Update` bytes if any change occurred.
    ///
    /// `new_dbml` tem o EOL normalizado para LF antes do diff ([`normalize_eol`]).
    #[must_use]
    pub fn sync_external_source(&self, new_dbml: &str) -> Option<Vec<u8>> {
        let new_dbml = normalize_eol(new_dbml);
        let new_dbml = new_dbml.as_ref();
        let old_dbml = self.dbml_text();
        if old_dbml == new_dbml {
            return None;
        }

        let diff = TextDiff::from_lines(old_dbml.as_str(), new_dbml);
        let mut txn = self.doc.transact_mut_with(ORIGIN_EXTERNAL_DISK);
        let mut byte_cursor: usize = 0;

        for change in diff.iter_all_changes() {
            let chunk = change.value();
            match change.tag() {
                ChangeTag::Equal => {
                    byte_cursor += chunk.len();
                }
                ChangeTag::Delete => {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "DBML documents are bounded well below 4 GiB"
                    )]
                    self.dbml
                        .remove_range(&mut txn, byte_cursor as u32, chunk.len() as u32);
                }
                ChangeTag::Insert => {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "DBML documents are bounded well below 4 GiB"
                    )]
                    self.dbml.insert(&mut txn, byte_cursor as u32, chunk);
                    byte_cursor += chunk.len();
                }
            }
        }

        Some(encode_txn_update(&txn))
    }

    /// Sets `pos:<table_key>` atomically to `[x, y]` in `Y.Map("layout_tables")`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::NonFiniteCoordinate`] if `x` or `y` is non-finite.
    pub fn set_table_pos(
        &self,
        table_key: &str,
        x: f64,
        y: f64,
        origin: &str,
    ) -> Result<Vec<u8>, CollabError> {
        validate_finite_pos(x, y)?;
        let key = format!("{KEY_PREFIX_POS}{table_key}");
        let mut txn = self.doc.transact_mut_with(origin);
        self.layout_tables.insert(&mut txn, key, pos_to_any(x, y));
        Ok(encode_txn_update(&txn))
    }

    /// Sets or removes `color:<table_key>` in `Y.Map("layout_tables")`.
    #[must_use]
    pub fn set_table_color(&self, table_key: &str, color: Option<&str>, origin: &str) -> Vec<u8> {
        let key = format!("{KEY_PREFIX_COLOR}{table_key}");
        let mut txn = self.doc.transact_mut_with(origin);
        match color {
            Some(c) if !c.is_empty() => {
                self.layout_tables.insert(&mut txn, key, c);
            }
            _ => {
                self.layout_tables.remove(&mut txn, &key);
            }
        }
        encode_txn_update(&txn)
    }

    /// Sets or removes `detail_default` in `Y.Map("layout_tables")`.
    #[must_use]
    pub fn set_detail_default(&self, level: Option<schema::DetailLevel>, origin: &str) -> Vec<u8> {
        let mut txn = self.doc.transact_mut_with(origin);
        match level {
            Some(l) if !l.is_full() => {
                self.layout_tables
                    .insert(&mut txn, KEY_DETAIL_DEFAULT, l.as_str());
            }
            _ => {
                self.layout_tables.remove(&mut txn, KEY_DETAIL_DEFAULT);
            }
        }
        encode_txn_update(&txn)
    }

    /// Sets or removes `detail:<table_key>` in `Y.Map("layout_tables")`.
    #[must_use]
    pub fn set_table_detail(
        &self,
        table_key: &str,
        level: Option<schema::DetailLevel>,
        origin: &str,
    ) -> Vec<u8> {
        let key = format!("{KEY_PREFIX_DETAIL}{table_key}");
        let mut txn = self.doc.transact_mut_with(origin);
        match level {
            Some(l) => {
                self.layout_tables.insert(&mut txn, key, l.as_str());
            }
            None => {
                self.layout_tables.remove(&mut txn, &key);
            }
        }
        encode_txn_update(&txn)
    }

    /// Sets or removes `color:<group_key>` in `Y.Map("layout_groups")`.
    #[must_use]
    pub fn set_group_color(&self, group_key: &str, color: Option<&str>, origin: &str) -> Vec<u8> {
        let key = format!("{KEY_PREFIX_COLOR}{group_key}");
        let mut txn = self.doc.transact_mut_with(origin);
        match color {
            Some(c) if !c.is_empty() => {
                self.layout_groups.insert(&mut txn, key, c);
            }
            _ => {
                self.layout_groups.remove(&mut txn, &key);
            }
        }
        encode_txn_update(&txn)
    }

    /// Sets or removes `collapsed:<group_key>` in `Y.Map("layout_groups")`.
    ///
    /// Expanded is the default, so `collapsed = false` removes the key instead of storing
    /// `false` (absent and `false` read the same).
    #[must_use]
    pub fn set_group_collapsed(&self, group_key: &str, collapsed: bool, origin: &str) -> Vec<u8> {
        let key = format!("{KEY_PREFIX_COLLAPSED}{group_key}");
        let mut txn = self.doc.transact_mut_with(origin);
        if collapsed {
            self.layout_groups.insert(&mut txn, key, true);
        } else {
            self.layout_groups.remove(&mut txn, &key);
        }
        encode_txn_update(&txn)
    }

    /// Encodes a raw `lib0` `SyncMessage::SyncStep1` carrying this document's state vector.
    #[must_use]
    pub fn encode_sync_step1(&self) -> Vec<u8> {
        let txn = self.doc.transact();
        let sv = txn.state_vector();
        SyncMessage::SyncStep1(sv).encode_v1()
    }

    /// Processes a raw `lib0` `SyncMessage::SyncStep1` payload and produces the corresponding
    /// raw `lib0` `SyncMessage::SyncStep2` diff payload.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::YrsDecode`] or [`CollabError::UnexpectedSyncMessage`] if invalid.
    pub fn handle_sync_step1(&self, payload: &[u8]) -> Result<Vec<u8>, CollabError> {
        let msg =
            SyncMessage::decode_v1(payload).map_err(|e| CollabError::YrsDecode(e.to_string()))?;
        let SyncMessage::SyncStep1(remote_sv) = msg else {
            return Err(CollabError::UnexpectedSyncMessage(
                crate::constants::FRAME_SYNC_STEP1,
            ));
        };
        let txn = self.doc.transact();
        let diff = txn.encode_diff_v1(&remote_sv);
        Ok(SyncMessage::SyncStep2(diff).encode_v1())
    }

    /// Applies a raw `lib0` `SyncMessage::SyncStep2` or `SyncMessage::Update` payload under
    /// [`ORIGIN_REMOTE`] so observers never echo it back.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::YrsDecode`] or [`CollabError::UnexpectedSyncMessage`] if invalid.
    pub fn apply_sync_update(&self, payload: &[u8]) -> Result<(), CollabError> {
        self.apply_sync_message(payload).map(|_| ())
    }

    /// Igual a [`Self::apply_sync_update`], mas informa se a mensagem era `SyncStep2`
    /// (hidratação) ou um `Update` incremental.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::YrsDecode`] or [`CollabError::UnexpectedSyncMessage`] if invalid.
    pub fn apply_sync_message(&self, payload: &[u8]) -> Result<AppliedSync, CollabError> {
        let msg =
            SyncMessage::decode_v1(payload).map_err(|e| CollabError::YrsDecode(e.to_string()))?;
        let (kind, update_bytes) = match msg {
            SyncMessage::SyncStep2(bytes) => (AppliedSync::Step2, bytes),
            SyncMessage::Update(bytes) => (AppliedSync::Update, bytes),
            SyncMessage::SyncStep1(_) => {
                return Err(CollabError::UnexpectedSyncMessage(
                    crate::constants::FRAME_SYNC_UPDATE,
                ));
            }
        };
        let update =
            Update::decode_v1(&update_bytes).map_err(|e| CollabError::YrsDecode(e.to_string()))?;
        let mut txn = self.doc.transact_mut_with(ORIGIN_REMOTE);
        txn.apply_update(update)
            .map_err(|e| CollabError::YrsDecode(e.to_string()))?;
        Ok(kind)
    }

    /// Exports all table positions, table colors, and group metadata into a deterministic
    /// `BTreeMap`-backed [`SidecarLayoutSnapshot`].
    #[must_use]
    pub fn export_layout(&self) -> SidecarLayoutSnapshot {
        let txn = self.doc.transact();
        let mut snapshot = SidecarLayoutSnapshot::default();
        collect_table_layout(&txn, &self.layout_tables, &mut snapshot);
        collect_group_layout(&txn, &self.layout_groups, &mut snapshot);
        snapshot
    }
}

fn collect_table_layout(
    txn: &yrs::Transaction<'_>,
    map: &MapRef,
    snapshot: &mut SidecarLayoutSnapshot,
) {
    for (key, value) in map.iter(txn) {
        if let Some(table_key) = key.strip_prefix(KEY_PREFIX_POS)
            && let Some(pos) = extract_pos(&value)
        {
            snapshot.tables.insert(table_key.to_string(), pos);
        } else if let Some(table_key) = key.strip_prefix(KEY_PREFIX_COLOR)
            && let yrs::Out::Any(Any::String(ref color)) = value
        {
            snapshot
                .colors
                .insert(table_key.to_string(), color.to_string());
        } else if key == KEY_DETAIL_DEFAULT
            && let yrs::Out::Any(Any::String(ref raw)) = value
            && let Some(level) = schema::DetailLevel::parse(raw.as_ref())
        {
            snapshot.detail.default = level;
        } else if let Some(table_key) = key.strip_prefix(KEY_PREFIX_DETAIL)
            && let yrs::Out::Any(Any::String(ref raw)) = value
            && let Some(level) = schema::DetailLevel::parse(raw.as_ref())
        {
            snapshot.detail.tables.insert(table_key.to_string(), level);
        }
    }
    snapshot.detail.normalize();
}

fn collect_group_layout(
    txn: &yrs::Transaction<'_>,
    map: &MapRef,
    snapshot: &mut SidecarLayoutSnapshot,
) {
    for (key, value) in map.iter(txn) {
        if let Some(group_key) = key.strip_prefix(KEY_PREFIX_COLOR)
            && let yrs::Out::Any(Any::String(color)) = value
        {
            snapshot
                .groups
                .entry(group_key.to_string())
                .or_default()
                .color = Some(color.to_string());
        } else if let Some(group_key) = key.strip_prefix(KEY_PREFIX_COLLAPSED)
            && let yrs::Out::Any(Any::Bool(collapsed)) = value
        {
            snapshot
                .groups
                .entry(group_key.to_string())
                .or_default()
                .collapsed = collapsed;
        }
    }
    // entrada sem cor e sem recolhimento não ocupa o sidecar (`collapsed: false` é o padrão)
    snapshot
        .groups
        .retain(|_, group| *group != GroupLayout::default());
}

fn extract_pos(value: &yrs::Out) -> Option<TablePos> {
    let yrs::Out::Any(Any::Array(items)) = value else {
        return None;
    };
    if items.len() != 2 {
        return None;
    }
    let x = any_to_f64(&items[0])?;
    let y = any_to_f64(&items[1])?;
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    Some(TablePos { x, y })
}

fn any_to_f64(any: &Any) -> Option<f64> {
    match any {
        Any::Number(n) => Some(*n),
        #[expect(
            clippy::cast_precision_loss,
            reason = "Yjs JSON integers represent finite canvas coordinates"
        )]
        Any::BigInt(n) => Some(*n as f64),
        _ => None,
    }
}

fn pos_to_any(x: f64, y: f64) -> Any {
    Any::Array(vec![Any::Number(round_2dp(x)), Any::Number(round_2dp(y))].into())
}

fn round_2dp(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn validate_finite_pos(x: f64, y: f64) -> Result<(), CollabError> {
    if !x.is_finite() || !y.is_finite() {
        return Err(CollabError::NonFiniteCoordinate("table_pos"));
    }
    Ok(())
}

fn clamp_byte_range(text: &str, start_byte: usize, end_byte: usize) -> (usize, usize) {
    let mut s = start_byte.min(text.len());
    let mut e = end_byte.min(text.len());
    while s > 0 && !text.is_char_boundary(s) {
        s -= 1;
    }
    while e > 0 && !text.is_char_boundary(e) {
        e -= 1;
    }
    if s > e {
        std::mem::swap(&mut s, &mut e);
    }
    (s, e)
}

fn encode_txn_update(txn: &yrs::TransactionMut<'_>) -> Vec<u8> {
    let update = txn.encode_update_v1();
    SyncMessage::Update(update).encode_v1()
}
