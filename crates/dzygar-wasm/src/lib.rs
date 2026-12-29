//! Optional browser host: runs one [`Session`] per WebAssembly instance.
//!
//! A game implements [`WasmGame`] and calls [`export_game!`] once. `js/dzygar.mjs` is the matching
//! loader. Bytes cross the boundary in both directions and the game picks their layout, so there is
//! no binding generator and no extra JavaScript to ship.
//!
//! `unsafe` lives only in [`memory`]; the rest of the crate denies it.
#![deny(unsafe_code)]

use dzygar_bridge::Session;
use dzygar_flow::{Command, RuleSet, TickConfig};

/// What a game adds to its [`RuleSet`] to run in a browser. Errors are language-neutral keys.
pub trait WasmGame: RuleSet {
    /// Identifies the save format, and is pinned in every save. Keep it when a new build can still
    /// read old saves; change it only when it cannot. The default never blocks a restore, so
    /// `rule_version` and `pack_hash` decide.
    const SAVE_BUILD: [u8; 32] = [0; 32];

    /// Read the game's own start message: the first world and its settings.
    fn start(init: &[u8]) -> Result<(Self::World, TickConfig), &'static str>;

    /// Settings for restoring a save, from the same start message. Must not build a world.
    fn config(init: &[u8]) -> Result<TickConfig, &'static str>;

    /// Read one player command.
    fn command(bytes: &[u8]) -> Result<Command<Self::Cmd>, &'static str>;

    /// Answer a question about the world, such as the rows a screen shows.
    fn query(world: &Self::World, kind: u32, args: &[u8]) -> Result<Vec<u8>, &'static str>;
}

/// One running game plus the last answer, which stays valid until the next call.
pub struct Host<G: WasmGame> {
    session: Option<Session<G>>,
    out: Vec<u8>,
}

impl<G: WasmGame> Default for Host<G> {
    fn default() -> Self {
        Self::new()
    }
}

impl<G: WasmGame> Host<G> {
    pub const fn new() -> Self {
        Self {
            session: None,
            out: Vec::new(),
        }
    }

    pub fn out(&self) -> &[u8] {
        &self.out
    }

    /// `true` when it worked; otherwise the answer holds the error key.
    fn answer(&mut self, r: Result<Vec<u8>, &'static str>) -> bool {
        let ok = r.is_ok();
        self.out = r.unwrap_or_else(|key| key.as_bytes().to_vec());
        ok
    }

    fn live(&mut self) -> Result<&mut Session<G>, &'static str> {
        self.session.as_mut().ok_or("wasm.notStarted")
    }

    pub fn start(&mut self, init: &[u8]) -> bool {
        let r = G::start(init).map(|(world, cfg)| {
            self.session = Some(Session::new(world, cfg, G::SAVE_BUILD, 0));
            Vec::new()
        });
        self.answer(r)
    }

    pub fn command(&mut self, bytes: &[u8]) -> bool {
        let r = self
            .live()
            .and_then(|s| G::command(bytes).map(|c| s.enqueue(c)))
            .map(|()| Vec::new());
        self.answer(r)
    }

    /// Advance and answer with the encoded delta.
    pub fn advance(&mut self, ticks: u32) -> bool {
        let r = self.live().and_then(|s| {
            if ticks == 0 {
                return Ok(Vec::new());
            }
            s.advance(ticks).map(|o| o.delta).map_err(|e| e.key())
        });
        self.answer(r)
    }

    pub fn query(&mut self, kind: u32, args: &[u8]) -> bool {
        let r = self.live().and_then(|s| G::query(s.world(), kind, args));
        self.answer(r)
    }

    /// Answer with a checksummed save.
    pub fn save(&mut self) -> bool {
        let r = self
            .live()
            .and_then(|s| s.snapshot_bundle(0).map(|(b, _)| b).map_err(|e| e.key()));
        self.answer(r)
    }

    /// Replace the running game with a saved one. The running game stays if the save is refused.
    pub fn restore(&mut self, init: &[u8], save: &[u8]) -> bool {
        let r = G::config(init).and_then(|cfg| {
            let s = Session::restore_bundle(save, cfg, G::SAVE_BUILD).map_err(|e| e.key())?;
            self.session = Some(s);
            Ok(Vec::new())
        });
        self.answer(r)
    }

    /// Answer with the 16-byte state hash.
    pub fn hash(&mut self) -> bool {
        let r = self.live().map(|s| s.state_hash().to_vec());
        self.answer(r)
    }

    /// Next day to simulate, or -1 before a game starts. `f64` because JavaScript numbers are.
    pub fn tick(&self) -> f64 {
        self.session.as_ref().map_or(-1.0, |s| s.tick() as f64)
    }
}

