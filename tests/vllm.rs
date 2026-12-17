use serde_json::Value;
use std::process::Command;

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_llmserde-cli"));
    command.env_clear();
    command
}

#[test]
fn vllm_preflight_does_not_claim_deployment_verification() {
    let output = command()
        .args(["preflight", "--provider", "vllm", "--model", "served-model"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["network"], "not_run");
    assert_eq!(result["deployment_evidence"], "unverified");
    assert_eq!(
        result["details"]["code"],
        if cfg!(feature = "openai") {
            "missing_endpoint"
        } else {
            "feature_unavailable"
        }
    );
}

#[cfg(feature = "openai")]
mod enabled {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };

    // Exercise the binary and real HTTP; these are synthetic fixtures, not vLLM captures.
    fn server(
        body: String,
        content_type: &'static str,
    ) -> (String, thread::JoinHandle<(String, Value)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "CLI did not connect");
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("accept: {error}"),
                }
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut header = Vec::new();
            while !header.ends_with(b"\r\n\r\n") {
                assert!(header.len() < 65536);
                let mut byte = [0];
                socket.read_exact(&mut byte).unwrap();
                header.push(byte[0]);
            }
            let header = String::from_utf8(header).unwrap();
            let length: usize = header
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .map(str::to_owned)
                })
                .unwrap()
                .parse()
                .unwrap();
            let mut request = vec![0; length];
            socket.read_exact(&mut request).unwrap();
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            (header, serde_json::from_slice(&request).unwrap())
        });
        (url, handle)
    }

    #[test]
    fn dedicated_configuration_uses_no_openai_credentials_or_default_endpoint() {
        let output = command()
            .args(["preflight", "--provider", "vllm", "--model", "served-model"])
            .env("VLLM_BASE_URL", "http://127.0.0.1:1/v1")
            .env("OPENAI_API_KEY", "WRONG_OPENAI_KEY")
            .output()
            .unwrap();
        assert!(output.status.success());
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["details"]["wire_surface"], "vllm");
        assert_eq!(
            result["details"]["configuration"]["credential_present"],
            false
        );
        assert_eq!(result["network"], "not_run");
        assert_eq!(result["deployment_evidence"], "unverified");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("WRONG_OPENAI_KEY"));
        let listing = command().arg("providers").output().unwrap();
        assert!(listing.status.success());
        assert!(String::from_utf8_lossy(&listing.stdout).contains("vllm"));
    }

    #[test]
    fn chat_uses_named_codec_and_dedicated_optional_authentication() {
        for key_var in [
            None,
            Some("VLLM_API_KEY"),
            Some("LLMSERDE_VLLM_API_KEY"),
            Some("CUSTOM_KEY"),
        ] {
            let body = serde_json::json!({"model":"served-model", "choices":[{
                "index":0,"finish_reason":"stop","message":{
                    "role":"assistant","content":"hello","reasoning":"native reasoning"}}]});
            let (url, handle) = server(body.to_string(), "application/json");
            let mut cmd = command();
            cmd.args([
                "chat",
                "--provider",
                "vllm",
                "--model",
                "served-model",
                "--base-url",
                &url,
                "--timeout",
                "5",
                "--format",
                "canonical",
                "hello",
            ])
            .env("OPENAI_API_KEY", "WRONG_OPENAI_KEY")
            .env("LLMSERDE_OPENAI_API_KEY", "WRONG_PREFIXED_KEY");
            if let Some(key_var) = key_var {
                cmd.env(key_var, "VLLM_TEST_SECRET");
            }
            if key_var == Some("LLMSERDE_VLLM_API_KEY") {
                cmd.env("VLLM_API_KEY", "WRONG_FALLBACK");
            }
            if key_var == Some("CUSTOM_KEY") {
                cmd.args(["--api-key-env", "CUSTOM_KEY"])
                    .env("VLLM_API_KEY", "WRONG_FALLBACK");
            }
            let output = cmd.output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let response: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(response["choices"][0]["message"]["content"], "hello");
            assert_eq!(
                response["choices"][0]["message"]["reasoning_content"],
                "native reasoning"
            );
            let (headers, request) = handle.join().unwrap();
            assert!(headers.starts_with("POST /v1/chat/completions "));
            assert_eq!(
                headers.to_ascii_lowercase().contains("authorization:"),
                key_var.is_some()
            );
            if key_var.is_some() {
                assert!(headers.contains("Bearer VLLM_TEST_SECRET"));
            }
            assert!(!headers.contains("WRONG_"));
            assert_eq!(request["model"], "served-model");
            assert_eq!(request["stream"], false);
            assert!(output.stderr.is_empty());
        }
    }

    #[test]
    fn local_schema_and_generation_completion_remain_separate_checks() {
        let directory = tempfile::tempdir().unwrap();
        let schema = directory.path().join("forecast.schema.json");
        std::fs::write(
            &schema,
            serde_json::json!({
                "type":"object", "properties":{
                    "location":{"type":"string"},
                    "days":{"type":"integer","minimum":1,"maximum":14}},
                "required":["location","days"],"additionalProperties":false
            })
            .to_string(),
        )
        .unwrap();
        for (days, finish, refusal, exit) in [
            (3, "stop", Value::Null, 0),
            (30, "stop", Value::Null, 2),
            (3, "length", Value::Null, 4),
            (3, "stop", Value::String("declined".into()), 4),
        ] {
            let text = serde_json::json!({"location":"Boston, MA","days":days}).to_string();
            let body = serde_json::json!({"model":"served-model","choices":[{
                "index":0,"finish_reason":finish,"message":{
                    "role":"assistant","content":text,"refusal":refusal}}]});
            let (url, handle) = server(body.to_string(), "application/json");
            let output = command()
                .args([
                    "chat",
                    "--provider",
                    "vllm",
                    "--model",
                    "served-model",
                    "--base-url",
                    &url,
                    "--timeout",
                    "5",
                    "--schema",
                    schema.to_str().unwrap(),
                    "Forecast JSON",
                ])
                .output()
                .unwrap();
            assert_eq!(
                output.status.code(),
                Some(exit),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            if exit == 0 {
                let value: Value = serde_json::from_slice(&output.stdout).unwrap();
                assert_eq!(value["days"], 3);
            } else {
                assert!(output.stdout.is_empty());
            }
            handle.join().unwrap();
        }
    }

    #[test]
    fn stream_exposes_canonical_reasoning_and_rejects_missing_done() {
        for done in [true, false] {
            let chunk = serde_json::json!({"model":"served-model","choices":[{
                "index":0,"delta":{"role":"assistant","reasoning":"inspect","content":"hello"},
                "finish_reason":"stop"}]});
            let body = format!(
                "data: {chunk}\n\n{}",
                if done { "data: [DONE]\n\n" } else { "" }
            );
            let (url, handle) = server(body, "text/event-stream");
            let output = command()
                .args([
                    "stream",
                    "--provider",
                    "vllm",
                    "--model",
                    "served-model",
                    "--base-url",
                    &url,
                    "--timeout",
                    "5",
                    "--json",
                    "hello",
                ])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(if done { 0 } else { 4 }));
            let text = String::from_utf8(output.stdout).unwrap();
            let first: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
            assert_eq!(first["choices"][0]["delta"]["reasoning_content"], "inspect");
            assert_eq!(handle.join().unwrap().1["stream"], true);
        }
    }
}
