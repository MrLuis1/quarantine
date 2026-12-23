# quarantine

A disposable, isolated environment to clone, test and run third-party projects away from your
real machine. It does not remove every risk, but it drastically reduces what a malicious repo can
reach: your files, credentials, local network and sessions.

```sh
quarantine new https://github.com/someone/take-home-test
```

That creates a fresh Linux VM, gives it its own `sudo` password, verifies that it is isolated,
clones the repository inside and opens a shell there. When you are done, `quarantine rm` deletes
it with everything in it.

## Why

Working with a stranger's repository runs their code on your machine far more often than it
seems, and long before you read it:

- **Installing dependencies**: `postinstall` scripts (npm, pnpm, yarn), `setup.py` (pip),
  `build.rs` (cargo), native extensions, and any malicious or hijacked package deep in the
  dependency tree.
- **Building, testing and running**: `Makefile`s, Gradle and Maven plugins, test suites, dev
  servers, `docker compose` files that mount your home folder or run privileged containers.
- **Just opening it**: editor tasks and workspace settings, `.envrc` files (direnv), git hooks
  installed by tools such as husky, and AI coding agents that follow instructions hidden in the
  repository.

All of that runs with your user's access: SSH keys, cloud and GitHub tokens, `.env` files, browser
sessions, password managers and crypto wallets, plus every device and service on your network.

quarantine moves all of it into a disposable VM that shares nothing with your computer: no
folders, no keys, no credentials, no access to your local network or to your computer's own
services. If something malicious runs, it finds an empty machine, and deleting the sandbox
removes it. See [THREAT_MODEL.md](THREAT_MODEL.md) for what is and is not protected.

## Status

Pre-release (v0.1). macOS on Apple Silicon and Intel. Linux and Windows hosts are planned.

## Requirements

- macOS 13 or newer
- [Lima](https://lima-vm.io) 2.3.0 or newer: `brew install lima`
- To build from source: Rust via [rustup](https://rustup.rs) (the exact version is pinned in
  `rust-toolchain.toml`)

## Install

```sh
git clone https://github.com/<owner>/quarantine && cd quarantine
cargo install --path . --locked
```

This puts `quarantine` and its short alias `qtine` in `~/.cargo/bin`, which rustup adds to your
`PATH`. Both are the same program: `qtine new <url>` is `quarantine new <url>`.

## Usage

```sh
quarantine init                    # build the base VM (once, a few minutes)
quarantine new <https-url>         # sandbox + repository; asks for the sandbox's sudo password
quarantine open <name>             # shell in the sandbox's repository (re-checks isolation)
quarantine list                    # base and sandboxes with their status
quarantine stop <name>             # stop a sandbox, keeping its data
quarantine rm <name>               # delete a sandbox and everything in it
quarantine doctor [name]           # read-only diagnosis of everything, or of one VM
quarantine init --rebuild          # rebuild the base after changing the configuration
```

Inside a sandbox:

- Review the project before running anything: `package.json` scripts, `Makefile`, hooks.
- Install system packages (`sudo apt ...`) **before** running project code.
- If the repository has git submodules, `quarantine new` says so; review `.gitmodules`, then
  run `git submodule update --init --recursive`.
- Apps you start are reachable on your computer at `http://localhost:<port>`. Open them in a private
  window.
- `exit` returns to your computer; the sandbox keeps running until `quarantine stop`.

`quarantine new` options: `--name <name>`, `--no-open`, and `--password-stdin` (read the
password from stdin, for scripts).

## Configuration

Optional, at `~/.config/quarantine/config.toml`: VM resources, DNS resolvers, local-network
blocking, which tools the base VM gets (Node, Python, Docker) and your personal setup (zsh,
Starship, your Neovim with the same versions as on your computer, clipboard). The isolation itself is not
configurable. Everything is described in [docs/CONFIGURATION.md](docs/CONFIGURATION.md).

```toml
[vm]
memory_gib = 8

[personal]
shell = "zsh"
starship = true
neovim = true
nvim_extras = ["lang.typescript"]
clipboard = true
```

## How it works

- **Lima** runs the VMs with Apple's Virtualization.framework. quarantine talks to it only
  through `limactl`.
- **The base VM** (`quarantine init`) is built from a hardened template that quarantine
  generates from your configuration. Every sandbox is a copy of it.
- **The guard** checks each VM before use: the configuration Lima actually applies and, inside
  the running VM, the firewall, mounts, SSH agent and `sudo` password. It refuses to continue if
  anything is off.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --locked --all-features
cargo test --test template -- --ignored   # validates the template with the real Lima
cargo deny check
```

The code forbids `unsafe`, denies `unwrap`/`expect`/`panic` outside tests and runs clippy's
pedantic lints as errors. Tests use a scripted VM engine, so they need no VM.

## License

MIT. See [LICENSE](LICENSE).
