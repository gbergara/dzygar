//! The smallest browser game with decimals: trees grow along a logistic curve every day.
//! `scripts/wasmCheck.mjs` runs it in JavaScript and compares it with [`replay`] run natively.

use dzygar_core::GameProfile;
use dzygar_core::hash::CanonicalHasher;
use dzygar_decimal::{Real, Reals};
use dzygar_flow::{Cadence, Command, MergeOutcome, RejectCode, RuleSet, SimError};
use dzygar_flow::{TickConfig, TickCtx};
use dzygar_wasm::{WasmGame, export_game};
use dzygar_world::CanonicalState;

const PROFILE: GameProfile = dzygar_core::DZYGAR_DEMO_PROFILE;

pub struct Orchard {
    height: Reals,
}

impl CanonicalState for Orchard {
    fn write_canonical(&self, w: &mut CanonicalHasher) {
        self.height.write_canonical(w);
    }
}

fn real(v: f64) -> Real {
    Real::new(v).unwrap_or_default()
}

pub struct Rules;

impl RuleSet for Rules {
    type World = Orchard;
    type Shard = usize;
    type Patch = Real;
    type Cmd = Real;
    const PHASES: usize = 1;

    fn phase_key(_: usize) -> &'static str {
        "orchard.grow"
    }
    fn phase_cadence(_: usize) -> Cadence {
        Cadence::D
    }
    fn plan_phase(w: &Orchard, _: usize, _: &TickCtx) -> Vec<usize> {
        (0..w.height.len()).collect()
    }
    fn eval_shard(w: &Orchard, _: usize, i: &usize, _: &TickCtx) -> Real {
        // Verhulst's logistic growth, solved exactly for one day.
        let (h, top, rate) = (w.height[*i], real(12.0), real(0.01));
        top / (Real::ONE + (top / h - Real::ONE) * (-rate).exp())
    }
    fn merge_phase(w: &mut Orchard, _: usize, p: Vec<Real>, _: &TickCtx) -> MergeOutcome {
        w.height = Reals(p);
        MergeOutcome::default()
    }
    fn apply_command(w: &mut Orchard, c: &Command<Real>, _: &TickCtx) -> Result<(), RejectCode> {
        w.height.push(c.action);
        Ok(())
    }
    fn encode_snapshot(w: &Orchard) -> Vec<u8> {
        w.height.encode().unwrap_or_default()
    }
    fn decode_snapshot(b: &[u8]) -> Result<Orchard, SimError> {
        match Reals::decode(b) {
            Ok((height, [])) => Ok(Orchard { height }),
            _ => Err(SimError::Unsupported("orchard.badSave")),
        }
    }
}

impl WasmGame for Rules {
    /// Start message: the number of trees, `u32` little-endian.
    fn start(init: &[u8]) -> Result<(Orchard, TickConfig), &'static str> {
        let n: [u8; 4] = init.try_into().map_err(|_| "orchard.badStart")?;
        let height = (0..u32::from_le_bytes(n))
            .map(|i| real(0.1 + f64::from(i % 90) / 10.0))
            .collect();
        Ok((Orchard { height }, Self::config(init)?))
    }
    fn config(_: &[u8]) -> Result<TickConfig, &'static str> {
        Ok(TickConfig::new(1, 1).with_profile(PROFILE))
    }
    /// Plant a tree: its day (`u64`), then its height.
    fn command(b: &[u8]) -> Result<Command<Real>, &'static str> {
        let (day, h) = b.split_first_chunk::<8>().ok_or("orchard.badCommand")?;
        let h = h.try_into().map_err(|_| "orchard.badCommand")?;
        let h = Real::from_le_bytes(h)
            .filter(|h| *h > Real::ZERO)
            .ok_or("orchard.badCommand")?;
        Ok(Command::new(0, 0, u64::from_le_bytes(*day), h))
    }
    /// Kind 0: the total height.
    fn query(w: &Orchard, kind: u32, _: &[u8]) -> Result<Vec<u8>, &'static str> {
        if kind != 0 {
            return Err("orchard.unknownQuery");
        }
        let total = w.height.iter().fold(Real::ZERO, |a, h| a + *h);
        Ok(total.to_le_bytes().to_vec())
    }
}

export_game!(Rules);

#[cfg(test)]
mod tests {
    use super::*;
    use dzygar_wasm::Host;

    /// The same run `scripts/wasmCheck.mjs` does in JavaScript, with the same expected hash.
    #[test]
    fn plays_saves_restores_and_matches_the_browser() {
        let n = 1_000u32.to_le_bytes();
        let mut a = Host::<Rules>::new();
        assert!(!a.advance(1), "nothing runs before a start");
        assert_eq!(a.out(), b"wasm.notStarted");
        assert!(a.start(&n));
        assert!(a.advance(200));
        let mut plant = 200u64.to_le_bytes().to_vec();
        plant.extend(real(0.5).to_le_bytes());
        assert!(a.command(&plant));
        assert!(!a.command(b"rubbish"));
        let mut save = Vec::new();
        assert!(!a.save_piece(false), "no save was started");
        assert!(a.save_piece(true));
        while !a.out().is_empty() {
            save.extend_from_slice(a.out());
            assert!(a.save_piece(false));
        }
        assert!(a.advance(165));

        let mut b = Host::<Rules>::new();
        assert!(b.restore_start(&n));
        assert!(save.chunks(1_000).all(|p| b.restore_piece(p)));
        assert!(b.restore_done());
        assert_eq!(b.tick(), 200.0);
        assert!(b.command(&plant));
        assert!(b.advance(165));
        assert!(a.hash() && b.hash());
        assert_eq!(a.out(), b.out());
        let hex = a
            .out()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert_eq!(hex, include_str!("orchard.hash").trim());

        // A damaged save is refused and the running game stays.
        let mut bad = save.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(b.restore_start(&n));
        assert!(!b.restore_piece(&bad));
        assert!(!b.restore_done());
        assert_eq!(b.tick(), 365.0);
    }
}
