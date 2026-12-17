//! Synthetic, bounded loopback checks; no model server or real credentials.
#![cfg(feature = "openai")]

use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn command(provider: &str, mode: &str, url: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_llmserde-cli"));
    command.env_clear().args([
        mode,
        "--provider",
        provider,
        "--model",
        "local-test",
        "--base-url",
        url,
        "--timeout",
        "3",
    ]);
    command.env("OPENAI_API_KEY", "WRONG_AMBIENT_KEY");
    command.env("LLMSERDE_OPENAI_API_KEY", "WRONG_PREFIXED_KEY");
    command
}

fn server(
    status: &str,
    body: String,
    streaming: bool,
) -> (String, thread::JoinHandle<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let content_type = if streaming {
        "text/event-stream"
    } else {
        "application/json"
    };
    let response = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let handle = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "CLI did not connect");
                    thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("accept: {e}"),
            }
        };
        socket
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut bytes = Vec::new();
        while !bytes.ends_with(b"\r\n\r\n") {
            assert!(bytes.len() < 65536);
            let mut byte = [0];
            socket.read_exact(&mut byte).unwrap();
            bytes.push(byte[0]);
        }
        let header = String::from_utf8(bytes).unwrap();
        let len: usize = header
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length: ")
                    .map(str::to_owned)
            })
            .unwrap()
            .parse()
            .unwrap();
        let mut request = vec![0; len];
        socket.read_exact(&mut request).unwrap();
        // Exercise byte fragmentation, including a split multibyte character.
        for piece in response.as_bytes().chunks(7) {
            if socket.write_all(piece).is_err() {
                break;
            }
        }
        (header, serde_json::from_slice(&request).unwrap())
    });
    (url, handle)
}

#[test]
fn hosted_openai_keeps_its_documented_credential_precedence() {
    let body = json!({"model":"local-test","choices":[{
        "index":0,"message":{"role":"assistant","content":"hello"},"finish_reason":"stop"}]});
    let (url, handle) = server("200 OK", body.to_string(), false);
    let output = command("openai", "chat", &url)
        .arg("hello")
        .output()
        .unwrap();
    assert!(output.status.success());
    let (header, _) = handle.join().unwrap();
    assert!(header.contains("Bearer WRONG_PREFIXED_KEY"));
    assert!(!header.contains("WRONG_AMBIENT_KEY"));
}

#[test]
fn explicit_authentication_and_unauthenticated_default_reach_the_same_route() {
    for provider in ["llama-cpp", "openai-compatible"] {
        for selected in [false, true] {
            let response = json!({"model":"local-test", "choices":[{
            "index":0,"message":{"role":"assistant","content":"hello"},"finish_reason":"stop"}]});
            let (url, handle) = server("200 OK", response.to_string(), false);
            let mut cmd = command(provider, "chat", &url);
            if selected {
                cmd.args(["--api-key-env", "LOCAL_KEY"])
                    .env("LOCAL_KEY", "LLAMA_SENTINEL");
            }
            let output = cmd.arg("hello").output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
            let (header, body) = handle.join().unwrap();
            assert!(header.starts_with("POST /v1/chat/completions "));
            assert_eq!(
                header.to_ascii_lowercase().contains("authorization:"),
                selected
            );
            if selected {
                assert!(header.contains("Bearer LLAMA_SENTINEL"));
            }
            assert!(!header.contains("WRONG_"));
            assert_eq!(body["model"], "local-test");
            assert_eq!(body["messages"], json!([{"role":"user","content":"hello"}]));
            assert_eq!(body["stream"], false);
        }
    }
}

#[test]
fn missing_empty_and_invalid_selected_credentials_fail_before_network_without_leaks() {
    for provider in ["llama-cpp", "openai-compatible"] {
        for key in [None, Some(""), Some("SECRET_SENTINEL\ninvalid")] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let url = format!("http://{}/v1", listener.local_addr().unwrap());
            for mode in ["chat", "stream", "preflight"] {
                let mut cmd = command(provider, mode, &url);
                cmd.args(["--api-key-env", "LOCAL_KEY"]);
                if let Some(key) = key {
                    cmd.env("LOCAL_KEY", key);
                }
                if mode != "preflight" {
                    cmd.arg("hello");
                }
                let output = cmd.output().unwrap();
                assert!(!output.status.success());
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
                assert!(!text.contains("SECRET_SENTINEL"));
                assert!(!text.contains("WRONG_"));
                if mode == "preflight" {
                    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
                    assert_eq!(result["network"], "not_run");
                    assert_eq!(
                        result["details"]["code"],
                        if key == Some("SECRET_SENTINEL\ninvalid") {
                            "invalid_configuration"
                        } else {
                            "missing_credential"
                        }
                    );
                } else {
                    assert_eq!(output.status.code(), Some(3));
                }
                assert_eq!(
                    listener.accept().unwrap_err().kind(),
                    std::io::ErrorKind::WouldBlock
                );
            }
        }
    }
}

#[test]
fn authenticated_stream_requires_terminal_and_http_success() {
    for provider in ["llama-cpp", "openai-compatible"] {
        let event = "data: {\"model\":\"local-test\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"héllo\"},\"finish_reason\":\"stop\"}]}\r\n\r\n";
        for (status, body, success) in [
            (
                "200 OK",
                format!(": keepalive\r\n\r\n{event}data: [DONE]\r\n\r\n"),
                true,
            ),
            ("200 OK", event.to_owned(), false),
            (
                "401 Unauthorized",
                json!({"error":{"message":"PRIVATE_PROVIDER_FIXTURE","type":"authentication_error"}})
                    .to_string(),
                false,
            ),
        ] {
            let (url, handle) = server(status, body, true);
            let output = command(provider, "stream", &url)
                .args(["--api-key-env", "LOCAL_KEY", "hello"])
                .env("LOCAL_KEY", "LLAMA_SENTINEL")
                .output()
                .unwrap();
            assert_eq!(
                output.status.success(),
                success,
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            if success {
                assert!(String::from_utf8_lossy(&output.stdout).contains("héllo"));
            } else {
                assert_eq!(output.status.code(), Some(4));
            }
            assert!(!String::from_utf8_lossy(&output.stderr).contains("PRIVATE_PROVIDER_FIXTURE"));
            assert!(!String::from_utf8_lossy(&output.stdout).contains("PRIVATE_PROVIDER_FIXTURE"));
            assert!(!String::from_utf8_lossy(&output.stderr).contains("LLAMA_SENTINEL"));
            assert!(handle.join().unwrap().0.contains("Bearer LLAMA_SENTINEL"));
        }
    }
}
