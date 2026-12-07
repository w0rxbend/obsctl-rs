//! `wss://` against a generated local relay. No real OBS, no public network.

mod support;

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use openssl::asn1::Asn1Time;
use openssl::bn::BigNum;
use openssl::hash::MessageDigest;
use openssl::pkey::{PKey, Private};
use openssl::rsa::Rsa;
use openssl::ssl::{SslAcceptor, SslMethod, SslStream, SslVerifyMode};
use openssl::x509::{X509, X509Name};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::mpsc as tokio_mpsc;

use obsctl_rs::config::loader;
use obsctl_rs::config::model::ConnectionConfig;
use obsctl_rs::obs::auth::compute_authentication;
use obsctl_rs::obs::connection::connect;
use obsctl_rs::server::supervisor::connection_params::connection_params;
use support::fake_obs_server::{FakeObsAuth, spawn_fake_obs};
use support::fs::private_tempdir;

const SALT: &str = "PZVbYpvAnZut2SS3k3tnTQ==";
const CHALLENGE: &str = "lfYW3AhFLp2YcILmwSQ9rSFRIiEQgxuEk5hSyQ3XGaQ=";
const OBS_PASSWORD: &str = "obs-fixture-password!";
const P12_PASSWORD: &str = "p12-fixture-password!";
const P12_ENV: &str = "OBSCTL_RS_WSS_P12_PASSWORD";

struct Issued {
    certificate: X509,
    key: PKey<Private>,
}

struct Observed {
    client_der: Option<Vec<u8>>,
    ops: Vec<u64>,
    saw_password: bool,
}

struct Relay {
    addr: SocketAddr,
    observed: mpsc::Receiver<Observed>,
}

#[tokio::test]
async fn tls_with_client_certificate_and_matching_pin_opens_the_websocket() {
    let server = issued("relay-a", 1);
    let client = issued("client-a", 2);
    let archive = pkcs12(&client, P12_PASSWORD);
    let directory = private_tempdir();
    let certificate_path = directory.path().join("client.p12");
    std::fs::write(&certificate_path, &archive).unwrap();

    let relay = spawn_relay(&server, true, Some(OBS_PASSWORD));
    let params = with_p12_password(|| {
        connection_params(&ConnectionConfig {
            host: "127.0.0.1".to_string(),
            port: relay.addr.port(),
            tls: true,
            password: Some(OBS_PASSWORD.to_string()),
            password_env: String::new(),
            client_certificate_file: Some(certificate_path.display().to_string()),
            client_certificate_password_env: P12_ENV.to_string(),
            relay_fingerprints: vec![fingerprint(&server.certificate)],
            ..ConnectionConfig::default()
        })
        .unwrap()
    });
    assert_secrets_stay_out_of_debug(&params);

    let session = connect(&params, tokio_mpsc::channel(4).0)
        .await
        .expect("matching pin opens the websocket");
    assert_eq!(session.obs_websocket_version, "5.0.0");

    let observed = relay.observed.recv_timeout(Duration::from_secs(5)).unwrap();
    let presented = observed
        .client_der
        .expect("the relay did not receive a client certificate");
    assert_eq!(presented, client.certificate.to_der().unwrap());
    assert!(
        observed.ops.contains(&1),
        "the OBS identify handshake did not run"
    );
}

#[tokio::test]
async fn a_different_server_leaf_is_refused_and_the_obs_password_is_not_sent() {
    let pinned = issued("relay-a", 1);
    let other = issued("relay-b", 3);
    let client = issued("client-a", 2);
    let directory = private_tempdir();
    let certificate_path = directory.path().join("client.p12");
    std::fs::write(&certificate_path, pkcs12(&client, P12_PASSWORD)).unwrap();

    let relay = spawn_relay(&other, true, Some(OBS_PASSWORD));
    let params = with_p12_password(|| {
        connection_params(&ConnectionConfig {
            host: "127.0.0.1".to_string(),
            port: relay.addr.port(),
            tls: true,
            password: Some(OBS_PASSWORD.to_string()),
            password_env: String::new(),
            client_certificate_file: Some(certificate_path.display().to_string()),
            client_certificate_password_env: P12_ENV.to_string(),
            relay_fingerprints: vec![fingerprint(&pinned.certificate)],
            ..ConnectionConfig::default()
        })
        .unwrap()
    });

    let error = connect(&params, tokio_mpsc::channel(4).0)
        .await
        .expect_err("a different leaf must be refused");
    assert!(
        error.to_string().contains("not pinned"),
        "expected a pin refusal, got {error}"
    );

    let observed = relay.observed.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!observed.saw_password, "OBS password was sent");
    assert!(!observed.ops.contains(&1), "Identify was sent");
}

