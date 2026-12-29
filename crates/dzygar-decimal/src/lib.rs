//! Optional decimals for games whose rules need them. The integer kernel does not depend on this
//! crate, so a game that keeps to whole numbers never compiles it.
//!
//! Why the results are the same everywhere:
//! - `+ - * /` and square root are exactly defined by IEEE 754, in WebAssembly and native alike.
//! - `exp`, `ln`, `pow` and friends come from one pinned library compiled into the game, never from
//!   the browser or the operating system, whose versions differ in the last digits.
//! - A [`Real`] is always finite and has one zero, so equal values have equal bytes and equal hashes.
//!
//! Results that would overflow saturate at ±[`Real::MAX`]. An undefined result (`0/0`, `ln(-1)`)
//! becomes zero, and trips a debug assertion because it means a caller bug.
#![forbid(unsafe_code)]

use core::cmp::Ordering;
use core::hash::{Hash, Hasher};
use core::ops::{Add, AddAssign, Deref, DerefMut, Div, Mul, MulAssign, Neg, Sub, SubAssign};

use dzygar_core::Cents;
use dzygar_core::hash::CanonicalHasher;
use dzygar_snapshot::SnapshotError;
use dzygar_world::CanonicalState;

/// A finite 64-bit decimal with a single zero.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
#[repr(transparent)]
pub struct Real(f64);

impl Real {
    pub const ZERO: Self = Self(0.0);
    pub const ONE: Self = Self(1.0);
    pub const MAX: Self = Self(f64::MAX);
    pub const MIN: Self = Self(f64::MIN);

    /// Strict constructor for input from outside: `None` for NaN and infinities.
    #[inline]
    pub fn new(v: f64) -> Option<Self> {
        v.is_finite().then(|| Self::sat(v))
    }

    /// Bring a raw result back into range: overflow saturates, NaN becomes zero, `-0` becomes `0`.
    #[inline]
    pub fn sat(v: f64) -> Self {
        debug_assert!(
            !v.is_nan(),
            "decimal: undefined result (0/0 or a bad domain)"
        );
        if v.is_nan() {
            return Self::ZERO;
        }
        // Adding +0 turns -0 into +0 and leaves every other value unchanged.
        Self(v.clamp(f64::MIN, f64::MAX) + 0.0)
    }

    #[inline]
    pub const fn get(self) -> f64 {
        self.0
    }

    /// Money to decimal currency units. Exact below 2^53 cents.
    #[inline]
    pub fn from_cents(c: Cents) -> Self {
        Self::sat(c.0 as f64 / 100.0)
    }

    /// Decimal currency units to money, rounding half away from zero like the integer kernel.
    #[inline]
    pub fn to_cents(self) -> Cents {
        // The cast saturates at the i64 limits.
        Cents(libm::round(self.0 * 100.0) as i64)
    }

    #[inline]
    pub fn exp(self) -> Self {
        Self::sat(libm::exp(self.0))
    }

    /// Natural logarithm. `ln(0)` saturates at [`Real::MIN`].
    #[inline]
    pub fn ln(self) -> Self {
        Self::sat(libm::log(self.0))
    }

    #[inline]
    pub fn pow(self, e: Self) -> Self {
        Self::sat(libm::pow(self.0, e.0))
    }

    #[inline]
    pub fn tanh(self) -> Self {
        Self::sat(libm::tanh(self.0))
    }

    #[inline]
    pub fn sqrt(self) -> Self {
        Self::sat(libm::sqrt(self.0))
    }

    #[inline]
    pub fn abs(self) -> Self {
        Self(self.0.abs())
    }

    #[inline]
    pub fn floor(self) -> Self {
        Self::sat(libm::floor(self.0))
    }

    #[inline]
    pub fn ceil(self) -> Self {
        Self::sat(libm::ceil(self.0))
    }

    /// Round half away from zero.
    #[inline]
    pub fn round(self) -> Self {
        Self::sat(libm::round(self.0))
    }

    #[inline]
    pub const fn to_le_bytes(self) -> [u8; 8] {
        self.0.to_le_bytes()
    }

