// Service install/uninstall/start/stop/restart/status actions using a CommandRunner.
use std::path::{Path, PathBuf};

use rust_i18n::t;

use super::systemctl::{CommandRunner, SYSTEMCTL_PROGRAM_NAME};
use super::unit_file::unit_file_content;
use crate::error::ObsctlError;
use crate::error::Result;
use crate::support::fs::{self, DirTrust};
use crate::support::validation::validate_no_control_characters;

/// The systemd unit this program installs and controls.
const UNIT_NAME: &str = "obsctl.service";
/// systemctl(1): "program is not running" (LSB), what `status` exits with for a
/// unit that is loaded but stopped.
const SYSTEMCTL_STATUS_NOT_RUNNING: i32 = 3;

pub struct ServiceInstaller<'a> {
    runner: &'a dyn CommandRunner,
    unit_path: PathBuf,
}

impl<'a> ServiceInstaller<'a> {
    pub fn new(runner: &'a dyn CommandRunner, unit_path: PathBuf) -> Self {
        Self { runner, unit_path }
    }

    pub fn install(&self, exec_path: &Path) -> Result<()> {
        let exec_path = validate_service_exec_path(exec_path)?;

        let outcome =
            fs::ensure_parent_dir(&self.unit_path, DirTrust::NoForeignWrite).map_err(|error| {
                ObsctlError::ServiceInstallFailed(
                    t!("fs.dir.service_parent_rejected", reason = error).to_string(),
                )
            })?;
        if let Some(parent) = self.unit_path.parent() {
            fs::warn_if_group_writable(parent, outcome);
        }
        fs::ensure_path_not_symlink(&self.unit_path).map_err(|_| {
            ObsctlError::ServiceInstallFailed(
                "refusing to overwrite symlink at service unit path".to_string(),
            )
        })?;

        let exec_text = exec_path
            .to_str()
            .expect("validate_service_exec_path rejects non-utf-8 paths");
        let content = unit_file_content(exec_text);
        fs::AtomicWrite::private("obsctl-systemd")
            .write_bytes(&self.unit_path, content.as_bytes())
            .map_err(|e| ObsctlError::ServiceInstallFailed(e.to_string()))?;
        self.daemon_reload()?;
        Ok(())
    }

    pub fn uninstall(&self) -> Result<()> {
        match fs::remove_with_type_guard(
            &self.unit_path,
            |metadata| metadata.is_file(),
            "regular file",
        ) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(ObsctlError::ServiceInstallFailed(error.to_string()));
            }
        }

        self.daemon_reload()?;
        Ok(())
    }

    pub fn start(&self) -> Result<String> {
        self.unit_command("start")
    }

    pub fn stop(&self) -> Result<String> {
        self.unit_command("stop")
    }

    pub fn restart(&self) -> Result<String> {
        self.unit_command("restart")
    }

    /// `systemctl status` exits 3 for a unit that is loaded but not running.
    /// That is a status to show, not a failure, so its output is returned.
    pub fn status(&self) -> Result<String> {
        let args = ["--user", "status", UNIT_NAME];
        let output = self.runner.run_output(SYSTEMCTL_PROGRAM_NAME, &args)?;
        match output.status {
            Some(0 | SYSTEMCTL_STATUS_NOT_RUNNING) => Ok(output.stdout),
            _ => Err(output.failure(SYSTEMCTL_PROGRAM_NAME, &args)),
        }
    }

    /// Run `systemctl --user <verb> obsctl.service`.
    ///
    /// The four callers above differ only in the verb, and naming the program
    /// and the unit here rather than at each call site means a typo in either
    /// cannot reach only some of them.
    fn unit_command(&self, verb: &str) -> Result<String> {
        self.runner
            .run(SYSTEMCTL_PROGRAM_NAME, &["--user", verb, UNIT_NAME])
    }

    fn daemon_reload(&self) -> Result<()> {
        self.runner
            .run(SYSTEMCTL_PROGRAM_NAME, &["--user", "daemon-reload"])
            .map(|_| ())
    }
}

