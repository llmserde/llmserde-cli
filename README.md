# llmserde-cli

LLMSerde parses untrusted LLM output into typed objects with an audit report.

Use the CLI to inspect model output locally or call a model from your shell.

## Install and try it

Install [the CLI](https://crates.io/crates/llmserde-cli/0.1.0) with Rust 1.88 or newer.
For Debian and Ubuntu on amd64, you can also use [APT or a standalone .deb](https://llmserde.org/install.html#debian-and-ubuntu).

```sh
cargo install llmserde-cli --version 0.1.0 --locked
```

Inspect a reply offline. No API key is needed.

```sh
printf '%s\n' 'Scores [8, 9,]' | llmserde-cli sanitize --report
```

The report shows that the original syntax failed and the effective syntax
passed. The accepted value is `[8, 9]`.
[Read the report](https://llmserde.org/getting-started.html#inspect-a-cli-result).

## Commands

- **Call a model** (`chat`, `stream`) — build a canonical request, send it
  through [`llmserde-client`](https://github.com/llmserde/llmserde-client),
  print the answer.
- **Tame what a model returned** (`sanitize`, `validate`) — offline extraction and parsing through the `llmserde` core, with
  explicit recovery and optional local schema validation. `sanitize --report`
  preserves acceptance evidence; value-only commands discard that report.

Put them together and the whole stack is one command:

```console
$ llmserde-cli chat --provider anthropic --model "${ANTHROPIC_MODEL:?select an available Messages model}" \
    --schema incident.schema.json \
    "Classify this incident: $(cat incident.log)"
{
  "service": "auth",
  "severity": "high"
}
```

This is a usage example, not a recorded live request. A successful command
reports local schema acceptance of the selected value; it does not establish
factual correctness, application invariants, or authorization.

Parser diagnostics omit normalized input snapshots. Instance validation
failures report the error count. A failed HTTP status retains its status and
retry information in human diagnostics. Successful raw output and accepted
values can contain the original application data.

**It implements no transport of its own.** Endpoints, authentication, timeouts
and SSE framing all belong to `llmserde-client`; parsing belongs to `llmserde`.
This binary is their shell surface. It is also deliberately not an agent runner
— there is no `agent`, `graph`, `workflow` or `tool-loop` command here, because
composing model calls into application behaviour is a different layer.

---

## 🎯 Features

- **Format Sanitization**: Removes trailing commas, `//` and `/* */` comments, BOM and CRLF from raw LLM output.
- **Markdown Extraction**: Strips conversational fluff (`"Sure! Here is the JSON:"`) and extracts JSON bodies specifically from inside markdown fences (```json ... ```).
- **Truncation Repair**: Explicitly opts into closing truncated JSON strings/arrays/objects (e.g., when the LLM hits its `max_tokens` limit).
- **Schema Validation**: Provides on-the-fly validation of the extracted JSON against a provided JSON Schema (Draft 7 / 2020-12).
- **Model Calls**: `chat` and `stream` against the documented OpenAI, Anthropic, Google, Mistral, Ollama, `llama.cpp` and vLLM surfaces. A configurable OpenAI-compatible endpoint is not a guarantee of every host's features.
- **Composable**: `chat --sanitize` and `chat --schema` run the answer straight through the sanitizer and your schema, so a model that will not stop talking still yields valid JSON.
- **High Performance**: `sanitize` and `validate` are pure synchronous Rust — no async runtime is even started for them, no model endpoint is needed. No performance guarantee is made here.

---

## Build from source

To build from source, first clone the sibling repositories listed below.

```bash
git clone https://github.com/llmserde/llmserde-cli.git
cd llmserde-cli
cargo install --path .
```

Building from source also requires [`llmserde`](https://github.com/llmserde/llmserde),
[`llmserde-client`](https://github.com/llmserde/llmserde-client),
[`llmserde-providers`](https://github.com/llmserde/llmserde-providers) and
[`llmserde-jsonschema`](https://github.com/llmserde/llmserde-jsonschema)
cloned as sibling directories — see the [family layout notes](https://github.com/llmserde/llmserde#working-on-the-family-locally).

Providers are features, so you can build only what you will use:

```bash
cargo install --path . --no-default-features --features anthropic
```

With no provider feature at all you get the original tool — `sanitize` and
`validate`, and no HTTP stack linked whatsoever:

```bash
cargo install --path . --no-default-features
```

CI asserts that second build links no `reqwest`, `rustls`, `hyper` or `tokio`,
because `sanitize` on a megabyte of logs should not be paying for TLS.

---

## 🚀 Usage Specifications

`llmserde-cli` accepts data via **Standard Input (stdin)** or via explicitly provided **file paths**. 

### 1. Basic Sanitization (`sanitize`)

Takes messy LLM output and repairs it into valid JSON.

```bash
# Using standard input (pipes)
cat llm_output.txt | llmserde-cli sanitize

# Using direct file input
llmserde-cli sanitize --file ./llm_output.txt

# Saving to an output file
llmserde-cli sanitize --file ./llm_output.txt -o ./clean_output.json
```

**Example Input (`llm_output.txt`):**
```text
Here is your requested configuration:
```json
{
  "server": "localhost",
  "port": 8080,
  "features": ["logging", "auth",], // trailing comma
}
```
Enjoy!
```

**Output:**
```json
{
  "server": "localhost",
  "port": 8080,
  "features": ["logging", "auth"]
}
```

### 2. Schema Validation (`validate`)

Sanitizes the generated output and enforces strict compliance against a JSON Schema. If the output fails validation, the CLI exits with a non-zero status code and provides a detailed error message.

```bash
# Validate extracted JSON against a local schema file
cat llm_output.txt | llmserde-cli validate --schema ./user_schema.json

# Extract, sanitize, validate, and write output if successful
llmserde-cli validate --file ./llm_output.txt --schema ./user_schema.json --output ./valid_user.json
```

### 3. Truncation Repair (`--repair-truncation`)

Sometimes LLMs stop mid-generation. The `--repair-truncation` flag uses aggressive bracket matching to seamlessly close the structure.

```bash
echo '{"key": "value", "list": [1, 2, 3' | llmserde-cli sanitize --repair-truncation
```

**Output:**
```json
{"key": "value", "list": [1, 2, 3]}
```

---

## 🛠 Command Line Interface Reference

```text
Usage: llmserde-cli <COMMAND>

Commands:
  preflight  Inspect model configuration offline; never contacts an endpoint
  batch      Parse JSONL records carrying model-output text
  responses  Execute a native OpenAI Responses request (openai-responses feature)
  sanitize   Extract and repair JSON from raw LLM output
  validate   Sanitize JSON and validate it against a JSON Schema file
  chat       Send a prompt to a model and print the answer
  stream     Send a prompt to a model and print the answer as it arrives
  providers  List the providers this binary was compiled with
  help       Print this message or the help of the given subcommand(s)

Options:
  -h, --help     Print help
  -V, --version  Print version
```

Options belong to the subcommands, not to the top-level command. These are
reference excerpts; run `<command> --help` for the exact options compiled into
your binary. Provider/model commands depend on enabled features.

### Subcommand: `sanitize`

```text
  -f, --file <FILE>        Input file. Reads from stdin when omitted
  -o, --output <OUTPUT>    Output file. Writes to stdout when omitted
      --repair-truncation  Attempt to close truncated JSON (e.g. when max_tokens was hit)
      --report             Emit a versioned acceptance or rejection envelope
      --salvage-nested      Independently allow nested salvage (requires --report)
      --candidate-selection <POLICY>  reject_ambiguous, first, last (report mode)
```

### Subcommand: `validate`

```text
  -f, --file <FILE>        Input file. Reads from stdin when omitted
  -s, --schema <SCHEMA>    (REQUIRED) JSON Schema file (Draft 7 / 2020-12)
  -o, --output <OUTPUT>    Output file for the sanitized JSON (written only on success)
      --repair-truncation  Attempt to close truncated JSON before validating
```

### Subcommand: `chat`

```text
  -p, --provider <PROVIDER>   A compiled profile; see `llmserde-cli providers`
  -m, --model <MODEL>         Model identifier, as the provider spells it
      --base-url <URL>        Endpoint override: gateway, proxy, local server
      --api-key-env <VAR>     Read the key from this variable instead of the default
      --timeout <SECS>        Request timeout
  -s, --system <SYSTEM>       System instruction, prepended as a system message
      --temperature <T>       Sampling temperature
      --max-tokens <N>        Cap on generated tokens
      --request <FILE>        A canonical ChatRequest as JSON, instead of the flags
  -F, --format <FORMAT>       text (default), canonical, raw
      --sanitize              Run the answer through the sanitizer before printing
      --schema <FILE>         Sanitize the answer and validate it (implies --sanitize)
      --repair-truncation     Attempt to close truncated JSON in the answer
  -o, --output <OUTPUT>       Output file. Writes to stdout when omitted
  [PROMPT]                    The user message. Read from stdin when omitted
```

### Subcommand: `stream`

Shares model/request options with `chat`, but not its sanitizer, schema,
recovery or output-file options. Adds:

```text
      --json  Print each canonical chunk as a JSON line instead of the text
```

Text arrives on stdout and is flushed per chunk, so it can be watched. A stream
that fails halfway ends the line before printing the error.

### Subcommand: `providers`

Prints what this binary can reach, where each provider points by default, and
which environment variables its key is read from. No network.

### Credentials

**API keys are read from the environment only.** There is no `--api-key` flag,
because an argument lands in shell history and in `ps` output, where a
credential has no business being. Use `--api-key-env` to name a variable other
than the default.

Credentialed hosted profiles read an `LLMSERDE_`-prefixed name first and the vendor's
conventional one second — `LLMSERDE_OPENAI_API_KEY`, then `OPENAI_API_KEY`. Run
`llmserde-cli providers` for the full list.

`--provider llama-cpp` and `--provider openai-compatible` send no credential by
default, even if OpenAI keys are set. Select one explicitly with
`--api-key-env YOUR_SERVER_KEY_VARIABLE` for an
authenticated server. A missing or empty selected variable is a configuration
error before networking. Header validation and Bearer authentication remain in
`llmserde-client`. Offline `preflight` checks configuration, not server access.

### vLLM Chat

The `openai` feature includes `--provider vllm`. Supply your server URL including
`/v1` and the model identifier it serves. The CLI calls `VllmClient`; the vLLM
adapter in `llmserde-providers` owns native-field conversion. No model server,
model download or transport implementation is added to this binary.

```sh
llmserde-cli preflight --provider vllm --model YOUR_SERVED_MODEL --base-url http://127.0.0.1:8000/v1
llmserde-cli chat --provider vllm --model YOUR_SERVED_MODEL --base-url http://127.0.0.1:8000/v1 --format canonical "Say hello."
llmserde-cli stream --provider vllm --model YOUR_SERVED_MODEL --base-url http://127.0.0.1:8000/v1 --json "Say hello."
```

`preflight` is offline configuration inspection, not a deployment check. The
other commands make a model request against your configured server. Synthetic
loopback tests exercise the same CLI paths; no live vLLM server or model was
run for that evidence.

`--base-url` takes precedence over `LLMSERDE_VLLM_BASE_URL`, then `VLLM_BASE_URL`.
There is no implicit server. Authentication is optional: the CLI reads
`LLMSERDE_VLLM_API_KEY`, then `VLLM_API_KEY`, or only the variable explicitly
selected with `--api-key-env`. It never falls back to an OpenAI credential.

Canonical JSON exposes normalized reasoning separately from assistant content;
`--format raw` retains the non-streaming provider JSON value. Neither is
original wire-byte capture. `--request` accepts the existing canonical request
format for tools, structured outputs and provider options. Server/model/template
support and local schema validation are distinct checks. Tool proposals are
not executed. See the [vLLM integration guide](https://github.com/llmserde/llmserde-client/blob/main/docs/VLLM.md)
for field mappings, application-object checks and the supported Chat scope.

### What `--repair-truncation` means

Recovery has two independent opt-ins, each announced on stderr when used:

- **`--repair-truncation`** — open delimiters and strings are closed, so
  `{"key": "trunc` becomes `{"key": "trunc"}`. Valid JSON, but the value is not
  what the model meant to emit.
- **`sanitize --report --salvage-nested`** — a complete value found inside a delimiter that never
  closed is accepted. This recovers real output, but for
  `{"tool":"x","args":["a","b"]` it can yield just `["a","b"]`.

Neither flag enables the other. With both disabled, incomplete input exits `1`
rather than being repaired or salvaged. Ordinary extraction and permitted syntax
normalization still apply; this is not whole-input strict JSON validation.
The same size limits apply either way: 2 MiB of raw
input and 1 MiB per extracted candidate.

---

## 🔗 Integration Examples

### One command instead of a pipeline

`chat` replaces the curl-and-jq dance, because the answer never has to leave the
tool to be cleaned up:

```bash
llmserde-cli chat --provider openai --model "${OPENAI_MODEL:?select an available Chat model}" --sanitize \
  "Extract the fields as JSON: $(cat ticket.txt)" | jq '.my_target_field'
```

### Bash Scripting (cURL + jq)

The pipeline still works, and is what you want when something else is already
doing the fetching — a response captured earlier, a provider this binary has no
adapter for, a log file:

```bash
curl https://api.openai.com/v1/chat/completions \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer $OPENAI_API_KEY" \
  -d '{...}' | \
  jq -r '.choices[0].message.content' | \
  llmserde-cli sanitize | \
  jq '.my_target_field'
```

### Handling a provider failure

Exit code `4` covers provider failures including unavailable models. Check the
diagnostic before retrying. For a transient rate limit, respect the suggested
delay and cap the number of attempts. For a retired model, select a current
Messages model available to your account before running the command again.

### Data Pipelines (Python)
If you do not want to use the Python native bindings (`llmserde`), you can shell out to `llmserde-cli` in a data pipeline. For many captured replies, prefer its bounded `batch` command over starting one process per input.

```python
import subprocess

def sanitize_llm_text(raw_text: str) -> str:
    process = subprocess.run(
        ["llmserde-cli", "sanitize", "--repair-truncation"],
        input=raw_text.encode("utf-8"),
        capture_output=True,
        check=True
    )
    return process.stdout.decode("utf-8")
```

---

## 🚦 Exit Codes
- `0`: Success (JSON successfully extracted, sanitized, and/or validated).
- `1`: Parsing rejection (including ambiguity, duplicate keys, numeric policy, limits, incomplete input or deserialization failure).
- `2`: Validation Error (The sanitized JSON did not precisely match the provided `--schema`).
- `3`: IO Error (File missing, permission denied, bad schema, missing API key, contradictory flags).
- `4`: Provider Error (the model call failed: transport, authentication, an HTTP status, a broken stream, or unsuccessful/missing model completion). Separate from `1` on purpose — "the model refused" and "the model answered with something unparseable" want different handling, and collapsing them means a retry loop cannot tell a 429 from bad JSON.
## Native Responses

The `openai-responses` feature (included in `all-providers`) adds a separate
command over the client's native Responses API:

```bash
llmserde-cli responses --request response-request.json
llmserde-cli responses --request response-request.json --stream
```

The file is a native request with `model`, `input`, optional `text`, `tools`,
`previous_response_id` and other Responses fields. Set `store: false` explicitly
when retention is unwanted. The command's `--stream` flag determines the wire
mode, overriding the file's stream field. The default prints full response JSON;
streaming prints native events as JSON lines, preserving tool items and unknown
fields. This command does not convert Responses into canonical Chat.

Use `--base-url` (including `/v1`), `--timeout-secs`, or `--api-key-env` to configure
execution. OpenAI key/base URL environment defaults match the Chat client.
Failed, incomplete or cancelled responses, terminal error events and premature
stream EOF exit 4. Request/configuration and output errors exit 3. Queued
background responses are returned without polling. Existing `chat --schema`
validates output locally; it does not request provider-side schema constraints.

For the first release, start with OpenAI Chat, OpenAI Responses or Anthropic.
See the [support policy](https://github.com/llmserde/llmserde/blob/main/docs/SUPPORT.md)
for other adapters' evidence limits and the extension plan.


## Completion and preservation boundaries

`chat` text output (including `--sanitize` and `--schema`) requires a recorded
normal stop. Length limits, content filtering, missing/unknown finish reasons,
and recorded refusals exit 4 before text is rendered or sanitized. Protocol
formats (`--format canonical`, `--format raw`) retain the received response
and exit 4 for unsuccessful completion; a tool-call finish is valid protocol
data and grants no authority to execute a tool.

`stream` can emit partial output before learning how the model stopped. A
transport terminator alone does not make that output complete: each observed
choice needs a successful finish, otherwise the command exits 4. JSON mode
retains the chunks, including unsuccessful finish metadata. Consumers must
check the exit status before accepting streamed text as a final value.

`--format raw` means the parsed provider JSON value re-encoded as JSON, not the
original wire bytes. Whitespace, key order, duplicate keys and numeric spelling
are not preserved by that path. Canonical conversion has its own documented
preservation limits; it does not inherit the acceptance report of parsed text.

The standalone consumer check requires only Python 3 and a built or installed
binary. It uses offline parsing and synthetic loopback HTTP, with no model
credentials or proprietary components:

```bash
python3 scripts/verify-installed-cli.py /absolute/path/to/llmserde-cli
# For a --no-default-features installation:
python3 scripts/verify-installed-cli.py /absolute/path/to/llmserde-cli --parsing-only
```

The script checks help, stdout/stderr, report dispositions and rejection exits,
provider completion, premature EOF and response limits. It is not live-provider
conformance or proof of registry installation; record the binary's provenance
alongside its result.

Human stderr diagnostics escape terminal control characters and directional
formatting controls, including provider error bodies and caller-supplied paths.
Ordinary Unicode text remains readable. This affects terminal rendering only:
raw/structured JSON payload values remain unchanged, and successful model text
on stdout is still model content rather than a terminal-sanitized display API.

### Hugging Face Inference Providers

With the `openai` feature, `chat` and `stream` accept `--provider hugging-face`.
Set `HF_TOKEN` securely, then use `--model 'owner/served-model:provider'` with a
currently served pair. `LLMSERDE_HF_TOKEN` takes precedence; `--api-key-env VAR`
selects another credential variable. The profile reuses the client transport.
See the [HF guide](https://github.com/llmserde/llmserde-client/blob/main/docs/HUGGING_FACE.md)
for endpoint overrides, explicit upstream attribution and limitations.
Offline loopback tests cover this entry point; live-provider checks are **NOT RUN**.
`chat --schema` validates locally and does not request provider-side constraints.

## Qwen/Kimi and offline preflight

The `openai` feature includes `--provider qwen` and `--provider kimi` for `chat`
and `stream`. Qwen requires `--base-url` or `LLMSERDE_QWEN_BASE_URL` from the chosen
region/workspace. Credentials: `LLMSERDE_QWEN_API_KEY` then `DASHSCOPE_API_KEY`;
Kimi: `LLMSERDE_KIMI_API_KEY` then `MOONSHOT_API_KEY`. An explicit `--api-key-env`
checks only that variable. Kimi accepts `MOONSHOT_BASE_URL` or `--base-url`.
No OpenAI-key fallback occurs in either profile. Use `--request` to supply
model-specific options and full assistant/tool continuation. See the
[client profile guide](https://github.com/llmserde/llmserde-client/blob/main/docs/QWEN_KIMI.md).

```sh
llmserde-cli preflight --provider qwen --model YOUR_MODEL --base-url YOUR_WORKSPACE_BASE_URL
llmserde-cli chat --provider kimi --model YOUR_MODEL 'Return a short greeting'
```

`preflight` always exists, including in parsing-only builds, and never sends a
request or reads prompt stdin. It emits JSON with configured/rejected status,
compiled profiles, model, effective endpoint/timeout/body limits when available,
and credential presence (not value or validity). Native Responses uses
`--provider openai-responses` and its separate configuration. A missing compiled
feature differs from an unknown provider; missing keys/endpoints and invalid
configuration have separate codes. Deployment evidence remains `unverified`:
configuration success does not establish model availability or schema enforcement.
Exit codes: 0 configured, 2 rejected configuration, 3 output I/O failure. Endpoint
user-info, queries, fragments, whitespace and non-HTTP schemes are refused.
Keep credentials in the named environment variables, never in endpoint paths.

## JSONL batch parsing (offline)

```sh
printf '%s\n' '{"id":"first","text":"prefix {\"count\":2}"}' '{"text":"broken"}' |
  llmserde-cli batch --max-record-bytes 1048576
```

Each physical line is a JSON object containing required string `text` and optional
string/null `id`. Unknown or duplicate record fields are rejected. Blank lines,
invalid UTF-8, malformed JSON and over-limit records each produce a `record_error`;
none are skipped. LF separates records; CRLF is accepted JSON whitespace, with CR
counted in the byte limit. A final record without LF is processed. One-based
`record` ordinals count every physical record, including failures. Missing/null
IDs are emitted as null; IDs are caller labels and need not be unique.

A valid record produces `{batch_version:1, record, id, result}`, where `result` is
the complete existing acceptance/rejection envelope. Framing errors instead carry
`status:record_error` and a stable `error.code`. This wrapper does not create a new
parser-report version. Truncation repair and salvage are independent opt-ins;
`--candidate-selection` follows the same policy as `sanitize --report`.

Memory is bounded per record; over-limit input is discarded through the next LF,
then processing continues. The configurable physical-record ceiling is 1 byte to
16 MiB (default 1 MiB); the core's own input/depth limits still apply independently.
No file-wide accumulation occurs. `--output` must name a new file, protecting
existing input/evidence aliases. Output is streamed and flushed per line; a crash
or I/O error can leave a valid prefix and an incomplete last line. Consumers must
check process exit and JSONL framing. This is not an atomic whole-file operation.
Exit 0 means every row parsed (including explicitly allowed recovery), 1 means at
least one record/parser rejection, and 3 means I/O failure. Empty input succeeds
with zero rows; no complete-suite or nonempty-input claim follows from that exit.
The command is available without model/HTTP/TLS features and is not a provider
Batch API, retry mechanism or task scheduler.


### Native Ollama

`chat`, `stream` and `preflight` accept `--provider ollama-native` with the
`ollama` feature. Its default root is `http://localhost:11434` (override with
`--base-url` or `LLMSERDE_OLLAMA_NATIVE_BASE_URL`). `ollama` continues to identify
the distinct `/v1/chat/completions` compatibility surface.

```bash
llmserde-cli preflight --provider ollama-native --model YOUR_INSTALLED_MODEL
llmserde-cli chat --provider ollama-native --model YOUR_INSTALLED_MODEL 'Return {"local":true}'
llmserde-cli stream --provider ollama-native --model YOUR_INSTALLED_MODEL --json 'Say hello'
```

For native `format`, `think`, `options` and conversation history, pass a JSON
`--request` file. `--max-tokens` maps to `options.num_predict`; `--temperature`
maps to `options.temperature`. `--schema` validates the answer locally; native
`format` constrains generation separately. No tools are executed.

`python3 scripts/verify-ollama-native.py /absolute/path/to/llmserde-cli` exercises
an installed CLI against synthetic loopback HTTP. Add `--model EXACT_LOCAL_TAG`
to opt into two real calls to an already installed model on localhost:11434.
The script never downloads a model and records server/model and binary identity.
Local inference requires suitable hardware and available model weights.

### Multiple streamed choices

`stream` text output selects choice index **0**, independent of chunk array order.
Only that choice determines text-mode completion and refusal; a missing index 0
or unsuccessful completion fails. Transport/provider errors still fail the stream.
`stream --json` emits all canonical choices with their indices and retains the
existing whole-stream completion checks. Partial stdout is not proof of success.

## Contributing and security

Patches, fixtures and provider reports are welcome — see
[CONTRIBUTING.md](CONTRIBUTING.md).

[SECURITY.md](SECURITY.md) explains how we handle vulnerability reports.

## Contact

General questions go to [hello@llmserde.org](mailto:hello@llmserde.org).
Report suspected vulnerabilities privately to [security@llmserde.org](mailto:security@llmserde.org).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
