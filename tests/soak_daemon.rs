//! Soak and capacity checks. Every test is `#[ignore]` so `cargo test` stays fast.
//!
//! ```text
//! cargo test --test soak_daemon -- --ignored --test-threads=1 --nocapture
//! ```
//!
//! `--test-threads=1` is required. RSS, idle CPU, alive tasks, and the lagged
//! counter are process-wide, and each `#[tokio::test]` starts its runtime
//! before the body can take the gate.
//!
//! Initial SLOs, taken as the bar for later perf work. Latencies and idle CPU
//! are printed. Counts that do not depend on the clock are asserted.
//!
//! - Event-to-subscriber p95 < 20 ms and p99 < 50 ms at 10 subscribers.
//! - No `broadcast lagged` warning for a subscriber that keeps reading.
//! - No task or RSS growth after connection churn (RSS under 5 MiB).
//! - Daemon idle CPU under 1%.
//! - TUI draws/s during a burst stay at or under `max(1000/refresh_ms, 60)`
//!   (the render bench is the measurement; this file does not draw).
//!
//! Snapshot frame cliff (`MAX_IPC_LINE_BYTES`, 40-character scene names, the
//! fake OBS default inputs): S=100 delivered, S=300 delivered, S=600 dropped.
//! First size with no state frame is 600.
//!
//! One debug-build sample, printed by the tests and not asserted: at 10
//! subscribers p95 was 1.2 ms and p99 was 39 ms, with no lagged warning.
//! Idle CPU over one second was 0. After 10k pings, RSS grew by under 200 KiB
//! and the alive-task count returned to its baseline.

mod support;

use std::collections::HashMap;
use std::fs::File;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use obsctl_rs::ipc::protocol::{ServerMessage, Topic};
use obsctl_rs::ipc::unix_client::IpcClient;
use serde_json::{Value, json};
use tokio::net::UnixStream;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::time::{MissedTickBehavior, timeout};
use tracing::Subscriber;
use tracing::field::{Field, Visit};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;
use tracing_subscriber::prelude::*;

use support::daemon::TestDaemon;
use support::fake_obs_server::{FakeObsAuth, FakeObsHandle, spawn_fake_obs};
use support::fs::private_tempdir;
use support::ipc::{cmd, send_ok};
use support::obs::config_for;

const FLOOD_SECS: u64 = 60;
const SUBSCRIBER_COUNTS: [usize; 3] = [1, 10, 50];
const PING_CHURN: usize = 10_000;
const RECONNECTS: usize = 50;
const SCENE_SIZES: [usize; 3] = [100, 300, 600];
const RSS_BUDGET_BYTES: u64 = 5 * 1024 * 1024;
const CHILD_NOFILE: u64 = 64;
static LAGGED: AtomicUsize = AtomicUsize::new(0);

fn lagged_warnings() -> &'static AtomicUsize {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let subscriber = tracing_subscriber::registry().with(LagWarnings);
        tracing::subscriber::set_global_default(subscriber)
            .expect("the soak binary installs one subscriber");
    });
    &LAGGED
}

struct LagWarnings;

impl<S> Layer<S> for LagWarnings
where
    S: Subscriber,
{
    fn max_level_hint(&self) -> Option<tracing::level_filters::LevelFilter> {
        Some(tracing::level_filters::LevelFilter::WARN)
    }

    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        let mut message = String::new();
        event.record(&mut MessageVisit(&mut message));
        if message.contains("lagged") {
            LAGGED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

struct MessageVisit<'a>(&'a mut String);

impl Visit for MessageVisit<'_> {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.0.push_str(value);
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0.push_str(&format!("{value:?}"));
        }
    }
}

#[derive(Default)]
struct TopicCounts {
    state: usize,
    events: usize,
    logs: usize,
}

struct Stamps {
    volume: Mutex<HashMap<u64, Instant>>,
    meters: Mutex<HashMap<u64, Instant>>,
    volume_sent: AtomicU64,
    meters_sent: AtomicU64,
}

impl Stamps {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            volume: Mutex::new(HashMap::new()),
            meters: Mutex::new(HashMap::new()),
            volume_sent: AtomicU64::new(0),
            meters_sent: AtomicU64::new(0),
        })
    }
}

