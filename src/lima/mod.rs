//! The single gateway to the VM engine.
//!
//! Nothing outside this module may spawn `limactl`. Callers depend on the [`VmEngine`] trait,
//! so a different backend (for example a Linux or Windows engine in later versions) can be
//! added by implementing the trait, and tests can swap in a scripted double
//! (`fake::FakeEngine`, available in unit tests and behind the `testing` feature).
//!
//! [`Limactl`] is the real implementation. It never goes through a shell: every argument is
//! passed separately to `std::process::Command`, and the child's stdin is closed unless the
//! caller explicitly provides bytes.

mod error;
#[cfg(any(test, feature = "testing"))]
pub mod fake;
mod instance;
mod limactl;
mod name;
mod version;

use std::path::Path;

pub use error::{Error, Result};
pub use instance::{Instance, InstanceStatus, parse_list_json};
pub use limactl::Limactl;
pub use name::{InstanceName, InvalidInstanceName, NameRule};
pub use version::{MINIMUM_VERSION, Version};

/// Captured result of a non-interactive command run inside a VM.
///
/// A non-zero exit status is *not* an [`Error`]: it is reported here so the caller decides
/// what it means.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExecOutput {
    /// Exit code, or `None` if the process was terminated by a signal.
    pub code: Option<i32>,
    /// Everything written to stdout.
    pub stdout: Vec<u8>,
    /// Everything written to stderr.
    pub stderr: Vec<u8>,
}

impl ExecOutput {
    /// `true` when the command exited with code 0.
    #[must_use]
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
}

/// Operations quarantine needs from a VM engine.
///
/// Every method is non-interactive. The interactive shell used by `quarantine open` is not part
/// of this trait yet.
pub trait VmEngine {
    /// Version of the engine, without checking the supported minimum.
    ///
    /// # Errors
    /// The engine is missing, fails, or prints a version that cannot be parsed.
    fn version(&self) -> Result<Version>;

    /// Version of the engine, rejected when older than [`MINIMUM_VERSION`].
    ///
    /// # Errors
    /// Same as [`VmEngine::version`], plus [`Error::UnsupportedVersion`].
    fn supported_version(&self) -> Result<Version> {
        self.version()?.ensure_supported()
    }

    /// All instances known to the engine, including ones not created by quarantine.
    ///
    /// # Errors
    /// The engine is missing, fails, or prints output that is not the expected JSON.
    fn list(&self) -> Result<Vec<Instance>>;

    /// The instance called `name`.
    ///
    /// # Errors
    /// [`Error::InstanceNotFound`] when no instance has that name, or any [`VmEngine::list`]
    /// error.
    fn instance(&self, name: &InstanceName) -> Result<Instance> {
        self.list()?
            .into_iter()
            .find(|instance| instance.name == name.as_str())
            .ok_or_else(|| Error::InstanceNotFound(name.clone()))
    }

    /// Creates (but does not start) an instance from a Lima template given as YAML text.
    ///
    /// # Errors
    /// The engine is missing or rejects the template or the name.
    fn create(&self, name: &InstanceName, template_yaml: &str) -> Result<()>;

    /// Starts an existing instance and waits until it is running.
    ///
    /// # Errors
    /// The engine is missing or fails to start the instance.
    fn start(&self, name: &InstanceName) -> Result<()>;

    /// Stops a running instance.
    ///
    /// # Errors
    /// The engine is missing or fails to stop the instance.
    fn stop(&self, name: &InstanceName) -> Result<()>;

    /// Deletes an instance and its disk, stopping it first if it is running.
    ///
    /// # Errors
    /// The engine is missing or fails to delete the instance.
    fn delete(&self, name: &InstanceName) -> Result<()>;

    /// Clones the stopped instance `src` into a new instance `dst`.
    ///
    /// # Errors
    /// The engine is missing or fails to clone.
    fn clone_instance(&self, src: &InstanceName, dst: &InstanceName) -> Result<()>;

    /// Runs `argv` inside the running instance `name`, non-interactively.
    ///
    /// The guest working directory is `/`. `stdin` is closed unless bytes are given.
    ///
    /// # Errors
    /// The engine is missing or cannot be spawned, or `argv` is empty. A non-zero exit of the
    /// guest command is reported in [`ExecOutput`], not as an error.
    fn exec(&self, name: &InstanceName, argv: &[&str], stdin: Option<&[u8]>) -> Result<ExecOutput>;

    /// Copies a host file or directory (recursively) to `guest_path` inside instance `name`.
    ///
    /// # Errors
    /// [`Error::InvalidCopyPath`] for paths the engine would misread, or a failed copy.
    fn copy_to(&self, name: &InstanceName, host_path: &Path, guest_path: &str) -> Result<()>;

    /// Validates a Lima template given as YAML text without creating anything.
    ///
    /// # Errors
    /// [`Error::CommandFailed`] with the engine's diagnosis when the template is invalid.
    fn validate(&self, template_yaml: &str) -> Result<()>;

    /// Opens an interactive login shell (`shell`, an absolute path such as `/bin/zsh`) in instance `name`, starting in `workdir`, attached to
    /// this process's terminal. Returns the shell's exit code (`None` if killed by a signal);
    /// a non-zero code is the user's business, not an error.
    ///
    /// # Errors
    /// The engine is missing or cannot be spawned.
    fn shell(&self, name: &InstanceName, workdir: &str, shell: &str) -> Result<Option<i32>>;
}
