#!/usr/bin/env node
// Update the workspace version in Cargo.toml, the local Dzygar package entries in Cargo.lock and
// package.json. Called by semantic-release with ${nextRelease.version}.

import { readFileSync, writeFileSync } from 'node:fs';

const version = process.argv[2];
if (!version || !/^\d+\.\d+\.\d+$/.test(version)) {
  console.error(`setVersion: invalid semantic version ${JSON.stringify(version)}`);
  process.exit(1);
}

let cargo = readFileSync('Cargo.toml', 'utf8');
const cargoNext = cargo.replace(
  /(\[workspace\.package\][\s\S]*?^version = ")[^"]+(")/m,
  (_m, a, b) => `${a}${version}${b}`,
);
if (cargoNext === cargo || !cargoNext.includes(`version = "${version}"`)) {
  console.error('setVersion: could not update [workspace.package] version in Cargo.toml');
  process.exit(1);
}
cargo = cargoNext;
writeFileSync('Cargo.toml', cargo);

let lock = readFileSync('Cargo.lock', 'utf8');
for (const name of [
  'dzygar-core', 'dzygar-world', 'dzygar-flow', 'dzygar-events', 'dzygar-ai',
  'dzygar-proto', 'dzygar-snapshot', 'dzygar-bridge', 'dzygar-demo', 'dzygar-decimal', 'dzygar-wasm',
]) {
  const re = new RegExp(`(name = "${name}"\\nversion = ")[^"]+(")`);
  if (!re.test(lock)) {
    console.error(`setVersion: missing ${name} in Cargo.lock`);
    process.exit(1);
  }
  lock = lock.replace(re, `$1${version}$2`);
}
writeFileSync('Cargo.lock', lock);

let pkg = readFileSync('package.json', 'utf8');
pkg = pkg.replace(/("version": ")[^"]+(")/, `$1${version}$2`);
writeFileSync('package.json', pkg);
console.log(`✓ set Dzygar version to ${version}`);
