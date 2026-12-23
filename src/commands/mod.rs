//! What each `quarantine` command does, independent of argument parsing.
//!
//! Commands receive the VM engine, a [`Prompt`] and an output writer, so they can be exercised
//! with the scripted engine and never need a real VM or terminal in tests.

mod doctor;
mod init;
mod names;
mod personal;
mod sandbox;

use std::io::{self, Write};

use crate::lima::{self, InstanceStatus, VmEngine};
use crate::ui::{Prompt, Ui};

pub use doctor::doctor;
pub use init::init;
pub use names::{
    BASE_INSTANCE, BASE_NAME, INSTANCE_PREFIX, MAX_NAME_LEN, base_instance, display_name,
    sandbox_instance,
};
pub use personal::{HostSetup, NvimChecksums};
pub use sandbox::{
    MAX_PASSWORD_LEN, MAX_URL_LEN, MIN_PASSWORD_LEN, NewOptions, PasswordSource, RepoUrl, new, open,
};

/// Result alias for [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a command failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The VM engine failed.
    #[error(transparent)]
    Engine(#[from] lima::Error),
    /// The configuration is invalid.
    #[error(transparent)]
    Config(#[from] crate::config::Error),
    /// A VM is not isolated or could not be checked.
    #[error(transparent)]
    Policy(#[from] crate::policy::Error),
    /// The sandbox name is not acceptable.
    #[error("invalid sandbox name {name:?}: {reason}")]
    InvalidName {
        /// The rejected name.
        name: String,
        /// Why.
        reason: String,
    },
    /// No sandbox with that name exists.
    #[error("there is no sandbox named {0:?}; see `quarantine list`")]
    NotFound(String),
    /// The user declined.
    #[error("cancelled")]
    Cancelled,
    /// `init` found an existing base VM.
    #[error("the base VM already exists; rebuild it with `quarantine init --rebuild`")]
    BaseExists,
    /// The first-boot setup of a VM failed.
    #[error("provisioning failed: {0}")]
    Provisioning(String),
    /// `new` needs the base VM.
    #[error("there is no base VM yet; build it with `quarantine init`")]
    NoBase,
    /// `new` would overwrite a sandbox.
    #[error(
        "a sandbox named {0:?} already exists; open it with `quarantine open {0}` or pick another --name"
    )]
    SandboxExists(String),
    /// The repository URL is not acceptable.
    #[error("invalid repository URL {url:?}: {reason}")]
    InvalidUrl {
        /// The rejected URL.
        url: String,
        /// Why.
        reason: String,
    },
    /// The sandbox password is not acceptable.
    #[error("invalid sandbox password: {0}")]
    InvalidPassword(String),
    /// `doctor` found problems (already reported line by line).
    #[error("doctor found {0} problem(s)")]
    Unhealthy(usize),
    /// `git clone` failed inside the sandbox.
    #[error("git clone failed inside the sandbox: {0}")]
    CloneFailed(String),
    /// Terminal or output I/O failed.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// `quarantine list`: every quarantine VM and its status, on `out`.
///
/// # Errors
///
/// [`Error::Engine`] if Lima cannot be queried, [`Error::Io`] if writing fails.
pub fn list(engine: &dyn VmEngine, out: &mut dyn Write) -> Result<()> {
    const NAME_HEADER: &str = "NAME";

    // Split quarantine's instances into the base and the sandboxes (sorted by name).
    let mut base = None;
    let mut sandboxes = Vec::new();
    for instance in engine.list()? {
        let Some(name) = display_name(&instance.name) else {
            continue;
        };
        let row = (name.to_owned(), status_label(&instance.status));
        if name == BASE_NAME {
            base = Some(row);
        } else {
            sandboxes.push(row);
        }
    }
    sandboxes.sort();

    if sandboxes.is_empty() && base.is_none() {
        writeln!(out, "No VMs yet. Build the base with `quarantine init`.")?;
        return Ok(());
    }
    let width = sandboxes
        .iter()
        .chain(base.iter())
        .map(|(n, _)| n.len())
        .fold(NAME_HEADER.len(), usize::max);
    writeln!(out, "{NAME_HEADER:<width$}  STATUS")?;
    for (name, status) in &sandboxes {
        writeln!(out, "{name:<width$}  {status}")?;
    }
    match base {
        Some((name, status)) => writeln!(out, "{name:<width$}  {status}  (base)")?,
        None => writeln!(out, "(no base VM: run `quarantine init`)")?,
    }
    if sandboxes.is_empty() {
        writeln!(
            out,
            "No sandboxes yet. Create one with `quarantine new <https-url>`."
        )?;
    }
    Ok(())
}

/// `quarantine stop <name>`: stops a sandbox, keeping its data.
///
/// # Errors
///
/// [`Error::InvalidName`], [`Error::NotFound`] or [`Error::Engine`].
pub fn stop(engine: &dyn VmEngine, ui: &Ui, name: &str) -> Result<()> {
    let instance = sandbox_instance(name)?;
    let current = find(engine, &instance, name)?;
    if current.status == InstanceStatus::Stopped {
        ui.ok(&format!("{name} is already stopped"));
        return Ok(());
    }
    ui.step(&format!("Stopping {name}"));
    engine.stop(&instance)?;
    ui.ok(&format!("{name} stopped"));
    Ok(())
}

/// `quarantine rm <name>`: deletes a sandbox and everything in it, after confirmation.
///
/// # Errors
///
/// [`Error::InvalidName`], [`Error::NotFound`], [`Error::Engine`], [`Error::Io`] when no
/// terminal is available to confirm, and [`Error::Cancelled`] if the user declines. A running
/// sandbox is deleted directly (the engine forces the deletion).
pub fn rm(
    engine: &dyn VmEngine,
    ui: &Ui,
    prompt: &dyn Prompt,
    name: &str,
    yes: bool,
) -> Result<()> {
    let instance = sandbox_instance(name)?;
    find(engine, &instance, name)?;
    if !yes && !prompt.confirm(&format!("Delete sandbox {name} and everything in it?"))? {
        return Err(Error::Cancelled);
    }
    ui.step(&format!("Deleting {name}"));
    engine.delete(&instance)?;
    ui.ok(&format!("{name} deleted"));
    Ok(())
}

/// Loads and validates the user configuration from its default location.
///
/// # Errors
///
/// [`Error::Config`] when the host limits cannot be read or the file is invalid.
pub fn load_config() -> Result<crate::config::Config> {
    let host = crate::config::HostLimits::detect()?;
    let path = crate::config::default_path_from_env()?;
    Ok(crate::config::load(&path, &host)?)
}

/// The instance, or `None` if Lima does not know it.
fn find_instance(
    engine: &dyn VmEngine,
    instance: &lima::InstanceName,
) -> Result<Option<lima::Instance>> {
    match engine.instance(instance) {
        Ok(found) => Ok(Some(found)),
        Err(lima::Error::InstanceNotFound { .. }) => Ok(None),
        Err(other) => Err(other.into()),
    }
}

fn find(
    engine: &dyn VmEngine,
    instance: &lima::InstanceName,
    name: &str,
) -> Result<lima::Instance> {
    match engine.instance(instance) {
        Ok(found) => Ok(found),
        Err(lima::Error::InstanceNotFound { .. }) => Err(Error::NotFound(name.to_owned())),
        Err(other) => Err(other.into()),
    }
}

fn status_label(status: &InstanceStatus) -> String {
    match status {
        InstanceStatus::Running => "running".to_owned(),
        InstanceStatus::Stopped => "stopped".to_owned(),
        InstanceStatus::Broken => "broken".to_owned(),
        InstanceStatus::Unknown(other) => other.to_lowercase(),
    }
}
