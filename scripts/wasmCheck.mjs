#!/usr/bin/env node
// Plays the orchard example through the JavaScript loader and compares its final state hash with
// the one the native test expects: the same rules must give the same bytes in both.
// Build first: cargo build -p dzygar-wasm --example orchard --release --target wasm32-unknown-unknown
import { readFileSync } from 'node:fs';
import { loadDzygar } from '../crates/dzygar-wasm/js/dzygar.mjs';

const root = new URL('..', import.meta.url);
const wasm = readFileSync(new URL('target/wasm32-unknown-unknown/release/examples/orchard.wasm', root));
const want = readFileSync(new URL('crates/dzygar-wasm/examples/orchard.hash', root), 'utf8').trim();

const start = new Uint8Array(new Uint32Array([1000]).buffer);
const plant = new Uint8Array(16);
new DataView(plant.buffer).setBigUint64(0, 200n, true);
new DataView(plant.buffer).setFloat64(8, 0.5, true);

const a = await loadDzygar(wasm);
a.start(start);
a.advance(200);
a.command(plant);
const save = a.save();
a.advance(165);
const b = await loadDzygar(wasm);
b.restore(start, save);
b.command(plant);
b.advance(165);

let refused = '';
try {
  b.query(9);
} catch (e) {
  refused = e.message;
}
const ok = a.hash() === want && b.hash() === want && refused === 'orchard.unknownQuery';
console.log(ok ? `✓ JavaScript and native agree: ${want}` : `✗ want ${want}, got ${a.hash()} and ${b.hash()} (${refused})`);
process.exit(ok ? 0 : 1);
