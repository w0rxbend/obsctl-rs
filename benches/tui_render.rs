//! Log-pane render cost against a resource index of size K.
//!
//! Terminal is 160x50. The pane holds 200 entries. K is 20 or 400.
//!
//! `cargo bench --bench tui_render`

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use obsctl_rs::ipc::protocol::LogLevel;
use obsctl_rs::snapshot::{ObsSnapshot, SceneState};
use obsctl_rs::tui::model::{TuiLogEntry, TuiModel};
use obsctl_rs::tui::widgets::logs;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use time::OffsetDateTime;

const ENTRIES: usize = 200;
const WIDTH: u16 = 160;
const HEIGHT: u16 = 50;
const RESOURCE_COUNTS: [usize; 2] = [20, 400];

fn model_with_resources(resources: usize) -> TuiModel {
    let mut model = TuiModel::default();
    let snapshot = ObsSnapshot {
        connected: true,
        scenes: (0..resources)
            .map(|index| SceneState {
                name: format!("res{index:04}"),
                active: index == 0,
                ..SceneState::default()
            })
            .collect(),
        ..ObsSnapshot::default()
    };
    model.set_snapshot(snapshot);

    for index in 0..ENTRIES {
        let name = format!("res{index:04}", index = index % resources);
        model.push_log(TuiLogEntry {
            level: LogLevel::Info,
            message: format!("switched to {name} now"),
            target: None,
            timestamp: OffsetDateTime::UNIX_EPOCH,
        });
    }
    model
}

fn render_log_pane(c: &mut Criterion) {
    let mut group = c.benchmark_group("tui_render");
    for resources in RESOURCE_COUNTS {
        let model = model_with_resources(resources);
        group.bench_with_input(
            BenchmarkId::from_parameter(resources),
            &model,
            |b, model| {
                let backend = TestBackend::new(WIDTH, HEIGHT);
                let mut terminal = Terminal::new(backend).expect("test backend");
                b.iter(|| {
                    terminal
                        .draw(|frame| {
                            logs::render(frame, Rect::new(0, 0, WIDTH, HEIGHT), model);
                        })
                        .expect("draw");
                    black_box(terminal.backend());
                });
            },
        );
    }
    group.finish();
}

criterion_group!(benches, render_log_pane);
criterion_main!(benches);
