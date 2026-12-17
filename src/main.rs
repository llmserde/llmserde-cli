use std::{
    fs,
    io::{self, Read, Write},
    path::PathBuf,
    process,
};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use llmserde::{JsonSanitizer, ParseConfig, SanitizeError};

mod batch;
mod diagnostics;
mod preflight;

// All human stderr passes through one renderer, including configuration,
// schema, parser and native Responses errors. JSON/stdout paths do not use it.
macro_rules! diagnostic {
    ($($argument:tt)*) => {
        crate::diagnostics::emit(format_args!($($argument)*))
    };
}

// The model-facing half. Behind the `model` feature, which any provider feature
// turns on, so `--no-default-features` builds the parsing tool with no HTTP
// stack linked at all.
#[cfg(feature = "model")]
mod model;

#[cfg(feature = "openai-responses")]
mod responses;

#[cfg(feature = "model")]
use model::{Format, ModelArgs};

// ---------------------------------------------------------------------------
// Exit codes (matches README spec)
// ---------------------------------------------------------------------------
// 0 — success
// 1 — parse / sanitization error (no recoverable JSON)
// 2 — validation error (JSON found but fails schema)
// 3 — I/O error (file missing, permission denied, bad schema JSON)
// 4 — the provider call failed (transport, auth, status, stream)
//
// 4 is separate from 1 on purpose. "the model refused" and "the model answered
// with something unparseable" want different handling in a script, and
// collapsing them means a retry loop cannot tell a 429 from bad JSON.

// ---------------------------------------------------------------------------
// CLI definition
// ---------------------------------------------------------------------------

#[derive(Parser)]
#[command(
    name = "llmserde-cli",
    version,
    about = "The command line for the llmserde stack: call models, and tame what they return.",
    long_about = "Call a model and print the answer (`chat`, `stream`), or repair and \
validate JSON a model already produced (`sanitize`, `validate`).\n\n\
Transport belongs to `llmserde-client`, parsing to `llmserde`; this binary is \
their shell surface and implements neither itself."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect model configuration offline; never contacts an endpoint.
    Preflight(preflight::Args),
    /// Parse JSONL records carrying model-output text; emit one result per line.
    Batch(batch::Args),
    /// Execute a native OpenAI Responses request; print JSON or streamed JSON lines.
    #[cfg(feature = "openai-responses")]
    Responses(responses::ResponsesArgs),

    /// Extract and repair JSON from raw LLM output.
    Sanitize {
        /// Input file. Reads from stdin when omitted.
        #[arg(long, short)]
        file: Option<PathBuf>,

        /// Output file. Writes to stdout when omitted.
        #[arg(long, short)]
        output: Option<PathBuf>,

        /// Attempt to close truncated JSON (e.g. when max_tokens was hit).
        #[arg(long)]
        repair_truncation: bool,

        /// Emit a versioned acceptance or rejection envelope.
        #[arg(long)]
        report: bool,

        /// Independently allow nested salvage in report mode.
        #[arg(long, requires = "report")]
        salvage_nested: bool,

        /// Select a source candidate before decoding.
        #[arg(long, default_value = "reject_ambiguous", value_parser = ["reject_ambiguous", "first", "last"], requires = "report")]
        candidate_selection: String,
    },

    /// Sanitize JSON and validate it against a JSON Schema file.
    ///
    /// Exit codes: 0 success · 1 parse error · 2 schema violation · 3 I/O error.
    Validate {
        /// Input file. Reads from stdin when omitted.
        #[arg(long, short)]
        file: Option<PathBuf>,

        /// JSON Schema file (Draft 7 / 2020-12).
        #[arg(long, short)]
        schema: PathBuf,

        /// Output file for the sanitized JSON (written only on success).
        #[arg(long, short)]
        output: Option<PathBuf>,

        /// Attempt to close truncated JSON before validating.
        #[arg(long)]
        repair_truncation: bool,
    },

    /// Send a prompt to a model and print the answer.
    #[cfg(feature = "model")]
    ///
    /// Exit codes: 0 success · 1 parse error (with --sanitize) ·
    /// 2 schema violation (with --schema) · 3 I/O error · 4 provider error.
    Chat {
        #[command(flatten)]
        model: Box<ModelArgs>,

        /// What to print.
        #[arg(long, short = 'F', value_enum, default_value_t = Format::Text)]
        format: Format,

        /// Run the answer through the sanitizer before printing it.
        ///
        /// This is the whole stack in one command: the model's prose fences and
        /// preamble come off, and what lands on stdout is JSON. Implied by
        /// --schema.
        #[arg(long)]
        sanitize: bool,

        /// Sanitize the answer and validate it against a JSON Schema file.
        #[arg(long, value_name = "FILE")]
        schema: Option<PathBuf>,

        /// Attempt to close truncated JSON in the answer.
        #[arg(long)]
        repair_truncation: bool,

        /// Output file. Writes to stdout when omitted.
        #[arg(long, short)]
        output: Option<PathBuf>,
    },

    /// Stream choice index 0 as text; --json retains all choice identities.
    #[cfg(feature = "model")]
    ///
    /// Exit codes: 0 success · 3 I/O error · 4 provider error.
    Stream {
        #[command(flatten)]
        model: Box<ModelArgs>,

        /// Print each canonical chunk as a JSON line instead of the text.
        #[arg(long)]
        json: bool,
    },

    /// List the providers this binary was compiled with.
    #[cfg(feature = "model")]
    Providers,
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

