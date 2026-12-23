//! Optional personal setup applied to the base VM by `quarantine init` (`[personal]` in the
//! configuration). Sandboxes inherit it because they are copies of the base.
//!
//! Host files reach the guest through stdin or `limactl copy`, never inside a command line.
//! Nothing here changes an isolation setting.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::config::{PersonalConfig, Shell};
use crate::lima::{InstanceName, VmEngine};
use crate::template::GUEST_USER;
use crate::ui::Ui;

use super::{Error, Result};

const ZSHRC: &str = include_str!("assets/zshrc");
const NVIM_CLIPBOARD: &str = include_str!("assets/nvim-clipboard.lua");

/// What the host offers to copy into the VM. Detected once; tests build it by hand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostSetup {
    /// Compiled terminfo source (`infocmp -x`) for the host terminal, when the guest may lack it
    /// (e.g. `xterm-ghostty`).
    pub terminfo: Option<Vec<u8>>,
    /// The host Starship configuration file.
    pub starship_config: Option<PathBuf>,
    /// The host Neovim configuration directory (`~/.config/nvim`).
    pub nvim_config: Option<PathBuf>,
    /// The host Neovim release, such as `v0.12.6`.
    pub nvim_version: Option<String>,
    /// The Neovim configuration pins plugins with lazy.nvim (`lazy-lock.json` exists).
    pub nvim_uses_lazy: bool,
    /// The Neovim configuration is LazyVim (`lazyvim.json` exists), so extras can be enabled.
    pub nvim_uses_lazyvim: bool,
    /// Official SHA-256 of the host's Neovim release archives for Linux, as published by GitHub.
    pub nvim_checksums: Option<NvimChecksums>,
}

/// SHA-256 (64 lowercase hex digits) of the Neovim Linux release archives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NvimChecksums {
    /// `nvim-linux-arm64.tar.gz`.
    pub arm64: String,
    /// `nvim-linux-x86_64.tar.gz`.
    pub x86_64: String,
}

impl NvimChecksums {
    /// Reads the digests of the two Linux archives from a GitHub release JSON document.
    #[must_use]
    pub fn from_release_json(json: &str) -> Option<Self> {
        let release: serde_json::Value = serde_json::from_str(json).ok()?;
        let digest = |name: &str| -> Option<String> {
            let asset = release
                .get("assets")?
                .as_array()?
                .iter()
                .find(|a| a.get("name").and_then(serde_json::Value::as_str) == Some(name))?;
            let hex = asset.get("digest")?.as_str()?.strip_prefix("sha256:")?;
            let valid = hex.len() == 64
                && hex
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
            valid.then(|| hex.to_owned())
        };
        Some(Self {
            arm64: digest("nvim-linux-arm64.tar.gz")?,
            x86_64: digest("nvim-linux-x86_64.tar.gz")?,
        })
    }
}

impl HostSetup {
    /// Looks at the current terminal and the user's configuration files.
    #[must_use]
    pub fn detect() -> Self {
        let home = env::var_os("HOME").map(PathBuf::from);
        let starship_config = env::var_os("STARSHIP_CONFIG")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".config/starship.toml")))
            .filter(|p| p.is_file());
        let nvim_dir = home.as_ref().map(|h| h.join(".config/nvim"));
        Self {
            terminfo: terminfo_source(),
            starship_config,
            ..Self::with_neovim(nvim_version(), nvim_dir.as_deref())
        }
    }

    /// The Neovim part of the host setup: `version` (if Neovim is installed) and the configuration
    /// directory `dir` (if it exists), with the marker files that tell how it manages plugins.
    #[must_use]
    pub fn with_neovim(version: Option<String>, dir: Option<&Path>) -> Self {
        let dir = dir.filter(|d| d.is_dir());
        Self {
            nvim_uses_lazy: has_file(dir, LAZY_LOCK),
            nvim_uses_lazyvim: has_file(dir, LAZYVIM_JSON),
            nvim_config: dir.map(Path::to_path_buf),
            nvim_version: version,
            ..Self::default()
        }
    }

    /// Asks GitHub for the official checksums of the host's Neovim release (one HTTPS request
    /// through `curl`). Only needed with `personal.neovim`; failures leave `nvim_checksums` empty
    /// and `preflight` refuses to continue.
    #[must_use]
    pub fn with_nvim_checksums(mut self) -> Self {
        if let Some(version) = self.nvim_version.as_deref().filter(|v| is_release(v)) {
            let url = format!("https://api.github.com/repos/neovim/neovim/releases/tags/{version}");
            self.nvim_checksums = Command::new("curl")
                .args(["-fsSL", "-H", "Accept: application/vnd.github+json", &url])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| {
                    NvimChecksums::from_release_json(&String::from_utf8_lossy(&o.stdout))
                });
        }
        self
    }

    /// The Neovim release and configuration to copy, or what is missing on the host. The single
    /// place that decides whether `personal.neovim` can be honored.
    fn neovim_source(&self) -> Result<(&str, &Path)> {
        let missing = |what: &str| {
            Error::Provisioning(format!(
                "personal.neovim is on, but {what} was not found on this Mac; install and \
                 configure Neovim first, or set personal.neovim = false"
            ))
        };
        let version = self
            .nvim_version
            .as_deref()
            .ok_or_else(|| missing("Neovim (`nvim --version`)"))?;
        let config = self
            .nvim_config
            .as_deref()
            .ok_or_else(|| missing("its configuration (~/.config/nvim)"))?;
        if !is_release(version) {
            return Err(Error::Provisioning(format!(
                "unexpected Neovim version {version:?}"
            )));
        }
        if self.nvim_uses_lazyvim && !self.nvim_uses_lazy {
            return Err(Error::Provisioning(format!(
                "your LazyVim configuration has no {LAZY_LOCK}, so the plugin versions of your Mac \
                 cannot be matched; open nvim once on your Mac to create it"
            )));
        }
        if self.nvim_checksums.is_none() {
            return Err(Error::Provisioning(format!(
                "could not get the official checksums of Neovim {version} from GitHub, so it \
                 cannot be verified; check your connection and retry"
            )));
        }
        Ok((version, config))
    }
}

