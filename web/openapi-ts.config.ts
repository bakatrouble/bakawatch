// Hey API generator config (PLAN §3): typed SDK from the OpenAPI document.
// Input is the committed YAML export (examples/export_openapi.rs writes it);
// output is generated code, never hand-edited.
import { defineConfig } from '@hey-api/openapi-ts';

export default defineConfig({
    input: '../docs/openapi/openapi.yaml',
    output: 'src/api/generated',
    plugins: ['@hey-api/client-fetch'],
});
