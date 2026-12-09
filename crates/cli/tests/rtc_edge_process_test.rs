#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `dbml rtc-edge` como processo real: segredos só por stdin, porta anunciada no stdout e saída
//! quando o stdin fecha (a extensão morreu), em até `RTC_SHUTDOWN_GRACE_MS`.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use collab::constants::RTC_SHUTDOWN_GRACE_MS;
use serde_json::{Value, json};

const EDGE_TOKEN: &str = "edge-token-0123456789-abcdef";
/// Folga de CI além do prazo de encerramento do protocolo.
const EXIT_SLACK_MS: u64 = 1_500;
const EXIT_POLL_MS: u64 = 20;

fn spawn_edge() -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_dbml"))
        .arg("rtc-edge")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn dbml rtc-edge")
}

#[test]
fn announces_the_port_on_stdout_and_exits_when_stdin_closes() {
    let mut child = spawn_edge();
    let mut stdin = child.stdin.take().expect("stdin");
    let config = json!({
        "mode": "guest",
        "edge_token": EDGE_TOKEN,
        "ws_url": "ws://127.0.0.1:1/ws/room/x",
        "room_id": "x",
        "stun_servers": [],
    });
    writeln!(stdin, "{config}").expect("config");
    stdin.flush().expect("flush");

    let mut lines = BufReader::new(child.stdout.take().expect("stdout")).lines();
    let line = lines.next().expect("linha").expect("io");
    let event: Value = serde_json::from_str(&line).expect("o stdout só tem JSON");
    assert_eq!(event["event"], "listening");
    assert!(event["port"].as_u64().is_some_and(|p| p > 0));
    assert_eq!(event["mode"], "guest");

    // A extensão morreu: o pipe do stdin fecha.
    drop(stdin);
    let started = Instant::now();
    let deadline = Duration::from_millis(RTC_SHUTDOWN_GRACE_MS + EXIT_SLACK_MS);
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait") {
            break status;
        }
        assert!(
            started.elapsed() < deadline,
            "o edge não encerrou após o EOF"
        );
        std::thread::sleep(Duration::from_millis(EXIT_POLL_MS));
    };
    assert!(status.success());
}

#[test]
fn does_not_accept_secrets_by_argv() {
    let output = Command::new(env!("CARGO_BIN_EXE_dbml"))
        .args(["rtc-edge", "--edge-token", EDGE_TOKEN])
        .stdin(Stdio::null())
        .output()
        .expect("run");
    assert!(!output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "");
}

#[test]
fn invalid_config_exits_with_failure_and_an_error_event() {
    let mut child = spawn_edge();
    let mut stdin = child.stdin.take().expect("stdin");
    writeln!(stdin, "isto não é json").expect("config");
    stdin.flush().expect("flush");
    let mut lines = BufReader::new(child.stdout.take().expect("stdout")).lines();
    let event: Value = serde_json::from_str(&lines.next().expect("linha").expect("io")).unwrap();
    assert_eq!(event["event"], "error");
    assert_eq!(event["code"], "bad_config");
    let status = child.wait().expect("wait");
    assert!(!status.success());
}
