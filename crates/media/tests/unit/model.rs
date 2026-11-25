use bakawatch_media::model::*;

#[test]
fn youtube_timedtext_detection() {
    assert!(is_youtube_timedtext_url(
        "https://www.youtube.com/api/timedtext?v=abc&lang=en&fmt=vtt"
    ));
    assert!(is_youtube_timedtext_url(
        "https://youtube.com/api/timedtext?v=abc&lang=en&fmt=vtt"
    ));
    assert!(!is_youtube_timedtext_url(
        "https://www.youtube.com/watch?v=abc"
    ));
    assert!(!is_youtube_timedtext_url("https://cdn.example/en.vtt"));
    assert!(!is_youtube_timedtext_url(
        "https://notyoutube.com/api/timedtext?lang=en"
    ));
    assert!(!is_youtube_timedtext_url(
        "https://youtube.com.evil.example/api/timedtext?lang=en"
    ));
    assert!(!is_youtube_timedtext_url(
        "ftp://www.youtube.com/api/timedtext?lang=en"
    ));
    assert!(!is_youtube_timedtext_url("not a url"));
}
