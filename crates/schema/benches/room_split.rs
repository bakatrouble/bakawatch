//! Room record split and merge: the durable/resolved/ephemeral projection
//! every write and read goes through. Pure. Run with
//! `cargo bench -p bakawatch-schema --bench room_split`.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};

use bakawatch_schema::room::SplitRoom;
use bakawatch_schema::room::{OwnerKind, PlaylistItem, RoomState, create_room_state};

const QUEUE_LEN: usize = 50;
const NOW_MS: i64 = 1_800_000_000_000;

fn item(id: usize) -> PlaylistItem {
    PlaylistItem {
        id: format!("item-{id}"),
        name: format!("Item {id}"),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/v.mp4".to_owned(),
        playable_url: "https://cdn.example/v.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        duration_seconds: Some(180.0),
        ..PlaylistItem::default()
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
            let split = SplitRoom::from(black_box(&state));
            black_box(RoomState::merge(
                split.durable,
                split.ephemeral,
                &split.resolved,
            ))
        });
    });
}

criterion_group!(benches, bench_split_merge);
criterion_main!(benches);
