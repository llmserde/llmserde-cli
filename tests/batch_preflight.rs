use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
};
fn run(args: &[&str], input: &[u8]) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_llmserde-cli"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}
#[test]
fn batch_preserves_every_row_and_separates_errors() {
    let input = format!(
        "{}\n{}\n{}\n{}\n{}\n",
        json!({"id":"one","text":"{\"n\":1}"}),
        json!({"text":"{\"n\":1} {\"n\":2}"}),
        "{\"text\":\"{}\",\"text\":\"[]\"}",
        json!({"text":"{\"n\":"}),
        json!({"text":"{\"n\":2}"})
    );
    let out = run(&["batch"], input.as_bytes());
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty());
    let rows: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["id"], "one");
    assert_eq!(rows[0]["result"]["value"]["n"], 1);
    assert_eq!(rows[1]["result"]["status"], "rejected");
    assert_eq!(rows[2]["status"], "record_error");
    assert_eq!(rows[3]["result"]["status"], "rejected");
    assert_eq!(rows[4]["record"], 5);
}
#[test]
fn oversized_utf8_and_final_record_do_not_merge() {
    let mut input = vec![b'x'; 4096];
    input.extend_from_slice(b"\n\xff\n{\"text\":\"{}\"}");
    let out = run(&["batch", "--max-record-bytes", "32"], &input);
    assert_eq!(out.status.code(), Some(1));
    let rows: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["error"]["code"], "record_too_large");
    assert_eq!(rows[1]["error"]["code"], "invalid_record");
    assert_eq!(rows[2]["result"]["status"], "accepted");
}
#[test]
fn recovered_batch_and_source_protection() {
    let raw = json!({"text":"{\"n\":1"}).to_string();
    let out = run(&["batch", "--repair-truncation"], raw.as_bytes());
    assert!(out.status.success());
    let row: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(row["result"]["report"]["disposition"], "recovered");
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("data");
    std::fs::write(&file, &raw).unwrap();
    let out = run(
        &[
            "batch",
            "--file",
            file.to_str().unwrap(),
            "--output",
            file.to_str().unwrap(),
        ],
        b"",
    );
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), raw);
}
#[test]
fn preflight_missing_feature_is_explicit() {
    let out = run(
        &[
            "preflight",
            "--provider",
            "nonexistent",
            "--model",
            "selected",
        ],
        b"",
    );
    assert_eq!(out.status.code(), Some(2));
    let row: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(row["details"]["code"], "unknown_provider");
    assert_eq!(row["network"], "not_run");
}
#[cfg(feature = "openai")]
#[test]
fn dedicated_credentials_and_offline_preflight() {
    for (provider, keyvar) in [("qwen", "DASHSCOPE_API_KEY"), ("kimi", "MOONSHOT_API_KEY")] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_llmserde-cli"));
        cmd.args([
            "preflight",
            "--provider",
            provider,
            "--model",
            "chosen",
            "--base-url",
            "http://127.0.0.1:1/v1",
        ])
        .env_clear()
        .env("OPENAI_API_KEY", "WRONG");
        let missing = cmd.output().unwrap();
        assert_eq!(missing.status.code(), Some(2));
        assert_eq!(
            serde_json::from_slice::<Value>(&missing.stdout).unwrap()["details"]["code"],
            "missing_credential"
        );
        let ok = cmd.env(keyvar, "SENTINEL_SECRET").output().unwrap();
        assert!(
            ok.status.success(),
            "{}",
            String::from_utf8_lossy(&ok.stderr)
        );
        assert!(!String::from_utf8_lossy(&ok.stdout).contains("SENTINEL_SECRET"));
        let row: Value = serde_json::from_slice(&ok.stdout).unwrap();
        assert_eq!(
            row["details"]["configuration"]["base_url"],
            "http://127.0.0.1:1/v1"
        );
        assert_eq!(row["deployment_evidence"], "unverified");
    }
    let out = run(
        &[
            "preflight",
            "--provider",
            "qwen",
            "--model",
            "chosen",
            "--base-url",
            "https://SECRET@host/v1?key=SECRET",
        ],
        b"",
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&out.stdout).contains("SECRET"));
}

#[test]
fn batch_result_is_the_complete_single_input_report() {
    for raw in [
        "prefix {\"x\":1,}",
        "{\"x\":1} {\"x\":2}",
        "{\"x\":1,\"x\":2}",
        "{\"x\":9007199254740992}",
        "{\"x\":",
    ] {
        let single = run(&["sanitize", "--report"], raw.as_bytes());
        let batch = run(&["batch"], json!({"text":raw}).to_string().as_bytes());
        let expected: Value = serde_json::from_slice(&single.stdout).unwrap();
        let actual: Value = serde_json::from_slice(&batch.stdout).unwrap();
        assert_eq!(actual["result"], expected);
    }
}