/// lazy.nvim's lockfile: plugin commits to restore.
const LAZY_LOCK: &str = "lazy-lock.json";
/// LazyVim's settings file, where extras are listed.
const LAZYVIM_JSON: &str = "lazyvim.json";

fn has_file(dir: Option<&Path>, name: &str) -> bool {
    dir.is_some_and(|d| d.join(name).is_file())
}

/// `v0.12.6` from the first line of `nvim --version` (`NVIM v0.12.6`), if it looks like a release.
fn nvim_version() -> Option<String> {
    let output = Command::new("nvim")
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.lines().next()?.split_whitespace().nth(1)?.to_owned();
    is_release(&version).then_some(version)
}

/// `vMAJOR.MINOR.PATCH` with digits only: safe to put in a download URL.
fn is_release(version: &str) -> bool {
    let Some(numbers) = version.strip_prefix('v') else {
        return false;
    };
    let parts: Vec<&str> = numbers.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

/// `infocmp -x $TERM`, also looking inside Ghostty's bundle, for terminals Ubuntu does not ship.
fn terminfo_source() -> Option<Vec<u8>> {
    let term = env::var("TERM").ok()?;
    let safe = !term.is_empty()
        && term
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '+'));
    if !safe
        || matches!(
            term.as_str(),
            "xterm-256color" | "xterm" | "screen-256color" | "tmux-256color" | "dumb"
        )
    {
        return None;
    }
    let mut dirs: Vec<Option<std::ffi::OsString>> = vec![env::var_os("TERMINFO"), None];
    dirs.push(Some(
        "/Applications/Ghostty.app/Contents/Resources/terminfo".into(),
    ));
    for dir in dirs {
        let mut command = Command::new("infocmp");
        command
            .arg("-x")
            .arg(&term)
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        match &dir {
            Some(d) => command.env("TERMINFO", d),
            None => command.env_remove("TERMINFO"),
        };
        if let Ok(output) = command.output()
            && output.status.success()
            && !output.stdout.is_empty()
        {
            return Some(output.stdout);
        }
    }
    None
}

/// Checks, before any VM is touched, that what `[personal]` asks for exists on this Mac.
/// quarantine never installs something you did not ask for to fill a gap.
///
/// # Errors
///
/// [`Error::Provisioning`] explaining what is missing.
pub(super) fn preflight(personal: &PersonalConfig, host: &HostSetup) -> Result<()> {
    if !personal.neovim {
        return Ok(());
    }
    host.neovim_source()?;
    if !personal.nvim_extras.is_empty() && !host.nvim_uses_lazyvim {
        return Err(Error::Provisioning(
            "personal.nvim_extras needs a LazyVim configuration (~/.config/nvim/lazyvim.json was \
             not found); remove the extras or use LazyVim"
                .to_owned(),
        ));
    }
    Ok(())
}

