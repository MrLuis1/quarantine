//! A scripted [`VmEngine`] test double.
//!
//! Compiled for this crate's unit tests and, for integration tests or other crates, behind the
//! `testing` cargo feature, so it never ships in the release binary.
//!
//! Each engine call is recorded as a [`Call`] and answered by the next scripted
//! [`Response`] (FIFO). An unscripted call, or a response of the wrong kind, fails with
//! [`Error::CommandFailed`] whose command starts with `fake`, so tests notice it.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::error::{Error, Result};
use super::instance::Instance;
use super::name::InstanceName;
use super::version::Version;
use super::{ExecOutput, VmEngine};

/// A recorded engine call, with owned copies of its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    /// [`VmEngine::version`] (also used by [`VmEngine::supported_version`]).
    Version,
    /// [`VmEngine::list`] (also used by [`VmEngine::instance`]).
    List,
    /// [`VmEngine::create`].
    Create {
        /// Instance name.
        name: InstanceName,
        /// Template YAML.
        template_yaml: String,
    },
    /// [`VmEngine::start`].
    Start(InstanceName),
    /// [`VmEngine::stop`].
    Stop(InstanceName),
    /// [`VmEngine::delete`].
    Delete(InstanceName),
    /// [`VmEngine::clone_instance`].
    Clone {
        /// Source instance.
        src: InstanceName,
        /// New instance.
        dst: InstanceName,
    },
    /// [`VmEngine::exec`].
    Exec {
        /// Instance name.
        name: InstanceName,
        /// Command and arguments.
        argv: Vec<String>,
        /// Bytes given on stdin, if any.
        stdin: Option<Vec<u8>>,
    },
    /// [`VmEngine::copy_to`].
    CopyTo {
        /// Instance name.
        name: InstanceName,
        /// Host source path.
        host_path: PathBuf,
        /// Guest destination path.
        guest_path: String,
    },
    /// [`VmEngine::validate`].
    Validate {
        /// Template YAML.
        template_yaml: String,
    },
    /// [`VmEngine::shell`].
    Shell {
        /// Instance.
        name: InstanceName,
        /// Starting directory.
        workdir: String,
        /// Login shell.
        shell: String,
    },
}

/// A scripted successful answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    /// Answer to [`Call::Version`].
    Version(Version),
    /// Answer to [`Call::List`].
    List(Vec<Instance>),
    /// Answer to [`Call::Exec`].
    Exec(ExecOutput),
    /// Answer to any call that returns `()`.
    Unit,
}

/// Scripted [`VmEngine`]: answers calls in order and records them.
#[derive(Debug, Default)]
pub struct FakeEngine {
    script: Mutex<VecDeque<Result<Response>>>,
    calls: Mutex<Vec<Call>>,
}

impl FakeEngine {
    /// An engine with an empty script.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a successful answer to the script.
    #[must_use]
    pub fn respond(self, response: Response) -> Self {
        self.push(Ok(response));
        self
    }

    /// Appends a failure to the script.
    #[must_use]
    pub fn fail(self, error: Error) -> Self {
        self.push(Err(error));
        self
    }

    /// Appends an answer (success or failure) through a shared reference.
    pub fn push(&self, answer: Result<Response>) {
        self.script
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(answer);
    }

    /// Every call received so far, in order.
    #[must_use]
    pub fn calls(&self) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Number of scripted answers not consumed yet.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.script
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    fn answer(&self, call: Call) -> Result<Response> {
        let label = format!("fake {call:?}");
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
        self.script
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .unwrap_or_else(|| Err(mismatch(label, "no scripted response left")))
    }

    fn unit(&self, call: Call) -> Result<()> {
        let label = format!("fake {call:?}");
        match self.answer(call)? {
            Response::Unit => Ok(()),
            other => Err(mismatch(label, &format!("expected Unit, got {other:?}"))),
        }
    }
}

fn mismatch(command: String, why: &str) -> Error {
    Error::CommandFailed {
        command,
        code: None,
        stderr: why.to_owned(),
    }
}

impl VmEngine for FakeEngine {
    fn version(&self) -> Result<Version> {
        match self.answer(Call::Version)? {
            Response::Version(v) => Ok(v),
            other => Err(mismatch("fake Version".into(), &format!("got {other:?}"))),
        }
    }

