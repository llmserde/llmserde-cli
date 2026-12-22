# Contributing to llmserde-cli

For a documentation fix, edit the relevant Markdown file. To report a
parsing issue, include the CLI version, exact command, synthetic input,
expected output and observed exit code. The [browser demo](https://llmserde.org/#try)
can help reduce a reply to a small example. Saved tests include raw text.
Keep credentials, private prompts and user data out of issues.

## The family layout

To build the CLI, clone it and its four Cargo path dependencies into the
same parent directory.

```bash
mkdir llmserde-family && cd llmserde-family
for repo in llmserde llmserde-providers llmserde-jsonschema llmserde-client llmserde-cli; do
  git clone "https://github.com/llmserde/$repo.git"
done
cd llmserde-cli
```

CI uses the revisions in [release/manifest.json](release/manifest.json).
For changes spanning repositories, link the pull requests to one another.

## Local checks

```sh
cargo fmt --all --check
cargo test --locked --no-default-features
cargo test --locked --all-features
cargo clippy --locked --all-features --all-targets -- -D warnings
```

The parser-only build must work without HTTP or TLS dependencies.
For changes to feature gates, also build with a single Chat provider and
test the standalone Responses feature.

```sh
cargo build --locked --no-default-features --features anthropic
cargo test --locked --no-default-features --features openai-responses
```

## Choosing a test

- For shell behavior, assert the exit code and inspect stdout and stderr
  independently. For a JSON result, check the relevant fields. See
  [tests/report.rs](tests/report.rs) and [tests/batch_preflight.rs](tests/batch_preflight.rs).
- For a provider response, derive expectations from vendor documentation or
  a redacted capture. Protocol fixtures belong in
  [llmserde-providers](https://github.com/llmserde/llmserde-providers/tree/main/conformance).
- Keep parsing bounded and recovery explicit. Exercise the default rejection
  alongside any opt-in recovery path. For performance changes, check how work
  grows with input size.

Explain how to reproduce the original problem in the pull request. Report
suspected vulnerabilities privately using [SECURITY.md](SECURITY.md).

## Licence

By contributing you agree that your contributions are dual-licensed under
MIT OR Apache-2.0, matching the project.
