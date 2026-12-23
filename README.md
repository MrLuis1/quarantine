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

## What quarantine does not promise

quarantine **reduces** the risk; it does **not** make you unhackable. Running someone else's
code is never completely safe, even in a VM:

- A flaw in the virtualization layer could let code escape the VM. It is rare, but possible.
- Code that becomes root inside the VM can disable its firewall and reach your local network.
- Anything you take out of the VM (files, copied text, a push with real credentials) leaves the
  protection behind.
- An app you open in your browser runs its JavaScript there.

Use it as one layer of protection, keep your system and tools updated, and read
[THREAT_MODEL.md](THREAT_MODEL.md) to know exactly where the limits are.

## Status

Pre-release (v0.1). macOS on Apple Silicon and Intel. Linux and Windows hosts are planned.

## What the VM includes

**Out of the box** (no configuration needed):

- Ubuntu LTS with `git`, `curl`, build tools, `jq`, `ripgrep`, `fd` and `vim`/`nano`
- `ls`, `la`, `ll` and `tree` as friendly listings (eza)
- Node.js LTS (nvm) with npm and pnpm, Python 3 with uv, rootless Docker
- `bash` as the shell
- 4 CPUs, 6 GiB of memory, up to 40 GiB of disk
- Local network blocked, public DNS (1.1.1.1, 9.9.9.9)

**Off until you turn it on**: Neovim (your own config and plugin versions), zsh, Starship,
LazyVim extras and copying from the VM to your clipboard.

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

## Configuration (optional)

quarantine works without any configuration file and **never creates one**: without it, every VM
gets the defaults above. Create the file only to change something:

```sh
mkdir -p ~/.config/quarantine
nvim ~/.config/quarantine/config.toml     # or any editor
```

Write only the keys you want to change; everything else keeps its default. For example, to
bring your own terminal and editor:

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

The base VM is built once, so apply changes by rebuilding it; sandboxes created afterwards get
them (existing sandboxes do not change):

```sh
quarantine init --rebuild
quarantine doctor           # warns if the base no longer matches your configuration
```

`~/.config` is a hidden folder: in Finder press `Cmd + Shift + G` and type
`~/.config/quarantine`. Every key, its default and its limits are in
[docs/CONFIGURATION.md](docs/CONFIGURATION.md). The isolation itself is not configurable.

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
