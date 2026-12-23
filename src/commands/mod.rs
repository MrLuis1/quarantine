//! What each `quarantine` command does, independent of argument parsing.
//!
//! Commands receive the VM engine, a [`Prompt`] and an output writer, so they can be exercised
//! with the scripted engine and never need a real VM or terminal in tests.

mod names;

use std::io::{self, Write};

use crate::lima::{self, InstanceStatus, VmEngine};
use crate::ui::{Prompt, Ui};

pub use names::{
    BASE_INSTANCE, INSTANCE_PREFIX, MAX_NAME_LEN, base_instance, display_name, sandbox_instance,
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
    let mut rows: Vec<(String, String)> = engine
        .list()?
        .into_iter()
        .filter_map(|i| display_name(&i.name).map(|n| (n.to_owned(), status_label(&i.status))))
        .collect();
    rows.sort();
    let base = rows
        .iter()
        .position(|(n, _)| n == "base")
        .map(|i| rows.remove(i));
    if rows.is_empty() && base.is_none() {
        writeln!(out, "No VMs yet. Build the base with `quarantine init`.")?;
        return Ok(());
    }
    let width = rows
        .iter()
        .chain(base.iter())
        .map(|(n, _)| n.len())
        .max()
        .unwrap_or(4)
        .max(4);
    writeln!(out, "{:<width$}  STATUS", "NAME")?;
    for (name, status) in &rows {
        writeln!(out, "{name:<width$}  {status}")?;
    }
    match base {
        Some((name, status)) => writeln!(out, "{name:<width$}  {status}  (base)")?,
        None => writeln!(out, "(no base VM: run `quarantine init`)")?,
    }
    if rows.is_empty() {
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
/// [`Error::Cancelled`] if the user declines, plus the errors of [`stop`].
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
