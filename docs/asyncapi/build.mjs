// Assemble docs/asyncapi/asyncapi.yaml (AsyncAPI 3.x) for GET /api/ws.
//
// Hand-written here (channel skeleton): info, server, channel address,
// operation list, message names and their C2S/S2C direction.
// Generated (read from schemas/*.json, emitted by the Rust example from
// serde types): each message's summary/description (from schema
// title/description) and its payload, which stays a $ref to the schema file.
//
// Run: /usr/bin/bun build.mjs   (cwd: docs/asyncapi)
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(fileURLToPath(import.meta.url));

// One entry per WS message. `local-media:ready` and
// `local-media:webrtc:signal` travel both ways, so they get a send and a
// receive entry each (distinct keys, distinct schema files, same wire name).
const MESSAGES = [
  { key: "roomJoin", name: "room:join", file: "room-join.json", action: "send" },
  { key: "roomDelete", name: "room:delete", file: "room-delete.json", action: "send" },
  { key: "roomPasswordSet", name: "room:password:set", file: "room-password-set.json", action: "send" },
  { key: "roomPasswordClear", name: "room:password:clear", file: "room-password-clear.json", action: "send" },
  { key: "roomDefaultRoleSet", name: "room:default-role:set", file: "room-default-role-set.json", action: "send" },
  { key: "roomYoutubeIframeSet", name: "room:youtube-iframe:set", file: "room-youtube-iframe-set.json", action: "send" },
  { key: "roomDisplayNameSet", name: "room:display-name:set", file: "room-display-name-set.json", action: "send" },
  { key: "roomSlugSet", name: "room:slug:set", file: "room-slug-set.json", action: "send" },
  { key: "participantRoleUpdate", name: "participant:role:update", file: "participant-role-update.json", action: "send" },
  { key: "playbackPlay", name: "playback:play", file: "playback-play.json", action: "send" },
  { key: "playbackPause", name: "playback:pause", file: "playback-pause.json", action: "send" },
  { key: "playbackSeek", name: "playback:seek", file: "playback-seek.json", action: "send" },
  { key: "playbackRate", name: "playback:rate", file: "playback-rate.json", action: "send" },
  { key: "playbackLoopVideo", name: "playback:loop:video", file: "playback-loop-video.json", action: "send" },
  { key: "playbackLoopPlaylist", name: "playback:loop:playlist", file: "playback-loop-playlist.json", action: "send" },
  { key: "playlistAddUrl", name: "playlist:add:url", file: "playlist-add-url.json", action: "send" },
  { key: "playlistAddLocal", name: "playlist:add:local", file: "playlist-add-local.json", action: "send" },
  { key: "playlistSelect", name: "playlist:select", file: "playlist-select.json", action: "send" },
  { key: "playlistAdvance", name: "playlist:advance", file: "playlist-advance.json", action: "send" },
  { key: "playlistReorder", name: "playlist:reorder", file: "playlist-reorder.json", action: "send" },
  { key: "playlistRename", name: "playlist:rename", file: "playlist-rename.json", action: "send" },
  { key: "playlistRemove", name: "playlist:remove", file: "playlist-remove.json", action: "send" },
  { key: "playlistRetry", name: "playlist:retry", file: "playlist-retry.json", action: "send" },
  { key: "playlistItemTitle", name: "playlist:item:title", file: "playlist-item-title.json", action: "send" },
  { key: "playlistItemDuration", name: "playlist:item:duration", file: "playlist-item-duration.json", action: "send" },
  { key: "playlistItemError", name: "playlist:item:error", file: "playlist-item-error.json", action: "send" },
  { key: "playlistPreview", name: "playlist:preview", file: "playlist-preview.json", action: "send" },
  { key: "playlistImport", name: "playlist:import", file: "playlist-import.json", action: "send" },
  { key: "participantUpdate", name: "participant:update", file: "participant-update.json", action: "send" },
  { key: "seekPreview", name: "seek:preview", file: "seek-preview.json", action: "send" },
  { key: "viewerMediaPreferences", name: "viewer:media:preferences", file: "viewer-media-preferences.json", action: "send" },
  { key: "localMediaChunk", name: "local-media:chunk", file: "local-media-chunk.json", action: "send" },
  { key: "localMediaReady", name: "local-media:ready", file: "local-media-ready.json", action: "send" },
  { key: "localMediaAbrPublish", name: "local-media:abr:publish", file: "local-media-abr-publish.json", action: "send" },
  { key: "viewerRemint", name: "viewer:remint", file: "viewer-remint.json", action: "send" },
  { key: "localMediaWebrtcSignal", name: "local-media:webrtc:signal", file: "local-media-webrtc-signal.json", action: "send" },
  { key: "webrtcSignalLegacy", name: "webrtc:signal", file: "webrtc-signal.json", action: "send" },
  {
    key: "roomSnapshot",
    name: "room:snapshot",
    file: "room-snapshot.json",
    action: "receive",
  },
  {
    key: "roomState",
    name: "room:state",
    file: "room-state.json",
    action: "receive",
  },
  {
    key: "roomControl",
    name: "room:control",
    file: "room-control.json",
    action: "receive",
  },
  {
    key: "roomDeleted",
    name: "room:deleted",
    file: "room-deleted.json",
    action: "receive",
  },
  {
    key: "roomJoinRejected",
    name: "room:join:rejected",
    file: "room-join-rejected.json",
    action: "receive",
  },
  {
    key: "roomAdmissionChanged",
    name: "room:admission:changed",
    file: "room-admission-changed.json",
    action: "receive",
  },
  {
    key: "sessionCapabilities",
    name: "session:capabilities",
    file: "session-capabilities.json",
    action: "receive",
  },
  {
    key: "sessionClock",
    name: "session:clock",
    file: "session-clock.json",
    action: "receive",
  },
  {
    key: "presenceBatch",
    name: "presence:batch",
    file: "presence-batch.json",
    action: "receive",
  },
  { key: "roomError", name: "room:error", file: "room-error.json", action: "receive" },
  {
    key: "playlistPreviewResult",
    name: "playlist:preview:result",
    file: "playlist-preview-result.json",
    action: "receive",
  },
  {
    key: "playlistImportResult",
    name: "playlist:import:result",
    file: "playlist-import-result.json",
    action: "receive",
  },
  {
    key: "localMediaRead",
    name: "local-media:read",
    file: "local-media-read.json",
    action: "receive",
  },
  {
    key: "localMediaReadyReply",
    name: "local-media:ready",
    file: "local-media-ready-s2c.json",
    action: "receive",
  },
  {
    key: "localMediaWebrtcSignalReceive",
    name: "local-media:webrtc:signal",
    file: "local-media-webrtc-signal-s2c.json",
    action: "receive",
  },
];