    /// Strict decode: only the bytes [`to_le_bytes`](Self::to_le_bytes) can produce are accepted.
    #[inline]
    pub fn from_le_bytes(b: [u8; 8]) -> Option<Self> {
        let v = f64::from_le_bytes(b);
        (v.is_finite() && !(v == 0.0 && v.is_sign_negative())).then_some(Self(v))
    }
}

macro_rules! op {
    ($t:ident, $f:ident, $o:tt) => {
        impl $t for Real {
            type Output = Self;
            #[inline]
            fn $f(self, rhs: Self) -> Self {
                Self::sat(self.0 $o rhs.0)
            }
        }
    };
}
op!(Add, add, +);
op!(Sub, sub, -);
op!(Mul, mul, *);
op!(Div, div, /);

macro_rules! op_assign {
    ($t:ident, $f:ident, $o:tt) => {
        impl $t for Real {
            #[inline]
            fn $f(&mut self, rhs: Self) {
                *self = *self $o rhs;
            }
        }
    };
}
op_assign!(AddAssign, add_assign, +);
op_assign!(SubAssign, sub_assign, -);
op_assign!(MulAssign, mul_assign, *);

impl Neg for Real {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self::sat(-self.0)
    }
}

impl From<i32> for Real {
    #[inline]
    fn from(v: i32) -> Self {
        Self(f64::from(v))
    }
}

impl From<u32> for Real {
    #[inline]
    fn from(v: u32) -> Self {
        Self(f64::from(v))
    }
}

// Never NaN and one zero, so equality, order and hashing agree.
impl Eq for Real {}

impl Ord for Real {
    #[inline]
    fn cmp(&self, o: &Self) -> Ordering {
        self.0.total_cmp(&o.0)
    }
}

impl PartialOrd for Real {
    #[inline]
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl Hash for Real {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.0.to_bits().hash(h);
    }
}

impl CanonicalState for Real {
    #[inline]
    fn write_canonical(&self, w: &mut CanonicalHasher) {
        w.update(&self.to_le_bytes());
    }
}

/// Values encoded per block, so hashing a long column makes few hasher calls.
const BLOCK: usize = 128;

/// A decimal column: a `Vec<Real>` that can be hashed and saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reals(pub Vec<Real>);

impl Reals {
    fn blocks(&self, mut out: impl FnMut(&[u8])) {
        let mut buf = [0u8; BLOCK * 8];
        for block in self.0.chunks(BLOCK) {
            for (v, b) in block.iter().zip(buf.chunks_exact_mut(8)) {
                b.copy_from_slice(&v.to_le_bytes());
            }
            out(&buf[..block.len() * 8]);
        }
    }

    /// Fast path for a whole column: compute with plain `f64` and check each value once, at the end,
    /// instead of after every step. Use only `+ - * /` and values from [`Real`] inside `f`: the
    /// standard library's `exp`, `ln` or `powf` may differ between machines.
    #[inline]
    pub fn update(&mut self, mut f: impl FnMut(f64) -> f64) {
        for v in &mut self.0 {
            *v = Real::sat(f(v.0));
        }
    }

    /// Saved form: a `u32` count, then eight bytes per value.
    pub fn encode(&self) -> Result<Vec<u8>, SnapshotError> {
        let len = u32::try_from(self.0.len()).map_err(|_| SnapshotError::BadLength)?;
        let mut out = Vec::with_capacity(4 + self.0.len() * 8);
        out.extend_from_slice(&len.to_le_bytes());
        self.blocks(|b| out.extend_from_slice(b));
        Ok(out)
    }

