//! Backwards compatibility: files written by the first release, v0.1.0.
//!
//! Every later version must read them and must still write the same bytes, because the games that
//! pin Dzygar have players' saves in these formats. Do not regenerate the files in `v0_1_0/`. If a
//! test here fails, the change is breaking: undo it, or make it opt-in next to the old behaviour.

use dzygar_core::rng::substream;
use dzygar_core::{Bps, mul_bps, mul_q32};
use dzygar_demo::{DEMO_PROFILE, replay};
use dzygar_proto::WorldDelta;
use dzygar_snapshot::save::{
    SnapshotMeta, decode_bundle, decode_snapshot, encode_bundle, encode_snapshot,
};
use dzygar_world::BitSet;

const SAVE: &[u8] = include_bytes!("v0_1_0/save.bin");
const DELTA: &[u8] = include_bytes!("v0_1_0/delta.bin");
const NUMBERS: &str = include_str!("v0_1_0/numbers.txt");

fn body() -> Vec<u8> {
    let mut rng = substream(7, 30, 2, 5);
    let mut out = b"a save from v0.1.0".to_vec();
    out.extend((0..40).flat_map(|_| rng.next_u64().to_le_bytes()));
    out
}

fn save() -> Vec<u8> {
    let meta = SnapshotMeta::synthetic(3, [9; 32], 42, 365, 365);
    let (manifest, chunks) = encode_snapshot(&body(), &meta, 0).unwrap();
    encode_bundle(&manifest, &chunks, &DEMO_PROFILE).unwrap()
}

fn delta() -> WorldDelta {
    let mut rows = BitSet::new();
    for r in [0, 3, 64, 200] {
        rows.set(r);
    }
    let mut d = WorldDelta::for_tick(11, 12);
    d.push_rows(2, &rows);
    d
}

fn numbers() -> String {
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let mut rng = substream(1, 2, 3, 4);
    format!(
        "replay {}\nrng {} {}\nmul_bps {}\nmul_q32 {}\n",
        hex(&replay(16, 400)),
        rng.next_u64(),
        rng.next_below(1_000),
        mul_bps(-12_345, Bps(3_333)),
        mul_q32(98_765, 6_442_450_945),
    )
}

#[test]
fn reads_a_save_from_the_first_release() {
    let (manifest, chunks) = decode_bundle(SAVE, &DEMO_PROFILE).unwrap();
    assert_eq!((manifest.seed, manifest.tick, manifest.rev), (42, 365, 365));
    assert_eq!(decode_snapshot(&manifest, &chunks).unwrap(), body());
}

#[test]
fn still_writes_the_same_save_and_delta_bytes() {
    assert_eq!(save(), SAVE);
    assert_eq!(delta().encode(&DEMO_PROFILE), DELTA);
    assert_eq!(WorldDelta::decode(DELTA, &DEMO_PROFILE).unwrap(), delta());
}

#[test]
fn replays_random_numbers_and_rounding_are_unchanged() {
    assert_eq!(numbers(), NUMBERS);
}
