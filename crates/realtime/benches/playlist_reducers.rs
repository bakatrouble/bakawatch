//! Pure playlist reducers: advance, reorder, remove on a 50-item queue.
//! No store, no network, no runtime. Run with
//! `cargo bench -p bakawatch-realtime --bench playlist_reducers`.

use std::collections::HashMap;
use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use serde_json::json;

use bakawatch_realtime::playlist::advance::advance;
use bakawatch_realtime::playlist::cmd::{PlaylistCtx, remove, reorder};
use bakawatch_schema::room::{OwnerKind, PlaylistItem, RoomState, create_room_state};
use bakawatch_schema::shared::AdvanceReason;

const QUEUE_LEN: usize = 50;
const NOW_MS: i64 = 1_800_000_000_000;

fn ctx() -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: Some("owner-1"),
        now_ms: NOW_MS,
        playlist_limit: 200,
        action_log_limit: 500,
    }
}

fn item(id: usize) -> PlaylistItem {
    let mut extra = HashMap::new();
    extra.insert("durationSeconds".to_owned(), json!(180.0));
    PlaylistItem {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: format!("item-{id}"),
        name: format!("Item {id}"),
        source_kind: "remote_url".to_owned(),
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/v.mp4".to_owned(),
        playable_url: "https://cdn.example/v.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        extra,
    }
}

fn queue() -> RoomState {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW_MS);
    state.playlist = (0..QUEUE_LEN).map(item).collect();
    state
}

fn bench_advance(c: &mut Criterion) {
    let ctx = ctx();
    c.bench_function("playlist/advance_head", |b| {
        b.iter_batched(
            queue,
            |mut state| {
                let head = state.playlist[0].id.clone();
                black_box(advance(&mut state, &head, AdvanceReason::Skip, &ctx, true))
            },
            BatchSize::SmallInput,
        );
    });
}

fn bench_reorder(c: &mut Criterion) {
    let ctx = ctx();
    c.bench_function("playlist/reorder_last_to_front", |b| {
        b.iter_batched(
            queue,
            |mut state| black_box(reorder(&mut state, QUEUE_LEN - 1, 0, &ctx)),
            BatchSize::SmallInput,
        );
    });
}

fn bench_remove(c: &mut Criterion) {
    let ctx = ctx();
    c.bench_function("playlist/remove_middle", |b| {
        b.iter_batched(
            queue,
            |mut state| black_box(remove(&mut state, "item-25", &ctx)),
            BatchSize::SmallInput,
        );
    });
}

criterion_group!(benches, bench_advance, bench_reorder, bench_remove);
criterion_main!(benches);
