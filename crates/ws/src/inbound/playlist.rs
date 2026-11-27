use tokio::sync::mpsc;

use super::{SocketState, send_values};
use crate::WsState;
use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_schema::room::rules::gate::{UNAUTHORIZED_CODE, authorize_advance, can_mutate};
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_schema::shared::PlaylistCommand;
use bakawatch_schema::ws::ClientMessage;
use bakawatch_schema::ws::PlaylistPreviewMessage;

impl WsState {
    /// Run a `playlist:*` command: apply the pure op on either backend,
    /// persist, and fan out `room:snapshot`. The gate and rate limits already ran
    /// in [`Router::route`], except `playlist:advance`'s reason check, which runs
    /// here ([`authorize_advance`](bakawatch_schema::room::rules::gate::authorize_advance))
    /// because the router cannot see the payload. `room:error` answers the
    /// sender only; snapshots fan out to the room. On the Fake backend the resolver never runs, so add/retry
    /// leave the item `resolving` (op-level tests cover the resolver run).
    #[allow(
        clippy::too_many_lines,
        reason = "command dispatch shares socket/outcome plumbing; splitting scatters the op table."
    )]
    pub(crate) async fn handle_playlist(
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        msg: &ClientMessage,
    ) -> bool {
        let room = msg
            .room_slug()
            .or_else(|| sock.rooms.iter().next().cloned());
        let Some(room) = room else {
            return send_values(out_tx, vec![error_event("invalid_payload", None)]).await;
        };
        let actor = sock.user_id.clone().unwrap_or_default();
        let actor_opt = (!actor.is_empty()).then_some(actor.as_str());
        let now = now_ms();
        let serve = self.serve_config();
        // The message already parsed once at the transport; building the
        // command from the typed variant keeps the `invalid_payload` nack for
        // malformed reads.
        let Ok(cmd) = PlaylistCommand::try_from(msg) else {
            return send_values(
                out_tx,
                vec![bakawatch_realtime::playlist::cmd::PlaylistCmdError::BadPayload.event()],
            )
            .await;
        };
        // `playlist:advance` is reason-gated, not role-gated:
        // `skip` needs the mutation permission, `ended` passes this coarse gate
        // for every role so each viewer's player can report end-of-media — the
        // op itself then enforces the projection rule (projection at the known
        // duration, or the mutation permission when the duration is unknown)
        // and nacks with the same `unauthorized` code. Unknown reasons never
        // reach the gate: the struct decode above already rejected them with
        // `invalid_payload`, like the earlier op check did. This check sits before
        // both backends: the single choke point.
        if let PlaylistCommand::Advance(msg) = &cmd
            && !authorize_advance(sock.role, msg.reason.as_str())
        {
            return send_values(out_tx, vec![error_event(UNAUTHORIZED_CODE, None)]).await;
        }
        // The sender's mutation permission, enforced by the advance op for
        // `skip` and for uncorroborated `ended` reports. Threaded
        // into both backends so Fake and Live reject identically.
        let can_mutate = can_mutate(sock.session_kind, sock.role);
        let direct = self
            .run_playlist_command(serve, &cmd, &room, actor_opt, now, can_mutate)
            .await;
        if direct.is_empty() {
            true
        } else {
            send_values(out_tx, direct).await
        }
    }
    // Run a `playlist:preview`: SSRF-gated flat enumeration, capped at
    // `PLAYLIST_IMPORT_MAX_ITEMS`, stored under `playlist:preview:{previewId}`
    // (TTL 900 s, bound to the room and the caller), answered with
    // `playlist:preview:result` on the sender's socket. The gate and the
    // 30/min bucket already ran in [`Router::route`].
    //
    /// @channel /api/ws
    /// Preview a URL without queueing it.
    /// Runs an SSRF-gated flat enumeration (`--flat-playlist`, or the Jellyfin
    /// API), stores a preview record bound to the room and caller, and answers
    /// with `playlist:preview:result`; the media resolver is not run.
    /// @tag playlist
    /// @send PlaylistPreview: $PlaylistPreviewMessage
    /// @openapi message PlaylistPreview
    /// name: playlist:preview
    #[allow(
        clippy::too_many_lines,
        reason = "preview dispatch is one sequential match over the message variants"
    )]
    pub(crate) async fn handle_playlist_preview(
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        msg: &PlaylistPreviewMessage,
    ) -> bool {
        let room = msg
            .envelope
            .room_slug()
            .or_else(|| sock.rooms.iter().next().cloned());
        let Some(room) = room else {
            return send_values(out_tx, vec![error_event("invalid_payload", None)]).await;
        };
        // The message already parsed once at the transport; a shape violation
        // nacks `invalid_payload` there, like the earlier `url` read did
        // (missing or non-string urls fell through to the same code).
        let url = msg.url.clone();
        let caller_id = sock.user_id.clone().unwrap_or_default();
        let events = self
            .run_preview(self.serve_config(), &room, &caller_id, &url)
            .await;
        send_values(out_tx, events).await
    }
}