fn note(map: &Mutex<HashMap<u64, Instant>>, seq: u64) {
    map.lock().expect("stamps").insert(seq, Instant::now());
}

fn latency_us(map: &Mutex<HashMap<u64, Instant>>, seq: u64) -> Option<u128> {
    map.lock()
        .expect("stamps")
        .get(&seq)
        .map(|sent| sent.elapsed().as_micros())
}

/// Meters at 20 Hz and volume changes at 30 Hz for [`FLOOD_SECS`], with N
/// subscribers that keep reading. Frame counts and lagged warnings are the
/// asserted numbers. Percentiles are printed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak: 60s flood at 1, 10 and 50 subscribers"]
async fn fan_out_under_meter_and_volume_flood() {
    let _permit = acquire_soak().await;
    let _ = lagged_warnings();

    for subscribers in SUBSCRIBER_COUNTS {
        run_flood(subscribers).await;
    }
}

async fn acquire_soak() -> OwnedSemaphorePermit {
    static GATE: std::sync::OnceLock<Arc<Semaphore>> = std::sync::OnceLock::new();
    let gate = GATE.get_or_init(|| Arc::new(Semaphore::new(1)));
    gate.clone()
        .acquire_owned()
        .await
        .expect("soak gate stays open")
}

async fn run_flood(subscribers: usize) {
    let fake = spawn_fake_obs(FakeObsAuth::None).await;
    let dir = private_tempdir();
    let daemon = TestDaemon::new(&dir)
        .config(config_for(fake.addr))
        .with_supervisor()
        .start()
        .await;
    daemon.wait_for_obs_connected().await;

    let stamps = Stamps::new();
    let (stop_tx, stop_rx) = watch::channel(false);
    let mut readers = Vec::with_capacity(subscribers);
    for _ in 0..subscribers {
        let mut client = daemon.client().await;
        client
            .subscribe(&[Topic::State, Topic::Events, Topic::Logs])
            .await
            .expect("subscribe");
        let stop = stop_rx.clone();
        let stamps = Arc::clone(&stamps);
        readers.push(tokio::spawn(async move {
            read_subscriber(client, stop, stamps).await
        }));
    }

    let lagged_before = lagged_warnings().load(Ordering::Relaxed);
    emit_for(FLOOD_SECS, &fake, &stamps).await;
    stop_tx.send(true).expect("readers are still watching");

    let mut latencies = Vec::new();
    let mut counts = Vec::new();
    for reader in readers {
        let (topic_counts, samples) = reader.await.expect("reader");
        assert!(
            topic_counts.events > 0,
            "{subscribers} subscribers: events topic stayed empty"
        );
        counts.push(topic_counts);
        latencies.extend(samples);
    }
    let lagged = lagged_warnings().load(Ordering::Relaxed) - lagged_before;
    report_flood(subscribers, &stamps, &counts, lagged, &mut latencies);

    assert_eq!(
        lagged, 0,
        "{subscribers} keeping-up subscribers saw broadcast lag"
    );

    daemon.shutdown.send(true).expect("shutdown");
    fake.shutdown();
}

fn report_flood(
    subscribers: usize,
    stamps: &Stamps,
    counts: &[TopicCounts],
    lagged: usize,
    latencies: &mut [u128],
) {
    let state: usize = counts.iter().map(|c| c.state).sum();
    let events: usize = counts.iter().map(|c| c.events).sum();
    let logs: usize = counts.iter().map(|c| c.logs).sum();
    latencies.sort_unstable();
    println!(
        "flood n={subscribers} sent_volume={} sent_meters={} frames state={state} events={events} logs={logs} lagged={lagged} {}",
        stamps.volume_sent.load(Ordering::Relaxed),
        stamps.meters_sent.load(Ordering::Relaxed),
        percentiles(latencies),
    );
}

fn percentiles(sorted: &[u128]) -> String {
    if sorted.is_empty() {
        return "p50=n/a p95=n/a p99=n/a".to_string();
    }
    let at = |quantile: f64| -> u128 {
        let index = ((sorted.len() - 1) as f64 * quantile).round() as usize;
        sorted[index]
    };
    format!("p50={}us p95={}us p99={}us", at(0.50), at(0.95), at(0.99))
}

