# Дзиґар / Dzygar

**A deterministic simulation kernel for browser-native strategy games and long-running simulations.**

Dzygar is the reusable engine underneath [Redline](https://github.com/gbergara/redline) and other games. It gives a game the hard, boring parts — fixed-point arithmetic, a phase-scheduled tick loop, binary deltas, chunked hashed saves and revision-fenced commands — while the game keeps its own world model, rules, content and UI.

It is deliberately game-agnostic: no countries, divisions, currencies or Redline concepts live here. A game supplies its rules and a `GameProfile` (calendar epoch, binary markers, hash domain labels).

## What it does

- **Deterministic by construction.** Integer-only state math, keyed RNG substreams, canonical hashing, no wall clock or locale in simulation paths, ordered merges and reproducible replays.
- **Fixed-point primitives.** `Bps`, `Cents`, `Micro`, `Q32`, `mul_bps`, `mul_micro`, `mul_q32` and `div_round` for rules that must hash identically across browsers and native builds.
- **Calendar and cadence.** A game-supplied `Calendar` converts ticks to civil dates and weekdays. `Cadence` schedules daily / weekly / monthly-staggered / quarterly phases over an ordered phase list.
- **Fork-join ticking.** A `RuleSet` declares phases, plans active shards, evaluates over an immutable world view and merges patches in deterministic ascending order. Optional native `parallel` evaluates shards on rayon with byte-identical results.
- **World plumbing.** Generational slot tables, bitsets and canonical state encoding for sparse, bounded-cost worlds.
- **Events and AI helpers.** MTTH hazard windows, event cursors and signal subscription indexes; fixed-point utility scoring for bounded AI decisions.
- **Wire protocol.** Revision-fenced `CommandEnvelope`, `WorldHeader`, `TickSummary` and compact row-bitmap `WorldDelta` frames for a worker/UI split.
- **Saves and snapshots.** Chunked, BLAKE3-verified saves with manifests, codec selection (raw or optional Zstd), single-file bundles, build pins and restore checks.
- **Session bridge.** `Session<RuleSet>` owns a world behind one interface: enqueue commands, advance slices, return union deltas, snapshot and restore only when schema/rule/pack/wasm pins match.
- **Boundary-proof demo.** `dzygar-demo` is a tiny playable reactor game built only from Dzygar crates; if a feature needs an engine change, the boundary is wrong.

## What it is for

Dzygar is a good fit when you are building:

- a browser strategy, management or economic simulation that runs in a Web Worker with a React/Canvas/WebGL UI;
- a game that needs deterministic replays, reproducible bugs, soak tests and same-hash saves across Chrome, Firefox, Safari and native;
- a simulation with a tick pipeline, scheduling tiers, event clocks and a client mirror updated by compact deltas;
- several games that want to share one tested kernel without sharing one game's content or rules.

It is **not** a renderer, UI toolkit, content pack library, database or server. Your game owns its state shape, rules, content compiler, map/art, player persistence layer and UI. Dzygar only owns the kernel boundary between those layers.

## Crates

| Crate | Responsibility |
|---|---|
| `dzygar-core` | Fixed-point math, IDs, keyed RNG, `Calendar`/`Tick`, `GameProfile`, canonical hashing |
| `dzygar-world` | `BitSet`, generational `Slots`, canonical state encoding helpers |
| `dzygar-flow` | `RuleSet`, `Cadence`, `Scheduler`, commands, deterministic `advance_tick` |
| `dzygar-events` | MTTH hazard math, padded windows, event cursors and signal index |
| `dzygar-ai` | Bounded utility scoring tables, curves and planning helpers |
| `dzygar-proto` | Protocol payloads and binary `WorldDelta` encoding/decoding |
| `dzygar-snapshot` | Chunked saves, manifests, BLAKE3 verification, bundles and codecs |
| `dzygar-bridge` | Game-agnostic `Session` over advance / delta / snapshot / restore |
| `dzygar-decimal` | *Optional.* 64-bit decimals that are never NaN or infinite, with `exp`, `ln`, `pow` that give the same bits everywhere |
| `dzygar-wasm` | *Optional.* Browser host for a `Session` and a small JavaScript loader; no binding generator |
| `dzygar-demo` | Boundary-proof sample game using only the crates above |

## Use it in a game

Pin a released tag so an engine update is always an explicit choice:

```toml
[dependencies]
dzygar-core = { git = "https://github.com/gbergara/dzygar", tag = "v0.1.0" }
dzygar-world = { git = "https://github.com/gbergara/dzygar", tag = "v0.1.0" }
dzygar-flow = { git = "https://github.com/gbergara/dzygar", tag = "v0.1.0" }
dzygar-proto = { git = "https://github.com/gbergara/dzygar", tag = "v0.1.0" }
dzygar-snapshot = { git = "https://github.com/gbergara/dzygar", tag = "v0.1.0" }
dzygar-bridge = { git = "https://github.com/gbergara/dzygar", tag = "v0.1.0" }
```

A minimal game supplies four things:

1. **A world type** implementing `dzygar_world::CanonicalState`.
2. **A `RuleSet`** declaring its phases, cadence, shard planning, evaluation and merge.
3. **A `GameProfile`** with its calendar epoch, four-byte delta/manifest/bundle/pack markers and pack/locale hash labels.
4. **A host** that creates a `Scheduler` + `TickConfig` and either drives `advance_tick` directly or wraps the world in `dzygar_bridge::Session`.

`crates/dzygar-demo/src/lib.rs` is the shortest complete example: a reactor world with a daily produce phase, a weekly inspect phase, a command and a deterministic replay test.

```sh
cargo test --workspace
cargo test -p dzygar-demo
cargo check --workspace --target wasm32-unknown-unknown
```

### Decimals

The kernel itself uses whole numbers only. A game whose rules need decimals adds `dzygar-decimal` and stores `Real` values or `Reals` columns; a game that doesn't never compiles it.

### Running in a browser

Implement `dzygar_wasm::WasmGame` next to your `RuleSet`, call `export_game!(MyRules)` in a `cdylib` crate, and load it with `crates/dzygar-wasm/js/dzygar.mjs`:

```js
const game = await loadDzygar(await (await fetch("game.wasm")).arrayBuffer());
game.start(settings);
game.advance(1);
const save = game.save();
```

`crates/dzygar-wasm/examples/orchard.rs` is a complete example.

### Very large worlds

Optional `RuleSet` hooks help when a world has hundreds of thousands of rows:

- `run_in_place` updates columns without building patches.
- `hash_due` hashes the state less often than every tick.
- `encode_snapshot_part` and `snapshot_loader` save and restore in pieces, so memory stays close to the size of the world. The file is the same either way.

## Determinism rules

- State, hashes and decisions use no wall clock or locale, and no floats except `dzygar-decimal` values, whose results are pinned to the bit.
- Patches merge in ascending shard order; `parallel` may change the schedule only, never the result.
- `GameProfile` settings are part of a game's format identity. Changing a marker, hash label or calendar epoch is a save-format change unless the game supplies a migration.
- Saves pin schema, rule version, pack hash and wasm/build hash; a mismatched build refuses a silent restore.
- Telemetry (timings, counters) never enters state hashes.

## Backwards compatibility

Games with players' saves depend on this kernel, so within a major version:

- Code written for an older release still compiles. New trait methods have defaults, and new features are new crates, functions or methods. CI compares the public interface with the latest release.
- Saves, deltas, hashes, random numbers and rounding stay the same to the byte. `crates/dzygar-demo/tests/compat.rs` reads files written by v0.1.0; never regenerate them.
- Anything that can't meet this needs a major version and a migration.

## Versioning

Engine releases are tagged `vX.Y.Z`. Games pin a tag in `Cargo.toml` and update deliberately; an engine change never breaks a game by surprise. The `Cargo.lock` of each consuming game pins the exact commit behind that tag.

## License

Dzygar is licensed under the **PolyForm Noncommercial License 1.0.0** — free to use, study, modify and share for noncommercial purposes, with attribution. **Commercial use, including selling games or services built on Dzygar, requires a separate commercial license.** See [LICENSE.md](LICENSE.md) for the full terms.

Required Notice: Copyright 2026 Garikoitz Bergara
