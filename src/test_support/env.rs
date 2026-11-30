//! Process-environment changes for unit tests.
//!
//! Environment variables belong to the whole process, and Rust's test harness
//! runs tests on many threads at once, so one test changing `PATH` or
//! `OBSCTL_CONFIG` is visible to every other test running at that moment.
//! `std::env::set_var` is `unsafe` in edition 2024 for exactly that reason.
//! The two helpers below take the process-wide lock, swap the variable, run the
//! closure, and put the previous value back — including when the variable was
//! absent, which has to be a *removal* rather than setting an empty string.

use std::ffi::OsString;
use std::sync::{Mutex, OnceLock};

/// Held by every test that reads or writes the process environment.
pub(crate) fn test_env_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Run `f` with `name` set to `value` (or removed when `value` is `None`).
pub(crate) fn with_env_var<R>(name: &str, value: Option<&str>, f: impl FnOnce() -> R) -> R {
    with_env_var_os(name, value.map(OsString::from), f)
}

/// Same as [`with_env_var`], for values that are not valid UTF-8 — the
/// tests that check how invalid environment content is rejected need to set
/// raw bytes that a `&str` cannot hold.
pub(crate) fn with_env_var_os<R>(name: &str, value: Option<OsString>, f: impl FnOnce() -> R) -> R {
    with_env_vars(&[(name, value)], f)
}

/// Set several variables under one lock.
///
/// [`with_env_var`] takes that lock, and the lock is not re-entrant, so a test
/// that needs two variables cannot nest the single-variable helper.
pub(crate) fn with_env_vars<R>(vars: &[(&str, Option<OsString>)], f: impl FnOnce() -> R) -> R {
    // A poisoned lock means some other test panicked while holding it. The
    // data it guards is the environment itself, not a Rust value that could
    // be left half-updated, so carrying on is correct here: refusing would
    // turn one failing test into a cascade of unrelated failures.
    let _lock = test_env_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let previous: Vec<_> = vars
        .iter()
        .map(|(name, _)| std::env::var_os(name))
        .collect();
    for (name, value) in vars {
        set_or_remove(name, value.clone());
    }

    let result = f();

    for ((name, _), value) in vars.iter().zip(previous) {
        set_or_remove(name, value);
    }
    result
}

fn set_or_remove(name: &str, value: Option<OsString>) {
    // SAFETY: the caller holds `test_env_lock`, so no other helper in this
    // module is touching the environment concurrently. Tests that read the
    // environment without going through these helpers are the remaining
    // hazard, and there are none in this crate.
    match value {
        Some(value) => unsafe { std::env::set_var(name, value) },
        None => unsafe { std::env::remove_var(name) },
    }
}
