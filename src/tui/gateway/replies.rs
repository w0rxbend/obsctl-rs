//! Reading a daemon reply: the payload, or why there is none.

use rust_i18n::t;
use serde_json::Value;

use crate::domain::result::Result;
use crate::ipc::protocol::ServerMessage;

/// Split a reply into the payload the daemon sent back, or the status line
/// that says why there is none.
///
/// [`ReplyStyle::format`] renders both halves into one string; callers that
/// read the payload's own fields — the scene-profile commands below — need the
/// halves kept apart, and must report a failure the same way `format` does
/// rather than inventing a second wording for it.
pub(super) fn reply_payload(
    res: Result<ServerMessage>,
) -> std::result::Result<Option<Value>, String> {
    match res {
        Ok(ServerMessage::Response {
            ok, result, error, ..
        }) => {
            if ok {
                Ok(result)
            } else {
                Err(error
                    .map(|e| {
                        t!(
                            "tui.daemon.reply_error_with_code",
                            code = e.code,
                            message = e.message
                        )
                        .into_owned()
                    })
                    .unwrap_or_else(|| t!("tui.daemon.reply_error_bare").into_owned()))
            }
        }
        Ok(_) => Err(t!("tui.daemon.unexpected_response").into_owned()),
        Err(e) => Err(t!("tui.daemon.reply_error", error = e).into_owned()),
    }
}

/// One-line rendering of a status payload, truncated on a char boundary so
/// it fits the single result line the palette gives us.
pub(super) fn summarize_json(value: &Value) -> String {
    const MAX_CHARS: usize = 220;
    let text = value.to_string();
    match text.char_indices().nth(MAX_CHARS) {
        Some((byte_idx, _)) => format!("{}…", &text[..byte_idx]),
        None => text,
    }
}
