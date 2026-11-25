//! The pipeline branch: a pasted download link resolves as a relay plan.

use super::*;

use std::net::IpAddr;

use bakawatch_egress::guard::{AllowList, DnsLookup, DnsLookupError};
use bakawatch_media::resolve::cors_probe::{CorsProbe, ProbeMethod, ProbeResponse, ProbeTransport};
use bakawatch_media::resolve::{ExtractFailure, Extractor, ResolveInput, resolve_media_source};
use bakawatch_media::ytdlp::VideoInfo;
use bakawatch_schema::shared::PlaybackMode;

struct NoDns;

impl DnsLookup for NoDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        Err(DnsLookupError::Failed(hostname.to_owned()))
    }
}

/// Fails the test if the yt-dlp branch runs for a Jellyfin link.
struct NeverExtractor;

impl Extractor for NeverExtractor {
    fn extract(
        &self,
        _url: &str,
        _args: &[String],
    ) -> impl std::future::Future<Output = Result<VideoInfo, ExtractFailure>> + Send {
        std::future::ready(Err(ExtractFailure(
            "yt-dlp must not run for a configured Jellyfin link".to_owned(),
        )))
    }
}

struct NoProbe;

impl ProbeTransport for NoProbe {
    fn fetch(
        &self,
        _method: ProbeMethod,
        _url: &str,
    ) -> impl std::future::Future<Output = Option<ProbeResponse>> + Send {
        std::future::ready(None)
    }
}

#[tokio::test]
async fn pasted_download_link_resolves_through_the_pipeline() {
    let base = serve().await;
    let servers = [jf(&base, KEY)];
    let allow = AllowList::from_entries(&["127.0.0.1".to_owned()]).expect("allow");
    let cors = CorsProbe::new(NoProbe);
    let pasted = format!("{base}/Items/{EP}/Download?ApiKey={KEY}");
    let media = resolve_media_source(ResolveInput {
        url: &pasted,
        name: None,
        allow: &allow,
        dns: &NoDns,
        extractor: &NeverExtractor,
        cors: &cors,
        jellyfin: &servers,
    })
    .await
    .expect("resolves");
    assert_eq!(media.playback_mode, PlaybackMode::Relay);
    assert_eq!(media.source_url, format!("{base}/web/#/details?id={EP}"));
    assert!(!media.source_url.contains(KEY));
    assert!(media.playable_url.contains("/Videos/"));
}
