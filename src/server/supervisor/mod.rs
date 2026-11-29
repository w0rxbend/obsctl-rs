//! The OBS supervisor and everything that lives for one OBS connection: the
//! connect/reconnect loop, the snapshot refresh, the event pump and adapter,
//! the stats poller, and the scope that ties their tasks to the connection.

pub mod connection_params;
pub(crate) mod connection_scope;
pub mod event_adapter;
pub(crate) mod event_pump;
mod outcomes;
pub mod reconnect_policy;
pub mod refresh;
mod run_loop;
pub mod stats_poller;

pub use run_loop::{ObsSupervisor, ObsSupervisorConfig};
