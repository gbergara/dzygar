// Loader for a game built with dzygar-wasm. Works in a page, a Web Worker and Node.
// One loaded game is one WebAssembly instance: load it again to run a second game.

const text = new TextDecoder();
const NONE = new Uint8Array(0);

/** @param {WebAssembly.Module | BufferSource} source */
export async function loadDzygar(source) {
  const made = await WebAssembly.instantiate(source, {});
  const x = (made.instance ?? made).exports;

  /** Copy bytes in. Views are made after the allocation, which may move the memory. */
  const lend = (bytes) => {
    const ptr = x.dz_lend(bytes.length);
    new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
    return ptr;
  };
  /** Copy the answer out, or throw an Error whose message is the kernel's error key. */
  const answer = (ok) => {
    const out = new Uint8Array(x.memory.buffer, x.dz_out_ptr(), x.dz_out_len()).slice();
    if (!ok) throw new Error(text.decode(out));
    return out;
  };

  return {
    start(init = NONE) {
      answer(x.dz_start(lend(init), init.length));
    },
    command(bytes) {
      answer(x.dz_command(lend(bytes), bytes.length));
    },
    advance: (ticks = 1) => answer(x.dz_advance(ticks)),
    query: (kind, args = NONE) => answer(x.dz_query(kind, lend(args), args.length)),
    save: () => answer(x.dz_save()),
    restore(init, save) {
      const a = lend(init);
      const b = lend(save);
      answer(x.dz_restore(a, init.length, b, save.length));
    },
    hash: () => Array.from(answer(x.dz_hash()), (b) => b.toString(16).padStart(2, "0")).join(""),
    tick: () => x.dz_tick(),
    memoryBytes: () => x.memory.buffer.byteLength,
  };
}
