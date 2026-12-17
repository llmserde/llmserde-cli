#![cfg(feature = "openai")]
use std::{
    io::{Read, Write},
    net::TcpListener,
    process::Command,
};

#[test]
fn named_profile_uses_hf_token_and_explicit_model_over_real_http() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        let mut raw = Vec::new();
        while !raw.ends_with(b"\r\n\r\n") {
            let mut b = [0];
            socket.read_exact(&mut b).unwrap();
            raw.push(b[0]);
        }
        let headers = String::from_utf8(raw).unwrap();
        let len: usize = headers
            .lines()
            .find_map(|line| {
                line.to_lowercase()
                    .strip_prefix("content-length: ")
                    .map(str::to_owned)
            })
            .unwrap()
            .parse()
            .unwrap();
        let mut body = vec![0; len];
        socket.read_exact(&mut body).unwrap();
        let response = r#"{"id":"synthetic","model":"org/model:upstream","choices":[{"index":0,"message":{"role":"assistant","content":"hello"},"finish_reason":"stop"}]}"#;
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            response.len(),
            response
        )
        .unwrap();
        (
            headers,
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        )
    });
    let output = Command::new(env!("CARGO_BIN_EXE_llmserde-cli"))
        .args([
            "chat",
            "--provider",
            "hugging-face",
            "--model",
            "org/model:upstream",
            "--base-url",
            &format!("http://{address}/v1"),
            "--timeout",
            "5",
            "hello",
        ])
        .env_remove("LLMSERDE_HF_TOKEN")
        .env("HF_TOKEN", "HF_CLI_SENTINEL")
        .env("OPENAI_API_KEY", "WRONG_KEY")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "hello");
    assert!(output.stderr.is_empty());
    let (headers, body) = server.join().unwrap();
    assert!(headers.starts_with("POST /v1/chat/completions "));
    assert!(headers.contains("Bearer HF_CLI_SENTINEL"));
    assert!(!headers.contains("WRONG_KEY"));
    assert_eq!(body["model"], "org/model:upstream");
}

#[test]
fn missing_hf_token_never_falls_back_to_openai_credentials() {
    let output = Command::new(env!("CARGO_BIN_EXE_llmserde-cli"))
        .args([
            "chat",
            "--provider",
            "hugging-face",
            "--model",
            "org/model:upstream",
            "hello",
        ])
        .env_remove("HF_TOKEN")
        .env_remove("LLMSERDE_HF_TOKEN")
        .env("OPENAI_API_KEY", "WRONG_SECRET")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("HF_TOKEN"));
    assert!(!error.contains("WRONG_SECRET"));
}
