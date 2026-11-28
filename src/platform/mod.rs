//! Where obsctl's files live on this machine: OS location policy, kept apart
//! from the config model so modules that only need a location (localization,
//! the daemon's startup) do not depend on `config`.

pub mod paths;
pub mod socket_path;
