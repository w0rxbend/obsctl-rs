//! Fan-out cost of one state publish: subscribers times snapshot size.
//!
//! `cargo bench --bench broadcast_fanout`

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use obsctl_rs::ipc::broadcast::BroadcastHub;
use obsctl_rs::ipc::protocol::Topic;
use obsctl_rs::snapshot::{ObsSnapshot, SceneState};

const SUBSCRIBERS: [usize; 3] = [1, 10, 50];
const SCENE_COUNTS: [usize; 3] = [10, 100, 300];
const NAME_CHARS: usize = 40;

fn snapshot_value(scene_count: usize) -> serde_json::Value {
    let scenes: Vec<SceneState> = (0..scene_count)
        .map(|index| SceneState {
            name: padded_name(index),
            active: index == 0,
            ..SceneState::default()
        })
        .collect();
    let current_scene = scenes.first().map(|scene| scene.name.clone());
    let snapshot = ObsSnapshot {
        connected: true,
        current_scene,
        scenes,
        ..ObsSnapshot::default()
    };
    serde_json::to_value(snapshot).expect("snapshot serializes")
}

fn padded_name(index: usize) -> String {
    let mut name = format!("Scene{index:02}");
    if name.len() < NAME_CHARS {
        name.push_str(&"x".repeat(NAME_CHARS - name.len()));
    }
    name.truncate(NAME_CHARS);
    name
}

fn fan_out(c: &mut Criterion) {
    let mut group = c.benchmark_group("broadcast_fanout");
    for subscribers in SUBSCRIBERS {
        for scenes in SCENE_COUNTS {
            let payload = snapshot_value(scenes);
            group.bench_with_input(
                BenchmarkId::new(format!("subscribers-{subscribers}"), scenes),
                &subscribers,
                |b, &subscribers| {
                    let hub = BroadcastHub::new();
                    let mut receivers: Vec<_> = (0..subscribers)
                        .map(|_| hub.subscribe(Topic::State))
                        .collect();
                    b.iter(|| {
                        hub.publish_state(black_box(payload.clone()));
                        for receiver in &mut receivers {
                            let _ = receiver.try_recv();
                        }
                    });
                },
            );
        }
    }
    group.finish();
}

criterion_group!(benches, fan_out);
criterion_main!(benches);
