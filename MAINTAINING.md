# Maintaining llmserde-cli

See [GOVERNANCE.md](GOVERNANCE.md) for maintainer responsibilities and
[CONTRIBUTING.md](CONTRIBUTING.md) for the local checkout and test commands.

## Where changes belong

- The CLI owns command-line arguments, files, stdin, stdout, diagnostic
  rendering and [exit codes](README.md#exit-codes).
- [llmserde](https://github.com/llmserde/llmserde) owns extraction,
  normalization, recovery, size limits and the acceptance report. Keep every
  parsing command on that path. A former CLI implementation of truncation
  repair bypassed the core input limits.
- [llmserde-client](https://github.com/llmserde/llmserde-client) handles HTTP,
  authentication and streaming. Only model commands start the async runtime.
  Keep orchestration and retries in the calling application.
- [llmserde-providers](https://github.com/llmserde/llmserde-providers) translates
  provider formats. [llmserde-jsonschema](https://github.com/llmserde/llmserde-jsonschema)
  handles generation constraints. The CLI separately validates the selected
  JSON value when a user supplies a local schema.

## Reviewing a change

Check whether the expected result comes from a documented contract or an
independent fixture. For malformed or truncated input, check bounds and
default rejection. If the caller opts into recovery, the result must
identify what happened. Check that errors omit private input and that a
partial stream cannot be mistaken for successful completion.

The [installed CLI check](scripts/verify-installed-cli.py) covers offline
commands and synthetic loopback requests. Run it against the actual binary,
recording its provenance. Use the second command for a parser-only build.

```sh
python3 scripts/verify-installed-cli.py /path/to/llmserde-cli
python3 scripts/verify-installed-cli.py /path/to/offline/llmserde-cli --parsing-only
```

## Release

Follow the [frozen inputs guide](release/README.md) and review
[the release workflow](.github/workflows/release.yml) before tagging.
The CLI depends on published versions of the core and client crates.
Verify their availability and the exact sibling revisions in the manifest.

For Debian packages, see [APT.md](APT.md) and the
[signed archive](https://github.com/llmserde/apt). Keep release checksums
and archive key fingerprints tied to the distributed artifacts.
