//! Room record split and merge: the durable/ephemeral projection every write
//! and read goes through. Pure. Run with
//! `cargo bench -p bakawatch-schema --bench room_split`.

use std::collections::HashMap;
use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use serde_json::json;

use bakawatch_schema::room::split::{merge, split};
use bakawatch_schema::room::{OwnerKind, PlaylistItem, create_room_state};

const QUEUE_LEN: usize = 50;
const NOW_MS: i64 = 1_800_000_000_000;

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

fn room() -> bakawatch_schema::room::RoomState {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW_MS);
    state.playlist = (0..QUEUE_LEN).map(item).collect();
    state
}

fn bench_split_merge(c: &mut Criterion) {
    let state = room();
    c.bench_function("room/split_then_merge_50_items", |b| {
        b.iter(|| {
            let (durable, ephemeral) = split(black_box(&state));
            black_box(merge(durable, ephemeral))
        });
    });
}

criterion_group!(benches, bench_split_merge);
criterion_main!(benches);