fn main() {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            if error.use_stderr() {
                diagnostic!("{error}");
                process::exit(error.exit_code());
            }
            // Help/version are trusted CLI output and keep their normal layout.
            error.exit();
        }
    };
    let exit_code = match cli.command {
        Command::Batch(args) => batch::run(args),
        Command::Preflight(args) => preflight::run(args),
        #[cfg(feature = "openai-responses")]
        Command::Responses(args) => responses::run(args),
        Command::Sanitize {
            file,
            output,
            repair_truncation,
            report,
            salvage_nested,
            candidate_selection,
        } => {
            if report {
                run_report(
                    file,
                    output,
                    repair_truncation,
                    salvage_nested,
                    &candidate_selection,
                )
            } else {
                run_sanitize(file, output, repair_truncation)
            }
        }
        Command::Validate {
            file,
            schema,
            output,
            repair_truncation,
        } => run_validate(file, schema, output, repair_truncation),
        #[cfg(feature = "model")]
        Command::Chat {
            model,
            format,
            sanitize,
            schema,
            repair_truncation,
            output,
        } => run_chat(*model, format, sanitize, schema, repair_truncation, output),
        #[cfg(feature = "model")]
        Command::Stream { model, json } => run_stream(*model, json),
        #[cfg(feature = "model")]
        Command::Providers => run_providers(),
    };
    process::exit(exit_code);
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Read all bytes from a file path or stdin.
fn read_input(file: Option<&PathBuf>) -> Result<String> {
    match file {
        Some(path) => {
            fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
        }
        None => {
            let mut buf = String::new();
            io::stdin()
                .read_to_string(&mut buf)
                .context("reading stdin")?;
            Ok(buf)
        }
    }
}

/// Write `content` to a file path or stdout.
fn write_output(dest: Option<&PathBuf>, content: &str) -> Result<()> {
    match dest {
        Some(path) => {
            fs::write(path, content).with_context(|| format!("writing {}", path.display()))
        }
        None => {
            let stdout = io::stdout();
            let mut handle = stdout.lock();
            handle
                .write_all(content.as_bytes())
                .context("writing stdout")?;
            // Trailing newline for shell friendliness.
            handle.write_all(b"\n").context("writing stdout")
        }
    }
}

/// Log a parse / sanitization error and return exit code 1.
fn parse_error_exit(err: SanitizeError) -> i32 {
    diagnostic!("error: {err}");
    1
}

/// Log an I/O error and return exit code 3.
fn io_error_exit(err: &anyhow::Error) -> i32 {
    diagnostic!("error: {err}");
    3
}

// ---------------------------------------------------------------------------
// sanitize
// ---------------------------------------------------------------------------

