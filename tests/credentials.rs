//! Error diagnostics must not echo caller-configured URL credentials.
#![cfg(feature = "openai")]
use std::process::Command;

#[test]
fn malformed_and_failed_request_urls_are_absent_from_diagnostics() {
    for (url, exit) in [
        (
            "http://user:URL_PASSWORD_SECRET@[invalid/URL_PATH_SECRET?token=URL_QUERY_SECRET",
            3,
        ),
        (
            "http://127.0.0.1:0/URL_PATH_SECRET?token=URL_QUERY_SECRET",
            3,
        ),
        ("http://127.0.0.1:0/URL_PATH_SECRET", 4),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_llmserde-cli"))
            .args([
                "chat",
                "--provider",
                "openai-compatible",
                "--model",
                "test",
                "--base-url",
                url,
                "--api-key-env",
                "LLMSERDE_AUDIT_KEY",
                "--timeout",
                "2",
                "hello",
            ])
            .env("LLMSERDE_AUDIT_KEY", "HEADER_KEY_SECRET")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(exit));
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("error:"));
        for secret in [
            "URL_PASSWORD_SECRET",
            "URL_PATH_SECRET",
            "URL_QUERY_SECRET",
            "HEADER_KEY_SECRET",
        ] {
            assert!(!error.contains(secret), "CLI error exposed credentials");
        }
    }
}
