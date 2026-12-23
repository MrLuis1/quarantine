# quarantine

A disposable, isolated environment to clone, test and run third-party projects away from your real machine. It does not remove every risk, but it drastically reduces what a malicious repo can reach: your files, credentials, local network and sessions.

## Status

Pre-alpha. v0.1 is in progress and nothing is usable yet: the binary currently only prints its
version and help. The first target platform is macOS on Apple Silicon and Intel.

## Requirements

- macOS (Apple Silicon or Intel)
- [Lima](https://lima-vm.io/)
- [Rust](https://rustup.rs/) to build from source (the toolchain is pinned in `rust-toolchain.toml`)

## Development

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo deny check
```

## License

MIT — see [LICENSE](LICENSE).
