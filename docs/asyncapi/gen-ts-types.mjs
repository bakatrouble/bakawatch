// Generate web/src/api/ws-types/*.ts from docs/asyncapi/asyncapi-rust.json.
//
// The spec is the crate-generated AsyncAPI document (examples/
// export_asyncapi_rust.rs via asyncapi-rust, the PLAN §3 source of truth).
// Run: /usr/bin/bun gen-ts-types.mjs   (cwd: docs/asyncapi)
//
// Uses only the documented Modelina API: TypeScriptFileGenerator with
// generateToFiles(input, outDir, { exportType: 'named' }). The whole-doc
// generate() yields zero models because asyncapi-rust 0.5.0 binds no
// messages to operations/channels, so the message payloads are fed
// explicitly with $id names. The WsMessage union comes from the
// documented oneOf -> TS union mapping (no custom template, no preset).
// rawPropertyNames keeps the `type` tag (else the TS-reserved word becomes
// `reservedType`). Do not hand-edit the output; re-run this script.
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { TypeScriptFileGenerator } from "@asyncapi/modelina";

const root = dirname(fileURLToPath(import.meta.url));
const spec = JSON.parse(readFileSync(join(root, "asyncapi-rust.json"), "utf8"));
const outDir = join(root, "..", "..", "web", "src", "api", "ws-types");

const cap = (s) => s.charAt(0).toUpperCase() + s.slice(1);

// $id seeds keep shared schemas named (else AnonymSchema_N) after $ref
// dereferencing. Message payloads get $id names from the message keys.
const schemas = Object.fromEntries(
  Object.entries(spec.components.schemas).map(([name, schema]) => [
    name,
    { $id: name, ...schema },
  ]),
);
const messages = Object.entries(spec.components.messages).map(([key, msg]) => ({
  $id: cap(key),
  ...msg.payload,
}));

// One root with oneOf so the envelope tag becomes a discriminated union:
// type WsMessage = RoomJoin | RoomSnapshot | PresenceBatch | RoomError.
const input = { $id: "WsMessage", oneOf: messages, components: { schemas } };

const generator = new TypeScriptFileGenerator({
  modelType: "interface",
  enumType: "union",
  rawPropertyNames: true,
  moduleSystem: "ESM",
});

rmSync(outDir, { recursive: true, force: true });
mkdirSync(outDir, { recursive: true });
const models = await generator.generateToFiles(input, outDir, {
  exportType: "named",
});
// Modelina 5.10.1 emits `export { Name };`, which web/tsconfig.json rejects
// (isolatedModules: TS1205 must be `export type`). Every model here is a
// pure type (modelType interface + enumType union), so the script rewrites
// the export line deterministically on every run. Not a hand-edit.
for (const m of models) {
  if (!m.modelName) continue;
  const file = join(outDir, `${m.modelName}.ts`);
  const code = readFileSync(file, "utf8").replace(
    `export { ${m.modelName} };`,
    `export type { ${m.modelName} };`,
  );
  writeFileSync(file, code);
}
const names = models.map((m) => m.modelName).filter(Boolean).sort();
writeFileSync(
  join(outDir, "index.ts"),
  `${names.map((n) => `export * from './${n}';`).join("\n")}\n`,
);
console.log(`wrote ${names.length + 1} files to web/src/api/ws-types/ (${names.join(", ")})`);
