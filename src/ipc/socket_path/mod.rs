//! The IPC socket path: location policy (re-exported from
//! `platform::socket_path`), the checks made where the path is used, and the
//! socket file's lifecycle.

mod lifecycle;
mod policy;

pub use crate::platform::socket_path::{
    SocketPathValidationError, default_socket_path, parse_optional_server_socket_path,
    parse_server_socket_path, resolve_server_socket_path, validate_socket_path,
};
pub use lifecycle::{InstanceLock, SocketPrepareError, cleanup, prepare};
pub use policy::{bind_private_listener, ensure_private_socket_parent, ensure_socket_file};
