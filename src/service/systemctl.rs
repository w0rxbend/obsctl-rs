use std::path::{Path, PathBuf};

use rust_i18n::t;

use crate::error::ObsctlError;
use crate::error::Result;
use crate::support::fs;

pub const SYSTEMCTL_PROGRAM_NAME: &str = "systemctl";
const SAFE_SYSTEMCTL_PATHS: [&str; 4] = [
    "/usr/bin/systemctl",
    "/bin/systemctl",
    "/usr/sbin/systemctl",
    "/sbin/systemctl",
];
const SAFE_SYSTEMCTL_PATH_ENV: &str = "/usr/bin:/bin";
const SYSTEMCTL_RUNTIME_DIR_ENV: &str = "XDG_RUNTIME_DIR";

/// What a finished command left behind. `status` is `None` when a signal
/// ended it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    /// The failure for a command that did not exit the way the caller needed.
    pub fn failure(&self, program: &str, args: &[&str]) -> ObsctlError {
        ObsctlError::ServiceInstallFailed(format!(
            "{program} {} failed: {}",
            args.join(" "),
            self.stderr
        ))
    }
}

pub trait CommandRunner {
    /// Run the command and report how it exited, whatever the exit code.
    fn run_output(&self, program: &str, args: &[&str]) -> Result<CommandOutput>;

    /// Run the command and return its stdout, failing unless it exited 0.
    fn run(&self, program: &str, args: &[&str]) -> Result<String> {
        let output = self.run_output(program, args)?;
        if output.status == Some(0) {
            Ok(output.stdout)
        } else {
            Err(output.failure(program, args))
        }
    }
}

pub struct SystemctlRunner;

