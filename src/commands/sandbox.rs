//! `quarantine new` and `quarantine open`: create a sandbox for a repository and work in it.

use crate::lima::{InstanceName, InstanceStatus, VmEngine};
use crate::policy::{self, Role};
use crate::template::GUEST_USER;
use crate::ui::{Prompt, Ui};

use super::{Error, MAX_NAME_LEN, Result, base_instance, find, find_instance, sandbox_instance};

/// Shortest accepted sandbox password.
pub const MIN_PASSWORD_LEN: usize = 8;
/// Longest accepted sandbox password.
pub const MAX_PASSWORD_LEN: usize = 1024;
/// Longest accepted repository URL.
pub const MAX_URL_LEN: usize = 2048;

/// A repository URL that is safe to pass to the guest: `https://` only, and only characters that
/// no shell treats specially (no quotes, spaces, `;`, `$`, `&`, `|`, backticks, …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoUrl {
    url: String,
    repo: String,
}

impl RepoUrl {
    /// Validates `url` and derives the repository directory name from its last path segment.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidUrl`] explaining which rule failed.
    pub fn parse(url: &str) -> Result<Self> {
        let invalid = |reason: &str| Error::InvalidUrl {
            url: url.to_owned(),
            reason: reason.to_owned(),
        };
        if url.len() > MAX_URL_LEN {
            return Err(invalid(&format!("longer than {MAX_URL_LEN} characters")));
        }
        let Some(rest) = url.strip_prefix("https://") else {
            return Err(invalid(
                "only https:// URLs are accepted (no ssh, git, file or http)",
            ));
        };
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host_ok = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
            && !host.starts_with(['.', '-']);
        if !host_ok {
            return Err(invalid(
                "the host may only contain letters, digits, '.' and '-' (no user, port or IP literal)",
            ));
        }
        let path_ok = path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '~' | '/'));
        if !path_ok {
            return Err(invalid(
                "the path may only contain letters, digits, '.', '_', '-', '~' and '/' (no query or fragment)",
            ));
        }
        if path.split('/').any(|segment| segment == "..") {
            return Err(invalid("the path may not contain '..'"));
        }
        let last = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default();
        let repo = last.strip_suffix(".git").unwrap_or(last);
        if repo.is_empty() || repo == "." || repo.starts_with('-') {
            return Err(invalid(
                "cannot derive a repository name from the last path segment",
            ));
        }
        Ok(Self {
            url: url.to_owned(),
            repo: repo.to_owned(),
        })
    }

    /// The URL as given.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.url
    }

    /// Directory name of the clone, e.g. `Hello-World` for `.../octocat/Hello-World.git`.
    #[must_use]
    pub fn repo(&self) -> &str {
        &self.repo
    }

    /// Default sandbox name: the repository name, lowercased, other characters turned into `-`.
    #[must_use]
    pub fn default_name(&self) -> String {
        let mut name = String::new();
        for c in self.repo.chars() {
            let c = c.to_ascii_lowercase();
            let c = if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '-'
            };
            if !(c == '-' && (name.is_empty() || name.ends_with('-'))) {
                name.push(c);
            }
        }
        name.truncate(MAX_NAME_LEN);
        name.trim_end_matches('-').to_owned()
    }
}

/// Where the sandbox password comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordSource {
    /// Ask twice on the terminal without echo.
    Prompt,
    /// Already read (e.g. from `--password-stdin`).
    Given(String),
}

/// Options of `quarantine new`.
#[derive(Debug, Clone)]
pub struct NewOptions {
    /// Repository URL.
    pub url: String,
    /// Sandbox name; derived from the repository when `None`.
    pub name: Option<String>,
    /// Where the sudo password comes from.
    pub password: PasswordSource,
    /// Open a shell in the sandbox when it is ready.
    pub open: bool,
}

/// Root-only script that sets the sandbox password read from stdin and makes `sudo` require it.
/// It never sees the password as an argument.
fn password_script() -> String {
    format!(
        "set -eu\n\
         mkdir -p /etc/quarantine\n\
         chpasswd\n\
         getent shadow {GUEST_USER} | cut -d: -f2 > /etc/quarantine/password-hash\n\
         chmod 0600 /etc/quarantine/password-hash\n\
         printf '%s\\n' '{GUEST_USER} ALL=(ALL) ALL' > /etc/sudoers.d/zz-quarantine-1-password\n\
         chmod 0440 /etc/sudoers.d/zz-quarantine-1-password\n\
         visudo -cq\n"
    )
}

