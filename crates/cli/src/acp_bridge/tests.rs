#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

use super::*;

const WAIT: Duration = Duration::from_secs(10);

/// Bridge em memória: devolve o que a extensão escreve (stdin) e lê (stdout).
fn start() -> (
    DuplexStream,
    tokio::io::Lines<BufReader<DuplexStream>>,
    tokio::task::JoinHandle<anyhow::Result<()>>,
) {
    let (stdin_ext, stdin_bridge) = tokio::io::duplex(1 << 16);
    let (stdout_bridge, stdout_ext) = tokio::io::duplex(1 << 16);
    let task = tokio::spawn(run(
        BufReader::new(stdin_bridge),
        stdout_bridge,
        std::env::temp_dir(),
    ));
    (stdin_ext, BufReader::new(stdout_ext).lines(), task)
}

async fn next_json(lines: &mut tokio::io::Lines<BufReader<DuplexStream>>) -> Value {
    let line = tokio::time::timeout(WAIT, lines.next_line())
        .await
        .expect("a linha não chegou")
        .unwrap()
        .expect("stdout fechou");
    serde_json::from_str(&line).expect("o stdout só tem JSON")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_that_is_neither_command_nor_reply_becomes_an_error_event() {
    let (mut stdin, mut lines, task) = start();
    stdin.write_all(b"isto nao e json\n").await.unwrap();
    let event = next_json(&mut lines).await;
    assert_eq!(event["type"], "error");
    assert!(
        event["message"]
            .as_str()
            .unwrap()
            .starts_with(ACP_BRIDGE_BAD_LINE),
        "{event}"
    );
    drop(stdin);
    tokio::time::timeout(WAIT, task)
        .await
        .expect("o bridge não encerrou no EOF")
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_without_a_session_answers_disconnected() {
    let (mut stdin, mut lines, _task) = start();
    stdin
        .write_all(b"{\"type\":\"cancelTurn\"}\n")
        .await
        .unwrap();
    let event = next_json(&mut lines).await;
    assert_eq!(event["type"], "error");
    assert!(event["message"].as_str().unwrap().contains("disconnected"));
}

/// Hooks isolados: o teste faz o papel da extensão lendo `out` e respondendo pelo `dispatch`.
struct Harness {
    hooks: Arc<BridgeFileHooks>,
    out: tokio_mpsc::UnboundedReceiver<String>,
    pending: Arc<Pending>,
    ctx: AcpContext,
    commands: tokio_mpsc::UnboundedSender<AgentCommand>,
}

fn harness(timeout: Duration) -> Harness {
    let (out_tx, out) = tokio_mpsc::unbounded_channel();
    let pending = Arc::new(Pending::default());
    let hooks = Arc::new(BridgeFileHooks {
        out: out_tx,
        pending: Arc::clone(&pending),
        next_id: AtomicU64::new(1),
        timeout,
    });
    let (commands, _rx) = tokio_mpsc::unbounded_channel();
    let ctx = AcpContext {
        hooks: Arc::clone(&hooks) as Arc<dyn WorkspaceFileHooks>,
        root: std::env::temp_dir(),
        emit: Arc::new(|_| {}),
    };
    Harness {
        hooks,
        out,
        pending,
        ctx,
        commands,
    }
}

impl Harness {
    fn reply(&self, value: &Value) {
        dispatch(&value.to_string(), &self.pending, &self.commands, &self.ctx);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_agent_reads_the_open_buffer_through_the_extension() {
    let mut h = harness(Duration::from_secs(10));
    let hooks = Arc::clone(&h.hooks);
    let read = tokio::spawn(async move { hooks.read_text_file(Path::new("/w/a.dbml")) });
    let request: Value = serde_json::from_str(&h.out.recv().await.unwrap()).unwrap();
    assert_eq!(request["type"], "fsRead");
    assert_eq!(request["path"], "/w/a.dbml");
    h.reply(&json!({"type": "fsReadResult", "id": request["id"], "content": "buffer"}));
    assert_eq!(read.await.unwrap().unwrap().as_deref(), Some("buffer"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_file_falls_back_to_the_disk() {
    let mut h = harness(Duration::from_secs(10));
    let hooks = Arc::clone(&h.hooks);
    let read = tokio::spawn(async move { hooks.read_text_file(Path::new("/w/a.dbml")) });
    let request: Value = serde_json::from_str(&h.out.recv().await.unwrap()).unwrap();
    h.reply(&json!({"type": "fsReadResult", "id": request["id"], "content": null}));
    assert_eq!(read.await.unwrap().unwrap(), None);

    let hooks = Arc::clone(&h.hooks);
    let write = tokio::spawn(async move { hooks.write_text_file(Path::new("/w/b.dbml"), "x") });
    let request: Value = serde_json::from_str(&h.out.recv().await.unwrap()).unwrap();
    assert_eq!(request["type"], "fsWrite");
    assert_eq!(request["content"], "x");
    h.reply(&json!({"type": "fsWriteResult", "id": request["id"], "handled": false}));
    assert!(!write.await.unwrap().unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_applied_by_the_extension_is_reported_as_handled() {
    let mut h = harness(Duration::from_secs(10));
    let hooks = Arc::clone(&h.hooks);
    let write = tokio::spawn(async move { hooks.write_text_file(Path::new("/w/a.dbml"), "novo") });
    let request: Value = serde_json::from_str(&h.out.recv().await.unwrap()).unwrap();
    h.reply(&json!({"type": "fsWriteResult", "id": request["id"], "handled": true}));
    assert!(write.await.unwrap().unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_error_from_the_extension_reaches_the_agent() {
    let mut h = harness(Duration::from_secs(10));
    let hooks = Arc::clone(&h.hooks);
    let write = tokio::spawn(async move { hooks.write_text_file(Path::new("/w/a.dbml"), "x") });
    let request: Value = serde_json::from_str(&h.out.recv().await.unwrap()).unwrap();
    h.reply(&json!({"type": "fsWriteResult", "id": request["id"], "error": "somente leitura"}));
    let err = write.await.unwrap().unwrap_err();
    assert!(err.to_string().contains("somente leitura"), "{err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_answer_fails_the_request_instead_of_hanging() {
    let h = harness(Duration::from_millis(50));
    let hooks = Arc::clone(&h.hooks);
    let err = tokio::spawn(async move { hooks.read_text_file(Path::new("/w/a.dbml")) })
        .await
        .unwrap()
        .unwrap_err();
    assert!(err.to_string().contains(ACP_BRIDGE_FS_UNANSWERED), "{err}");
    assert!(h.pending.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn windows_verbatim_prefix_is_not_sent_to_the_extension() {
    let mut h = harness(Duration::from_millis(50));
    let hooks = Arc::clone(&h.hooks);
    let _ = tokio::spawn(async move {
        let _ = hooks.read_text_file(Path::new(r"\\?\C:\w\a.dbml"));
    })
    .await;
    let request: Value = serde_json::from_str(&h.out.recv().await.unwrap()).unwrap();
    assert!(
        request["path"].as_str().unwrap().starts_with(r"C:\w") || !cfg!(windows),
        "{request}"
    );
}
