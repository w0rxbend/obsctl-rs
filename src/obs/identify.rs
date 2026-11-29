//! The obs-websocket identify handshake: read Hello, answer with Identify (and
//! the auth challenge), wait for Identified.

use super::transport::{WsStream, read_ws_message};
use crate::domain::errors::ObsctlError;
use crate::domain::result::Result;
use crate::obs::protocol::{
    HelloData, IdentifyData, OPCODE_HELLO, OPCODE_IDENTIFIED, OPCODE_IDENTIFY, ObsMessage,
};

const ES_GENERAL: u32 = 1;

/// Profile and scene-collection change/list events live under this scope in
/// obs-websocket, not `General` — without it, OBS never sends
/// `CurrentProfileChanged`/`ProfileListChanged`/`CurrentSceneCollectionChanged`/
/// `SceneCollectionListChanged` to this client.
const ES_CONFIG: u32 = 2;

const ES_SCENES: u32 = 4;

const ES_INPUTS: u32 = 8;

const ES_OUTPUTS: u32 = 64;

const ES_INPUT_VOLUME_METERS: u32 = 65536;

pub(super) const EVENT_SUBSCRIPTIONS: u32 =
    ES_GENERAL | ES_CONFIG | ES_SCENES | ES_INPUTS | ES_OUTPUTS | ES_INPUT_VOLUME_METERS;

/// Read the first frame of the handshake, which obs-websocket guarantees is a
/// `Hello` describing the server and, when a password is set, the auth challenge.
pub(super) async fn read_hello(stream: &mut WsStream) -> Result<HelloData> {
    let hello_raw = read_ws_message(stream).await?;
    if hello_raw.op != OPCODE_HELLO {
        return Err(ObsctlError::ConnectionFailed(format!(
            "expected Hello (opcode {}), got {}",
            OPCODE_HELLO, hello_raw.op
        )));
    }
    serde_json::from_value(hello_raw.d)
        .map_err(|e| ObsctlError::ConnectionFailed(format!("invalid Hello: {e}")))
}

/// Build the `Identify` reply to a `Hello`.
///
/// When the `Hello` carried an `authentication` block, OBS has a password set
/// and we must answer its challenge; failing to have one configured is an
/// authentication failure rather than a connection failure. When it did not,
/// the `authentication` field is sent as null.
pub(super) fn build_identify(hello: &HelloData, password: Option<&str>) -> Result<ObsMessage> {
    let authentication = if let Some(auth_cfg) = &hello.authentication {
        let pw = password.ok_or(ObsctlError::AuthenticationFailed)?;
        Some(crate::obs::auth::compute_authentication(
            pw,
            &auth_cfg.salt,
            &auth_cfg.challenge,
        ))
    } else {
        None
    };

    Ok(ObsMessage {
        op: OPCODE_IDENTIFY,
        d: serde_json::to_value(IdentifyData {
            rpc_version: 1,
            authentication,
            event_subscriptions: Some(EVENT_SUBSCRIPTIONS),
        })
        .map_err(|e| ObsctlError::ConnectionFailed(format!("serialize Identify: {e}")))?,
    })
}

/// Wait for OBS to accept the `Identify`. Anything other than `Identified`
/// means the credentials were not accepted.
pub(super) async fn await_identified(stream: &mut WsStream) -> Result<()> {
    let identified_raw = read_ws_message(stream).await?;
    if identified_raw.op != OPCODE_IDENTIFIED {
        return Err(ObsctlError::AuthenticationFailed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::obs::protocol::HelloAuthentication;

    fn hello(authentication: Option<HelloAuthentication>) -> HelloData {
        HelloData {
            obs_web_socket_version: "5.4.2".to_string(),
            rpc_version: 1,
            authentication,
        }
    }

    #[test]
    fn identify_omits_authentication_when_obs_has_no_password() {
        let identify = build_identify(&hello(None), None).unwrap();
        assert_eq!(identify.op, OPCODE_IDENTIFY);
        assert_eq!(identify.d["authentication"], Value::Null);
        assert_eq!(identify.d["rpcVersion"], 1);
        assert_eq!(identify.d["eventSubscriptions"], EVENT_SUBSCRIPTIONS);
    }

    #[test]
    fn identify_answers_the_challenge_when_obs_has_a_password() {
        let challenge = HelloAuthentication {
            challenge: "challenge".to_string(),
            salt: "salt".to_string(),
        };
        let expected = crate::obs::auth::compute_authentication("hunter2", "salt", "challenge");

        let identify = build_identify(&hello(Some(challenge)), Some("hunter2")).unwrap();
        assert_eq!(identify.d["authentication"], Value::String(expected));
    }

    #[test]
    fn identify_fails_when_obs_wants_a_password_and_none_is_configured() {
        let challenge = HelloAuthentication {
            challenge: "challenge".to_string(),
            salt: "salt".to_string(),
        };
        assert!(matches!(
            build_identify(&hello(Some(challenge)), None),
            Err(ObsctlError::AuthenticationFailed)
        ));
    }
}
