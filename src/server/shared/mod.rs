//! State the executor and the supervisor share, each behind one type that
//! owns its locking and ordering rules.

pub mod config_store;
pub mod obs_link;
pub mod reconnect;
