# LLMSerde APT archive

The [signed APT repository](https://llmserde.org/apt/) distributes `llmserde-cli` for amd64 Debian and Ubuntu systems with glibc 2.34 or newer. Compare the public key fingerprint before installation.

| Identity | Fingerprint |
|---|---|
| Archive certificate | `7CAB 0A1F F4AD 260B B8D4 72A7 4A5F 4654 E562 B554` |
| Signing subkey | `748A 9328 AFC1 6FF8 D0C6 B9EF 2960 3E00 C73F B29F` |

The repository key is scoped with `Signed-By`. See [installation and removal](https://github.com/llmserde/apt#readme).
For a single installation, the [0.1.0 release](https://github.com/llmserde/llmserde-cli/releases/tag/v0.1.0) includes the package and its build scripts.

```bash
base=https://github.com/llmserde/llmserde-cli/releases/download/v0.1.0
deb=llmserde-cli_0.1.0-1_amd64.deb
curl -fSL "$base/$deb" -o "$deb" &&
echo "fead71e4a155666fcceaf45d0c6bb75aedb41e13c04545fcbf35822bb84497db  $deb" | sha256sum --check &&
sudo apt install "./$deb"
```

Run `/usr/bin/llmserde-cli --version` to check the packaged executable.
If you also installed a Cargo binary, check `type -a llmserde-cli` for the order your shell uses.