async fn emit_for(secs: u64, fake: &FakeObsHandle, stamps: &Stamps) {
    let mut volume = tokio::time::interval(Duration::from_secs(1) / 30);
    let mut meters = tokio::time::interval(Duration::from_millis(50));
    volume.set_missed_tick_behavior(MissedTickBehavior::Skip);
    meters.set_missed_tick_behavior(MissedTickBehavior::Skip);
    volume.tick().await;
    meters.tick().await;
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        if Instant::now() >= end {
            break;
        }
        tokio::select! {
            _ = volume.tick() => emit_volume(fake, stamps),
            _ = meters.tick() => emit_meters(fake, stamps),
        }
    }
}

fn emit_volume(fake: &FakeObsHandle, stamps: &Stamps) {
    let seq = stamps.volume_sent.fetch_add(1, Ordering::Relaxed) + 1;
    note(&stamps.volume, seq);
    fake.emit_event(
        "InputVolumeChanged",
        json!({
            "inputName": "Mic",
            "inputVolumeMul": 0.5,
            "inputVolumeDb": seq as f64,
        }),
    );
}

fn emit_meters(fake: &FakeObsHandle, stamps: &Stamps) {
    let seq = stamps.meters_sent.fetch_add(1, Ordering::Relaxed) + 1;
    note(&stamps.meters, seq);
    fake.emit_event(
        "InputVolumeMeters",
        json!({
            "inputs": [{
                "inputName": "Mic",
                "inputLevelsMul": [[seq as f64]],
            }],
        }),
    );
}

async fn read_subscriber(
    mut client: IpcClient,
    mut stop: watch::Receiver<bool>,
    stamps: Arc<Stamps>,
) -> (TopicCounts, Vec<u128>) {
    let mut counts = TopicCounts::default();
    let mut latencies = Vec::new();
    loop {
        tokio::select! {
            biased;
            changed = stop.changed() => {
                if changed.is_err() || *stop.borrow() {
                    drain_tail(&mut client, &mut counts, &mut latencies, &stamps).await;
                    break;
                }
            }
            message = client.next_event() => {
                match message {
                    Ok(message) => record(&message, &mut counts, &mut latencies, &stamps),
                    Err(_) => break,
                }
            }
        }
    }
    (counts, latencies)
}

async fn drain_tail(
    client: &mut IpcClient,
    counts: &mut TopicCounts,
    latencies: &mut Vec<u128>,
    stamps: &Stamps,
) {
    while let Ok(Ok(message)) = timeout(Duration::from_millis(200), client.next_event()).await {
        record(&message, counts, latencies, stamps);
    }
}

fn record(
    message: &ServerMessage,
    counts: &mut TopicCounts,
    latencies: &mut Vec<u128>,
    stamps: &Stamps,
) {
    let ServerMessage::Event { topic, data } = message else {
        return;
    };
    match topic {
        Topic::State => counts.state += 1,
        Topic::Logs => counts.logs += 1,
        Topic::Events => {
            counts.events += 1;
            if let Some(seq) = integer_field(data, "volume_db")
                && let Some(micros) = latency_us(&stamps.volume, seq)
            {
                latencies.push(micros);
            } else if let Some(seq) = meter_seq(data)
                && let Some(micros) = latency_us(&stamps.meters, seq)
            {
                latencies.push(micros);
            }
        }
    }
}

fn integer_field(data: &Value, key: &str) -> Option<u64> {
    let number = data.get(key)?.as_f64()?;
    (number.is_finite() && number >= 1.0 && number.fract() == 0.0).then_some(number as u64)
}

fn meter_seq(data: &Value) -> Option<u64> {
    if data.get("type")?.as_str()? != "InputVolumeMeters" {
        return None;
    }
    integer_field(data["inputs"].get(0)?, "level")
}