impl CommandRunner for SystemctlRunner {
    fn run_output(&self, program: &str, args: &[&str]) -> Result<CommandOutput> {
        let resolved = resolve_systemctl_program(program)?;
        let output = std::process::Command::new(&resolved)
            .args(args)
            .env_clear()
            .env("PATH", SAFE_SYSTEMCTL_PATH_ENV)
            .envs(systemctl_safe_env_vars())
            .output()
            .map_err(|e| ObsctlError::ServiceInstallFailed(e.to_string()))?;
        Ok(CommandOutput {
            status: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

fn invalid_systemctl_path(program: &str) -> ObsctlError {
    ObsctlError::ServiceInstallFailed(format!("invalid systemctl path: {program}"))
}

fn resolve_systemctl_program(program: &str) -> Result<PathBuf> {
    if program.is_empty() {
        return Err(ObsctlError::ServiceInstallFailed(
            "refusing to run empty program name".to_string(),
        ));
    }

    let candidate = Path::new(program);
    if candidate.is_absolute() {
        if fs::has_path_traversal(candidate) {
            return Err(invalid_systemctl_path(program));
        }
        if candidate.file_name().and_then(std::ffi::OsStr::to_str) != Some(SYSTEMCTL_PROGRAM_NAME) {
            return Err(invalid_systemctl_path(program));
        }
        validate_systemctl_binary(candidate)
            .map_err(|error| ObsctlError::ServiceInstallFailed(error.to_string()))?;
        return Ok(candidate.to_path_buf());
    }
    if candidate.components().count() > 1 {
        return Err(invalid_systemctl_path(program));
    }

    if program != SYSTEMCTL_PROGRAM_NAME {
        return Err(ObsctlError::ServiceInstallFailed(format!(
            "invalid system service command: {program}"
        )));
    }

    for candidate in SAFE_SYSTEMCTL_PATHS {
        let path = Path::new(candidate);
        if validate_systemctl_binary(path).is_ok() {
            return Ok(path.to_path_buf());
        }
    }

    Err(ObsctlError::ServiceInstallFailed(
        "failed to resolve a safe systemctl binary".to_string(),
    ))
}

fn systemctl_safe_env_vars() -> Vec<(String, String)> {
    let mut envs = Vec::new();

    let xdg_runtime_dir =
        match crate::support::validation::read_env_path_token(SYSTEMCTL_RUNTIME_DIR_ENV) {
            Some(value) => value,
            None => return envs,
        };

    let path = Path::new(&xdg_runtime_dir);
    if !path.is_absolute() {
        return envs;
    }

    if fs::has_symlink(path) {
        return envs;
    }

    envs.push((SYSTEMCTL_RUNTIME_DIR_ENV.to_string(), xdg_runtime_dir));
    envs
}

fn systemctl_insecure(problem: fs::InsecureExecutable) -> std::io::Error {
    let message = match problem {
        fs::InsecureExecutable::NotExecutable => t!("service.systemctl.not_executable"),
        fs::InsecureExecutable::GroupOrOtherWritable => {
            t!("service.systemctl.group_or_other_writable")
        }
        fs::InsecureExecutable::SpecialModeBits => t!("service.systemctl.special_mode_bits"),
        fs::InsecureExecutable::ForeignOwner => t!("service.systemctl.foreign_owner"),
        fs::InsecureExecutable::WritableParent => t!("service.systemctl.writable_parent"),
    };
    std::io::Error::new(std::io::ErrorKind::PermissionDenied, message.to_string())
}

/// Refuse a systemctl binary owned by neither this user nor root, or one whose
/// parent directory lets someone else replace it.
///
/// Mode and owner come from the metadata `ensure_regular_file_with_metadata`
/// already returned. Stating the file again would open a window between the
/// inode that was checked and the inode that is described.
fn validate_systemctl_binary(path: &Path) -> std::io::Result<()> {
    fs::ensure_path_not_symlink(path)?;
    let metadata = fs::ensure_regular_file_with_metadata(path)?;

    fs::check_executable_permissions(&metadata).map_err(systemctl_insecure)?;
    fs::check_executable_location(path).map_err(|error| match error {
        fs::ExecutableLocationError::Io(error) => std::io::Error::new(
            error.kind(),
            t!("service.systemctl.parent_unreadable", error = error).to_string(),
        ),
        fs::ExecutableLocationError::Insecure(problem) => systemctl_insecure(problem),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    use crate::test_support::env::with_env_var;

    fn with_path_env<R>(value: &str, f: impl FnOnce() -> R) -> R {
        with_env_var("PATH", Some(value), f)
    }

    #[test]
    fn resolve_systemctl_program_rejects_empty_program() {
        assert!(matches!(
            resolve_systemctl_program("").unwrap_err(),
            ObsctlError::ServiceInstallFailed(_)
        ));
    }

    #[test]
    fn resolve_systemctl_program_rejects_non_systemctl_program_name() {
        assert!(matches!(
            resolve_systemctl_program("rm"),
            Err(ObsctlError::ServiceInstallFailed(_))
        ));
    }

    #[test]
    fn resolve_systemctl_program_accepts_systemctl_absolute_path() {
        use std::fs::OpenOptions;
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("systemctl");
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&path)
            .unwrap();
        file.write_all(b"#!/bin/sh\necho systemctl shim\n").unwrap();

        #[cfg(unix)]
        crate::test_support::fs::set_permissions_for_test(&path, 0o755);

        assert!(resolve_systemctl_program(path.to_str().unwrap()).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn resolve_systemctl_program_rejects_relative_path_with_parent() {
        assert!(matches!(
            resolve_systemctl_program("./systemctl"),
            Err(ObsctlError::ServiceInstallFailed(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn resolve_systemctl_program_rejects_absolute_symlink() {
        use std::fs::File;
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target-systemctl");
        let link = dir.path().join("systemctl");
        let _ = File::create(&target).unwrap();
        symlink(&target, &link).unwrap();

        let err = resolve_systemctl_program(link.to_str().unwrap());
        assert!(matches!(err, Err(ObsctlError::ServiceInstallFailed(_))));
    }

    #[cfg(unix)]
    #[test]
    fn resolve_systemctl_program_rejects_absolute_non_systemctl_binary() {
        use std::fs::OpenOptions;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cat");
        OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&path)
            .unwrap();

        assert!(matches!(
            resolve_systemctl_program(path.to_str().unwrap()),
            Err(ObsctlError::ServiceInstallFailed(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn resolve_systemctl_program_rejects_non_executable_absolute_path() {
        use std::fs::OpenOptions;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("systemctl");
        OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&path)
            .unwrap();
        crate::test_support::fs::set_permissions_for_test(&path, 0o644);

        assert!(matches!(
            resolve_systemctl_program(path.to_str().unwrap()),
            Err(ObsctlError::ServiceInstallFailed(_))
        ));
    }

    #[test]
    fn systemctl_foreign_owner_message_names_the_owner() {
        let text = systemctl_insecure(fs::InsecureExecutable::ForeignOwner).to_string();
        assert!(text.contains("not owned by this user or root"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn resolve_systemctl_program_rejects_group_writable_parent() {
        use std::fs::OpenOptions;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("systemctl");
        OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&path)
            .unwrap();
        crate::test_support::fs::set_permissions_for_test(&path, 0o755);
        crate::test_support::fs::set_permissions_for_test(dir.path(), 0o777);

        let err = resolve_systemctl_program(path.to_str().unwrap()).unwrap_err();
        assert!(
            err.to_string().contains("parent"),
            "group-writable parent must be named, got {err}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn resolve_systemctl_program_rejects_insecure_systemctl_permissions() {
        use std::fs::OpenOptions;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("systemctl");
        OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&path)
            .unwrap();
        crate::test_support::fs::set_permissions_for_test(&path, 0o775);

        assert!(matches!(
            resolve_systemctl_program(path.to_str().unwrap()),
            Err(ObsctlError::ServiceInstallFailed(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn run_rejects_relative_xdg_runtime_dir() {
        let runner = SystemctlRunner;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("systemctl");
        {
            let mut script = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&path)
                .unwrap();
            script
                .write_all(b"#!/bin/sh\necho \"$XDG_RUNTIME_DIR\"\n")
                .unwrap();
        }
        crate::test_support::fs::set_permissions_for_test(&path, 0o755);

        with_env_var("XDG_RUNTIME_DIR", Some("relative/runtime"), || {
            let out = runner
                .run(path.to_str().unwrap(), &[])
                .expect("systemctl runner should execute script");
            assert!(out.trim_end().is_empty());
        });
    }

    #[cfg(unix)]
    #[test]
    fn run_rejects_traversal_xdg_runtime_dir() {
        let runner = SystemctlRunner;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("systemctl");
        {
            let mut script = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&path)
                .unwrap();
            script
                .write_all(b"#!/bin/sh\necho \"$XDG_RUNTIME_DIR\"\n")
                .unwrap();
        }
        crate::test_support::fs::set_permissions_for_test(&path, 0o755);

        with_env_var("XDG_RUNTIME_DIR", Some("/tmp/../run/user"), || {
            let out = runner
                .run(path.to_str().unwrap(), &[])
                .expect("systemctl runner should execute script");
            assert!(out.trim_end().is_empty());
        });
    }

    #[cfg(unix)]
    #[test]
    fn run_rejects_symlinked_xdg_runtime_dir() {
        use std::os::unix::fs::symlink;
        use tempfile::tempdir;

        let runner = SystemctlRunner;
        let dir = tempdir().unwrap();
        let real_runtime_dir = dir.path().join("real-xdg");
        let linked_runtime_dir = dir.path().join("linked-xdg");
        std::fs::create_dir_all(&real_runtime_dir).unwrap();
        symlink(&real_runtime_dir, &linked_runtime_dir).unwrap();

        let path = dir.path().join("systemctl");
        {
            let mut script = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&path)
                .unwrap();
            script
                .write_all(b"#!/bin/sh\necho \"$XDG_RUNTIME_DIR\"\n")
                .unwrap();
        }
        crate::test_support::fs::set_permissions_for_test(&path, 0o755);

        with_env_var(
            "XDG_RUNTIME_DIR",
            Some(linked_runtime_dir.to_str().unwrap()),
            || {
                let out = runner
                    .run(path.to_str().unwrap(), &[])
                    .expect("systemctl runner should execute script");
                assert!(out.trim_end().is_empty());
            },
        );
    }

    #[cfg(unix)]
    #[test]
    fn run_rejects_inherited_path_environment() {
        use tempfile::tempdir;

        let runner = SystemctlRunner;
        let dir = tempdir().unwrap();
        let path = dir.path().join("systemctl");
        {
            let mut script = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&path)
                .unwrap();
            script.write_all(b"#!/bin/sh\necho \"$PATH\"\n").unwrap();
        }
        crate::test_support::fs::set_permissions_for_test(&path, 0o755);

        with_path_env("/tmp/should-not-be-used:/not-a-real-dir", || {
            let out = runner
                .run(path.to_str().unwrap(), &[])
                .expect("systemctl runner should execute script");
            assert_eq!(out.trim_end(), "/usr/bin:/bin");
        });
    }

    #[cfg(unix)]
    #[test]
    fn run_preserves_safe_xdg_runtime_dir() {
        use tempfile::tempdir;

        let runner = SystemctlRunner;
        let dir = tempdir().unwrap();
        let runtime_dir = dir.path().join("xdg");
        std::fs::create_dir_all(&runtime_dir).unwrap();
        let path = dir.path().join("systemctl");
        {
            let mut script = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&path)
                .unwrap();
            script
                .write_all(b"#!/bin/sh\necho \"$XDG_RUNTIME_DIR\"\n")
                .unwrap();
        }
        crate::test_support::fs::set_permissions_for_test(&path, 0o755);
        let runtime_dir_display = runtime_dir.to_string_lossy().into_owned();

        with_env_var(
            "XDG_RUNTIME_DIR",
            Some(runtime_dir_display.as_str()),
            || {
                let out = runner
                    .run(path.to_str().unwrap(), &[])
                    .expect("systemctl runner should execute script");
                assert_eq!(out.trim_end(), runtime_dir_display);
            },
        );
    }

    #[test]
    fn resolve_systemctl_program_rejects_absolute_path_with_parent_component() {
        assert!(matches!(
            resolve_systemctl_program("/usr/bin/../bin/systemctl"),
            Err(ObsctlError::ServiceInstallFailed(_))
        ));
    }

    #[test]
    fn resolve_systemctl_program_rejects_absolute_path_with_curdir_component() {
        assert!(matches!(
            resolve_systemctl_program("/usr/./bin/systemctl"),
            Err(ObsctlError::ServiceInstallFailed(_))
        ));
    }
}