/// Buffers shared with JavaScript. Used by [`export_game!`], not by games.
#[doc(hidden)]
#[allow(unsafe_code)]
pub mod memory {
    /// Hand `len` zeroed bytes to JavaScript. Every buffer must come back through [`take`] once.
    pub fn lend(len: usize) -> *mut u8 {
        Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
    }

    /// Take back a buffer from [`lend`].
    ///
    /// # Safety
    /// `ptr` and `len` must be exactly what one [`lend`] call returned and was given, and the
    /// buffer must not have been taken before.
    pub unsafe fn take(ptr: *mut u8, len: usize) -> Box<[u8]> {
        // SAFETY: the caller guarantees this is the box `lend` leaked, taken once.
        unsafe { Box::from_raw(core::ptr::slice_from_raw_parts_mut(ptr, len)) }
    }
}

/// Export one game. Call it once, in the game's `cdylib` crate.
#[macro_export]
macro_rules! export_game {
    ($game:ty) => {
        ::std::thread_local! {
            static DZYGAR_HOST: ::core::cell::RefCell<$crate::Host<$game>> =
                const { ::core::cell::RefCell::new($crate::Host::new()) };
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn dz_lend(len: usize) -> *mut u8 {
            $crate::memory::lend(len)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn dz_out_ptr() -> *const u8 {
            DZYGAR_HOST.with_borrow(|h| h.out().as_ptr())
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn dz_out_len() -> usize {
            DZYGAR_HOST.with_borrow(|h| h.out().len())
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn dz_tick() -> f64 {
            DZYGAR_HOST.with_borrow(|h| h.tick())
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn dz_advance(ticks: u32) -> u32 {
            DZYGAR_HOST.with_borrow_mut(|h| h.advance(ticks)) as u32
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn dz_save() -> u32 {
            DZYGAR_HOST.with_borrow_mut(|h| h.save()) as u32
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn dz_hash() -> u32 {
            DZYGAR_HOST.with_borrow_mut(|h| h.hash()) as u32
        }

        /// # Safety
        /// The buffer must come from `dz_lend` with the same length; it is freed here.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn dz_start(ptr: *mut u8, len: usize) -> u32 {
            let init = unsafe { $crate::memory::take(ptr, len) };
            DZYGAR_HOST.with_borrow_mut(|h| h.start(&init)) as u32
        }

        /// # Safety
        /// The buffer must come from `dz_lend` with the same length; it is freed here.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn dz_command(ptr: *mut u8, len: usize) -> u32 {
            let bytes = unsafe { $crate::memory::take(ptr, len) };
            DZYGAR_HOST.with_borrow_mut(|h| h.command(&bytes)) as u32
        }

        /// # Safety
        /// The buffer must come from `dz_lend` with the same length; it is freed here.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn dz_query(kind: u32, ptr: *mut u8, len: usize) -> u32 {
            let args = unsafe { $crate::memory::take(ptr, len) };
            DZYGAR_HOST.with_borrow_mut(|h| h.query(kind, &args)) as u32
        }

        /// # Safety
        /// Both buffers must come from `dz_lend` with the same lengths; they are freed here.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn dz_restore(
            init: *mut u8,
            init_len: usize,
            save: *mut u8,
            save_len: usize,
        ) -> u32 {
            let init = unsafe { $crate::memory::take(init, init_len) };
            let save = unsafe { $crate::memory::take(save, save_len) };
            DZYGAR_HOST.with_borrow_mut(|h| h.restore(&init, &save)) as u32
        }
    };
}
