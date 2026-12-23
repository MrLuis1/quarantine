# Configuration

> Living document: it is updated with every change to what can or cannot be configured.
> Status: the configuration is parsed and validated; the commands that use it are not built yet.

## Where the file lives

quarantine reads one optional TOML file:

1. `$XDG_CONFIG_HOME/quarantine/config.toml`, when `XDG_CONFIG_HOME` is set to an absolute path.
2. Otherwise `~/.config/quarantine/config.toml`.

No file means every value takes its default. You only write the keys you want to change.

## Strict by design

- An unknown key (including a typo) is an error, never ignored.
- A wrong type or an invalid value is an error.
- Errors name the file, the line, the column and show the offending line, for example:

  ```text
  /Users/you/.config/quarantine/config.toml:3:1: unknown field `forward_agent`, expected one of `cpus`, `memory_gib`, `disk_gib`
    3 | forward_agent = true
  ```

## Keys

### `[vm]`: resources of every VM

| Key | Type | Default | Allowed |
| --- | --- | --- | --- |
| `cpus` | integer | `4` | 1 up to the CPUs of your computer |
| `memory_gib` | integer | `6` | 2 up to the RAM of your computer (GiB, read with `/usr/sbin/sysctl`) |
| `disk_gib` | integer | `40` | 10 to 500. A maximum: the disk only uses what the VM writes |

The defaults are checked too: on a computer with fewer than 4 CPUs or 6 GiB of RAM, set lower values.

### `[network]`: guest networking

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `block_lan` | boolean | `true` | Block traffic from the VM to your local network (router, other devices, your computer's LAN address). The Internet keeps working. |
| `dns` | list of IP addresses | `["1.1.1.1", "9.9.9.9"]` | The only resolvers the VM may query (enforced by its firewall whether or not `block_lan` is on), so local and VPN names do not leak through your computer. At least one, no duplicates. Loopback, `0.0.0.0` and multicast addresses are rejected; local-network addresses (`192.168.x.x`, `10.x.x.x`, …) are rejected while `block_lan = true`. |

### `[tools]`: installed in the base VM

| Key | Type | Default | Installs |
| --- | --- | --- | --- |
| `node` | boolean | `true` | Node.js (nvm), npm, pnpm |
| `python` | boolean | `true` | Python 3, uv |
| `docker` | boolean | `true` | Rootless Docker |

### `[personal]`: your own setup, all off by default

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `neovim` | boolean | `false` | Copy your `~/.config/nvim`, with the same Neovim release and plugin versions as your computer |
| `starship` | boolean | `false` | Copy your Starship config |
| `shell` | `"bash"` or `"zsh"` | `"bash"` | Login shell in the VM (zsh adds autosuggestions and syntax highlighting) |
| `nvim_extras` | list of strings | `[]` | LazyVim extras enabled only inside the VM, e.g. `"lang.typescript"`. Must start with a lowercase letter; only lowercase letters, digits, `.`, `_`, `-`; at most 100 characters; no duplicates |
| `clipboard` | boolean | `false` | Copy from the VM to your computer clipboard (OSC 52). The VM never reads your clipboard |

Nothing personal is copied unless you turn it on, and quarantine never installs something you did
not ask for to fill a gap: with `neovim = true`, Neovim and `~/.config/nvim` must exist on your
computer, and `nvim_extras` needs a LazyVim configuration. Otherwise `quarantine init` stops before
touching any VM and says what is missing. `clipboard` and `nvim_extras` require `neovim = true`.
A Neovim configuration that does not use lazy.nvim is copied as is.

The personal setup is applied to the base VM by `quarantine init` and recorded in it, so
`quarantine doctor` warns when you change it and the base needs `quarantine init --rebuild`.

Status: every personal option is applied (verified on a real VM). With `neovim = true` the VM gets
the same Neovim release as your computer and your plugins at the commits in your `lazy-lock.json`
(restored, never updated); `nvim_extras` are added only to the VM's copy of `lazyvim.json`; language
servers that LazyVim installs through Mason download on first use inside the VM.

Always set up, not configurable because it is harmless: `eza` listings (`ls`, `la`, `ll`,
`tree`) and your terminal's description (terminfo, e.g. for Ghostty) so `clear` and colors work.

## Example

```toml
[vm]
memory_gib = 8

[personal]
neovim = true
shell = "zsh"
nvim_extras = ["lang.typescript", "lang.angular"]
```

## Not configurable (by design)

These protections are fixed. There is no key for them, so they cannot be turned off by mistake.

| Protection | Why it is fixed |
| --- | --- |
| No folders shared with the computer | A shared folder is the shortest path to your files and keys |
| No SSH agent forwarding, no host public keys copied | A forwarded agent lets the VM use your keys while you are connected |
| No host credentials inside the VM | Nothing to steal if the project is malicious |
| VM ports reachable only from `127.0.0.1` on the computer | Apps running in the VM are not exposed to your network |
| The computer's own localhost is unreachable from the VM | Local services on your computer (databases, dev servers) stay out of reach |
| DNS only to the configured resolvers, never through your computer | Your computer's resolver knows local and VPN names |
| Host proxy settings are not copied | Proxy URLs can carry credentials |
| Anonymous user inside the VM | Your name does not leak into the VM |
| Docker is rootless and its socket is not shared with the computer | Docker cannot become a door to the host |
| Repositories are cloned only over `https://` | No other git transports, no credentials needed |
| Dependencies and submodules are never installed or fetched automatically | You review the project before any of its code runs |
| Each VM asks for its own `sudo` password when created | Code running as your user cannot silently become root |

Status: the VM template enforces these settings (verified on a real VM). The isolation guard
re-checks them from the configuration Lima resolved for the VM and from inside the running guest
(firewall loaded, no host filesystem mounted, no SSH agent, `sudo` needs a password) and refuses
a VM that fails any check. `quarantine init` runs the guard on the base, `quarantine new` sets the
sandbox's own `sudo` password and runs the guard before cloning anything, and `quarantine open`
runs it again every time (all verified on real VMs).
