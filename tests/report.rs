use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn a_schema_refusal_keeps_the_instance_out_of_both_output_streams() {
    let mut schema = tempfile::NamedTempFile::new().unwrap();
    schema.write_all(br#"{"type":"integer"}"#).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_llmserde-cli"))
        .arg("validate")
        .arg("--schema")
        .arg(schema.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#""PRIVATE_VALIDATION_FIXTURE""#)
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("validation failed"));
    assert!(!stderr.contains("PRIVATE_VALIDATION_FIXTURE"));
}
#[test]
fn report_mode_emits_acceptance_and_structured_rejection() {
    for (raw, success) in [("{\"a\":1,}", true), ("{\"a\":\"x", false)] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_llmserde-cli"))
            .args(["sanitize", "--report"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(raw.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.success(), success);
        let envelope: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            envelope["status"],
            if success { "accepted" } else { "rejected" }
        );
        assert_eq!(envelope["report"]["preservation"]["status"], "unknown");
    }
}

#[test]
fn explicit_source_selection_is_shared_with_core() {
    for (selection, expected) in [
        ("reject_ambiguous", None),
        ("first", Some(1)),
        ("last", Some(2)),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_llmserde-cli"))
            .args(["sanitize", "--report", "--candidate-selection", selection])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"{\"id\":1} {\"id\":2}")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.success(), expected.is_some());
        match expected {
            Some(id) => assert_eq!(result["value"]["id"], id),
            None => assert_eq!(result["error"]["code"], "ambiguous_candidates"),
        }
    }
}