pub fn validate_service_exec_path(exec_path: &Path) -> Result<PathBuf> {
    let Some(exec_text) = exec_path.to_str() else {
        return Err(ObsctlError::ServiceInstallFailed(
            t!("service.exec.not_utf8").to_string(),
        ));
    };
    validate_no_control_characters(exec_text).map_err(|_| {
        ObsctlError::ServiceInstallFailed(
            "service executable path contains control characters".to_string(),
        )
    })?;

    if !exec_path.is_absolute() {
        return Err(ObsctlError::ServiceInstallFailed(
            "service executable path must be an absolute path".to_string(),
        ));
    }

    fs::ensure_path_not_symlink(exec_path).map_err(|_| {
        ObsctlError::ServiceInstallFailed(
            "service executable path resolves to a symbolic link, refusing to install service"
                .to_string(),
        )
    })?;
    let metadata = fs::ensure_regular_file_with_metadata(exec_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ObsctlError::ServiceInstallFailed(format!(
                "service executable path does not exist: {}",
                exec_text
            ))
        } else {
            ObsctlError::ServiceInstallFailed(format!(
                "service executable path is not a regular executable file: {} ({error})",
                exec_text
            ))
        }
    })?;

    #[cfg(unix)]
    {
        fs::check_executable_permissions(&metadata)
            .map_err(|problem| insecure_service_executable(problem, exec_text))?;
        fs::check_executable_location(exec_path).map_err(|error| match error {
            fs::ExecutableLocationError::Io(error) => ObsctlError::ServiceInstallFailed(
                t!(
                    "service.exec.parent_unreadable",
                    error = error,
                    path = exec_text
                )
                .to_string(),
            ),
            fs::ExecutableLocationError::Insecure(problem) => {
                insecure_service_executable(problem, exec_text)
            }
        })?;
    }

    Ok(exec_path.to_path_buf())
}