/// 10k sequential `ping` connections. Alive tasks return to the baseline.
/// RSS growth stays under 5 MiB. Idle CPU over one quiet second is printed
/// and must stay under 1% — the second is the sample, not a readiness wait.
#[tokio::test]
#[ignore = "soak: 10k ping connections"]
async fn ping_churn_returns_tasks_and_rss() {
    let _permit = acquire_soak().await;
    let dir = private_tempdir();
    let daemon = TestDaemon::new(&dir).start().await;

    let mut warmup = daemon.client().await;
    send_ok(&mut warmup, "ping", Value::Null).await;
    drop(warmup);

    let cpu_start = process_cpu_seconds();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let cpu_used = process_cpu_seconds() - cpu_start;
    println!("idle cpu seconds in 1s: {cpu_used:.4}");
    assert!(cpu_used < 0.01, "idle cpu {cpu_used:.4}s over 1s");

    let baseline = alive_tasks();
    let rss_before = rss_bytes();
    for _ in 0..PING_CHURN {
        let mut client = daemon.client().await;
        send_ok(&mut client, "ping", Value::Null).await;
    }
    settle_tasks(baseline).await;
    let rss_growth = rss_bytes().saturating_sub(rss_before);
    println!(
        "ping churn: tasks {baseline} -> {} rss_growth={rss_growth}",
        alive_tasks()
    );
    assert!(
        rss_growth < RSS_BUDGET_BYTES,
        "rss grew by {rss_growth} bytes"
    );
    daemon.shutdown.send(true).expect("shutdown");
}

/// Fifty `reconnect_obs` calls leave one OBS connection.
#[tokio::test]
#[ignore = "soak: 50 reconnect_obs"]
async fn repeated_reconnect_keeps_one_obs_connection() {
    let _permit = acquire_soak().await;
    let fake = spawn_fake_obs(FakeObsAuth::None).await;
    let dir = private_tempdir();
    let daemon = TestDaemon::new(&dir)
        .config(config_for(fake.addr))
        .with_supervisor()
        .start()
        .await;
    daemon.wait_for_obs_connected().await;
    let mut client = daemon.client().await;

    for handshakes in 2..=(RECONNECTS + 1) {
        send_ok(&mut client, "reconnect_obs", Value::Null).await;
        fake.wait_for_handshakes(handshakes).await;
        fake.wait_for_active_connections(1).await;
    }
    assert_eq!(fake.active_connections(), 1);

    daemon.shutdown.send(true).expect("shutdown");
    fake.shutdown();
}

/// Whether a subscriber receives a state frame at each scene count.
/// The cliff is recorded in the module docs.
#[tokio::test]
#[ignore = "soak: snapshot frame capacity"]
async fn snapshot_capacity() {
    let _permit = acquire_soak().await;
    let mut delivered = Vec::with_capacity(SCENE_SIZES.len());
    for scenes in SCENE_SIZES {
        delivered.push((scenes, subscriber_got_scenes(scenes).await));
    }
    println!("snapshot capacity delivered: {delivered:?}");
    assert_eq!(delivered, [(100, true), (300, true), (600, false)]);
}

async fn subscriber_got_scenes(scenes: usize) -> bool {
    let fake = spawn_fake_obs(FakeObsAuth::None).await;
    fake.with_scenes(scenes).await;
    let dir = private_tempdir();
    let daemon = TestDaemon::new(&dir)
        .config(config_for(fake.addr))
        .with_supervisor()
        .start()
        .await;
    daemon.wait_for_obs_connected().await;
    let mut client = daemon.client().await;
    client.subscribe(&[Topic::State]).await.expect("subscribe");
    let got = timeout(Duration::from_secs(2), client.next_event()).await;
    let delivered = match got {
        Ok(Ok(ServerMessage::Event { topic, data })) => {
            topic == Topic::State
                && data["scenes"]
                    .as_array()
                    .is_some_and(|scenes_json| scenes_json.len() == scenes)
        }
        _ => false,
    };
    daemon.shutdown.send(true).expect("shutdown");
    fake.shutdown();
    delivered
}

