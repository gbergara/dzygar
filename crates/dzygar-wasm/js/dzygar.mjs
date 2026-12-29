// Loader for a game built with dzygar-wasm. Works in a page, a Web Worker and Node.
// One loaded game is one WebAssembly instance: load it again to run a second game.

const text = new TextDecoder();
const NONE = new Uint8Array(0);
const PIECE = 65536;

const join = (pieces) => {
  const all = new Uint8Array(pieces.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of pieces) {
    all.set(p, at);
    at += p.length;
  }
  return all;
};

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

  const feed = (piece) => answer(x.dz_restore_piece(lend(piece), piece.length));

  return {
    start(init = NONE) {
      answer(x.dz_start(lend(init), init.length));
    },
    command(bytes) {
      answer(x.dz_command(lend(bytes), bytes.length));
    },
    advance: (ticks = 1) => answer(x.dz_advance(ticks)),
    query: (kind, args = NONE) => answer(x.dz_query(kind, lend(args), args.length)),
    *savePieces() {
      for (let first = 1; ; first = 0) {
        const piece = answer(x.dz_save(first));
        if (!piece.length) return;
        yield piece;
      }
    },
    save() {
      return join([...this.savePieces()]);
    },
    saveStream() {
      const pieces = this.savePieces();
      return new ReadableStream(
        {
          pull(to) {
            const { value, done } = pieces.next();
            if (done) to.close();
            else to.enqueue(value);
          },
        },
        { highWaterMark: 0 },
      );
    },
    restore(init, save) {
      answer(x.dz_restore_start(lend(init), init.length));
      for (let at = 0; at < save.length; at += PIECE) feed(save.subarray(at, at + PIECE));
      answer(x.dz_restore_done());
    },
    async restoreStream(init, stream) {
      answer(x.dz_restore_start(lend(init), init.length));
      const from = stream.getReader();
      for (let r = await from.read(); !r.done; r = await from.read()) feed(r.value);
      answer(x.dz_restore_done());
    },
    hash: () => Array.from(answer(x.dz_hash()), (b) => b.toString(16).padStart(2, "0")).join(""),
    tick: () => x.dz_tick(),
    memoryBytes: () => x.memory.buffer.byteLength,
  };
}