    fn list(&self) -> Result<Vec<Instance>> {
        match self.answer(Call::List)? {
            Response::List(list) => Ok(list),
            other => Err(mismatch("fake List".into(), &format!("got {other:?}"))),
        }
    }

    fn create(&self, name: &InstanceName, template_yaml: &str) -> Result<()> {
        self.unit(Call::Create {
            name: name.clone(),
            template_yaml: template_yaml.to_owned(),
        })
    }

    fn start(&self, name: &InstanceName) -> Result<()> {
        self.unit(Call::Start(name.clone()))
    }

    fn stop(&self, name: &InstanceName) -> Result<()> {
        self.unit(Call::Stop(name.clone()))
    }

    fn delete(&self, name: &InstanceName) -> Result<()> {
        self.unit(Call::Delete(name.clone()))
    }

    fn clone_instance(&self, src: &InstanceName, dst: &InstanceName) -> Result<()> {
        self.unit(Call::Clone {
            src: src.clone(),
            dst: dst.clone(),
        })
    }

    fn exec(&self, name: &InstanceName, argv: &[&str], stdin: Option<&[u8]>) -> Result<ExecOutput> {
        let call = Call::Exec {
            name: name.clone(),
            argv: argv.iter().map(|&a| a.to_owned()).collect(),
            stdin: stdin.map(<[u8]>::to_vec),
        };
        match self.answer(call)? {
            Response::Exec(output) => Ok(output),
            other => Err(mismatch("fake Exec".into(), &format!("got {other:?}"))),
        }
    }

    fn copy_to(&self, name: &InstanceName, host_path: &Path, guest_path: &str) -> Result<()> {
        self.unit(Call::CopyTo {
            name: name.clone(),
            host_path: host_path.to_path_buf(),
            guest_path: guest_path.to_owned(),
        })
    }

    fn validate(&self, template_yaml: &str) -> Result<()> {
        self.unit(Call::Validate {
            template_yaml: template_yaml.to_owned(),
        })
    }

    fn shell(&self, name: &InstanceName, workdir: &str, shell: &str) -> Result<Option<i32>> {
        self.unit(Call::Shell {
            name: name.clone(),
            workdir: workdir.to_owned(),
            shell: shell.to_owned(),
        })
        .map(|()| Some(0))
    }
}

#[cfg(test)]
mod tests {
    use super::{Call, FakeEngine, Response};
    use crate::lima::{Error, InstanceName, InstanceStatus, Version, VmEngine, parse_list_json};

    fn name(s: &str) -> InstanceName {
        InstanceName::new(s).unwrap()
    }

    #[test]
    fn answers_in_order_and_records_calls() {
        let engine = FakeEngine::new()
            .respond(Response::Version(Version::parse("2.3.1").unwrap()))
            .respond(Response::Unit)
            .fail(Error::EmptyCommand);
        assert_eq!(engine.supported_version().unwrap().to_string(), "2.3.1");
        engine.start(&name("demo")).unwrap();
        assert!(matches!(
            engine.stop(&name("demo")),
            Err(Error::EmptyCommand)
        ));
        assert_eq!(
            engine.calls(),
            [
                Call::Version,
                Call::Start(name("demo")),
                Call::Stop(name("demo"))
            ]
        );
        assert_eq!(engine.remaining(), 0);
    }

    #[test]
    fn unscripted_or_mismatched_calls_fail() {
        let engine = FakeEngine::new().respond(Response::Unit);
        assert!(matches!(engine.list(), Err(Error::CommandFailed { .. })));
        assert!(matches!(engine.list(), Err(Error::CommandFailed { .. })));
    }

    #[test]
    fn instance_lookup_maps_missing_name() {
        let list = parse_list_json(r#"{"name":"demo","status":"Running","dir":"/d"}"#).unwrap();
        let engine = FakeEngine::new()
            .respond(Response::List(list.clone()))
            .respond(Response::List(list));
        assert_eq!(
            engine.instance(&name("demo")).unwrap().status,
            InstanceStatus::Running
        );
        assert!(matches!(
            engine.instance(&name("other")),
            Err(Error::InstanceNotFound(n)) if n == name("other")
        ));
    }
}
