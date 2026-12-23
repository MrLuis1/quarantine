# Threat model

quarantine reduces what a malicious repository can reach. It does not make running untrusted
code safe; it makes a successful attack much less likely and much less damaging.

## What we defend against

Third-party projects you clone to evaluate or test (technical interviews, unknown repositories)
that run hostile code when you install dependencies, build, run tests or open them in a tool:
`postinstall` scripts, build hooks, malicious packages, booby-trapped editor tasks. The typical
goal of such code is to steal credentials (SSH keys, tokens, `.env` files, browser sessions,
crypto wallets) or to move into your network.

## What protects you

| Layer | Protection | Enforced by |
| --- | --- | --- |
| Separate machine | The project runs in a Linux VM (Apple Virtualization.framework), never on your computer | Lima |
| Your files | No folder of your computer is shared with the VM | template; checked by the guard |
| Your keys | No SSH agent forwarding, no host public keys, no host credentials | template; checked by the guard |
| Your computer's services | The VM cannot reach your computer's localhost (`hostLoopback: false`, enforced on the computer side) | Lima; checked by the guard |
| Your network | Traffic to the local network (router, devices, your computer's LAN address) is rejected; the Internet works | firewall inside the VM; checked by the guard |
| Your names | DNS only to public resolvers, never through your computer, so local and VPN names do not leak | firewall inside the VM |
| Your exposure | Ports opened in the VM are reachable only from `127.0.0.1` on your computer | template; checked by the guard |
| Root in the VM | Each sandbox has its own `sudo` password, set before any project code exists; no cached `sudo` | per-boot policy; checked by the guard |
| Your review | Dependencies are never installed and submodules never fetched automatically | `quarantine new` |
| Bad input | Repository URLs must be `https://` with shell-safe characters; nothing reaches a shell unescaped | `quarantine new` |
| Drift | `quarantine open` re-checks the isolation every time; `quarantine doctor` checks everything | the guard |
| Disposal | A sandbox is deleted with everything in it; a half-made sandbox is deleted automatically | `quarantine rm`, `quarantine new` |

The guard fails closed: a check that cannot run counts as a failure.

## What is NOT protected (residual risk)

- **Code that becomes root inside the VM** can remove the firewall and reach your local network
  (including services on your computer's LAN address). It still cannot read your computer's files or keys,
  and your computer's localhost stays blocked by Lima from outside the VM. A fake `sudo` planted by
  project code could capture the sandbox password the next time you type it: install system
  packages before running project code, and use a password unique to each sandbox.
- **VM escapes**: a vulnerability in the hypervisor (Apple Virtualization.framework) or in Lima
  could let code out of the VM. This is rare and outside what quarantine can control.
- **Your browser**: opening an app from the VM at `localhost:<port>` runs its JavaScript in your
  browser. Use a private window or a separate browser profile without your sessions and
  extensions (cookies are shared across `localhost` ports).
- **Anything you take out of the VM**: copied text, files you move to your computer, pushes made with
  credentials you put inside the VM. Use a separate GitHub account or a short-lived token limited
  to one repository if you must push.
- **IPv6**: global IPv6 addresses of local devices cannot be told apart from Internet addresses,
  so they are not blocked. Today Lima's VM network is IPv4-only, so the VM cannot reach them.
- **Supply chain of the VM itself**: the base VM downloads its tools from the Internet. The install
  scripts are pinned and verified before they run (Docker's install script at a fixed commit with
  Docker 29.10.2, nvm v0.40.3 and uv 0.14.0, each checked against a SHA-256 kept in this
  repository), and with `personal.neovim` the Neovim archive is checked against the SHA-256 that
  GitHub publishes for that release before it is unpacked. What those tools then fetch (Ubuntu and
  Docker packages, signed by their publishers; Node.js through nvm; npm packages) is trusted as
  published. This affects the disposable VM, not your computer.
- **What you copy in with the personal setup**: with `personal.neovim` or `personal.starship`,
  those configuration directories are copied into the base VM. Do not keep secrets in them.
- **Editors and AI agents on your computer**: pointing a host editor's remote mode or an AI agent at
  the repository brings the repository's content back to your computer, where prompts or tasks could
  act with your credentials. Edit inside the VM.

## Reporting

If you find a way around a protection listed above, please open a private security advisory on
the repository instead of a public issue.
