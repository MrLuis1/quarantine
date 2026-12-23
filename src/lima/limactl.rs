//! [`VmEngine`] implementation that drives the real `limactl` binary.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use super::error::{Error, Result};
use super::instance::{Instance, parse_list_json};
use super::name::InstanceName;
use super::version::Version;
use super::{ExecOutput, VmEngine};

/// Global flag that disables Lima's interactive TUI (editor prompts) for automation.
const NO_TTY: &str = "--tty=false";

/// The real Lima engine: spawns `limactl` directly, never through a shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limactl {
    binary: PathBuf,
}

impl Default for Limactl {
    fn default() -> Self {
        Self::new()
    }
}

impl Limactl {
    /// Uses `limactl` resolved from `PATH`.
    #[must_use]
    pub fn new() -> Self {
        Self::with_binary("limactl")
    }

    /// Uses the given `limactl` binary (a bare name is resolved from `PATH`).
    #[must_use]
    pub fn with_binary(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    /// The configured binary.
    #[must_use]
    pub fn binary(&self) -> &Path {
        &self.binary
    }

    fn describe(&self, args: &[OsString]) -> String {
        let mut line = self.binary.display().to_string();
        for arg in args {
            line.push(' ');
            line.push_str(&arg.to_string_lossy());
        }
        line
    }

    /// Spawns `limactl args...` with stdin closed (or fed `stdin`) and captures the output.
    fn spawn(&self, args: &[OsString], stdin: Option<&[u8]>) -> Result<Output> {
        let mut command = Command::new(&self.binary);
        command
            .args(args)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|source| {
            if source.kind() == io::ErrorKind::NotFound {
                Error::NotInstalled {
                    binary: self.binary.clone(),
                }
            } else {
                Error::Spawn {
                    command: self.describe(args),
                    source,
                }
            }
        })?;

        let io_error = |source| Error::Io {
            context: format!("talking to `{}`", self.describe(args)),
            source,
        };
        let pipe = child.stdin.take();
        // Feed stdin from a separate thread so a child that writes a lot before reading cannot
        // deadlock against us; dropping the pipe afterwards signals EOF.
        thread::scope(|scope| {
            let writer = scope.spawn(move || -> io::Result<()> {
                if let (Some(mut pipe), Some(bytes)) = (pipe, stdin) {
                    match pipe.write_all(bytes) {
                        // The child may legitimately exit without reading all of its input.
                        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {}
                        other => other?,
                    }
                }
                Ok(())
            });
            let output = child.wait_with_output().map_err(io_error)?;
            match writer.join() {
                Ok(written) => written.map_err(io_error)?,
                Err(_) => {
                    return Err(io_error(io::Error::other("stdin writer thread panicked")));
                }
            }
            Ok(output)
        })
    }

    /// Like [`Self::spawn`] but maps a non-zero exit to [`Error::CommandFailed`].
    fn run(&self, args: &[OsString], stdin: Option<&[u8]>) -> Result<Output> {
        let output = self.spawn(args, stdin)?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(Error::CommandFailed {
                command: self.describe(args),
                code: output.status.code(),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            })
        }
    }
}

fn args<I, S>(items: I) -> Vec<OsString>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    items.into_iter().map(|s| s.as_ref().to_owned()).collect()
}

impl VmEngine for Limactl {
    fn version(&self) -> Result<Version> {
        let output = self.run(&args(["--version"]), None)?;
        Version::parse(&String::from_utf8_lossy(&output.stdout))
    }

    fn list(&self) -> Result<Vec<Instance>> {
        let output = self.run(&args([NO_TTY, "list", "--json"]), None)?;
        parse_list_json(&String::from_utf8_lossy(&output.stdout))
    }

    fn create(&self, name: &InstanceName, template_yaml: &str) -> Result<()> {
        let name_flag = format!("--name={name}");
        self.run(
            &args([NO_TTY, "create", name_flag.as_str(), "-"]),
            Some(template_yaml.as_bytes()),
        )?;
        Ok(())
    }

