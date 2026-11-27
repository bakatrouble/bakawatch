//! Close decisions and the RFC 6455 closing handshake.

use axum::extract::ws::{CloseFrame, Message, WebSocket};
use futures_util::StreamExt as _;
use futures_util::stream::SplitStream;
use tokio::sync::{mpsc, oneshot};

use crate::WsState;
use crate::inbound::SocketState;

use super::{CLOSE_HANDSHAKE_TIMEOUT, CLOSE_QUEUE_FULL};

pub(super) fn close_frame(code: u16, reason: &'static str) -> CloseFrame {
    CloseFrame {
        code,
        reason: reason.into(),
    }
}

/// How the forwarder loop ended: the close frame to emit and whether the
/// closing handshake still waits for the peer's reply.
pub(super) struct SocketExit {
    frame: CloseFrame,
    wait_for_reply: bool,
}

impl SocketExit {
    pub(super) fn new(code: u16, reason: &'static str, wait_for_reply: bool) -> Self {
        Self {
            frame: close_frame(code, reason),
            wait_for_reply,
        }
    }

    pub(super) fn queue_full() -> Self {
        Self::new(CLOSE_QUEUE_FULL, "outbound queue full", true)
    }

    pub(super) fn peer_gone() -> Self {
        Self::new(1000, "bye", false)
    }
}

/// Queue one outbound message; `Some` closes the socket when the queue is full.
pub(super) fn send_or_close(out_tx: &mpsc::Sender<Message>, msg: Message) -> Option<SocketExit> {
    if out_tx.try_send(msg).is_err() {
        return Some(SocketExit::queue_full());
    }
    None
}

/// Complete the closing handshake (RFC 6455 section 7.1.1): read until the
/// peer's close reply so no unread data remains when the socket is dropped.
/// Dropping with unread data makes the kernel send RST, which can discard our
/// queued Close frame before the peer reads it.
async fn complete_close_handshake(stream: &mut SplitStream<WebSocket>) {
    let _ = tokio::time::timeout(CLOSE_HANDSHAKE_TIMEOUT, async {
        while let Some(message) = stream.next().await {
            if matches!(message, Ok(Message::Close(_)) | Err(_)) {
                break;
            }
        }
    })
    .await;
}

impl WsState {
    /// Record the departure, emit the close frame, and complete the closing
    /// handshake when the peer still owes a reply.
    pub(super) async fn close_socket(
        &self,
        sock: &SocketState,
        exit: SocketExit,
        close_tx: oneshot::Sender<CloseFrame>,
        out_tx: mpsc::Sender<Message>,
        writer: tokio::task::JoinHandle<()>,
        stream: &mut SplitStream<WebSocket>,
    ) {
        (self.hub()).provider_socket_closed(sock.id);
        let departed = self.registry().leave_all(sock.id).await;
        self.note_participants_left(&departed).await; // Drop rows, announce the room.
        self.note_rooms_quiet(&sock.rooms).await; // Stamp emptied rooms.
        tracing::info!(
            socket_id = sock.id,
            close_code = exit.frame.code,
            rooms = sock.rooms.len(),
            "ws disconnected"
        );
        let wait_for_reply = exit.wait_for_reply;
        let _ = close_tx.send(exit.frame);
        drop(out_tx);
        let _ = writer.await;
        if wait_for_reply {
            complete_close_handshake(stream).await;
        }
    }
}
