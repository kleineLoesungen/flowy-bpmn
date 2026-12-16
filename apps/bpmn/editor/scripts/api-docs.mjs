// Builds the API reference served at /api/docs (ADR 24) from the services'
// openapi.yaml with Redocly, so it always matches the deployed version.
//
// Redocly's pages load Redoc from its CDN and run inline scripts; the gateway's
// Content-Security-Policy allows neither, and flowy loads nothing from outside.
// So the Redoc bundle is copied next to the pages and each page's script moves
// into a file of its own.
//
//   node scripts/api-docs.mjs <repository root> <output folder>

import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** Exact version, so the pages and the copied bundle always belong together. */
const REDOCLY = '@redocly/cli@2.87.0';
const BUNDLE = 'redoc.standalone.js';

/** Page name, spec path in the repository, title. */
const SPECS = [
  ['engine', 'apps/bpmn/engine/openapi.yaml', 'Vorgänge und Aufgaben'],
  ['store', 'apps/bpmn/store/openapi.yaml', 'Flows und Kataloge'],
  ['exporter', 'apps/bpmn/exporter/openapi.yaml', 'Export als Doku'],
  ['directory', 'core/directory/openapi.yaml', 'Personen, Rollen und Vertretungen'],
  ['notify', 'core/notify/openapi.yaml', 'Benachrichtigungen'],
  ['keys', 'core/keys/openapi.yaml', 'API-Schlüssel'],
];

const [root, out] = process.argv.slice(2);
if (!root || !out) {
  console.error('usage: node scripts/api-docs.mjs <repository root> <output folder>');
  process.exit(2);
}
const config = join(dirname(fileURLToPath(import.meta.url)), 'redocly.yaml');
// Redocly would otherwise report usage to its servers.
const env = { ...process.env, REDOCLY_TELEMETRY: 'off', REDOCLY_SUPPRESS_UPDATE_NOTICE: 'true' };

mkdirSync(out, { recursive: true });
for (const [name, spec, title] of SPECS) {
  const html = join(out, `${name}.html`);
  execFileSync(
    'npx',
    ['--yes', REDOCLY, 'build-docs', join(root, spec), '--config', config, '--output', html,
      '--title', `flowy API: ${title}`,
      // Otherwise Redoc reports usage from the reader's browser to Redocly.
      '--openapi.disableTelemetry', 'true'],
    { env, stdio: ['ignore', 'ignore', 'inherit'] },
  );
  writeFileSync(html, withoutInlineScripts(readFileSync(html, 'utf8'), name));
}
writeFileSync(join(out, BUNDLE), withoutOutsideImages(readFileSync(bundlePath(), 'utf8')));
console.log(`API reference for ${SPECS.length} services in ${out}`);

/** The page with its module script in `<name>.js` and no script from outside. */
function withoutInlineScripts(page, name) {
  const module = /<script type="module">([\s\S]*?)<\/script>/;
  const found = page.match(module);
  if (!found) {
    throw new Error(`${name}: Redocly's page changed, no module script found`);
  }
  const script = found[1].replace(/from\s+"https:\/\/cdn\.redocly\.com\/[^"]+"/, `from "./${BUNDLE}"`);
  writeFileSync(join(out, `${name}.js`), script);
  const result = page
    .replace(module, `<script type="module" src="./${name}.js"></script>`)
    .replace(/<link rel="modulepreload"[^>]*>/g, '')
    // A small theme script inside the rendered page; the page works without it.
    .replace(/<script>try\{[\s\S]*?<\/script>/g, '')
    // Redocly's badge would load its logo from outside.
    .replace('</head>', '<style>a[href^="https://redocly.com"]{display:none!important}</style></head>');
  if (/<script(?![^>]*\bsrc=)[^>]*>/.test(result) || /(src|href)="https:\/\/cdn\./.test(result)) {
    throw new Error(`${name}: the page still has an inline script or loads from a CDN`);
  }
  if (script.includes('https://cdn.')) {
    throw new Error(`${name}: the script still loads from a CDN`);
  }
  if (!/"disableTelemetry":\s*true/.test(script)) {
    throw new Error(`${name}: telemetry is not switched off`);
  }
  if (/"\/internal[/"]/.test(script)) {
    throw new Error(`${name}: internal routes are still in the reference`);
  }
  return result;
}

/**
 * The bundle without Redocly's logo, which it would load from its CDN; an empty
 * image hides it. Everything else from outside (icons, telemetry) stays unused,
 * and the gateway's Content-Security-Policy would block it anyway.
 */
function withoutOutsideImages(bundle) {
  const logo = /https:\/\/cdn\.redoc\.ly\/redoc\/logo-mini(-full)?\.svg/g;
  const found = bundle.match(logo) ?? [];
  if (found.length !== 2) {
    throw new Error(`Redoc's bundle changed: expected 2 logo addresses, found ${found.length}`);
  }
  return bundle.replace(logo, 'data:,');
}

/** Redoc's bundle as shipped in the Redocly CLI that built the pages. */
function bundlePath() {
  const cli = execFileSync('npx', ['--yes', '-p', REDOCLY, 'sh', '-c', 'command -v redocly'], { env })
    .toString()
    .trim();
  const lib = join(dirname(realpathSync(cli)), '..', 'lib', 'chunks', BUNDLE);
  readFileSync(lib); // fails clearly if Redocly moved it
  return lib;
}