/// Applies the terminal integration and the `[personal]` settings to the running base VM.
///
/// # Errors
///
/// [`Error::Provisioning`] naming the step that failed, or engine errors.
pub(super) fn apply(
    engine: &dyn VmEngine,
    ui: Ui,
    base: &InstanceName,
    personal: &PersonalConfig,
    host: &HostSetup,
) -> Result<()> {
    if let Some(terminfo) = &host.terminfo {
        ui.step("Installing your terminal's description (terminfo)");
        run(
            engine,
            base,
            "install the terminfo",
            &["tic", "-x", "-"],
            Some(terminfo),
        )?;
    }

    if personal.shell == Shell::Zsh {
        ui.step("Setting up zsh");
        let install = format!(
            "apt-get install -y -qq zsh zsh-autosuggestions zsh-syntax-highlighting >/dev/null && usermod -s /bin/zsh {GUEST_USER}"
        );
        sudo(engine, base, "install zsh", &install)?;
        run(
            engine,
            base,
            "write ~/.zshrc",
            &["sh", "-c", "cat > \"$HOME/.zshrc\""],
            Some(ZSHRC.as_bytes()),
        )?;
        run(
            engine,
            base,
            "write ~/.zshenv",
            &[
                "sh",
                "-c",
                "printf 'skip_global_compinit=1\\n' > \"$HOME/.zshenv\"",
            ],
            None,
        )?;
    }

    if personal.starship {
        ui.step("Setting up Starship");
        sudo(
            engine,
            base,
            "install Starship",
            "apt-get install -y -qq starship >/dev/null",
        )?;
        if personal.shell == Shell::Bash {
            run(
                engine,
                base,
                "enable Starship in bash",
                &[
                    "sh",
                    "-c",
                    "grep -q 'starship init bash' \"$HOME/.bashrc\" || printf '\\neval \"$(starship init bash)\"\\n' >> \"$HOME/.bashrc\"",
                ],
                None,
            )?;
        }
        match &host.starship_config {
            Some(file) => copy_config(engine, base, file, ".config/starship.toml")?,
            None => {
                ui.warn("No Starship configuration found on this Mac; the default prompt is used");
            }
        }
    }
    if personal.neovim {
        neovim(engine, ui, base, personal, host)?;
    }
    Ok(())
}

/// The host's Neovim release and configuration, with plugins at the commits of its
/// `lazy-lock.json`, plus VM-only extras and clipboard.
fn neovim(
    engine: &dyn VmEngine,
    ui: Ui,
    base: &InstanceName,
    personal: &PersonalConfig,
    host: &HostSetup,
) -> Result<()> {
    // `preflight` already ran this check; repeating it is deliberate, so this step stays safe even
    // for a caller that skips the preflight. Same single source of truth.
    let (version, config_dir) = host.neovim_source()?;
    let arch = match engine
        .exec(base, &["uname", "-m"], None)?
        .stdout
        .trim_ascii()
    {
        b"aarch64" | b"arm64" => "arm64",
        b"x86_64" => "x86_64",
        other => {
            return Err(Error::Provisioning(format!(
                "unsupported guest architecture {:?}",
                String::from_utf8_lossy(other)
            )));
        }
    };

    ui.step(&format!(
        "Installing Neovim {version} (same release as this Mac)"
    ));
    // Verified against the official digest before it is unpacked (validated 64-hex string).
    let checksum = match (arch, &host.nvim_checksums) {
        ("arm64", Some(c)) => c.arm64.as_str(),
        (_, Some(c)) => c.x86_64.as_str(),
        (_, None) => return Err(Error::Provisioning("missing Neovim checksums".to_owned())),
    };
    let install = "set -e\n\
        curl -fsSL -o /tmp/nvim.tar.gz \"https://github.com/neovim/neovim/releases/download/$1/nvim-linux-$2.tar.gz\"\n\
        echo \"$3  /tmp/nvim.tar.gz\" | sha256sum -c -\n\
        rm -rf /opt/nvim && mkdir -p /opt/nvim\n\
        tar -xzf /tmp/nvim.tar.gz -C /opt/nvim --strip-components=1\n\
        ln -sf /opt/nvim/bin/nvim /usr/local/bin/nvim\n\
        rm -f /tmp/nvim.tar.gz\n";
    run(
        engine,
        base,
        "install Neovim",
        &[
            "sudo", "-n", "sh", "-c", install, "sh", version, arch, checksum,
        ],
        None,
    )?;

    ui.step("Copying your Neovim configuration");
    run(
        engine,
        base,
        "create ~/.config",
        &["sh", "-c", "mkdir -p \"$HOME/.config\""],
        None,
    )?;
    let home = super::sandbox::guest_home(engine, base)?;
    engine.copy_to(base, config_dir, &format!("{home}/.config/"))?;

    vm_only_settings(engine, ui, base, personal)?;

    if !host.nvim_uses_lazy {
        // Not a lazy.nvim configuration: it is copied as is, nothing else is installed.
        return Ok(());
    }
    ui.step("Installing your plugins at the versions in lazy-lock.json");
    // `restore`, never `sync`: sync would update past the lockfile (a lab lesson).
    let plugins = engine.exec(
        base,
        &["bash", "-c", "[ -s \"$HOME/.nvm/nvm.sh\" ] && . \"$HOME/.nvm/nvm.sh\"; nvim --headless '+Lazy! restore' '+Lazy! install' +qa"],
        None,
    )?;
    // The VM must match the host's lockfile (S8): a failed restore is an error, not a warning.
    if !plugins.success() {
        return Err(Error::Provisioning(format!(
            "could not restore your Neovim plugins to lazy-lock.json: {}",
            String::from_utf8_lossy(&plugins.stderr).trim()
        )));
    }
    Ok(())
}

