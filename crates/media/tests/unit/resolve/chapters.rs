use bakawatch_media::resolve::chapters::*;

use bakawatch_schema::room::PlaylistChapter;
use yt_dlp::model::chapter::Chapter;

fn chapter(start: f64, end: f64, title: Option<&str>) -> Chapter {
    Chapter {
        start_time: start,
        end_time: end,
        title: title.map(str::to_owned),
    }
}

#[test]
fn sorts_clamps_and_keeps_titles() {
    let raw = [
        chapter(60.0, 120.0, Some(" Second ")),
        chapter(0.0, 60.0, Some("First")),
        chapter(120.0, 400.0, None),
    ];
    let built = build_chapters(&raw, Some(200));
    assert_eq!(
        built,
        vec![
            PlaylistChapter {
                start_ms: 0,
                end_ms: 60_000,
                title: "First".to_owned(),
            },
            PlaylistChapter {
                start_ms: 60_000,
                end_ms: 120_000,
                title: "Second".to_owned(),
            },
            PlaylistChapter {
                start_ms: 120_000,
                end_ms: 200_000,
                title: String::new(),
            },
        ]
    );
}

#[test]
fn drops_malformed_and_out_of_range_spans() {
    let raw = [
        chapter(f64::NAN, 10.0, Some("nan")),
        chapter(-5.0, 10.0, Some("negative")),
        chapter(30.0, 30.0, Some("empty")),
        chapter(40.0, 20.0, Some("reversed")),
        chapter(0.0, 10.0, Some("ok")),
        chapter(10.0, 20.0, Some("later")),
        chapter(500.0, 600.0, Some("after the end")),
    ];
    let titles: Vec<String> = build_chapters(&raw, Some(100))
        .into_iter()
        .map(|c| c.title)
        .collect();
    assert_eq!(titles, vec!["ok".to_owned(), "later".to_owned()]);
}

#[test]
fn fewer_than_two_chapters_yield_none() {
    assert!(build_chapters(&[], Some(100)).is_empty());
    assert!(build_chapters(&[chapter(0.0, 50.0, Some("only"))], Some(100)).is_empty());
}

#[test]
fn overlapping_chapters_end_where_the_next_starts() {
    let raw = [chapter(0.0, 50.0, None), chapter(30.0, 90.0, None)];
    let built = build_chapters(&raw, None);
    assert_eq!(built.len(), 2);
    assert_eq!(built[0].end_ms, 30_000);
    assert_eq!(built[1].end_ms, 90_000);
}

#[test]
fn unknown_duration_keeps_end_times() {
    let raw = [chapter(0.0, 50.0, None), chapter(50.0, 500.0, None)];
    let built = build_chapters(&raw, None);
    assert_eq!(built[1].end_ms, 500_000);
}