const cap = (s) => s.charAt(0).toUpperCase() + s.slice(1);

// Load each schema file for its title/description; the payload itself is
// referenced, not inlined.
for (const m of MESSAGES) {
  const schema = JSON.parse(readFileSync(join(root, "schemas", m.file), "utf8"));
  m.summary = schema.title ?? m.name;
  m.description = schema.description ?? "";
}

const channelMessages = MESSAGES.map((m) => `      ${m.key}:\n        $ref: '#/components/messages/${m.key}'`).join(
  "\n",
);

const operations = MESSAGES.map(
  (m) => `  ${m.action}${cap(m.key)}:
    action: ${m.action}
    summary: ${JSON.stringify(m.summary)}
    channel:
      $ref: '#/channels/roomChannel'
    messages:
      - $ref: '#/channels/roomChannel/messages/${m.key}'`,
).join("\n");

const components = MESSAGES.map(
  (m) => `    ${m.key}:
      name: ${m.name}
      title: ${JSON.stringify(m.summary)}
      summary: ${JSON.stringify(m.description)}
      payload:
        $ref: './schemas/${m.file}'`,
).join("\n");

const yaml = `asyncapi: 3.0.0
info:
  title: bakasync WebSocket API
  version: 0.1.0
  description: Message flow for GET /api/ws (PLAN 2.3). HTTP stays in OpenAPI; this document covers WS only.
servers:
  homelab:
    host: 127.0.0.1:3000
    protocol: ws
    description: Single-node homelab deploy. Use wss behind TLS.
channels:
  roomChannel:
    address: /api/ws
    description: Room multiplex. Flat envelope {type, requestId?, sourceUserId?, ...fields inline} (PLAN 2.3). requestId dedupe per socket; outbound queue cap 64.
    messages:
${channelMessages}
operations:
${operations}
components:
  messages:
${components}
`;

writeFileSync(join(root, "asyncapi.yaml"), yaml);
console.log(`wrote asyncapi.yaml (${MESSAGES.length} messages)`);
