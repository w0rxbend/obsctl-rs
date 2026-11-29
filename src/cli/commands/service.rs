//! `obsctl service ...`: install and manage the systemd user unit.

use rust_i18n::t;

use crate::cli::args::ServiceAction;
use crate::cli::exit::fail;
use crate::service::installer::ServiceInstaller;
use crate::service::systemd_user_service::SystemctlRunner;
use crate::service::{installer, systemd_user_service};

/// The three systemctl verbs that act on an installed unit and behave alike.
///
/// A separate enum from [`ServiceAction`] on purpose. `service_action` used to
/// take the full `ServiceAction`, which meant carrying an arm for `Install`,
/// `Uninstall` and `Status` that could never be reached but still had to
/// invent an error for the day it was. Naming only the three verbs it handles
/// makes the caller do the choosing, where the compiler can check it.
enum UnitVerb {
    Start,
    Stop,
    Restart,
}

/// Run one of the three systemctl verbs that behave alike: do it, then print
/// either the matching success line or the error.
fn service_action(installer: &ServiceInstaller<'_>, verb: UnitVerb) -> i32 {
    let (result, done_key) = match verb {
        UnitVerb::Start => (installer.start(), "cli.service.action_started"),
        UnitVerb::Stop => (installer.stop(), "cli.service.action_stopped"),
        UnitVerb::Restart => (installer.restart(), "cli.service.action_restarted"),
    };

    match result {
        Ok(_) => {
            println!("{}", t!(done_key));
            0
        }
        Err(e) => fail(e),
    }
}

pub(in crate::cli) fn run_service(action: ServiceAction) -> i32 {
    let runner = SystemctlRunner;
    let unit_path = match systemd_user_service::unit_file_path() {
        Some(p) => p,
        None => return fail(t!("cli.service.no_unit_dir")),
    };
    let installer = ServiceInstaller::new(&runner, unit_path.clone());

    match action {
        ServiceAction::Install => {
            let exec = match resolve_service_exec_path() {
                Ok(exec) => exec,
                Err(message) => return fail(message),
            };
            if let Err(e) = installer.install(&exec) {
                return fail(e);
            }
            println!(
                "{}",
                t!("cli.service.installed", path = unit_path.display())
            );
            println!(
                "{}",
                t!(
                    "cli.service.enable_hint",
                    hint = crate::service::hints::SYSTEMCTL_ENABLE
                )
            );
            0
        }
        ServiceAction::Uninstall => {
            if let Err(e) = installer.uninstall() {
                return fail(e);
            }
            println!("{}", t!("cli.service.uninstalled"));
            0
        }
        // Reported through `fail` like every other local failure, so the
        // stderr line carries the same localized `error:` prefix; the exit
        // code is the same 1 it always was.
        ServiceAction::Status => match installer.status() {
            Ok(out) => {
                print!("{out}");
                0
            }
            Err(e) => fail(e),
        },
        ServiceAction::Start => service_action(&installer, UnitVerb::Start),
        ServiceAction::Stop => service_action(&installer, UnitVerb::Stop),
        ServiceAction::Restart => service_action(&installer, UnitVerb::Restart),
    }
}

fn resolve_service_exec_path() -> Result<std::path::PathBuf, String> {
    let exec = std::env::current_exe()
        .map_err(|e| t!("cli.service.exec_path_unresolved", error = e).to_string())?;
    installer::validate_service_exec_path(&exec).map_err(|e| e.to_string())
}
