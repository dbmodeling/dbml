//! #261: a gravação feita pela aba do dono (`/ws` clássico: patch + gravação adiada) entra no
//! `CollabDoc` da sala e chega aos convidados, sem eco nem duplicação.

use std::sync::Arc;
use std::time::Instant;

use collab::constants::{FRAME_SYNC_UPDATE, ORIGIN_LOCAL};
use collab::{
    CollabDoc, DecodedFrame, InviteLink, NonceGenerator, RoomKey, SidecarLayoutSnapshot,
    decode_frame, encode_data_frame,
};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{RwLock, broadcast};
use tokio_tungstenite::tungstenite::Message as WsMsg;

use super::tests::{
    POLL_INTERVAL, RECV_TIMEOUT, TestWs, WATCHER_QUIET, WATCHER_REACT_TIMEOUT, connect_and_hello,
    hydrate_peer, spawn_relay_server,
};
use crate::room::RoomHub;
use crate::state::{AppState, DocState, INITIAL_VERSION, compute_hash};

const INITIAL: &str = "Table users {\n  id int [pk]\n}\n";
const OWNER_TABLE: &str = "Table faturas {\n  id int [pk]\n}\n\n";
const OWNER_MARKER: &str = "Table faturas";
const GUEST_NOTE: &str = "// nota do convidado\n";

struct Scenario {
    _dir: tempfile::TempDir,
    dbml_path: std::path::PathBuf,
    state: AppState,
    hub: RoomHub,
    room_id: String,
    room_key: RoomKey,
    nonces: NonceGenerator,
    editor_ws: TestWs,
    editor_doc: CollabDoc,
}

impl Scenario {
    async fn start() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let dbml_path = dir.path().join("schema.dbml");
        let layout_path = dir.path().join("schema.dbml.layout.json");
        tokio::fs::write(&dbml_path, INITIAL).await.expect("write");

        let hub = RoomHub::default();
        let (changes_tx, _) = broadcast::channel(16);
        let state = AppState {
            token: "t".into(),
            public_demo: false,
            max_ws_connections: 8,
            target_path: dbml_path.clone(),
            project_dir: Some(dir.path().to_path_buf()),
            doc: Arc::new(RwLock::new(DocState {
                file_path: dbml_path.clone(),
                layout_path: layout_path.clone(),
                content: INITIAL.into(),
                layout: None,
                last_saved_hash: compute_hash(INITIAL),
                dirty: false,
                flush_scheduled: false,
                version: INITIAL_VERSION,
            })),
            tx: changes_tx,
            lifecycle: Arc::default(),
            rooms: hub.clone(),
            connections: crate::connections::ConnectionsRuntime::new(),
        };
        crate::watcher::start_file_watcher(state.clone()).expect("watcher");

