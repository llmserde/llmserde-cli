#![cfg(feature = "openai-responses")]

use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpListener,
    process::{Command, Output},
    thread,
    time::Duration,
};

fn execute(body: &str, stream: bool) -> (Output, Value) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let body = body.to_owned();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            socket.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap().to_lowercase();
        assert!(head.starts_with("post /v1/responses "));
        assert!(head.contains("authorization: bearer test-key"));
        let len: usize = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .unwrap()
            .parse()
            .unwrap();
        let mut request = vec![0; len];
        socket.read_exact(&mut request).unwrap();
        let content_type = if stream {
            "text/event-stream"
        } else {
            "application/json"
        };
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        serde_json::from_slice(&request).unwrap()
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("request.json");
    std::fs::write(
        &path,
        r#"{"model":"test","input":"ping","stream":true,"tools":[{"type":"web_search"}]}"#,
    )
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_llmserde-cli"));
    command
        .args(["responses", "--request"])
        .arg(path)
        .args([
            "--base-url",
            &format!("http://{address}/v1"),
            "--api-key-env",
            "LLMSERDE_TEST_KEY",
            "--timeout-secs",
            "3",
        ])
        .env("LLMSERDE_TEST_KEY", "test-key");
    if stream {
        command.arg("--stream");
    }
    let output = command.output().unwrap();
    (output, server.join().unwrap())
}

#[test]
fn native_request_and_full_output_survive_the_cli() {
    let response = json!({"id":"resp_1","status":"completed","output":[{"type":"web_search_call","id":"ws_1","status":"completed"}]});
    let (output, request) = execute(&response.to_string(), false);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed["output"], response["output"]);
    assert_eq!(request["tools"], json!([{"type":"web_search"}]));
    assert_eq!(request["stream"], false);
}

#[test]
fn stream_preserves_terminal_failure_and_exits_four() {
    let event = json!({"type":"response.failed","sequence_number":1,"response":{"id":"resp_1","error":{"code":"server_error","message":"failed"},"output":[]}});
    let (output, request) = execute(&format!("data: {event}\n\n"), true);
    assert_eq!(output.status.code(), Some(4));
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed["response"]["error"], event["response"]["error"]);
    assert_eq!(request["stream"], true);
}

#[test]
fn truncated_stream_is_not_a_successful_command() {
    let (output, _) = execute(
        "data: {\"type\":\"response.future\",\"payload\":42}\n\n",
        true,
    );
    assert_eq!(output.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&output.stderr).contains("terminal"));
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed["payload"], 42);
}