/// `quarantine new <url>`: clone the base into a new sandbox, protect it with its own password,
/// verify its isolation, then clone the repository inside. Dependencies are never installed.
///
/// # Errors
///
/// Invalid input, no base VM, an existing sandbox, a failed password or isolation check (the
/// new sandbox is then deleted), a failed `git clone` (also deleted), or engine errors.
pub fn new(engine: &dyn VmEngine, ui: Ui, prompt: &dyn Prompt, options: NewOptions) -> Result<()> {
    let repo = RepoUrl::parse(&options.url)?;
    let name = options.name.unwrap_or_else(|| repo.default_name());
    let instance = sandbox_instance(&name)?;

    let base = base_instance()?;
    let Some(base_vm) = find_instance(engine, &base)? else {
        return Err(Error::NoBase);
    };
    if find_instance(engine, &instance)?.is_some() {
        return Err(Error::SandboxExists(name));
    }
    let password = read_password(prompt, options.password, &name)?;

    if base_vm.status != InstanceStatus::Stopped {
        ui.step("Stopping the base VM so it can be copied");
        engine.stop(&base)?;
    }
    ui.step(&format!("Creating sandbox {name} from the base VM"));
    // From the copy until the repository is cloned, any failure deletes the half-made sandbox.
    // Nothing from the repository has run at that point: it is only cloned, never executed.
    let built = engine
        .clone_instance(&base, &instance)
        .and_then(|()| engine.start(&instance))
        .map_err(Error::from)
        .and_then(|()| set_password(engine, &instance, &password))
        .and_then(|()| {
            ui.step("Checking its isolation");
            Ok(policy::ensure_isolated(engine, &instance, Role::Sandbox)?)
        })
        .and_then(|_| {
            ui.ok("Isolation verified");
            ui.step(&format!("Cloning {} inside the sandbox", repo.as_str()));
            clone_repository(engine, &instance, &repo)
        });
    let dir = match built {
        Ok(dir) => dir,
        Err(err) => {
            discard(engine, ui, &instance, &name);
            return Err(err);
        }
    };

    // Conveniences: a failure here only degrades `open`, so it is reported, not fatal.
    let recorded = engine.exec(
        &instance,
        &[
            "sh",
            "-c",
            "mkdir -p \"$HOME/.quarantine\" && printf '%s\\n' \"$1\" > \"$HOME/.quarantine/repo\"",
            "sh",
            repo.repo(),
        ],
        None,
    );
    if !recorded.is_ok_and(|r| r.success()) {
        ui.warn(
            "Could not record the repository directory; `open` will start in the home directory",
        );
    }
    let submodules = engine.exec(
        &instance,
        &["test", "-f", &format!("{dir}/.gitmodules")],
        None,
    );
    if submodules.is_ok_and(|r| r.success()) {
        ui.warn(
            "This repository has git submodules that were NOT downloaded. Inside the repository, \
             review where they come from, then fetch them:\n    cat .gitmodules\n    git submodule update --init --recursive",
        );
    }
    ui.ok(&format!(
        "Sandbox {name} ready. Dependencies are NOT installed: review the project before running anything."
    ));
    if options.open {
        open(engine, ui, &name)
    } else {
        Ok(())
    }
}

/// `quarantine open <name>`: start the sandbox if needed, re-check its isolation and open a shell
/// in its repository.
///
/// # Errors
///
/// [`Error::NotFound`], [`Error::Policy`] when the sandbox is no longer isolated, or engine
/// errors.
pub fn open(engine: &dyn VmEngine, ui: Ui, name: &str) -> Result<()> {
    let instance = sandbox_instance(name)?;
    let current = find(engine, &instance, name)?;
    if current.status != InstanceStatus::Running {
        ui.step(&format!("Starting {name}"));
        engine.start(&instance)?;
    }
    policy::ensure_isolated(engine, &instance, Role::Sandbox)?;
    let home = guest_home(engine, &instance)?;
    let recorded = engine.exec(
        &instance,
        &["cat", &format!("{home}/.quarantine/repo")],
        None,
    )?;
    let repo = String::from_utf8_lossy(&recorded.stdout).trim().to_owned();
    let safe = !repo.is_empty()
        && repo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !repo.starts_with('.');
    let workdir = if recorded.success() && safe {
        format!("{home}/{repo}")
    } else {
        home
    };
    ui.ok(&format!(
        "Opening {name} (type `exit` to come back to your Mac)"
    ));
    let shell = login_shell(engine, &instance)?;
    engine.shell(&instance, &workdir, &shell)?;
    Ok(())
}

