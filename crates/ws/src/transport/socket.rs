//! Socket lifecycle: the writer task and the forwarder loop.

use axum::extract::ws::{CloseFrame, Message, WebSocket};
use futures_util::stream::SplitSink;
use futures_util::{SinkExt as _, StreamExt as _};
use tokio::sync::{mpsc, oneshot};
use tower_sessions::Session;

use crate::WsState;
use crate::inbound::SocketState;

use super::CLOSE_DRAINING;
use super::close::{SocketExit, close_frame};
use super::frame::{FrameContext, Heartbeat, next_event};
use super::queue::RequestIdDedupe;

/// Writer task: drains the queue into the sink, then emits exactly one close
/// frame from the forwarder's oneshot.
fn spawn_writer(
    mut sink: SplitSink<WebSocket, Message>,
    mut out_rx: mpsc::Receiver<Message>,
    close_rx: oneshot::Receiver<CloseFrame>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            if sink.send(msg).await.is_err() {
                return;
            }
        }
        let frame = close_rx.await.unwrap_or_else(|_| close_frame(1000, "bye"));
        // Exactly one close frame. A second `sink.close()` raced with the
        // peer's close reply and produced TCP RSTs that discarded this frame.
        // The sink is dropped here; the forwarder completes the closing
        // handshake before dropping the stream.
        let _ = sink.send(Message::Close(Some(frame))).await;
    })
}

/// Run one socket until it closes, times out, overflows, drains, or its
/// room is deleted.
///
/// The writer task owns the sink; this task ends by sending the final close
/// reason through a oneshot and dropping the queue sender, after which the
/// writer emits the close frame and closes the socket.
pub async fn handle_socket(socket: WebSocket, state: WsState, session: Option<Session>) {
    let config = state.socket_config().clone();
    let (sink, mut stream) = socket.split();
    let (out_tx, out_rx) = mpsc::channel::<Message>(config.outbound_cap.max(1));
    let mut fanout_rx = state.subscribe();
    let mut shutdown_rx = state.shutdown_watcher();
    let mut dedupe = RequestIdDedupe::new(config.dedupe_cap);
    let (close_tx, close_rx) = oneshot::channel::<CloseFrame>();
    let mut sock = SocketState::new(state.registry().alloc_socket());
    tracing::info!(
        socket_id = sock.id,
        has_session = session.is_some(),
        "ws connected"
    );

    let writer = spawn_writer(sink, out_rx, close_rx);

    let mut ticker = tokio::time::interval(config.heartbeat.ping_interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut heartbeat = Heartbeat::new();

    let exit = loop {
        let mut ctx = FrameContext {
            state: &state,
            out_tx: &out_tx,
            session: &session,
            dedupe: &mut dedupe,
            heartbeat: &mut heartbeat,
        };
        let event = next_event(&mut stream, &mut ticker, &mut fanout_rx, &mut shutdown_rx).await;
        let next = event
            .run(&mut ctx, &mut sock, config.heartbeat.pong_timeout)
            .await;
        if let Some(exit) = next {
            break exit;
        }
        if state.is_draining() {
            break SocketExit::new(CLOSE_DRAINING, "server draining", true);
        }
    };

    state
        .close_socket(&sock, exit, close_tx, out_tx, writer, &mut stream)
        .await;
}
