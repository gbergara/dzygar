export interface DzygarGame {
  /** Start a game from its own start message. Every method throws an Error with the kernel's error key. */
  start(init?: Uint8Array): void;
  command(bytes: Uint8Array): void;
  /** Advance days and return the encoded delta (empty if the game sends none). */
  advance(ticks?: number): Uint8Array;
  query(kind: number, args?: Uint8Array): Uint8Array;
  save(): Uint8Array;
  /** The same save in pieces of about 64 KB. Don't advance the game until the last one. */
  savePieces(): Generator<Uint8Array, void>;
  /** The same save as a stream: `game.saveStream().pipeThrough(new CompressionStream("gzip"))`. */
  saveStream(): ReadableStream<Uint8Array>;
  /** Replace the running game with a saved one. It keeps running if the save is refused. */
  restore(init: Uint8Array, save: Uint8Array): void;
  /** Restore from a stream, for example one from a `DecompressionStream`. */
  restoreStream(init: Uint8Array, stream: ReadableStream<Uint8Array>): Promise<void>;
  /** Canonical state hash, as hex. */
  hash(): string;
  /** Next day to simulate; -1 before a game starts. */
  tick(): number;
  memoryBytes(): number;
}
export function loadDzygar(source: WebAssembly.Module | BufferSource): Promise<DzygarGame>;
