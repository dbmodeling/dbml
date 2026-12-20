#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `dbml acp-bridge` como processo real, com um agente ACP falso: lista agentes, conecta, repassa o
//! pedido de permissão e faz a ponte de leitura e escrita de arquivo pela "extensão" (este teste).
//!
//! Sem o harness do libtest (`harness = false`): o agente falso é este mesmo executável, iniciado
//! com `DBML_FAKE_ACP_AGENT` no ambiente do perfil, e o stdout dele só pode ter JSON-RPC.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const FAKE_AGENT_ENV: &str = "DBML_FAKE_ACP_AGENT";
const BUFFER_TEXT: &str = "Table do_editor { id int }\n";
const AGENT_TEXT: &str = "Table do_agente { id int }\n";
/// Listar agentes consulta o registry pela rede (10 s por origem) antes de cair no que há local.
const LIST_WAIT: Duration = Duration::from_secs(60);
const WAIT: Duration = Duration::from_secs(30);
/// Prazo para o processo sair depois do EOF no stdin.
const EXIT_WAIT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(20);

fn main() {
    if std::env::var_os(FAKE_AGENT_ENV).is_some() {
        fake_agent();
        return;
    }
    let tests: [(&str, fn()); 3] = [
        ("lists_agents", lists_agents),
        (
            "connects_and_bridges_permission_and_files",
            connects_and_bridges_permission_and_files,
        ),
        ("exits_when_stdin_closes", exits_when_stdin_closes),
    ];
    for (name, test) in tests {
        print!("test {name} ... ");
        std::io::stdout().flush().unwrap();
        test();
        println!("ok");
    }
}

// ---- lado da extensão ----

struct Bridge {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<Value>,
}

fn spawn_bridge(root: &Path) -> Bridge {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dbml"))
        .args(["acp-bridge", "--root"])
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn dbml acp-bridge");
    let stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let value: Value = serde_json::from_str(&line)
                .unwrap_or_else(|err| panic!("o stdout só pode ter JSON ({err}): {line}"));
            if tx.send(value).is_err() {
                break;
            }
        }
    });
    Bridge {
        child,
        stdin,
        lines,
    }
}

impl Bridge {
    fn send(&mut self, value: &Value) {
        writeln!(self.stdin, "{value}").expect("stdin do bridge");
        self.stdin.flush().expect("flush");
    }

    /// Próxima linha que satisfaz `wanted`, descartando as outras (eventos de estado etc.).
    fn wait_for(&self, wait: Duration, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self
                .lines
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("não chegou: {what}"));
            if wanted(&line) {
                return line;
            }
            assert!(line["type"] != "error", "erro inesperado: {line}");
        }
    }

    fn wait_type(&self, kind: &str) -> Value {
        self.wait_for(WAIT, kind, |v| v["type"] == kind)
    }

    fn close_and_wait_exit(mut self) -> std::process::ExitStatus {
        drop(self.stdin);
        let deadline = Instant::now() + EXIT_WAIT;
        loop {
            if let Some(status) = self.child.try_wait().expect("wait") {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "o bridge não encerrou depois do EOF"
            );
            std::thread::sleep(POLL);
        }
    }
}

fn fake_profile() -> Value {
    let exe = std::env::current_exe().expect("current_exe");
    json!({
        "label": "Agente falso",
        "command": exe,
        "env": { FAKE_AGENT_ENV: "1" },
    })
}

fn workspace() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("schema.dbml"),
        "Table no_disco { id int }\n",
    )
    .unwrap();
    dir
}

fn lists_agents() {
    let dir = workspace();
    let mut bridge = spawn_bridge(dir.path());
    bridge.send(&json!({"type": "listAgents"}));
    let event = bridge.wait_for(LIST_WAIT, "agentsUpdated", |v| v["type"] == "agentsUpdated");
    assert!(event["agents"].is_array(), "{event}");
    assert!(bridge.close_and_wait_exit().success());
}

