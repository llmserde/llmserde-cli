# Changelog

All notable changes to `llmserde-cli` are documented here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0](https://crates.io/crates/llmserde-cli/0.1.0)

Command-line interface for `llmserde`.

### Fixed

- Pins the reviewed provider/client revisions for Ollama-compatible reasoning
  conversion in responses, streaming and assistant history. This is a provider
  mapping fix; CLI parsing, completion policy and native Ollama remain separate.
- `--provider llama-cpp` honors an explicitly selected `--api-key-env` for
  optional Bearer authentication. Missing/empty selected variables fail before
  networking; no explicit selection retains the unauthenticated default and
  never borrows ambient OpenAI credentials. Client owns header validation.

### Added

- `sanitize` and `validate` — read raw LLM output from a file or stdin, repair
  and extract clean JSON, and optionally validate it against a JSON Schema
  (Draft 7 / 2020-12). Pure synchronous Rust; a `--no-default-features` build
  links no async runtime or HTTP stack.
- `sanitize --report` — structured acceptance/rejection reporting with
  independent nested salvage, governed by `--candidate-selection`.
- `chat` and `stream` — call a model through `llmserde-client`: OpenAI,
  Anthropic, Google, Mistral, Ollama, `llama.cpp` and any OpenAI-compatible
  gateway, each behind its own provider feature (`default = ["all-providers"]`).
- `chat --sanitize` and `chat --schema` — run the answer through the sanitizer
  and, optionally, a JSON Schema, reusing the same code path as `validate`.
- `responses` (behind `openai-responses`) — native OpenAI Responses API calls,
  streamed or not, preserving full response/event JSON.
- `batch` — offline JSONL batch parsing with a per-record
  acceptance/rejection envelope and a bounded per-record byte limit.
- `preflight` — configuration/credential presence checks with no network
  call, available even in parsing-only builds.
- `providers` — lists the providers this binary was compiled with, their
  default endpoints, and the environment variables their keys are read from.
- Provider coverage: Hugging Face Inference Providers, Qwen, Kimi and native
  Ollama (`--provider ollama-native`), alongside OpenAI, Anthropic, Google,
  Mistral and `llama.cpp`.
- Exit code `4` for a provider failure, distinct from `1` for a parsing
  rejection, so a retry loop can tell a 429 from unparseable JSON.

### Contracts

- Completion and preservation boundaries: `chat`/`stream` text output
  requires a recorded normal stop; length limits, content filtering,
  missing/unknown finish reasons and recorded refusals exit 4 before text is
  rendered. `--format raw` preserves a parsed JSON value, not original wire
  bytes.
- API keys are read from the environment only; there is no `--api-key` flag.
- Human stderr diagnostics escape terminal control and directional
  formatting characters; stdout JSON payload values are unaffected.
- Error snapshots delegate to the core's cap rather than printing unbounded
  input.
- MSRV 1.88.

### Evidence

- `scripts/verify-installed-cli.py`, `scripts/verify-installed-diagnostics.py`,
  `scripts/verify-installed-anthropic.py`, `scripts/verify-stream-choices.py`
  and `scripts/verify-ollama-native.py` exercise an installed binary through
  offline/loopback HTTP; none require model credentials or spend.

### Tooling

- CI pins workflow actions and the release SBOM generator to immutable
  references; movable action references are rejected.
