//! Telemetry redaction on the per-span hot path. Pure string work.
//! Run with `cargo bench -p bakawatch-telemetry --bench redact`.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};

use bakawatch_telemetry::redact::redact;

fn bench_redact(c: &mut Criterion) {
    let cases: [(&str, &str); 5] = [
        ("roomId", "literally-unwatchable"),
        ("userId", "00000000-0000-4000-8000-000000000001"),
        ("joinPassword", "hunter2"),
        (
            "mediaUrl",
            "https://cdn.example.com/path/to/v.mp4?sig=abc123",
        ),
        ("message", "plain text with no sensitive shape at all"),
    ];
    c.bench_function("redact/mixed_keys", |b| {
        b.iter(|| {
            for (key, value) in cases {
                black_box(redact(black_box(key), black_box(value)));
            }
        });
    });
}

criterion_group!(benches, bench_redact);
criterion_main!(benches);