/// A child daemon whose `RLIMIT_NOFILE` is lowered still answers `ping`
/// after enough connections to exhaust that limit.
#[tokio::test]
#[ignore = "soak: child daemon under RLIMIT_NOFILE"]
async fn low_nofile_daemon_survives() {
    let _permit = acquire_soak().await;
    let dir = private_tempdir();
    let runtime = dir.path().join("run");
    std::fs::create_dir_all(&runtime).expect("runtime dir");
    support::fs::private_mode(&runtime);
    let socket = dir.path().join("obsctl.sock");
    let config_path = dir.path().join("config.yml");
    let yaml = format!(
        "version: 1\nconnection:\n  host: 127.0.0.1\n  port: 1\n  password_env: \"\"\nreconnect:\n  enabled: false\nserver:\n  socket_path: \"{}\"\n",
        socket.display()
    );
    std::fs::write(&config_path, yaml).expect("config");
    let stderr_path = dir.path().join("stderr.log");
    let stderr = File::create(&stderr_path).expect("stderr");

    let mut command = Command::new(assert_cmd::cargo::cargo_bin("obsctl"));
    command
        .args([
            "--config",
            config_path.to_str().expect("utf-8 config path"),
            "server",
            "--headless",
        ])
        .env("HOME", dir.path())
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr));
    // SAFETY: runs in the forked child before exec. `setrlimit` only lowers
    // this process's file-descriptor cap and takes no pointer.
    unsafe {
        command.pre_exec(|| {
            let limit = libc::rlimit {
                rlim_cur: CHILD_NOFILE,
                rlim_max: CHILD_NOFILE,
            };
            if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command.spawn().expect("spawn obsctl");
    let mut child = ChildGuard(child);

    ping_until(&socket).await;
    let mut held = Vec::new();
    for _ in 0..80 {
        match timeout(Duration::from_millis(200), UnixStream::connect(&socket)).await {
            Ok(Ok(stream)) => held.push(stream),
            _ => break,
        }
    }
    assert!(
        held.len() > 8,
        "opened {} connections before the limit\n{}",
        held.len(),
        std::fs::read_to_string(&stderr_path).unwrap_or_default()
    );
    if let Some(status) = child.0.try_wait().expect("try_wait") {
        panic!(
            "daemon exited {status} under RLIMIT_NOFILE\n{}",
            std::fs::read_to_string(&stderr_path).unwrap_or_default()
        );
    }
    drop(held);
    ping_until(&socket).await;
    assert!(
        child.0.try_wait().expect("try_wait").is_none(),
        "daemon exited after the file-descriptor pressure\n{}",
        std::fs::read_to_string(&stderr_path).unwrap_or_default()
    );
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn ping_until(socket: &Path) {
    let ready = timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(mut client) = IpcClient::connect(socket).await
                && client.send_command(cmd("ping", Value::Null)).await.is_ok()
            {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    ready.expect("daemon answered ping");
}

fn alive_tasks() -> usize {
    tokio::runtime::Handle::current()
        .metrics()
        .num_alive_tasks()
}

async fn settle_tasks(baseline: usize) {
    let settled = timeout(Duration::from_secs(5), async {
        loop {
            if alive_tasks() <= baseline {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(
        settled.is_ok(),
        "alive tasks {} stayed above {baseline}",
        alive_tasks()
    );
}

fn rss_bytes() -> u64 {
    // SAFETY: `malloc_trim` only returns free glibc arenas to the OS.
    unsafe { libc::malloc_trim(0) };
    let statm = std::fs::read_to_string("/proc/self/statm").expect("statm");
    let resident_pages: u64 = statm
        .split_whitespace()
        .nth(1)
        .expect("resident field")
        .parse()
        .expect("resident pages");
    resident_pages * page_size()
}

fn page_size() -> u64 {
    // SAFETY: `sysconf` with `_SC_PAGESIZE` only reads a system constant.
    let pages = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    assert!(pages > 0, "page size");
    pages as u64
}

fn process_cpu_seconds() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").expect("stat");
    let fields = stat
        .rsplit_once(')')
        .expect("comm")
        .1
        .split_whitespace()
        .collect::<Vec<_>>();
    let utime: f64 = fields[11].parse().expect("utime");
    let stime: f64 = fields[12].parse().expect("stime");
    // SAFETY: `sysconf` with `_SC_CLK_TCK` only reads a system constant.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;
    (utime + stime) / hz
}