fn run_report(
    file: Option<PathBuf>,
    output: Option<PathBuf>,
    repair: bool,
    salvage: bool,
    selection: &str,
) -> i32 {
    let raw = match read_input(file.as_ref()) {
        Ok(raw) => raw,
        Err(e) => return io_error_exit(&e),
    };
    let config = ParseConfig::new()
        .with_error_input_capture(false)
        .with_candidate_selection(match selection {
            "first" => llmserde::CandidateSelection::First,
            "last" => llmserde::CandidateSelection::Last,
            _ => llmserde::CandidateSelection::RejectAmbiguous,
        })
        .with_json5_fallback(false)
        .with_repair_truncated(repair)
        .with_salvage_nested(salvage);
    let (envelope, code) = match llmserde::parse_with_report::<serde_json::Value>(&raw, config) {
        Ok(outcome) => (serde_json::to_value(outcome).unwrap(), 0),
        Err(rejection) => (serde_json::to_value(rejection).unwrap(), 1),
    };
    if let Err(e) = write_output(
        output.as_ref(),
        &serde_json::to_string_pretty(&envelope).unwrap(),
    ) {
        return io_error_exit(&e);
    }
    code
}

fn run_sanitize(file: Option<PathBuf>, output: Option<PathBuf>, repair_truncation: bool) -> i32 {
    let raw = match read_input(file.as_ref()) {
        Ok(s) => s,
        Err(e) => return io_error_exit(&e),
    };

    let sanitizer = sanitizer_for(repair_truncation);
    let json_value = match parse_reporting_approximations(&sanitizer, &raw) {
        Ok(value) => value,
        Err(e) => return parse_error_exit(e),
    };

    let pretty =
        serde_json::to_string_pretty(&json_value).expect("serializing Value is infallible");
    if let Err(e) = write_output(output.as_ref(), &pretty) {
        return io_error_exit(&e);
    }
    0
}

/// Build the sanitizer for this invocation.
///
/// The core owns extraction, repair and normalization, including the raw-input
/// and candidate size limits. The CLI previously reimplemented that pipeline,
/// which meant `--repair-truncation` silently bypassed both limits and kept the
/// entire normalized payload in the error instead of the core's capped snapshot.
fn sanitizer_for(repair_truncation: bool) -> JsonSanitizer {
    // Truncation repair and nested salvage are independent opt-ins. The
    // command applies its separately selected salvage policy below.
    let config = ParseConfig::new()
        .with_error_input_capture(false)
        .with_repair_truncated(repair_truncation)
        .with_salvage_nested(false);
    JsonSanitizer::with_config(config)
}

/// Parse `raw`, reporting on stderr when the result required an approximation.
///
/// Approximations are announced rather than applied silently: a repaired value
/// is syntactically valid but may have lost content, and a salvaged one is a
/// fragment of something truncated.
fn parse_reporting_approximations(
    sanitizer: &JsonSanitizer,
    raw: &str,
) -> Result<serde_json::Value, SanitizeError> {
    let outcome = sanitizer.parse_with_outcome::<serde_json::Value>(raw)?;

    if outcome.was_repaired {
        diagnostic!(
            "warning: input was truncated ({}); output was repaired and may be incomplete",
            outcome
                .incomplete_reason
                .map_or_else(|| "unknown".to_owned(), |reason| reason.to_string())
        );
    }
    if outcome.was_salvaged {
        diagnostic!(
            "warning: recovered a value from inside an unclosed delimiter; \
             it may be a fragment of truncated output"
        );
    }

    Ok(outcome.value)
}

// ---------------------------------------------------------------------------
// schema checking, shared by `validate` and `chat --schema`
// ---------------------------------------------------------------------------