/// `nvim_extras` and `clipboard`: changes made only to the VM's copy of the configuration.
fn vm_only_settings(
    engine: &dyn VmEngine,
    ui: Ui,
    base: &InstanceName,
    personal: &PersonalConfig,
) -> Result<()> {
    if !personal.nvim_extras.is_empty() {
        ui.step("Enabling LazyVim extras inside the VM");
        // jq reads the file on stdin: with --args, a file name would be taken as an argument.
        let script = "set -e\n\
            cd \"$HOME/.config/nvim\"\n\
            [ -f lazyvim.json ] || echo '{}' > lazyvim.json\n\
            jq --args '.extras = ((.extras // []) + $ARGS.positional | unique)' \"$@\" < lazyvim.json > lazyvim.json.tmp\n\
            [ -s lazyvim.json.tmp ] && mv lazyvim.json.tmp lazyvim.json\n";
        let extras: Vec<String> = personal
            .nvim_extras
            .iter()
            .map(|e| format!("lazyvim.plugins.extras.{}", e.as_str()))
            .collect();
        let mut argv = vec!["sh", "-c", script, "sh"];
        argv.extend(extras.iter().map(String::as_str));
        run(engine, base, "enable the LazyVim extras", &argv, None)?;
    }

    if personal.clipboard {
        ui.step("Enabling the clipboard (VM to Mac only)");
        run(
            engine,
            base,
            "write the clipboard settings",
            &[
                "sh",
                "-c",
                "mkdir -p \"$HOME/.config/nvim/lua/config\" && cat > \"$HOME/.config/nvim/lua/config/quarantine.lua\"",
            ],
            Some(NVIM_CLIPBOARD.as_bytes()),
        )?;
        run(
            engine,
            base,
            "load the clipboard settings",
            &[
                "sh",
                "-c",
                "f=\"$HOME/.config/nvim/lua/config/options.lua\"; grep -q 'config.quarantine' \"$f\" 2>/dev/null || printf '\\npcall(require, \"config.quarantine\") -- quarantine VM only\\n' >> \"$f\"",
            ],
            None,
        )?;
    }
    Ok(())
}

fn copy_config(
    engine: &dyn VmEngine,
    base: &InstanceName,
    file: &Path,
    guest_path: &str,
) -> Result<()> {
    run(
        engine,
        base,
        "create ~/.config",
        // Guest commands run from `/`, so the home directory must be explicit.
        &["sh", "-c", "mkdir -p \"$HOME/.config\""],
        None,
    )?;
    // The engine only accepts absolute guest paths.
    let home = super::sandbox::guest_home(engine, base)?;
    engine.copy_to(base, file, &format!("{home}/{guest_path}"))?;
    Ok(())
}

/// Runs a fixed root script; the base still has passwordless sudo while it is being built.
fn sudo(engine: &dyn VmEngine, base: &InstanceName, what: &str, script: &str) -> Result<()> {
    let wrapped = format!("export DEBIAN_FRONTEND=noninteractive; {script}");
    run(
        engine,
        base,
        what,
        &["sudo", "-n", "sh", "-c", &wrapped],
        None,
    )
}

fn run(
    engine: &dyn VmEngine,
    base: &InstanceName,
    what: &str,
    argv: &[&str],
    stdin: Option<&[u8]>,
) -> Result<()> {
    let output = engine.exec(base, argv, stdin)?;
    if output.success() {
        Ok(())
    } else {
        Err(Error::Provisioning(format!(
            "could not {what}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}
