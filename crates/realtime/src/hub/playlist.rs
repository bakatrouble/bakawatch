//! Playlist commands on the hub: the sync op under the room CAS, then, on
//! the live store only, the resolve and its background probes.

use serde_json::Value;

use bakasync_schema::shared::fanout::FanoutEvent;

use super::RoomHub;
use crate::config::WsConfig;
use crate::dispatch::build_snapshot_value;
use crate::playlist_duration::{self, DurationJob};
use crate::playlist_live::{self, SyncOutcome};
use crate::playlist_thumbnail::{self, ThumbnailJob};
use bakasync_schema::shared::notices::RoomErrorMessage;
use bakasync_schema::shared::playlist_msg::PlaylistCommand;

/// Run one playlist command for `room` and publish what it changes.
///
/// Returns the events the sender must receive directly (the errors); every
/// other event fans out through the hub. Fake rooms have no store, so they
/// skip the resolve and the probes, as they always have.
pub async fn run_playlist_command(
    hub: &RoomHub,
    serve: &WsConfig,
    cmd: &PlaylistCommand,
    room: &str,
    actor: Option<&str>,
    now: i64,
    can_mutate: bool,
) -> Vec<Value> {
    let (room_state, outcome) = match playlist_live::begin_playlist_live(
        hub.backend(),
        serve,
        cmd,
        room,
        actor,
        now,
        can_mutate,
    )
    .await
    {
        Ok(ok) => ok,
        Err(event) => return vec![event],
    };
    hub.fanout().publish(FanoutEvent::room(
        room,
        build_snapshot_value(&room_state, serve.youtube_iframe_default),
    ));
    let (final_events, duration_job, thumbnail_job) = match outcome {
        SyncOutcome::Resolve { item_id, .. } => {
            Box::pin(playlist_live::finish_playlist_resolve(
                hub.store(),
                serve,
                room,
                actor,
                &item_id,
            ))
            .await
        }
        SyncOutcome::Done => (vec![], None, None),
    };
    if duration_job.is_some() || thumbnail_job.is_some() {
        spawn_background_jobs(hub, serve, room, duration_job, thumbnail_job);
    }
    let mut direct = Vec::new();
    for event in final_events {
        let is_error = serde_json::from_value::<RoomErrorMessage>(event.clone())
            .is_ok_and(|msg| msg.msg_type == "room:error");
        if is_error {
            direct.push(event);
        } else {
            hub.fanout().publish(FanoutEvent::room(room, event));
        }
    }
    direct
}

/// Probe the duration and render the thumbnail in the background, fanning
/// out each stamped snapshot when it lands. The probe runs first so the
/// thumbnail's frame offset can use the probed duration; a failed probe
/// falls back to the thumbnail job derived at resolve time.
fn spawn_background_jobs(
    hub: &RoomHub,
    serve: &WsConfig,
    room: &str,
    duration_job: Option<DurationJob>,
    thumbnail_job: Option<ThumbnailJob>,
) {
    let store = hub.store().clone();
    let fanout = hub.fanout().clone();
    let serve = serve.clone();
    let room = room.to_owned();
    tokio::spawn(async move {
        let mut thumbnail_job = thumbnail_job;
        if let Some(duration_job) = duration_job {
            let item_id = duration_job.item_id.clone();
            let room_id = duration_job.room_id.clone();
            if let Some(saved) =
                playlist_duration::run_duration_job(&store, &serve, &duration_job).await
            {
                fanout.publish(FanoutEvent::room(
                    &room,
                    build_snapshot_value(&saved, serve.youtube_iframe_default),
                ));
                thumbnail_job = playlist_thumbnail::thumbnail_job_for(&saved, &room_id, &item_id);
            }
        }
        if let Some(job) = thumbnail_job
            && let Some(saved) = playlist_thumbnail::run_thumbnail_job(&store, &serve, &job).await
        {
            fanout.publish(FanoutEvent::room(
                &room,
                build_snapshot_value(&saved, serve.youtube_iframe_default),
            ));
        }
    });
}
