//! `local-media:abr:publish` on the hub: validate the renditions, store the
//! ABR record on the parent file, and point the playlist item at the HLS
//! master.

use serde_json::Value;

use crate::room::state::now_ms;
use bakawatch_media::local::hls::{
    AbrPublishFields, abr_ready_event, apply_abr_to_meta, parse_abr_publish,
};
use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::AbrVariant;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_store::media::model::LocalMediaMeta;
use bakawatch_store::media::seams::MediaMetaStore;

use super::RoomHub;
use crate::dispatch::router::error_event;
use crate::dispatch::snapshot::build_snapshot_value;
use crate::room::gate::UNAUTHORIZED_CODE;
use crate::room::store::RoomStateUpdateError;

/// Publish the ABR renditions of `parent_id` for `room`. `owner` must own the
/// parent file (stored meta or the provider table).
#[must_use]
pub async fn publish(
    hub: &RoomHub,
    room: &str,
    owner: &str,
    parent_id: &str,
    duration_sec: f64,
    variants: &[AbrVariant],
) -> Vec<Value> {
    let Ok(publish) = parse_abr_publish(AbrPublishFields {
        parent_local_media_id: parent_id,
        duration_sec,
        variants,
    }) else {
        return vec![error_event("invalid_payload", None)];
    };
    let store = hub.store();
    let stored = {
        match store.media.meta_get(&publish.parent_id).await {
            Ok(meta) => meta,
            Err(_) => return vec![error_event("internal", None)],
        }
    };
    if let Some(meta) = &stored
        && meta.room_id != room
    {
        return vec![error_event("invalid_payload", None)];
    }
    let owns = stored
        .as_ref()
        .is_some_and(|meta| meta.owner_user_id == owner)
        || hub
            .providers()
            .owner_of(room, &publish.parent_id)
            .as_deref()
            == Some(owner);
    if !owns {
        return vec![error_event(UNAUTHORIZED_CODE, None)];
    }
    // The Fake backend has no meta store; the revision bump and snapshot
    // below run on both backends.
    let store = hub.store();
    {
        let mut meta = stored.unwrap_or(LocalMediaMeta {
            id: publish.parent_id.clone(),
            room_id: room.to_owned(),
            owner_user_id: owner.to_owned(),
            name: String::new(),
            size_bytes: None,
            content_type: None,
            ready: true,
            abr: None,
        });
        apply_abr_to_meta(&mut meta, &publish);
        if store.media.meta_put(&meta).await.is_err() {
            return vec![error_event("internal", None)];
        }
    }
    let now = now_ms();
    let youtube_iframe_default = hub.serve_config().youtube_iframe_default;
    let parent_id = publish.parent_id.clone();
    let updated = hub
        .backend()
        .update_room(room, |room_state| {
            room_state.structural_revision = room_state.structural_revision.saturating_add(1);
            room_state.updated_at = now;
            restamp_abr_playable(room_state, &parent_id);
            Ok::<(), std::convert::Infallible>(())
        })
        .await;
    match updated {
        Ok((saved, ())) => {
            hub.fanout().publish(FanoutEvent::room(
                room,
                build_snapshot_value(&saved, youtube_iframe_default),
            ));
            vec![abr_ready_event(room, &publish.parent_id)]
        }
        Err(RoomStateUpdateError::NotFound) => vec![error_event("room_not_found", None)],
        Err(_) => vec![error_event("internal", None)],
    }
}

/// Restamp the parent's playlist item to the HLS master path after an ABR
/// publish: the single-file range path stays for everything else.
fn restamp_abr_playable(state: &mut RoomState, parent_id: &str) {
    let hls = format!("/api/media/local/{parent_id}/hls");
    for item in state
        .playlist
        .iter_mut()
        .filter(|item| item.source_kind == "local_file" && item.local_media_id() == Some(parent_id))
    {
        hls.clone_into(&mut item.playable_url);
    }
}
