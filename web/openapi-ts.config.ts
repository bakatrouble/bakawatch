// Hey API generator config (PLAN §3): typed SDK from the utoipa spec.
// Input is the committed export (examples/export_openapi.rs writes it);
// output is generated code, never hand-edited.
import { defineConfig } from '@hey-api/openapi-ts';

export default defineConfig({
    input: '../docs/openapi/openapi.json',
    output: 'src/api/generated',
    plugins: ['@hey-api/client-fetch'],
});