fn read_password(prompt: &dyn Prompt, source: PasswordSource, name: &str) -> Result<String> {
    let password = match source {
        PasswordSource::Given(password) => password,
        PasswordSource::Prompt => {
            let first = prompt.password(&format!(
                "sudo password for sandbox {name} (unique to this sandbox, not your Mac's): "
            ))?;
            let again = prompt.password("Repeat it: ")?;
            if first != again {
                return Err(Error::InvalidPassword(
                    "the passwords do not match".to_owned(),
                ));
            }
            first
        }
    };
    let length = password.chars().count();
    if !(MIN_PASSWORD_LEN..=MAX_PASSWORD_LEN).contains(&length) {
        return Err(Error::InvalidPassword(format!(
            "use {MIN_PASSWORD_LEN} to {MAX_PASSWORD_LEN} characters"
        )));
    }
    if password.contains(['\n', '\r', '\0']) {
        return Err(Error::InvalidPassword(
            "it may not contain line breaks or NUL".to_owned(),
        ));
    }
    Ok(password)
}

fn set_password(engine: &dyn VmEngine, instance: &InstanceName, password: &str) -> Result<()> {
    let input = format!("{GUEST_USER}:{password}\n");
    let script = password_script();
    let output = engine.exec(
        instance,
        &["sudo", "-n", "sh", "-c", &script],
        Some(input.as_bytes()),
    )?;
    if output.success() {
        Ok(())
    } else {
        Err(Error::Provisioning(format!(
            "could not set the sandbox password: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

/// Clones the repository into the guest home and returns the clone directory.
fn clone_repository(
    engine: &dyn VmEngine,
    instance: &InstanceName,
    repo: &RepoUrl,
) -> Result<String> {
    let home = guest_home(engine, instance)?;
    let dir = format!("{home}/{}", repo.repo());
    let clone = engine.exec(
        instance,
        &[
            "git",
            "-c",
            "protocol.allow=never",
            "-c",
            "protocol.https.allow=always",
            "clone",
            "--",
            repo.as_str(),
            &dir,
        ],
        None,
    )?;
    if clone.success() {
        Ok(dir)
    } else {
        Err(Error::CloneFailed(
            String::from_utf8_lossy(&clone.stderr).trim().to_owned(),
        ))
    }
}

/// The guest user's login shell (bash, or zsh with the personal setup); bash if unexpected.
fn login_shell(engine: &dyn VmEngine, instance: &InstanceName) -> Result<String> {
    let output = engine.exec(instance, &["getent", "passwd", GUEST_USER], None)?;
    let entry = String::from_utf8_lossy(&output.stdout);
    let shell = entry.trim().rsplit(':').next().unwrap_or_default();
    Ok(match shell {
        "/bin/zsh" | "/usr/bin/zsh" | "/bin/bash" | "/usr/bin/bash" => shell.to_owned(),
        _ => "/bin/bash".to_owned(),
    })
}

pub(super) fn guest_home(engine: &dyn VmEngine, instance: &InstanceName) -> Result<String> {
    let output = engine.exec(instance, &["printenv", "HOME"], None)?;
    let home = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let safe = home.starts_with('/')
        && home
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-'));
    if output.success() && safe {
        Ok(home)
    } else {
        Err(Error::Provisioning(format!(
            "unexpected home directory in the guest: {home:?}"
        )))
    }
}

/// Deletes a sandbox that failed before any third-party code entered it.
fn discard(engine: &dyn VmEngine, ui: Ui, instance: &InstanceName, name: &str) {
    match engine.delete(instance) {
        // A copy that failed early may never have been registered.
        Err(crate::lima::Error::InstanceNotFound { .. }) => {}
        Ok(()) => ui.warn(&format!("Sandbox {name} was deleted because it could not be prepared")),
        Err(err) => ui.warn(&format!(
            "Sandbox {name} could not be prepared and deleting it failed ({err}); remove it with `quarantine rm {name}`"
        )),
    }
}