    fn start(&self, name: &InstanceName) -> Result<()> {
        self.run(&args([NO_TTY, "start", name.as_str()]), None)?;
        Ok(())
    }

    fn stop(&self, name: &InstanceName) -> Result<()> {
        self.run(&args([NO_TTY, "stop", name.as_str()]), None)?;
        Ok(())
    }

    fn delete(&self, name: &InstanceName) -> Result<()> {
        self.run(&args([NO_TTY, "delete", "--force", name.as_str()]), None)?;
        Ok(())
    }

    fn clone_instance(&self, src: &InstanceName, dst: &InstanceName) -> Result<()> {
        self.run(&args([NO_TTY, "clone", src.as_str(), dst.as_str()]), None)?;
        Ok(())
    }

    fn shell(&self, name: &InstanceName, workdir: &str, shell: &str) -> Result<Option<i32>> {
        // Attached to the user's terminal: stdin, stdout and stderr are inherited.
        let workdir = format!("--workdir={workdir}");
        let shell = format!("--shell={shell}");
        let args = args(["shell", workdir.as_str(), shell.as_str(), name.as_str()]);
        let status = Command::new(&self.binary)
            .args(&args)
            .status()
            .map_err(|source| {
                if source.kind() == io::ErrorKind::NotFound {
                    Error::NotInstalled {
                        binary: self.binary.clone(),
                    }
                } else {
                    Error::Spawn {
                        command: self.describe(&args),
                        source,
                    }
                }
            })?;
        Ok(status.code())
    }

    fn exec(&self, name: &InstanceName, argv: &[&str], stdin: Option<&[u8]>) -> Result<ExecOutput> {
        if argv.is_empty() {
            return Err(Error::EmptyCommand);
        }
        // `--workdir=/` keeps the host's current directory (and user name) out of the guest.
        // `--` goes before the instance: `limactl shell` stops parsing flags at the instance
        // name and would forward a later `--` to the guest as part of the command.
        let mut full = args([NO_TTY, "shell", "--workdir=/", "--", name.as_str()]);
        full.extend(args(argv));
        let output = self.spawn(&full, stdin)?;
        Ok(ExecOutput {
            code: output.status.code(),
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }

    fn copy_to(&self, name: &InstanceName, host_path: &Path, guest_path: &str) -> Result<()> {
        let host = host_path.as_os_str();
        if host.is_empty() || host.to_string_lossy().contains(':') {
            return Err(Error::InvalidCopyPath {
                path: host.to_string_lossy().into_owned(),
                reason: "host paths must be non-empty and must not contain ':'",
            });
        }
        if !guest_path.starts_with('/') {
            return Err(Error::InvalidCopyPath {
                path: guest_path.to_owned(),
                reason: "guest paths must be absolute",
            });
        }
        let target = format!("{name}:{guest_path}");
        let mut full = args([NO_TTY, "copy", "--recursive", "--"]);
        full.push(host.to_owned());
        full.push(target.into());
        self.run(&full, None)?;
        Ok(())
    }

    fn validate(&self, template_yaml: &str) -> Result<()> {
        let file = TempTemplate::create(template_yaml)?;
        let mut full = args([NO_TTY, "validate", "--"]);
        full.push(file.path().as_os_str().to_owned());
        self.run(&full, None)?;
        Ok(())
    }
}

/// A template written to a fresh, owner-only file in the system temp dir; removed on drop.
///
/// `limactl validate` only reads templates from files (it rejects `-`).
struct TempTemplate {
    path: PathBuf,
}

impl TempTemplate {
    fn create(contents: &str) -> Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let io_error = |source| Error::Io {
            context: "writing a temporary template for `limactl validate`".to_owned(),
            source,
        };
        let path = std::env::temp_dir().join(format!(
            "quarantine-validate-{}-{}.yaml",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(io_error)?;
        let this = Self { path };
        file.write_all(contents.as_bytes()).map_err(io_error)?;
        Ok(this)
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempTemplate {
    fn drop(&mut self) {
        // Best effort: a leftover file holds only a template, never secrets.
        let _ = fs::remove_file(&self.path);
    }
}
