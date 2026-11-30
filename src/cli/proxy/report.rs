//! Reporting a proxy command's outcome: text or the `--json` envelope, and
//! the exit code.

use rust_i18n::t;

use super::transport::ProxyCtx;
use crate::error::ObsctlError;
use crate::ipc::protocol::{
    ErrorPayload, PublicErrorCode, exit_code_for_public_error_code, public_error_code,
};
use crate::support::redaction::{redact_and_strip_controls, redact_message, strip_control_chars};

impl ProxyCtx {
    /// Report `outcome` in whichever form the invocation asked for, and hand
    /// back its exit code.
    ///
    /// This is the single place that decides between the `--json` envelope and
    /// a line on stderr, applies redaction, strips terminal controls from the
    /// text form, and returns the process exit code. `--json` keeps the
    /// characters and lets serde escape them.
    /// The three `emit_*` functions below only *describe* the failure and
    /// leave the reporting to this one, so the branch exists once.
    fn report(&self, outcome: Outcome) -> i32 {
        if self.json_output {
            print_envelope(
                false,
                None,
                Some((outcome.code.as_str(), outcome.message.as_str())),
                outcome.exit_code,
            );
        } else {
            let message = redact_and_strip_controls(&outcome.message);
            match outcome.text_style {
                TextStyle::Bare => eprintln!("{message}"),
                TextStyle::WithCode => eprintln!(
                    "{}",
                    t!(
                        "cli.client.error_with_code",
                        code = strip_control_chars(&outcome.code),
                        message = message
                    )
                ),
                TextStyle::WithErrorPrefix => {
                    eprintln!("{}", t!("common.error", message = message))
                }
            }
        }
        outcome.exit_code
    }

    pub(super) fn emit_response_error(&self, error: Option<&ErrorPayload>) -> i32 {
        let unknown = t!("cli.proxy.unknown_error");
        let (code, message) = error
            .map(|e| (e.code.as_str(), e.message.as_str()))
            .unwrap_or((PublicErrorCode::ServerError.as_str(), &unknown));
        self.report(Outcome {
            exit_code: exit_code_for_public_error_code(code),
            code: code.to_string(),
            message: message.to_string(),
            text_style: TextStyle::WithCode,
        })
    }

    pub(super) fn emit_protocol_error(&self, message: &str) -> i32 {
        self.report(Outcome {
            code: PublicErrorCode::IpcProtocolError.as_str().to_string(),
            message: message.to_string(),
            exit_code: PublicErrorCode::IpcProtocolError.exit_code(),
            // The protocol message is already a finished sentence, so it is
            // printed as-is rather than wrapped in "error: ...".
            text_style: TextStyle::Bare,
        })
    }

    pub(crate) fn emit_local_error(&self, error: &ObsctlError) -> i32 {
        let code = public_error_code(error);
        // "Server unavailable" carries a multi-line hint telling the user how to
        // start the daemon. That hint is the whole message, so it is printed
        // plain instead of being wrapped in "error: ...". The old code decided
        // this twice — once inside the `--json` arm and again with a `matches!`
        // in the text arm; here it is one decision, made once.
        let (text_style, message) = match error {
            ObsctlError::ServerUnavailable { message, .. } => (TextStyle::Bare, message.clone()),
            other => (TextStyle::WithErrorPrefix, other.to_string()),
        };
        self.report(Outcome {
            code: code.as_str().to_string(),
            message,
            exit_code: code.exit_code(),
            text_style,
        })
    }
}

/// A failure ready to be reported, independent of how it will be shown.
///
/// Collecting the four things every failure needs — a public error code, a
/// message, the process exit code, and how the plain-text form should be
/// worded — into one value is what lets `ProxyCtx::report` own the `--json`
/// versus stderr decision instead of each caller repeating it.
struct Outcome {
    /// Public IPC error code, e.g. `OBS_UNAVAILABLE`. Appears verbatim in the
    /// `--json` envelope, which is a public contract.
    code: String,
    /// Human-readable text. Redacted by `report`, not by the constructors, so
    /// redaction cannot be forgotten at one of the call sites.
    message: String,
    exit_code: i32,
    /// How the plain-text (non-`--json`) form is worded.
    text_style: TextStyle,
}