#[tokio::test]
async fn tls_false_still_opens_ws() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let params = connection_params(&ConnectionConfig {
        host: "127.0.0.1".to_string(),
        port: server.addr.port(),
        tls: false,
        password_env: String::new(),
        client_certificate_file: Some("/no/such/client.p12".to_string()),
        client_certificate_password_env: "1BAD".to_string(),
        relay_fingerprints: vec!["not-a-fingerprint".to_string()],
        ..ConnectionConfig::default()
    })
    .unwrap();
    assert!(params.url.starts_with("ws://"));
    assert!(params.client_certificate.is_none());
    assert!(params.relay_fingerprints.is_empty());

    let session = connect(&params, tokio_mpsc::channel(4).0)
        .await
        .expect("tls false opens ws://");
    assert_eq!(session.obs_websocket_version, "5.0.0");
    server.shutdown();
}

#[tokio::test]
async fn a_config_that_omits_the_tls_keys_keeps_the_old_behavior() {
    let plain = spawn_fake_obs(FakeObsAuth::None).await;
    let loaded = load_without_tls_keys(plain.addr.port(), false);
    assert!(loaded.connection.client_certificate_file.is_none());
    assert!(loaded.connection.client_certificate_password_env.is_empty());
    assert!(loaded.connection.relay_fingerprints.is_empty());
    assert!(!loaded.connection.tls);

    let params = connection_params(&loaded.connection).unwrap();
    assert!(params.url.starts_with("ws://"));
    assert!(params.client_certificate.is_none());
    assert!(params.relay_fingerprints.is_empty());
    connect(&params, tokio_mpsc::channel(4).0)
        .await
        .expect("an old config still opens ws://");
    plain.shutdown();

    let self_signed = issued("unpinned", 4);
    let relay = spawn_relay(&self_signed, false, Some(OBS_PASSWORD));
    let mut secured = load_without_tls_keys(relay.addr.port(), true);
    secured.connection.password = Some(OBS_PASSWORD.to_string());
    secured.connection.password_env.clear();
    assert!(secured.connection.client_certificate_file.is_none());
    assert!(secured.connection.relay_fingerprints.is_empty());
    let params = connection_params(&secured.connection).unwrap();
    assert!(params.url.starts_with("wss://"));
    assert!(params.relay_fingerprints.is_empty());
    assert!(params.client_certificate.is_none());

    connect(&params, tokio_mpsc::channel(4).0)
        .await
        .expect_err("no pins keeps the system trust store, which rejects this leaf");
    let observed = relay.observed.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!observed.saw_password, "OBS password was sent");
    assert!(!observed.ops.contains(&1), "Identify was sent");
}

#[test]
fn an_empty_pkcs12_password_env_loads_an_archive_with_no_password() {
    let client = issued("client-empty", 5);
    let directory = private_tempdir();
    let certificate_path = directory.path().join("client.p12");
    std::fs::write(&certificate_path, pkcs12(&client, "")).unwrap();
    let params = connection_params(&ConnectionConfig {
        tls: true,
        password_env: String::new(),
        client_certificate_file: Some(certificate_path.display().to_string()),
        client_certificate_password_env: String::new(),
        ..ConnectionConfig::default()
    })
    .expect("an empty password env means the PKCS#12 has no password");
    assert!(params.client_certificate.is_some());
    let debug = format!("{params:?}");
    assert!(!debug.contains("BEGIN"), "debug printed key material");
}

fn load_without_tls_keys(port: u16, tls: bool) -> obsctl_rs::config::model::Config {
    let directory = private_tempdir();
    let path = directory.path().join("config.yml");
    std::fs::write(
        &path,
        format!(
            "version: 1\nconnection:\n  host: 127.0.0.1\n  port: {port}\n  tls: {tls}\n  password_env: \"\"\n"
        ),
    )
    .unwrap();
    loader::load(&path).unwrap()
}

fn assert_secrets_stay_out_of_debug(params: &obsctl_rs::obs::connection::ObsConnectionParams) {
    let debug = format!("{params:?}");
    assert!(
        !debug.contains(P12_PASSWORD),
        "debug printed the PKCS#12 password"
    );
    assert!(
        !debug.contains(OBS_PASSWORD),
        "debug printed the OBS password"
    );
}

fn with_p12_password<R>(body: impl FnOnce() -> R) -> R {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let previous = std::env::var_os(P12_ENV);
    // SAFETY: this test binary is the only process here, and `LOCK` is held.
    unsafe { std::env::set_var(P12_ENV, P12_PASSWORD) };
    let result = body();
    match previous {
        Some(value) => unsafe { std::env::set_var(P12_ENV, value) },
        None => unsafe { std::env::remove_var(P12_ENV) },
    }
    result
}

fn spawn_relay(identity: &Issued, require_client: bool, obs_password: Option<&str>) -> Relay {
    let acceptor = acceptor(identity, require_client);
    let password = obs_password.map(str::to_string);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (sender, observed) = mpsc::channel();
    std::thread::spawn(move || {
        let mut report = Observed {
            client_der: None,
            ops: Vec::new(),
            saw_password: false,
        };
        if let Ok((tcp, _)) = listener.accept() {
            tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            tcp.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
            if let Ok(tls) = acceptor.accept(tcp) {
                report.client_der = tls
                    .ssl()
                    .peer_certificate()
                    .and_then(|cert| cert.to_der().ok());
                if let Ok(socket) = tokio_tungstenite::tungstenite::accept(tls) {
                    serve_obs(socket, password.as_deref(), &mut report);
                }
            }
        }
        let _ = sender.send(report);
    });
    Relay { addr, observed }
}

