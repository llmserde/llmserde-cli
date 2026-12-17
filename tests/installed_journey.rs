//! The same standard-library-only journey also accepts a packaged executable.
#![cfg(all(feature = "openai", unix))]

#[test]
fn offline_and_loopback_stranger_journey() {
    let result = std::process::Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/scripts/verify-installed-cli.py"
        ))
        .arg(env!("CARGO_BIN_EXE_llmserde-cli"))
        .output()
        .expect("Python 3 runs the portable consumer script");
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}
