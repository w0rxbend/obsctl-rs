//! The systemd user unit obsctl installs.

use std::path::PathBuf;

pub fn unit_file_path() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.config_dir().join("systemd/user/obsctl.service"))
}

pub fn unit_file_content(exec_path: &str) -> String {
    let exec_path = quote_exec_path(exec_path);
    format!(
        "[Unit]\n\
         Description=obsctl OBS WebSocket control daemon\n\
         After=graphical-session.target\n\
         StartLimitIntervalSec=0\n\
         \n\
         [Service]\n\
         Type=simple\n\
         ExecStart={exec} server --headless\n\
         Restart=on-failure\n\
         RestartSec=10\n\
         UMask=0077\n\
         NoNewPrivileges=yes\n\
         LockPersonality=yes\n\
         RestrictRealtime=yes\n\
         SystemCallArchitectures=native\n\
         \n\
         [Install]\n\
         WantedBy=graphical-session.target\n",
        exec = exec_path
    )
}

/// Quote one executable path for `ExecStart=`.
///
/// `$` is the hex escape `\x24`. On systemd 262, `\$` is an unknown escape and
/// the unit is rejected because the backslash stays in the executable path.
/// `$$` becomes a literal `$` only in arguments. The executable path is not
/// environment-expanded, so `$$` looks up a different file and does not start.
fn quote_exec_path(path: &str) -> String {
    let escaped = path
        .replace('%', "%%")
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\x24")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_file_contains_exec_path() {
        let content = unit_file_content("/usr/local/bin/obsctl");
        assert!(content.contains("\"/usr/local/bin/obsctl\" server --headless"));
        assert!(content.contains("[Unit]"));
        assert!(content.contains("[Service]"));
        assert!(content.contains("[Install]"));
        assert!(content.contains("WantedBy=graphical-session.target"));
        assert!(!content.contains("sudo"));
    }

    #[test]
    fn unit_file_escapes_exec_path_with_spaces() {
        let content = unit_file_content("/tmp/My App/obsctl");
        assert!(content.contains(r#""/tmp/My App/obsctl" server --headless"#));
    }

    #[test]
    fn unit_file_escapes_exec_path_with_quotes() {
        let content = unit_file_content("/tmp/weird\"app/obsctl");
        assert!(content.contains(r#""/tmp/weird\"app/obsctl" server --headless"#));
    }

    #[test]
    fn unit_file_escapes_exec_path_with_percent() {
        let content = unit_file_content("/tmp/we%ird%env/obsctl");
        assert!(content.contains(r#""/tmp/we%%ird%%env/obsctl" server --headless"#));
    }

    #[test]
    fn unit_file_escapes_exec_path_with_dollar() {
        let content = unit_file_content("/tmp/we$ird/path");
        assert!(content.contains(r#""/tmp/we\x24ird/path" server --headless"#));
    }

    #[test]
    fn unit_file_sets_user_service_hardening() {
        let content = unit_file_content("/usr/local/bin/obsctl");
        assert!(content.contains("UMask=0077\n"));
        assert!(content.contains("NoNewPrivileges=yes\n"));
        assert!(content.contains("LockPersonality=yes\n"));
        assert!(content.contains("RestrictRealtime=yes\n"));
        assert!(content.contains("SystemCallArchitectures=native\n"));
        assert!(!content.contains("PrivateTmp="));
    }

    #[test]
    fn unit_file_escapes_exec_path_with_newline() {
        let content = unit_file_content("/tmp/weird\npath/obsctl");
        assert!(content.contains(r#""/tmp/weird\npath/obsctl" server --headless"#));
    }

    #[test]
    fn unit_file_escapes_exec_path_with_tab() {
        let content = unit_file_content("/tmp/weird\tpath/obsctl");
        assert!(content.contains(r#""/tmp/weird\tpath/obsctl" server --headless"#));
    }
}