fn serve_obs(
    mut socket: tokio_tungstenite::tungstenite::WebSocket<SslStream<TcpStream>>,
    password: Option<&str>,
    observed: &mut Observed,
) {
    let hello = hello_frame(password.is_some());
    if socket.send(text(&hello)).is_err() {
        return;
    }
    let _ = socket.flush();
    for _ in 0..4 {
        let message = match socket.read() {
            Ok(message) => message,
            Err(_) => return,
        };
        let payload = match message {
            tokio_tungstenite::tungstenite::Message::Text(text) => text.into_bytes(),
            tokio_tungstenite::tungstenite::Message::Binary(bytes) => bytes,
            tokio_tungstenite::tungstenite::Message::Ping(payload) => {
                let _ = socket.send(tokio_tungstenite::tungstenite::Message::Pong(payload));
                continue;
            }
            tokio_tungstenite::tungstenite::Message::Close(_) => return,
            _ => continue,
        };
        if password.is_some_and(|password| {
            payload
                .windows(password.len())
                .any(|window| window == password.as_bytes())
        }) {
            observed.saw_password = true;
        }
        let frame: Value = serde_json::from_slice(&payload).unwrap_or(Value::Null);
        let Some(op) = frame.get("op").and_then(Value::as_u64) else {
            continue;
        };
        observed.ops.push(op);
        match op {
            1 if identify_accepted(&frame, password) => {
                let _ = socket.send(text(
                    &serde_json::json!({"op": 2, "d": {"negotiatedRpcVersion": 1}}),
                ));
                let _ = socket.flush();
            }
            6 => {
                let request_id = frame
                    .pointer("/d/requestId")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let _ = socket.send(text(&serde_json::json!({
                    "op": 7,
                    "d": {
                        "requestType": "GetVersion",
                        "requestId": request_id,
                        "requestStatus": {"result": true, "code": 100},
                        "responseData": {"obsVersion": "30.0.0"}
                    }
                })));
                let _ = socket.flush();
                return;
            }
            _ => {}
        }
    }
}

fn identify_accepted(frame: &Value, password: Option<&str>) -> bool {
    let provided = frame.pointer("/d/authentication").and_then(Value::as_str);
    match password {
        None => provided.is_none(),
        Some(password) => {
            let expected = compute_authentication(password, SALT, CHALLENGE);
            provided == Some(expected.as_str())
        }
    }
}

fn hello_frame(with_auth: bool) -> Value {
    let mut hello = serde_json::json!({
        "op": 0,
        "d": {"obsWebSocketVersion": "5.0.0", "rpcVersion": 1}
    });
    if with_auth {
        hello["d"]["authentication"] = serde_json::json!({"challenge": CHALLENGE, "salt": SALT});
    }
    hello
}

fn text(frame: &Value) -> tokio_tungstenite::tungstenite::Message {
    tokio_tungstenite::tungstenite::Message::Text(frame.to_string())
}

fn issued(common_name: &str, serial: u32) -> Issued {
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509Name::builder().unwrap();
    name.append_entry_by_text("CN", common_name).unwrap();
    let name = name.build();
    let mut builder = X509::builder().unwrap();
    builder.set_version(2).unwrap();
    let serial = BigNum::from_u32(serial).unwrap().to_asn1_integer().unwrap();
    builder.set_serial_number(&serial).unwrap();
    builder.set_subject_name(&name).unwrap();
    builder.set_issuer_name(&name).unwrap();
    builder.set_pubkey(&key).unwrap();
    builder
        .set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    builder
        .set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    builder.sign(&key, MessageDigest::sha256()).unwrap();
    Issued {
        certificate: builder.build(),
        key,
    }
}

fn pkcs12(identity: &Issued, password: &str) -> Vec<u8> {
    openssl::pkcs12::Pkcs12::builder()
        .name("obsctl-fixture")
        .pkey(&identity.key)
        .cert(&identity.certificate)
        .build2(password)
        .unwrap()
        .to_der()
        .unwrap()
}

fn fingerprint(certificate: &X509) -> String {
    let digest = Sha256::digest(certificate.to_der().unwrap());
    let mut text = String::from("sha256:");
    for byte in digest {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

fn acceptor(identity: &Issued, require_client: bool) -> SslAcceptor {
    let mut builder = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls()).unwrap();
    builder.set_private_key(&identity.key).unwrap();
    builder.set_certificate(&identity.certificate).unwrap();
    builder.check_private_key().unwrap();
    if require_client {
        builder.set_verify_callback(
            SslVerifyMode::PEER | SslVerifyMode::FAIL_IF_NO_PEER_CERT,
            |_, _| true,
        );
    }
    builder.build()
}