    /// Read one encoded column and return it with the bytes that follow it.
    pub fn decode(bytes: &[u8]) -> Result<(Self, &[u8]), SnapshotError> {
        let (len, rest) = bytes
            .split_first_chunk::<4>()
            .ok_or(SnapshotError::BadLength)?;
        let size = (u32::from_le_bytes(*len) as usize)
            .checked_mul(8)
            .filter(|n| *n <= rest.len())
            .ok_or(SnapshotError::BadLength)?;
        let (body, rest) = rest.split_at(size);
        let values = body
            .chunks_exact(8)
            .map(|c| {
                let mut b = [0u8; 8];
                b.copy_from_slice(c);
                Real::from_le_bytes(b).ok_or(SnapshotError::Mismatch("decimal"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((Self(values), rest))
    }
}

impl CanonicalState for Reals {
    fn write_canonical(&self, w: &mut CanonicalHasher) {
        w.write_u64(self.0.len() as u64);
        self.blocks(|b| w.update(b));
    }
}

impl Deref for Reals {
    type Target = Vec<Real>;
    fn deref(&self) -> &Vec<Real> {
        &self.0
    }
}

impl DerefMut for Reals {
    fn deref_mut(&mut self) -> &mut Vec<Real> {
        &mut self.0
    }
}

impl FromIterator<Real> for Reals {
    fn from_iter<I: IntoIterator<Item = Real>>(it: I) -> Self {
        Self(it.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dzygar_world::write_hash;

    fn r(v: f64) -> Real {
        Real::new(v).unwrap()
    }

    #[test]
    fn there_is_one_zero_and_no_nan_or_infinity() {
        assert_eq!(Real::new(f64::NAN), None);
        assert_eq!(Real::new(f64::INFINITY), None);
        assert_eq!(r(-0.0).to_le_bytes(), Real::ZERO.to_le_bytes());
        assert_eq!((-Real::ZERO).to_le_bytes(), [0u8; 8]);
        assert_eq!(write_hash(&(r(-1.0) * Real::ZERO)), write_hash(&Real::ZERO));
        assert_eq!(Real::from_le_bytes((-0.0f64).to_le_bytes()), None);
        assert_eq!(Real::from_le_bytes(f64::NAN.to_le_bytes()), None);
    }

    #[test]
    fn overflow_saturates() {
        assert_eq!(Real::MAX * r(2.0), Real::MAX);
        assert_eq!(Real::MIN - Real::MAX, Real::MIN);
        assert_eq!(r(1000.0).exp(), Real::MAX);
        assert_eq!(Real::ONE / Real::ZERO, Real::MAX);
        assert_eq!(Real::ZERO.ln(), Real::MIN);
    }

    #[test]
    fn money_rounds_like_the_integer_kernel() {
        assert_eq!(r(0.125).to_cents(), Cents(13));
        assert_eq!(r(-0.125).to_cents(), Cents(-13));
        assert_eq!(Real::from_cents(Cents(123_456)).to_cents(), Cents(123_456));
        assert_eq!(Real::MAX.to_cents(), Cents(i64::MAX));
    }

    /// The exact bits are part of every decimal game's save format. If this fails after a library
    /// update, saved games would replay differently: treat it as a breaking change.
    #[test]
    fn maths_results_are_pinned_to_the_bit() {
        let mut all = Reals::default();
        for i in 1..=2_000 {
            let x = r(f64::from(i) * 0.037);
            all.extend([x.exp(), x.ln(), x.pow(r(1.7)), x.tanh(), x.sqrt()]);
        }
        let hash = write_hash(&all);
        assert_eq!(
            hash.map(|b| format!("{b:02x}")).concat(),
            "c60978982c495ec7dc0ed388c3a585e0",
            "decimal results changed"
        );
    }

    #[test]
    fn a_column_update_matches_step_by_step_and_stays_finite() {
        let mut a: Reals = (0..500).map(|i| r(f64::from(i) / 3.0)).collect();
        let want: Reals = a.iter().map(|v| *v + r(0.3) * (r(100.0) - *v)).collect();
        a.update(|v| v + 0.3 * (100.0 - v));
        assert_eq!(a, want);
        a.update(|v| v * f64::MAX * f64::MAX);
        assert!(a.iter().all(|v| v.get().is_finite()));
    }

    #[test]
    fn columns_round_trip_and_reject_damage() {
        let a: Reals = (0..1_000).map(|i| r(f64::from(i) / 7.0)).collect();
        let mut bytes = a.encode().unwrap();
        bytes.extend_from_slice(b"next");
        let (b, rest) = Reals::decode(&bytes).unwrap();
        assert_eq!(a, b);
        assert_eq!(rest, b"next");
        assert_eq!(write_hash(&a), write_hash(&b));
        assert!(Reals::decode(&bytes[..100]).is_err());
        assert!(Reals::decode(&[255, 255, 255, 255, 0]).is_err());
        bytes[4..12].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(Reals::decode(&bytes).is_err());
    }
}
