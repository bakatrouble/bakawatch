//! Playlist commands on the hub: the sync op under the room CAS, then, on
//! the live store only, a queued resolve and its background probes.

use bakawatch_schema::shared::FanoutEvent;
use bakawatch_schema::ws::ServerMessage;
use bakawatch_store::Store;

use super::RoomHub;
use crate::config::WsConfig;
use crate::dispatch::build_snapshot_message;
use crate::hub::fanout::Fanout;
use crate::resolve::duration::{self, DurationJob};
use crate::resolve::live::{self, SyncOutcome};
use crate::resolve::thumbnail::{self, ThumbnailJob};
use bakawatch_schema::shared::PlaylistCommand;

/// One lazy item waiting for its resolve in the process-wide queue. It
/// carries the store, fan-out and config it needs, so the worker holds no
/// hub state that a builder could replace after the worker started.
#[derive(Clone, Debug)]
pub struct ResolveJob {
    pub store: Store,
    pub fanout: Fanout,
    pub serve: WsConfig,
    pub room: String,
    pub actor: Option<String>,
    pub item_id: String,
}

/// Route one resolve outcome: `room:error` to the actor when there is one,
/// every other event to the room.
fn room_event(room: &str, actor: Option<&str>, event: ServerMessage) -> FanoutEvent {
    let is_error = matches!(event, ServerMessage::RoomError(_));
    match (is_error, actor) {
        (true, Some(actor)) => FanoutEvent::room_target(room, actor, event),
        _ => FanoutEvent::room(room, event),
    }
}

/// Probe the duration and render the thumbnail in the background, fanning
/// out each stamped snapshot when it lands. The probe runs first so the
/// thumbnail's frame offset can use the probed duration; a failed probe
/// falls back to the thumbnail job derived at resolve time.
fn spawn_background_jobs(
    store: &Store,
    fanout: &Fanout,
    serve: &WsConfig,
    room: &str,
    duration_job: Option<DurationJob>,
    thumbnail_job: Option<ThumbnailJob>,
) {
    let store = store.clone();
    let fanout = fanout.clone();
    let serve = serve.clone();
    let room = room.to_owned();
    tokio::spawn(async move {
        let mut thumbnail_job = thumbnail_job;
        if let Some(duration_job) = duration_job {
            let item_id = duration_job.item_id.clone();
            let room_id = duration_job.room_id.clone();
            if let Some(saved) = duration::run_duration_job(&store, &serve, &duration_job).await {
                fanout.publish(FanoutEvent::room(
                    &room,
                    build_snapshot_message(&saved, serve.youtube_iframe_default),
                ));
                thumbnail_job = thumbnail::thumbnail_job_for(&saved, &room_id, &item_id);
            }
        }
        if let Some(job) = thumbnail_job
            && let Some(saved) = thumbnail::run_thumbnail_job(&store, &serve, &job).await
        {
            fanout.publish(FanoutEvent::room(
                &room,
                build_snapshot_message(&saved, serve.youtube_iframe_default),
            ));
        }
    });
}

impl RoomHub {
    /// Run one playlist command for `room` and publish what it changes.
    ///
    /// Returns the events the sender must receive directly (the errors); every
    /// other event fans out through the hub. A resolve is queued, not run here:
    /// its snapshot and any `room:error` fan out later, from [`run_resolve_job`].
    /// Fake rooms have no store, so they skip the resolve and the probes, as they
    /// always have.
    pub async fn run_playlist_command(
        &self,
        serve: &WsConfig,
        cmd: &PlaylistCommand,
        room: &str,
        actor: Option<&str>,
        now: i64,
        can_mutate: bool,
    ) -> Vec<ServerMessage> {
        let (room_state, outcome) = match (self.backend())
            .begin_playlist_live(serve, cmd, room, actor, now, can_mutate)
            .await
        {
            Ok(ok) => ok,
            Err(event) => return vec![*event],
        };
        self.fanout().publish(FanoutEvent::room(
            room,
            build_snapshot_message(&room_state, serve.youtube_iframe_default),
        ));
        if let SyncOutcome::Resolve { item_id, .. } = outcome {
            self.resolve_queue().enqueue(ResolveJob {
                store: self.store().clone(),
                fanout: self.fanout().clone(),
                serve: serve.clone(),
                room: room.to_owned(),
                actor: actor.map(str::to_owned),
                item_id,
            });
        }
        Vec::new()
    }
}

impl ResolveJob {
    /// Worker side of a queued resolve: run it, then fan out what it produced.
    /// The saved snapshot goes to the room, a `room:error` goes to the actor
    /// alone, and the duration and thumbnail probes run in the background.
    pub async fn run_resolve_job(self) {
        let ResolveJob {
            store,
            fanout,
            serve,
            room,
            actor,
            item_id,
        } = self;
        let (final_events, duration_job, thumbnail_job) = Box::pin(live::finish_playlist_resolve(
            &store,
            &serve,
            &room,
            actor.as_deref(),
            &item_id,
        ))
        .await;
        if duration_job.is_some() || thumbnail_job.is_some() {
            spawn_background_jobs(&store, &fanout, &serve, &room, duration_job, thumbnail_job);
        }
        for event in final_events {
            fanout.publish(room_event(&room, actor.as_deref(), event));
        }
    }
}
