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

/// What the host offers to copy into the VM. Detected once; tests build it by hand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostSetup {
    /// Compiled terminfo source (`infocmp -x`) for the host terminal, when the guest may lack it
    /// (e.g. `xterm-ghostty`).
    pub terminfo: Option<Vec<u8>>,
    /// The host Starship configuration file.
    pub starship_config: Option<PathBuf>,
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
        Self {
            terminfo: terminfo_source(),
            starship_config,
        }
    }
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