fn connects_and_bridges_permission_and_files() {
    let dir = workspace();
    let mut bridge = spawn_bridge(dir.path());
    bridge.send(&json!({"type": "connect", "profile": fake_profile()}));
    let ready = bridge.wait_for(WAIT, "ready", |v| {
        v["type"] == "stateChanged" && v["state"] == "ready"
    });
    assert_eq!(ready["agentName"], "fake-agent");

    bridge.send(&json!({"type": "sendPrompt", "text": "oi"}));

    // O agente pede permissão: o bridge repassa e a extensão responde.
    let permission = bridge.wait_type("permissionRequested");
    assert_eq!(permission["title"], "Gravar schema.dbml");
    bridge.send(&json!({
        "type": "resolvePermission",
        "requestId": permission["requestId"],
        "decision": {"outcome": "selected", "optionId": "allow-once"},
    }));

    // Leitura: serve o buffer aberto, não o disco.
    let read = bridge.wait_type("fsRead");
    assert!(read["path"].as_str().unwrap().ends_with("schema.dbml"));
    bridge.send(&json!({"type": "fsReadResult", "id": read["id"], "content": BUFFER_TEXT}));

    // Escrita: a extensão aplica no buffer (WorkspaceEdit) e confirma; o disco não muda.
    let write = bridge.wait_type("fsWrite");
    assert_eq!(write["content"], AGENT_TEXT);
    bridge.send(&json!({"type": "fsWriteResult", "id": write["id"], "handled": true}));

    let delta = bridge.wait_type("textDelta");
    assert_eq!(delta["text"], format!("leu: {BUFFER_TEXT}"));
    let done = bridge.wait_type("turnCompleted");
    assert_eq!(done["stopReason"], "end_turn");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("schema.dbml")).unwrap(),
        "Table no_disco { id int }\n"
    );
    assert!(bridge.close_and_wait_exit().success());
}

fn exits_when_stdin_closes() {
    let dir = workspace();
    let bridge = spawn_bridge(dir.path());
    assert!(bridge.close_and_wait_exit().success());
}

// ---- agente ACP falso (JSON-RPC por linha, só `std` + `serde_json`) ----

fn fake_agent() {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut out = std::io::stdout();
    let mut send = |value: Value| {
        writeln!(out, "{value}").unwrap();
        out.flush().unwrap();
    };
    let mut cwd = String::new();
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line).unwrap() == 0 {
            return;
        }
        let msg: Value = serde_json::from_str(line.trim()).unwrap();
        let id = msg["id"].clone();
        match msg["method"].as_str() {
            Some("initialize") => send(json!({"jsonrpc": "2.0", "id": id, "result": {
                "protocolVersion": 1,
                "agentCapabilities": {},
                "agentInfo": {"name": "fake-agent", "version": "0.1.0"},
                "authMethods": [],
            }})),
            Some("session/new") => {
                msg["params"]["cwd"].as_str().unwrap().clone_into(&mut cwd);
                send(json!({"jsonrpc": "2.0", "id": id, "result": {"sessionId": "s1"}}));
            }
            Some("session/prompt") => {
                let target = Path::new(&cwd).join("schema.dbml");
                let target = target.to_string_lossy();
                let permission = ask(
                    &mut input,
                    &mut send,
                    "session/request_permission",
                    &json!({
                        "sessionId": "s1",
                        "toolCall": {"toolCallId": "t1", "title": "Gravar schema.dbml"},
                        "options": [{"optionId": "allow-once", "name": "Permitir", "kind": "allow_once"}],
                    }),
                );
                assert_eq!(permission["outcome"]["optionId"], "allow-once");
                let read = ask(
                    &mut input,
                    &mut send,
                    "fs/read_text_file",
                    &json!({"sessionId": "s1", "path": target}),
                );
                ask(
                    &mut input,
                    &mut send,
                    "fs/write_text_file",
                    &json!({"sessionId": "s1", "path": target, "content": AGENT_TEXT}),
                );
                send(
                    json!({"jsonrpc": "2.0", "method": "session/update", "params": {
                        "sessionId": "s1",
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": {"type": "text", "text": format!("leu: {}", read["content"].as_str().unwrap())},
                        },
                    }}),
                );
                send(json!({"jsonrpc": "2.0", "id": id, "result": {"stopReason": "end_turn"}}));
            }
            _ => {}
        }
    }
}

/// Pedido do agente ao cliente: envia e espera a resposta com o mesmo id.
fn ask(
    input: &mut impl BufRead,
    send: &mut impl FnMut(Value),
    method: &str,
    params: &Value,
) -> Value {
    const ASK_ID: u64 = 9_001;
    send(json!({"jsonrpc": "2.0", "id": ASK_ID, "method": method, "params": params}));
    let mut line = String::new();
    loop {
        line.clear();
        assert!(input.read_line(&mut line).unwrap() > 0, "cliente fechou");
        let msg: Value = serde_json::from_str(line.trim()).unwrap();
        if msg["id"] == ASK_ID && msg.get("method").is_none() {
            assert!(msg.get("error").is_none(), "{msg}");
            return msg["result"].clone();
        }
    }
}