/// Validate `value` against the schema at `schema_path`.
///
/// `Err` carries the exit code, so both callers report the same way: 3 for a
/// schema that could not be read or compiled (the operator's mistake) and 2 for
/// a document that does not satisfy it (the model's).
fn check_against_schema(value: &serde_json::Value, schema_path: &PathBuf) -> Result<(), i32> {
    let schema_src = match fs::read_to_string(schema_path) {
        Ok(s) => s,
        Err(e) => {
            diagnostic!("error: reading schema {}: {e}", schema_path.display());
            return Err(3);
        }
    };
    let schema_value: serde_json::Value = match serde_json::from_str(&schema_src) {
        Ok(v) => v,
        Err(e) => {
            diagnostic!("error: invalid JSON Schema {}: {e}", schema_path.display());
            return Err(3);
        }
    };
    let compiled = match jsonschema::validator_for(&schema_value) {
        Ok(c) => c,
        Err(e) => {
            diagnostic!("error: could not compile schema: {e}");
            return Err(3);
        }
    };

    let count = compiled.iter_errors(value).count();
    if count > 0 {
        diagnostic!("validation failed ({count} error(s))");
        return Err(2);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// validate
// ---------------------------------------------------------------------------

fn run_validate(
    file: Option<PathBuf>,
    schema_path: PathBuf,
    output: Option<PathBuf>,
    repair_truncation: bool,
) -> i32 {
    // 1. Read and sanitize input.
    let raw = match read_input(file.as_ref()) {
        Ok(s) => s,
        Err(e) => return io_error_exit(&e),
    };

    let sanitizer = sanitizer_for(repair_truncation);
    let json_value = match parse_reporting_approximations(&sanitizer, &raw) {
        Ok(value) => value,
        Err(e) => return parse_error_exit(e),
    };

    // 2-3. Load, compile and validate.
    if let Err(code) = check_against_schema(&json_value, &schema_path) {
        return code;
    }

    // 4. Write output on success.
    let pretty =
        serde_json::to_string_pretty(&json_value).expect("serializing Value is infallible");
    if let Err(e) = write_output(output.as_ref(), &pretty) {
        return io_error_exit(&e);
    }
    0
}

// ---------------------------------------------------------------------------
// chat / stream / providers
//
// All of this is behind the `model` feature, which any provider feature turns
// on. Without one the binary is the parsing tool it started as, and links no
// HTTP stack at all.
// ---------------------------------------------------------------------------

/// Log a provider failure and return exit code 4.
#[cfg(feature = "model")]
fn provider_error_exit(error: &llmserde_client::ClientError) -> i32 {
    diagnostic!("error: {}", model::describe_error(error));
    4
}

/// Build the async runtime the model-facing commands need.
///
/// Built here rather than by a `#[tokio::main]` on `main`, so `sanitize` and
/// `validate` -- which touch no network and are the reason this tool is fast on
/// a megabyte of logs -- never start a reactor at all.
#[cfg(feature = "model")]
fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the async runtime")
}

#[cfg(feature = "model")]
fn successful_finish(
    reason: Option<&llmserde_client::types::FinishReason>,
    protocol: bool,
) -> bool {
    use llmserde_client::types::FinishReason;
    matches!(reason, Some(FinishReason::Stop))
        || (protocol && matches!(reason, Some(FinishReason::ToolCalls)))
}

#[cfg(feature = "model")]
fn run_chat(
    args: ModelArgs,
    format: Format,
    sanitize: bool,
    schema: Option<PathBuf>,
    repair_truncation: bool,
    output: Option<PathBuf>,
) -> i32 {
    // `--schema` is `--sanitize` plus a check: validating the model's prose
    // against a JSON Schema is not a thing anyone means.
    let sanitize = sanitize || schema.is_some();
    if sanitize && format != Format::Text {
        diagnostic!(
            "error: --sanitize and --schema parse the assistant's text, so they \
             cannot be combined with --format {}",
            match format {
                Format::Canonical => "canonical",
                Format::Raw => "raw",
                Format::Text => unreachable!("guarded by the condition above"),
            }
        );
        return 3;
    }

    let request = match args.build_request(|| read_input(None)) {
        Ok(request) => request,
        Err(e) => return io_error_exit(&e),
    };
    let client = match args.build_client() {
        Ok(client) => client,
        Err(e) => return io_error_exit(&e),
    };

    let runtime = match runtime() {
        Ok(runtime) => runtime,
        Err(e) => return io_error_exit(&e),
    };
    let response = match runtime.block_on(client.chat(&request)) {
        Ok(response) => response,
        Err(e) => return provider_error_exit(&e),
    };

    // Transport completion is not successful model completion. Keep native
    // protocol output inspectable, but never sanitize an incomplete answer.
    let completed = !response.choices.is_empty()
        && response.choices.iter().all(|choice| {
            successful_finish(choice.finish_reason.as_ref(), format != Format::Text)
                && choice
                    .message
                    .extra
                    .get("refusal")
                    .is_none_or(serde_json::Value::is_null)
        });
    if !completed && format == Format::Text {
        diagnostic!("error: model response has no successful completion; inspect --format canonical or --format raw");
        return 4;
    }

    let rendered = match format {
        Format::Canonical => serde_json::to_string_pretty(&response)
            .expect("serializing a canonical response is infallible"),
        Format::Raw => match &response.raw {
            Some(raw) => {
                serde_json::to_string_pretty(raw).expect("serializing a Value is infallible")
            }
            None => {
                diagnostic!("error: the client kept no raw body for this response");
                return 3;
            }
        },
        Format::Text => {
            let Some(text) = model::assistant_text(&response) else {
                // A response whose only content is a tool call, or a content
                // shape this build cannot render. Saying so beats printing an
                // empty line that looks like an empty answer.
                diagnostic!(
                    "error: the model returned no text content; \
                     use --format canonical to see the whole response"
                );
                return 1;
            };
            if !sanitize {
                text
            } else {
                let sanitizer = sanitizer_for(repair_truncation);
                let value = match parse_reporting_approximations(&sanitizer, &text) {
                    Ok(value) => value,
                    Err(e) => return parse_error_exit(e),
                };
                if let Some(schema) = &schema {
                    if let Err(code) = check_against_schema(&value, schema) {
                        return code;
                    }
                }
                serde_json::to_string_pretty(&value).expect("serializing a Value is infallible")
            }
        }
    };

    if let Err(e) = write_output(output.as_ref(), &rendered) {
        return io_error_exit(&e);
    }
    if completed {
        0
    } else {
        diagnostic!(
            "error: model response has no successful completion; protocol data was retained"
        );
        4
    }
}

#[cfg(feature = "model")]
fn run_stream(args: ModelArgs, json: bool) -> i32 {
    let request = match args.build_request(|| read_input(None)) {
        Ok(request) => request,
        Err(e) => return io_error_exit(&e),
    };
    let client = match args.build_client() {
        Ok(client) => client,
        Err(e) => return io_error_exit(&e),
    };

    let runtime = match runtime() {
        Ok(runtime) => runtime,
        Err(e) => return io_error_exit(&e),
    };

    runtime.block_on(async move {
        let mut stream = match client.chat_stream(&request).await {
            Ok(stream) => stream,
            Err(e) => return provider_error_exit(&e),
        };

        let stdout = io::stdout();
        let mut handle = stdout.lock();
        let mut wrote_text = false;
        let mut finishes = std::collections::BTreeMap::new();
        let mut refused = false;

        while let Some(chunk) = stream.recv().await {
            let chunk = match chunk {
                Ok(chunk) => chunk,
                Err(e) => {
                    // A stream that fails halfway has already printed real
                    // output. End the line before the error so the two do not
                    // run together on the terminal.
                    if wrote_text {
                        let _ = writeln!(handle);
                    }
                    let _ = handle.flush();
                    return provider_error_exit(&e);
                }
            };

            for choice in &chunk.choices {
                if !json && choice.index != 0 {
                    continue;
                }
                let finish = finishes.entry(choice.index).or_insert(None);
                if choice.finish_reason.is_some() {
                    *finish = choice.finish_reason.clone();
                }
                refused |= choice.delta.extra.get("refusal").is_some_and(|v| !v.is_null());
            }

            if json {
                let line = serde_json::to_string(&chunk)
                    .expect("serializing a canonical chunk is infallible");
                if writeln!(handle, "{line}").is_err() {
                    return 3;
                }
                continue;
            }

            let Some(text) = chunk
                .choices
                .iter()
                .find(|choice| choice.index == 0)
                .and_then(|choice| choice.delta.content.as_deref())
            else {
                continue;
            };
            if write!(handle, "{text}").is_err() {
                return 3;
            }
            // Flushed per chunk: a stream the reader cannot see arrive is just
            // a slow non-streaming call.
            if handle.flush().is_err() {
                return 3;
            }
            wrote_text = true;
        }

        if wrote_text && writeln!(handle).is_err() {
            return 3;
        }
        if handle.flush().is_err() {
            return 3;
        }
        if refused || finishes.is_empty()
            || finishes.values().any(|reason| !successful_finish(reason.as_ref(), json))
        {
            diagnostic!("error: model stream has no successful completion; emitted chunks are partial protocol data");
            return 4;
        }
        0
    })
}

#[cfg(feature = "model")]
fn run_providers() -> i32 {
    let providers = model::compiled_providers();
    println!(
        "{:<19} {:<45} API KEY READ FROM",
        "PROVIDER", "DEFAULT ENDPOINT"
    );
    for provider in providers {
        println!(
            "{:<19} {:<45} {}",
            provider.name, provider.default_endpoint, provider.key_vars
        );
    }
    println!();
    println!("Override any endpoint with --base-url. Keys are read from the");
    println!("environment only -- never from an argument, which would put a");
    println!("credential in shell history and in `ps` output.");
    0
}

// ---------------------------------------------------------------------------
// Unit + integration tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // --- sanitize unit tests ---

    #[test]
    fn sanitize_trailing_comma_and_comment() {
        let raw = r#"Here is your config:
```json
{
  "server": "localhost",
  "port": 8080,
  "features": ["logging", "auth",], // trailing comma
}
```
Enjoy!"#;
        let result: serde_json::Value = JsonSanitizer::new().parse(raw).unwrap();
        assert_eq!(result["server"], "localhost");
        assert_eq!(result["port"], 8080);
        assert_eq!(result["features"][0], "logging");
        assert_eq!(result["features"][1], "auth");
        assert_eq!(result["features"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn sanitize_conversational_fluff() {
        let raw = r#"Sure! Here is the JSON: {"key": "value"}"#;
        let result: serde_json::Value = JsonSanitizer::new().parse(raw).unwrap();
        assert_eq!(result["key"], "value");
    }

    #[test]
    fn sanitize_with_repair_truncated_object() {
        let raw = r#"{"name": "Alice", "scores": [1, 2, 3"#;
        let sanitizer = sanitizer_for(true);
        let result = parse_reporting_approximations(&sanitizer, raw).unwrap();
        assert_eq!(result["name"], "Alice");
    }

    #[test]
    fn repair_path_still_enforces_core_size_limits() {
        // The CLI used to reimplement the pipeline, so `--repair-truncation`
        // bypassed the 2 MiB raw-input and 1 MiB candidate limits entirely.
        let oversized = format!("{{\"a\":\"{}\"", "x".repeat(3 * 1024 * 1024));
        let sanitizer = sanitizer_for(true);
        assert!(matches!(
            parse_reporting_approximations(&sanitizer, &oversized),
            Err(SanitizeError::InputTooLarge { .. })
        ));
    }

    #[test]
    fn repair_path_omits_the_error_snapshot() {
        let raw = r#"{"PRIVATE_JOURNAL_FIXTURE": !}"#;
        let sanitizer = sanitizer_for(true);
        let error = parse_reporting_approximations(&sanitizer, raw).unwrap_err();
        assert_eq!(error.sanitized_input(), None);
        assert!(!format!("{error:?}").contains("PRIVATE_JOURNAL_FIXTURE"));
    }

    #[test]
    fn sanitize_no_repair_fails_on_truncated() {
        let raw = r#"{"name": "Bob", "val": "#;
        let result: Result<serde_json::Value, _> = JsonSanitizer::new().parse(raw);
        assert!(result.is_err());
    }

    #[test]
    fn sanitize_md_fence_extraction() {
        let raw = "```json\n{\"x\": 1}\n```";
        let result: serde_json::Value = JsonSanitizer::new().parse(raw).unwrap();
        assert_eq!(result["x"], 1);
    }

    // --- validate unit tests ---

    #[test]
    fn validate_passes_matching_schema() {
        let raw = r#"{"name": "Alice", "age": 30}"#;
        let schema_src = r#"{"type":"object","properties":{"name":{"type":"string"},"age":{"type":"integer"}},"required":["name","age"]}"#;
        let json_value: serde_json::Value = JsonSanitizer::new().parse(raw).unwrap();
        let schema_value: serde_json::Value = serde_json::from_str(schema_src).unwrap();
        let compiled = jsonschema::validator_for(&schema_value).unwrap();
        assert!(compiled.iter_errors(&json_value).count() == 0);
    }

    #[test]
    fn validate_fails_mismatched_schema() {
        let raw = r#"{"name": 42}"#;
        let schema_src =
            r#"{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}"#;
        let json_value: serde_json::Value = JsonSanitizer::new().parse(raw).unwrap();
        let schema_value: serde_json::Value = serde_json::from_str(schema_src).unwrap();
        let compiled = jsonschema::validator_for(&schema_value).unwrap();
        assert!(compiled.iter_errors(&json_value).count() > 0);
    }

    // --- exit-code integration tests using tempfile ---

    /// Write `content` to a temp file and return the path.
    fn tmp_file(content: &str) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(content.as_bytes()).unwrap();
        f
    }

    #[test]
    fn integration_sanitize_file_exits_0() {
        let input = tmp_file(r#"{"ok": true}"#);
        let code = run_sanitize(Some(input.path().to_path_buf()), None, false);
        assert_eq!(code, 0);
    }

    #[test]
    fn integration_sanitize_no_json_exits_1() {
        let input = tmp_file("no json here");
        let code = run_sanitize(Some(input.path().to_path_buf()), None, false);
        assert_eq!(code, 1);
    }

    #[test]
    fn integration_sanitize_missing_file_exits_3() {
        let code = run_sanitize(
            Some(PathBuf::from("/nonexistent/path/file.txt")),
            None,
            false,
        );
        assert_eq!(code, 3);
    }

    #[test]
    fn integration_sanitize_repair_truncated_exits_0() {
        let input = tmp_file(r#"{"name": "Alice", "list": [1, 2"#);
        let code = run_sanitize(Some(input.path().to_path_buf()), None, true);
        assert_eq!(code, 0);
    }

    #[test]
    fn integration_validate_passes_exits_0() {
        let input = tmp_file(r#"{"name": "Alice", "age": 30}"#);
        let schema = tmp_file(
            r#"{"type":"object","properties":{"name":{"type":"string"},"age":{"type":"integer"}},"required":["name","age"]}"#,
        );
        let code = run_validate(
            Some(input.path().to_path_buf()),
            schema.path().to_path_buf(),
            None,
            false,
        );
        assert_eq!(code, 0);
    }

    #[test]
    fn integration_validate_schema_mismatch_exits_2() {
        let input = tmp_file(r#"{"name": 42}"#);
        let schema = tmp_file(
            r#"{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}"#,
        );
        let code = run_validate(
            Some(input.path().to_path_buf()),
            schema.path().to_path_buf(),
            None,
            false,
        );
        assert_eq!(code, 2);
    }

    #[test]
    fn integration_validate_missing_schema_exits_3() {
        let input = tmp_file(r#"{"ok": true}"#);
        let code = run_validate(
            Some(input.path().to_path_buf()),
            PathBuf::from("/nonexistent/schema.json"),
            None,
            false,
        );
        assert_eq!(code, 3);
    }

    #[test]
    fn integration_validate_repair_truncation_exits_0() {
        let input = tmp_file(r#"{"name": "Bob", "age": 25"#);
        let schema = tmp_file(
            r#"{"type":"object","properties":{"name":{"type":"string"},"age":{"type":"integer"}},"required":["name","age"]}"#,
        );
        let code = run_validate(
            Some(input.path().to_path_buf()),
            schema.path().to_path_buf(),
            None,
            true,
        );
        assert_eq!(code, 0);
    }

    #[test]
    fn integration_validate_output_file_written() {
        let input = tmp_file(r#"{"x": 1}"#);
        let schema = tmp_file(r#"{"type":"object"}"#);
        let output = tempfile::NamedTempFile::new().unwrap();
        let code = run_validate(
            Some(input.path().to_path_buf()),
            schema.path().to_path_buf(),
            Some(output.path().to_path_buf()),
            false,
        );
        assert_eq!(code, 0);
        let written = fs::read_to_string(output.path()).unwrap();
        let v: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(v["x"], 1);
    }
}
