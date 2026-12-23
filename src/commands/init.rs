//! `quarantine init`: build the hardened base VM that every sandbox is cloned from.

use crate::config::Config;
use crate::lima::{self, VmEngine};
use crate::policy::{self, Role};
use crate::template;
use crate::ui::Ui;

use super::{Error, Result, base_instance, find_instance};

/// Builds the base VM from `config`, verifies its isolation and leaves it stopped.
///
/// With `rebuild`, an existing base is deleted first; sandboxes are independent copies and are
/// not affected.
///
/// # Errors
///
/// [`Error::BaseExists`] without `rebuild`, [`Error::Provisioning`] when the first-boot setup
/// failed, [`Error::Policy`] when the new base is not isolated, and [`Error::Engine`].
pub fn init(
    engine: &dyn VmEngine,
    ui: Ui,
    config: &Config,
    host: &super::HostSetup,
    rebuild: bool,
) -> Result<()> {
    let version = engine.supported_version()?;
    ui.ok(&format!("Lima {version}"));

    let base = base_instance()?;
    let exists = find_instance(engine, &base)?.is_some();
    if exists && !rebuild {
        return Err(Error::BaseExists);
    }

    // What the personal setup needs must exist on this Mac before any VM is touched.
    super::personal::preflight(&config.personal, host)?;

    // Validate before touching an existing base, so a bad template never leaves you without one.
    let rendered = template::render(config);
    engine.validate(&rendered)?;
    if exists {
        ui.step("Deleting the current base VM (sandboxes are not affected)");
        engine.delete(&base)?;
    }
    ui.step("Creating the base VM");
    engine.create(&base, &rendered)?;

    ui.step("Starting and provisioning it (the first time takes a few minutes)");
    let verified = engine
        .start(&base)
        .map_err(|err| provisioning_failed(&base, &err.to_string()))
        .and_then(|()| check_user_provisioning(engine, &base))
        .and_then(|()| super::personal::apply(engine, ui, &base, &config.personal, host))
        .and_then(|()| {
            ui.step("Checking its isolation");
            Ok(policy::ensure_isolated(engine, &base, Role::Base)?)
        });
    let report = match verified {
        Ok(report) => report,
        Err(err) => {
            ui.warn(&format!(
                "The base VM is left as is for inspection and may still be running; \
                 stop it with `limactl stop {base}` or retry with `quarantine init --rebuild`"
            ));
            return Err(err);
        }
    };
    ui.ok(&format!(
        "Isolation verified ({} checks)",
        report.findings.len()
    ));

    ui.step("Stopping the base VM");
    engine.stop(&base)?;
    ui.ok("Base VM ready. Create a sandbox with `quarantine new <https-url>`.");
    Ok(())
}

/// The per-user setup (Node, Python, Docker) must have finished and not failed.
fn check_user_provisioning(engine: &dyn VmEngine, base: &lima::InstanceName) -> Result<()> {
    let status = engine
        .exec(
            base,
            &[
                "sh",
                "-c",
                "test ! -e \"$HOME/.quarantine/user-failed\" && test -f \"$HOME/.quarantine/user-done\"",
            ],
            None,
        )
        .map_err(|err| provisioning_failed(base, &err.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(provisioning_failed(
            base,
            "the per-user setup (Node, Python, Docker) did not finish",
        ))
    }
}

fn provisioning_failed(base: &lima::InstanceName, why: &str) -> Error {
    Error::Provisioning(format!(
        "{why}. Inspect it with `limactl shell {base} sudo tail -n 50 /var/log/cloud-init-output.log`, \
         then retry with `quarantine init --rebuild`"
    ))
}