/// The wording of an `Outcome`'s plain-text form on stderr.
enum TextStyle {
    /// The message on its own, with no `error: ` prefix — for messages that
    /// are already a complete explanation.
    Bare,
    /// The message wrapped in the generic `error: ...` line.
    WithErrorPrefix,
    /// The message prefixed with its error code, the form used for failures
    /// the daemon reported.
    WithCode,
}

/// The default rendering for a successful proxy command.
///
/// A reply with a known `action` is printed from `cli.reply.<action>` in the
/// active locale. Anything else falls back to the English `message`, then to
/// the raw JSON when the reply has no sentence at all.
pub(crate) fn print_result_message(result: &serde_json::Value) {
    let text = localized_reply(result).unwrap_or_else(|| fallback_message(result));
    println!("{}", strip_control_chars(&text));
}

fn fallback_message(reply: &serde_json::Value) -> String {
    reply
        .get("message")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| reply.to_string())
}

/// `cli.reply.<action>`, or `None` when the reply cannot be localized.
///
/// `action` is daemon data. Only a short lowercase token is looked up, so a
/// reply cannot name an arbitrary translation key.
fn localized_reply(reply: &serde_json::Value) -> Option<String> {
    let action = reply.get("action").and_then(serde_json::Value::as_str)?;
    if !is_reply_action(action) {
        return None;
    }
    let key = format!("cli.reply.{action}");
    let target = template_arg(reply, "target")?;
    let percent = template_arg(reply, "percent")?;
    let scenes = template_arg(reply, "scenes")?;
    let inputs = template_arg(reply, "inputs")?;
    let rendered = t!(
        key.clone(),
        target = target,
        percent = percent,
        scenes = scenes,
        inputs = inputs,
    );
    (rendered != key).then(|| rendered.into_owned())
}

fn is_reply_action(action: &str) -> bool {
    const MAX_ACTION_LEN: usize = 64;
    let mut chars = action.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() && action.len() <= MAX_ACTION_LEN => {
            chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        }
        _ => false,
    }
}

/// A placeholder value from the reply. Missing and `null` fill in as empty.
/// A value that is not a string or a number is not interpolated.
fn template_arg(reply: &serde_json::Value, key: &str) -> Option<String> {
    match reply.get(key) {
        None | Some(serde_json::Value::Null) => Some(String::new()),
        Some(serde_json::Value::String(text)) => Some(text.clone()),
        Some(serde_json::Value::Number(number)) => Some(number.to_string()),
        Some(_) => None,
    }
}

/// What `--json` prints when the envelope itself cannot be serialized.
///
/// Serializing the envelope can only fail in ways that would leave the caller
/// with no JSON at all, so a literal well-formed envelope is printed instead.
/// The success and the error path share this one constant so their wording
/// cannot drift apart. The wording matches the `cli.client.json_encode_warning`
/// locale string printed alongside it.
const JSON_ENCODE_FALLBACK: &str = r#"{"ok":false,"result":null,"error":{"code":"internal","message":"failed to encode JSON output"},"exit_code":1}"#;

/// Print the one `--json` envelope shape: `{ok, result, error, exit_code}`.
///
/// Success and failure differ only in which of `result` and `error` is filled
/// in, so they share a single builder — the field names, their order, and the
/// null-versus-value choice are a public contract and must not drift apart.
pub(super) fn print_envelope(
    ok: bool,
    result: Option<serde_json::Value>,
    error: Option<(&str, &str)>,
    exit_code: i32,
) {
    let error = match error {
        Some((code, message)) => serde_json::json!({
            "code": code,
            "message": redact_message(message),
        }),
        None => serde_json::Value::Null,
    };
    let envelope = serde_json::json!({
        "ok": ok,
        "result": result.unwrap_or(serde_json::Value::Null),
        "error": error,
        "exit_code": exit_code,
    });

    match serde_json::to_string(&envelope) {
        Ok(value) => println!("{value}"),
        Err(error) => {
            eprintln!(
                "{}",
                t!(
                    "common.warning",
                    message = t!("cli.client.json_encode_warning", error = error)
                )
            );
            println!("{JSON_ENCODE_FALLBACK}");
        }
    }
}

/// Render a structured result as one `key: value` line per field — for
/// commands whose result is a structure rather than a sentence.
pub(crate) fn print_result_fields(v: &serde_json::Value) {
    if let Some(obj) = v.as_object() {
        for (k, val) in obj {
            println!("{}", strip_control_chars(&format!("{k}: {val}")));
        }
    } else {
        println!("{}", strip_control_chars(&v.to_string()));
    }
}