        let info = hub
            .start_host_room(
                "http://127.0.0.1:0",
                INITIAL,
                &SidecarLayoutSnapshot::default(),
                dbml_path.clone(),
                layout_path,
                None,
            )
            .expect("start host room");
        let editor_link = InviteLink::parse(&info.editor_url).expect("editor link");
        let room_key = RoomKey::from_base64url(&info.key).expect("room key");
        let addr = spawn_relay_server(hub.clone()).await;
        let (mut editor_ws, _) =
            connect_and_hello(addr, &info.room_id, &editor_link.token, "Convidado").await;
        let nonces = NonceGenerator::new().expect("nonces");
        let editor_doc = hydrate_peer(&mut editor_ws, &info.room_id, &room_key, &nonces).await;
        Self {
            _dir: dir,
            dbml_path,
            state,
            hub,
            room_id: info.room_id,
            room_key,
            nonces,
            editor_ws,
            editor_doc,
        }
    }

    /// Edição da aba do dono: o mesmo caminho do `/ws` clássico (`apply_patch` + gravação adiada).
    async fn owner_patch(&self, start: usize, end: usize, new_text: &str) {
        let (file, version, source) = {
            let doc = self.state.doc.read().await;
            (
                doc.file_path.to_string_lossy().into_owned(),
                doc.version,
                doc.content.clone(),
            )
        };
        self.state
            .apply_patch(&file, version, &source, start, end, new_text)
            .await
            .expect("patch do dono");
    }

    /// Lê quadros do convidado até a condição valer sobre o texto do documento dele.
    async fn editor_waits(&mut self, what: &str, done: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + WATCHER_REACT_TIMEOUT;
        while !done(&self.editor_doc.dbml_text()) {
            assert!(Instant::now() < deadline, "convidado não viu: {what}");
            let Ok(Some(Ok(WsMsg::Binary(bytes)))) =
                tokio::time::timeout(RECV_TIMEOUT, self.editor_ws.next()).await
            else {
                continue;
            };
            if let Ok(DecodedFrame::SyncUpdate(update)) =
                decode_frame(&bytes, &self.room_id, Some(&self.room_key))
            {
                self.editor_doc.apply_sync_update(&update).expect("apply");
            }
        }
    }

    async fn guest_edit(&mut self, start: usize, end: usize, text: &str) {
        let update = self
            .editor_doc
            .apply_text_patch(start, end, text, ORIGIN_LOCAL);
        let frame = encode_data_frame(
            FRAME_SYNC_UPDATE,
            &self.room_id,
            &update,
            Some(&self.room_key),
            &self.nonces,
        )
        .expect("frame");
        self.editor_ws
            .send(WsMsg::Binary(frame.into()))
            .await
            .expect("send");
    }

    async fn disk_waits(&self, what: &str, done: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + WATCHER_REACT_TIMEOUT;
        loop {
            let on_disk = tokio::fs::read_to_string(&self.dbml_path)
                .await
                .expect("read");
            if done(&on_disk) {
                return on_disk;
            }
            assert!(Instant::now() < deadline, "disco sem: {what}");
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    async fn owner_content_waits(&self, what: &str, done: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + WATCHER_REACT_TIMEOUT;
        loop {
            if done(&self.state.doc.read().await.content) {
                return;
            }
            assert!(Instant::now() < deadline, "aba do dono sem: {what}");
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

/// Dono → convidado → dono, sem duplicar em nenhum dos três (aba, sala e arquivo).
#[tokio::test]
async fn owner_tab_write_reaches_guest_and_round_trips_without_echo() {
    let mut sc = Scenario::start().await;

    // 1) dono cria `faturas` na aba dele → o convidado vê.
    sc.owner_patch(0, 0, OWNER_TABLE).await;
    sc.editor_waits("a tabela do dono", |t| t.contains(OWNER_MARKER))
        .await;
    let on_disk = sc
        .disk_waits("a tabela do dono", |t| t.contains(OWNER_MARKER))
        .await;
    assert_eq!(count(&on_disk, OWNER_MARKER), 1);

    // 2) convidado responde → chega à aba do dono e ao arquivo.
    let end = sc.editor_doc.dbml_text().len();
    sc.guest_edit(end, end, GUEST_NOTE).await;
    sc.owner_content_waits("a nota do convidado", |t| t.contains(GUEST_NOTE))
        .await;
    sc.disk_waits("a nota do convidado", |t| t.contains(GUEST_NOTE))
        .await;

    // 3) nada ecoa nem duplica depois de assentar.
    tokio::time::sleep(WATCHER_QUIET).await;
    let on_disk = tokio::fs::read_to_string(&sc.dbml_path)
        .await
        .expect("read");
    let owner_content = sc.state.doc.read().await.content.clone();
    let guest_text = sc.editor_doc.dbml_text();
    assert_eq!(on_disk, owner_content, "aba do dono == arquivo");
    assert_eq!(count(&on_disk, OWNER_MARKER), 1);
    assert_eq!(count(&on_disk, GUEST_NOTE), 1);
    assert_eq!(count(&on_disk, "Table users"), 1);
    assert_eq!(count(&guest_text, OWNER_MARKER), 1);
    sc.hub.stop_room(&sc.room_id, "test done");
}

/// O dono desfaz uma edição do convidado e volta a um texto que a própria sala já gravou antes
/// (hash ainda no anel de escritas próprias): a gravação é do dono e entra na sala.
#[tokio::test]
async fn owner_write_matching_an_earlier_room_flush_still_reaches_guest() {
    let mut sc = Scenario::start().await;

    sc.owner_patch(0, 0, OWNER_TABLE).await;
    sc.editor_waits("a tabela do dono", |t| t.contains(OWNER_MARKER))
        .await;
    sc.disk_waits("a tabela do dono", |t| t.contains(OWNER_MARKER))
        .await;
    tokio::time::sleep(WATCHER_QUIET).await;

    let end = sc.editor_doc.dbml_text().len();
    sc.guest_edit(end, end, GUEST_NOTE).await;
    sc.owner_content_waits("a nota do convidado", |t| t.contains(GUEST_NOTE))
        .await;
    tokio::time::sleep(WATCHER_QUIET).await;

    // Dono apaga a nota do convidado: o texto volta ao que a sala já tinha gravado.
    let (start, stop) = {
        let doc = sc.state.doc.read().await;
        let at = doc.content.find(GUEST_NOTE).expect("nota");
        (at, at + GUEST_NOTE.len())
    };
    sc.owner_patch(start, stop, "").await;
    sc.editor_waits("a remoção da nota", |t| !t.contains(GUEST_NOTE))
        .await;
    let on_disk = sc
        .disk_waits("a remoção da nota", |t| !t.contains(GUEST_NOTE))
        .await;
    assert_eq!(count(&on_disk, OWNER_MARKER), 1);
    sc.hub.stop_room(&sc.room_id, "test done");
}
