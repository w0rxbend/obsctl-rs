//! Proxy subcommands: send one command to the daemon and report the reply.

mod report;
pub(super) mod request;
pub(super) mod transport;

use std::path::PathBuf;

use rust_i18n::t;

use self::request::{ProxyRequest, proxy_payload};
use self::transport::ProxyCtx;
use crate::cli::args::Commands;
use crate::cli::exit::fail;
use crate::cli::startup::Startup;

pub(in crate::cli) fn run_proxy(startup: &Startup, cmd: Commands, json_output: bool) -> i32 {
    // The config is checked before the subcommand is examined, which is the
    // order this function has always used: if the config cannot be loaded, the
    // user hears about that first, whatever they were trying to run. The
    // report is the same local-error path as a failure after connect, so
    // `--json` gets the envelope and the exit code is the public class
    // (an invalid config is 2). The socket is never opened on this path.
    let socket_path = match startup.runtime() {
        Ok(runtime) => runtime.socket_path.clone(),
        Err(error) => {
            let ctx = ProxyCtx {
                socket_path: PathBuf::new(),
                json_output,
            };
            return ctx.emit_local_error(error);
        }
    };
    let ctx = ProxyCtx {
        socket_path,
        json_output,
    };

    match proxy_payload(&cmd) {
        ProxyRequest::Send(payload, render) => ctx.run_proxy_with(payload, render),
        ProxyRequest::Invalid(error) => ctx.emit_local_error(&error),
        ProxyRequest::NotProxied => fail(t!(
            "cli.proxy.unsupported_command",
            command = format!("{cmd:?}")
        )),
    }
}