#[cfg(unix)]
fn insecure_service_executable(problem: fs::InsecureExecutable, path: &str) -> ObsctlError {
    let reason = match problem {
        fs::InsecureExecutable::NotExecutable => t!("service.exec.not_executable"),
        fs::InsecureExecutable::GroupOrOtherWritable => t!("service.exec.group_or_other_writable"),
        fs::InsecureExecutable::SpecialModeBits => t!("service.exec.special_mode_bits"),
        fs::InsecureExecutable::ForeignOwner => t!("service.exec.foreign_owner"),
        fs::InsecureExecutable::WritableParent => t!("service.exec.writable_parent"),
    };
    ObsctlError::ServiceInstallFailed(
        t!("service.exec.insecure", reason = reason, path = path).to_string(),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::Write as _;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::service::systemctl::{CommandOutput, CommandRunner};

    struct FakeRunner {
        calls: RefCell<Vec<(String, Vec<String>)>>,
        response: String,
        /// What every command exits with.
        exit_code: i32,
    }

    impl FakeRunner {
        fn new(response: &str) -> Self {
            Self {
                calls: RefCell::new(vec![]),
                response: response.to_string(),
                exit_code: 0,
            }
        }

        fn exiting(code: i32, response: &str) -> Self {
            Self {
                exit_code: code,
                ..Self::new(response)
            }
        }

        fn failing() -> Self {
            Self {
                calls: RefCell::new(vec![]),
                response: String::new(),
                exit_code: 1,
            }
        }

        fn calls(&self) -> Vec<(String, Vec<String>)> {
            self.calls.borrow().clone()
        }
    }

    impl CommandRunner for FakeRunner {
        fn run_output(&self, program: &str, args: &[&str]) -> crate::error::Result<CommandOutput> {
            self.calls.borrow_mut().push((
                program.to_string(),
                args.iter().map(|s| s.to_string()).collect(),
            ));
            Ok(CommandOutput {
                status: Some(self.exit_code),
                stdout: self.response.clone(),
                stderr: if self.exit_code == 0 {
                    String::new()
                } else {
                    "fake failure".to_string()
                },
            })
        }
    }

    fn make_installer<'a>(runner: &'a FakeRunner, dir: &std::path::Path) -> ServiceInstaller<'a> {
        let unit_path = dir.join("systemd/user/obsctl.service");
        ServiceInstaller::new(runner, unit_path)
    }

    fn make_exec_file(path: &std::path::Path) {
        use crate::support::fs::secure_permissions;
        use std::io::Write;

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let mut f = std::fs::File::create(path).unwrap();
        f.write_all(b"#!/bin/sh\necho test\n").unwrap();
        secure_permissions(path, 0o755).unwrap();
    }

    #[test]
    fn install_writes_unit_file_and_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("ok");
        let installer = make_installer(&runner, dir.path());
        let exec = dir.path().join("obsctl");
        make_exec_file(&exec);

        installer.install(&exec).unwrap();

        let unit_path = dir.path().join("systemd/user/obsctl.service");
        assert!(unit_path.exists());
        let content = std::fs::read_to_string(&unit_path).unwrap();
        assert!(content.contains(&format!(r#""{}" server --headless"#, exec.display())));
        assert!(content.contains("[Unit]"));
        assert!(!content.contains("sudo"));

        let calls = runner.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "systemctl");
        assert!(calls[0].1.contains(&"daemon-reload".to_string()));
    }

    #[test]
    fn install_writes_quoted_exec_path() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("ok");
        let installer = make_installer(&runner, dir.path());
        let exec = dir.path().join("My App/obsctl");
        make_exec_file(&exec);

        installer.install(&exec).unwrap();

        let unit_path = dir.path().join("systemd/user/obsctl.service");
        let content = std::fs::read_to_string(&unit_path).unwrap();
        assert!(content.contains(&format!(r#""{}" server --headless"#, exec.display())));
        assert!(content.contains("server --headless"));
    }

    #[test]
    fn install_replaces_existing_unit_file() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("ok");
        let installer = make_installer(&runner, dir.path());
        let unit_dir = dir.path().join("systemd/user");
        std::fs::create_dir_all(&unit_dir).unwrap();
        std::fs::write(unit_dir.join("obsctl.service"), "stale unit content").unwrap();

        let exec = dir.path().join("My App/obsctl");
        make_exec_file(&exec);
        installer.install(&exec).unwrap();

        let unit_path = unit_dir.join("obsctl.service");
        let content = std::fs::read_to_string(&unit_path).unwrap();
        assert!(content.contains(&format!(r#""{}" server --headless"#, exec.display())));
        assert!(!content.contains("stale unit content"));
    }

    #[cfg(unix)]
    #[test]
    fn install_rejects_control_characters_in_exec_path() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;

        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("ok");
        let installer = make_installer(&runner, dir.path());

        let mut name = b"obsctl".to_vec();
        name.extend(b"\n-bad");
        let file = dir
            .path()
            .join(std::path::PathBuf::from(OsString::from_vec(name)));
        make_exec_file(&file);
        let err = installer.install(&file).unwrap_err();
        assert!(err.to_string().contains("contains control characters"));
        assert!(runner.calls().is_empty());
        assert!(!dir.path().join("systemd/user/obsctl.service").exists());
    }

    #[cfg(unix)]
    #[test]
    fn install_rejects_symlinked_exec_path() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("ok");
        let installer = make_installer(&runner, dir.path());

        let real = dir.path().join("obsctl-real");
        make_exec_file(&real);
        let link = dir.path().join("obsctl-link");
        symlink(&real, &link).unwrap();

        let err = installer.install(&link).unwrap_err();
        assert!(err.to_string().contains("symbolic link"));
        assert!(real.exists());
        assert!(!dir.path().join("systemd/user/obsctl.service").exists());
        let calls = runner.calls();
        assert!(calls.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn install_rejects_relative_exec_path() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("ok");
        let installer = make_installer(&runner, dir.path());
        let exec = std::path::Path::new("relative/path");
        let err = installer.install(exec).unwrap_err();
        assert!(err.to_string().contains("must be an absolute path"));
        assert!(runner.calls().is_empty());
        assert!(!dir.path().join("systemd/user/obsctl.service").exists());
    }

    #[test]
    fn uninstall_removes_unit_file_and_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("ok");
        let installer = make_installer(&runner, dir.path());
        let exec = dir.path().join("obsctl");
        make_exec_file(&exec);

        // First install.
        installer.install(&exec).unwrap();
        assert!(dir.path().join("systemd/user/obsctl.service").exists());

        // Then uninstall.
        installer.uninstall().unwrap();
        assert!(!dir.path().join("systemd/user/obsctl.service").exists());

        let calls = runner.calls();
        // Two daemon-reload calls: one from install, one from uninstall.
        assert_eq!(calls.len(), 2);
        assert!(calls[1].1.contains(&"daemon-reload".to_string()));
    }

    #[test]
    fn uninstall_is_noop_when_unit_missing() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("ok");
        let installer = make_installer(&runner, dir.path());
        // No install first — uninstall should still succeed.
        installer.uninstall().unwrap();
    }

    #[test]
    fn start_delegates_to_systemctl() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("started");
        let installer = make_installer(&runner, dir.path());

        let out = installer.start().unwrap();
        assert_eq!(out, "started");

        let calls = runner.calls();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].1.contains(&"start".to_string()));
        assert!(calls[0].1.contains(&"obsctl.service".to_string()));
        assert!(calls[0].1.contains(&"--user".to_string()));
    }

    #[test]
    fn stop_delegates_to_systemctl() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("stopped");
        let installer = make_installer(&runner, dir.path());

        installer.stop().unwrap();
        let calls = runner.calls();
        assert!(calls[0].1.contains(&"stop".to_string()));
    }

    #[test]
    fn restart_delegates_to_systemctl() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("restarted");
        let installer = make_installer(&runner, dir.path());

        installer.restart().unwrap();
        let calls = runner.calls();
        assert!(calls[0].1.contains(&"restart".to_string()));
    }

    #[test]
    fn status_delegates_to_systemctl() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("active (running)");
        let installer = make_installer(&runner, dir.path());

        let out = installer.status().unwrap();
        assert_eq!(out, "active (running)");
        let calls = runner.calls();
        assert!(calls[0].1.contains(&"status".to_string()));
    }

    /// `systemctl status` exits 3 for a unit that is loaded but not running;
    /// that is still a status, and the one a user most needs to read.
    #[test]
    fn status_reports_inactive_unit_output() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::exiting(3, "inactive (dead)");
        let installer = make_installer(&runner, dir.path());

        assert_eq!(installer.status().unwrap(), "inactive (dead)");
    }

    #[test]
    fn status_fails_for_other_exit_codes() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::exiting(4, "");
        let installer = make_installer(&runner, dir.path());

        let error = installer.status().unwrap_err().to_string();
        assert!(
            error.contains("--user status obsctl.service failed"),
            "arguments read as a command line: {error}"
        );
    }

    #[test]
    fn install_propagates_daemon_reload_failure() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::failing();
        let installer = make_installer(&runner, dir.path());
        let exec = dir.path().join("obsctl");
        make_exec_file(&exec);
        assert!(installer.install(&exec).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn install_rejects_symlinked_unit_path() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("ok");
        let exec = dir.path().join("obsctl");
        make_exec_file(&exec);

        let real_file = dir.path().join("systemd/user/real-obsctl.service");
        std::fs::create_dir_all(real_file.parent().unwrap()).unwrap();
        std::fs::write(&real_file, b"[Unit]").unwrap();

        let link = dir.path().join("systemd/user/obsctl.service");
        symlink(&real_file, &link).unwrap();

        let installer = ServiceInstaller::new(&runner, link);
        let err = installer.install(&exec).unwrap_err();
        assert!(err.to_string().contains("refusing to overwrite symlink"));
        assert!(real_file.exists());
        let calls = runner.calls();
        assert!(calls.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn uninstall_rejects_symlinked_unit_path() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("ok");

        let link = dir.path().join("systemd/user/obsctl.service");
        let real = dir.path().join("systemd/user/obsctl-real.service");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::fs::write(&real, b"[Unit]").unwrap();
        symlink(&real, &link).unwrap();
        let symlinked = ServiceInstaller::new(&runner, link.clone());

        let err = symlinked.uninstall().unwrap_err();
        assert!(err.to_string().contains("path is symbolic link"));
        assert!(real.exists());
        assert!(link.exists());
        let calls = runner.calls();
        assert!(calls.is_empty());
    }

    #[test]
    fn uninstall_rejects_non_file_unit_path() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new("ok");
        let dir_unit = dir.path().join("systemd/user/obsctl.service");
        std::fs::create_dir_all(&dir_unit).unwrap();

        let installer = ServiceInstaller::new(&runner, dir_unit.clone());
        let err = installer.uninstall().unwrap_err();
        assert!(err.to_string().contains("path is not a regular file"));
        assert!(dir_unit.exists());
        let calls = runner.calls();
        assert!(calls.is_empty());
    }

    #[test]
    fn service_exec_validator_rejects_directory() {
        let dir = tempfile::tempdir().unwrap();
        let err = validate_service_exec_path(dir.path()).unwrap_err();
        assert!(err.to_string().contains("not a regular executable file"));
    }

    #[cfg(unix)]
    #[test]
    fn service_exec_validator_rejects_non_executable_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("obsctl-temp-bin");
        let mut f = std::fs::File::create(&file).unwrap();
        f.write_all(b"#!/bin/sh\necho test\n").unwrap();
        crate::support::fs::secure_permissions(&file, 0o644).unwrap();
        let err = validate_service_exec_path(&file).unwrap_err();
        assert!(err.to_string().contains("is not executable"));
    }

    #[cfg(unix)]
    #[test]
    fn service_exec_validator_rejects_world_or_group_writable_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("obsctl-world-writable");
        let mut f = std::fs::File::create(&file).unwrap();
        f.write_all(b"#!/bin/sh\necho test\n").unwrap();
        crate::support::fs::secure_permissions(&file, 0o777).unwrap();
        let err = validate_service_exec_path(&file).unwrap_err();
        assert!(err.to_string().contains("writable by group or other"));
    }

    #[cfg(unix)]
    #[test]
    fn service_exec_validator_rejects_insecure_special_mode_bits() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("obsctl-special-bits");
        let mut f = std::fs::File::create(&file).unwrap();
        f.write_all(b"#!/bin/sh\necho test\n").unwrap();
        crate::support::fs::secure_permissions(&file, 0o4755).unwrap();
        let err = validate_service_exec_path(&file).unwrap_err();
        assert!(err.to_string().contains("insecure special mode bits"));
    }

    #[cfg(unix)]
    #[test]
    fn service_exec_validator_rejects_symlinked_file() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("obsctl-real-bin");
        let link = dir.path().join("obsctl-link-bin");
        let mut f = std::fs::File::create(&real).unwrap();
        f.write_all(b"#!/bin/sh\necho test\n").unwrap();
        crate::support::fs::secure_permissions(&real, 0o755).unwrap();
        symlink(&real, &link).unwrap();

        let err = validate_service_exec_path(&link).unwrap_err();
        assert!(err.to_string().contains("symbolic link"));
    }

    #[cfg(unix)]
    #[test]
    fn service_exec_validator_rejects_non_utf8_path() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;

        let path = std::path::PathBuf::from(OsString::from_vec(b"/tmp/obsctl-\xff-bin".to_vec()));
        let err = validate_service_exec_path(&path).unwrap_err();
        assert!(
            err.to_string()
                .contains("service executable path is not valid UTF-8")
        );
    }

    #[cfg(unix)]
    #[test]
    fn service_exec_validator_rejects_control_characters() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;

        let dir = tempfile::tempdir().unwrap();
        let mut name = b"obsctl".to_vec();
        name.extend(b"-bad\x0a-path");
        let path = dir
            .path()
            .join(std::path::PathBuf::from(OsString::from_vec(name)));

        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(b"#!/bin/sh\necho test\n").unwrap();
        crate::support::fs::secure_permissions(&path, 0o755).unwrap();

        let err = validate_service_exec_path(&path).unwrap_err();
        assert!(err.to_string().contains("contains control characters"));
    }

    #[test]
    fn service_exec_validator_accepts_executable_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("obsctl-temp-bin");
        let mut f = std::fs::File::create(&file).unwrap();
        f.write_all(b"#!/bin/sh\necho test\n").unwrap();
        crate::support::fs::secure_permissions(&file, 0o755).unwrap();

        let validated = validate_service_exec_path(&file).unwrap();
        assert_eq!(validated, file);
    }

    #[cfg(unix)]
    #[test]
    fn service_exec_foreign_owner_names_the_owner() {
        let err = insecure_service_executable(fs::InsecureExecutable::ForeignOwner, "/bin/obsctl");
        let text = err.to_string();
        assert!(text.contains("not owned by this user or root"), "{text}");
        assert!(text.contains("/bin/obsctl"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn service_exec_validator_rejects_group_writable_parent() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("obsctl-temp-bin");
        let mut f = std::fs::File::create(&file).unwrap();
        f.write_all(b"#!/bin/sh\necho test\n").unwrap();
        crate::support::fs::secure_permissions(&file, 0o755).unwrap();
        crate::test_support::fs::set_permissions_for_test(dir.path(), 0o770);

        let err = validate_service_exec_path(&file).unwrap_err();
        assert!(
            err.to_string().contains("parent directory"),
            "group-writable parent must be named, got {err}"
        );
    }
}
