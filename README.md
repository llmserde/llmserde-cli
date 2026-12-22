# llmserde-cli

Parse saved model replies, inspect what changed, and validate JSON against a
local schema. The CLI can also send prompts and stream replies through
[`llmserde-client`](https://github.com/llmserde/llmserde-client).

[Try the parser in your browser](https://llmserde.org/#try) · [Batch processing](#jsonl-batch-parsing-offline) · [Exit codes](#exit-codes)

## Install and try it

Install [the CLI](https://crates.io/crates/llmserde-cli/0.1.0) with Rust 1.88 or newer.
For Debian and Ubuntu on amd64, you can also use [APT or a standalone .deb](https://llmserde.org/install.html#debian-and-ubuntu).

```sh
cargo install llmserde-cli --version 0.1.0 --locked
```

Try the document tagger from the homepage without an API key.

```sh
printf '%s\n%s' 'Suggested tags:' '{"tags":["rust","json"],}' | llmserde-cli sanitize --report
```

The value is `{"tags":["rust","json"]}`. The [report](https://llmserde.org/getting-started.html#inspect-a-cli-result)
records both `extract_candidate` and `syntax_normalization`. Remove the trailing
comma and run the command again. The tags stay the same and only extraction
remains in the operations list.

## Commands

| Command | Use it to |
| --- | --- |
| `sanitize` | Select one JSON value from text. Add `--report` for the decision and its evidence. |
| `validate` | Parse a reply and check the value against a local JSON Schema. |
| `batch` | Process saved replies from JSONL and emit a result for each line. |
| `preflight` | Inspect configuration offline, including which profiles are available. |
| `providers` | List compiled Chat profiles and credential variable names. |
| `chat`, `stream` | Send a prompt and print the reply or its chunks. |
| `responses` | Run an OpenAI Responses request using its native request format. |

Run `llmserde-cli --help` for the commands in your build and
`llmserde-cli sanitize --help` for command-specific options.
Provider commands depend on the enabled features.

## Build from source

Follow [the checkout instructions](CONTRIBUTING.md#the-family-layout) to
clone the four sibling dependencies. From the CLI directory, choose a build.

```sh
# All providers
cargo install --locked --path .

# Anthropic only
cargo install --locked --path . --no-default-features --features anthropic

# Offline parsing and configuration checks, without the HTTP stack
cargo install --locked --path . --no-default-features
```

## Usage

### Parse a saved reply

`sanitize` reads from standard input or `--file`. By default it rejects
duplicate keys and competing values. Use `--report` to see why a reply failed.
For example, save this model reply as `llm_output.txt`.

````text
Here is your requested configuration:
```json
{
  "server": "localhost",
  "port": 8080,
  "features": ["logging", "auth",], // trailing comma
}
```
Enjoy!
````

```sh
llmserde-cli sanitize --file llm_output.txt
```

The command extracts the fenced object and normalizes its syntax.

```json
{
  "server": "localhost",
  "port": 8080,
  "features": ["logging", "auth"]
}
```

### Validate a value against a schema

Save this schema as `config.schema.json`. It requires an integer port.

```json
{"type":"object","required":["port"],"properties":{"port":{"type":"integer"}}}
```

```sh
llmserde-cli validate --file llm_output.txt --schema config.schema.json --output valid_config.json
printf '%s' '{"port":"8080"}' | llmserde-cli validate --schema config.schema.json
```

The first command writes the validated object. The second exits with code
`2` and prints `validation failed (1 error(s))` on stderr. The diagnostic
gives the error count and omits the instance data.

### Call a model

With a configured Anthropic account, set `ANTHROPIC_MODEL` to an available
Messages model and run the following command. This sends a real request and
validates the reply locally against the schema above.

```sh
llmserde-cli chat --provider anthropic --model "${ANTHROPIC_MODEL:?select an available Messages model}" \
  --schema config.schema.json 'Return JSON with an integer port for HTTPS.'
```

`--schema` implies `--sanitize`. Your application still checks the facts and
decides whether to use the result. Successful outputs can contain original
application data. Treat captured replies and reports as private.

### Credentials

The CLI reads API keys from the environment. Pass the variable name to
`--api-key-env` to override the default. Keep key values out of command
arguments, where shell history and process listings can expose them.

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

Recovery requires explicit options. Each option can be used independently.

- `--repair-truncation` closes open delimiters or strings. For example,
  `{"key": "trunc` becomes `{"key": "trunc"}`. The string can still be incomplete.
- `sanitize --report --salvage-nested` can accept a complete value inside
  an unfinished container. For `{"tool":"x","args":["a","b"]` the value
  may be just `["a","b"]`.

Inspect `report.outcome.was_repaired` and `report.outcome.was_salvaged`
when using `--report`. Without either option, incomplete input can fail
even when an inner value looks valid. The core limits raw input to 2 MiB
and each extracted candidate to 1 MiB.

## Integration examples

### Inspect a captured Chat response

If you already have an OpenAI Chat response saved as `response.json`,
extract the assistant text with `jq` and pipe it into the parser.

```sh
jq -er '.choices[0].message.content' response.json | llmserde-cli sanitize --report
```

### Call the CLI from Python

```python
import json
import subprocess

def inspect_reply(text):
    result = subprocess.run(
        ["llmserde-cli", "sanitize", "--report"],
        input=text, text=True, capture_output=True,
    )
    if result.returncode not in (0, 1):
        result.check_returncode()
    return json.loads(result.stdout)
```

For multiple saved replies, use [batch](#jsonl-batch-parsing-offline)
or the [Python package](https://llmserde.org/install.html#python).

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Success |
| 1 | Parser or batch record rejection, including incomplete input or ambiguous candidates |
| 2 | Schema validation failed, preflight rejected the configuration, or command-line usage was invalid |
| 3 | I/O or configuration error, such as a missing key or invalid schema file |
| 4 | Provider failure, including a transport error, unsuccessful completion or broken stream |

Check the diagnostic before retrying. For a transient rate limit, respect the
suggested delay and limit retries. For a retired model, choose an available model.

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

## Hugging Face Inference Providers

With the `openai` feature, `chat` and `stream` accept `--provider hugging-face`.
Set `HF_TOKEN` securely, then use `--model 'owner/served-model:provider'` with a
currently served pair. `LLMSERDE_HF_TOKEN` takes precedence; `--api-key-env VAR`
selects another credential variable. The profile reuses the client transport.
See the [HF guide](https://github.com/llmserde/llmserde-client/blob/main/docs/HUGGING_FACE.md)
for endpoint overrides, explicit upstream attribution and limitations.
Loopback tests cover this entry point. Live-provider checks remain open.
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

## Native Ollama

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

## Multiple streamed choices

`stream` text output selects choice index **0**, independent of chunk array order.
Only that choice determines text-mode completion and refusal; a missing index 0
or unsuccessful completion fails. Transport/provider errors still fail the stream.
`stream --json` emits all canonical choices with their indices and retains the
existing whole-stream completion checks. Partial stdout is not proof of success.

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

## Contributing and security

Patches, fixtures and provider reports are welcome — see
[CONTRIBUTING.md](CONTRIBUTING.md).

[SECURITY.md](SECURITY.md) explains how we handle vulnerability reports.

General questions go to [hello@llmserde.org](mailto:hello@llmserde.org).
Report suspected vulnerabilities privately to [security@llmserde.org](mailto:security@llmserde.org).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
