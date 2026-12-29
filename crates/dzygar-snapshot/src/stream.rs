//! Saves in pieces, for worlds too large to copy. The bytes are exactly those of
//! [`encode_bundle`](crate::save::encode_bundle) with the raw codec, so either way of writing can be
//! read by either way of reading.
//!
//! Writing makes two passes over the world: the first computes the checksums that open the file, the
//! second hands out the content. Memory stays at one chunk plus the manifest.

use dzygar_core::GameProfile;

use crate::codec::CODEC_RAW;
use crate::save::{CHUNK_SIZE, SnapshotMeta};
use crate::{ByteReader, ByteWriter, ChunkRef, SNAPSHOT_SCHEMA, SaveManifest, SnapshotError};

/// Appends part `n` of the snapshot; `false` when there is no such part. The snapshot is
/// all parts in order. Asked twice for the same part, it must give the same bytes.
pub type Part<'a> = dyn FnMut(u32, &mut Vec<u8>) -> bool + 'a;

/// Cuts the snapshot's parts into chunks.
struct Cutter {
    pending: Vec<u8>,
    from: usize,
    part: u32,
    done: bool,
}

impl Cutter {
    fn new() -> Self {
        Self {
            pending: vec![CODEC_RAW],
            from: 0,
            part: 0,
            done: false,
        }
    }

    /// The next chunk, or `None` after the last.
    fn next(&mut self, parts: &mut Part<'_>) -> Option<&[u8]> {
        if self.pending.len() - self.from < CHUNK_SIZE && !self.done {
            self.pending.drain(..self.from);
            self.from = 0;
            while self.pending.len() < CHUNK_SIZE && !self.done {
                self.done = !parts(self.part, &mut self.pending);
                self.part += 1;
            }
        }
        let left = self.pending.len() - self.from;
        let size = left.min(CHUNK_SIZE);
        self.from += size;
        (size > 0).then(|| &self.pending[self.from - size..self.from])
    }
}

/// Writes one save piece by piece.
pub struct SaveWriter {
    head: Option<Vec<u8>>,
    manifest: SaveManifest,
    cut: Cutter,
}

impl SaveWriter {
    pub fn new(
        meta: &SnapshotMeta,
        profile: &GameProfile,
        parts: &mut Part<'_>,
    ) -> Result<Self, SnapshotError> {
        let mut cut = Cutter::new();
        let mut raw = blake3::Hasher::new();
        let mut chunks = Vec::new();
        let mut offset = 0u64;
        while let Some(chunk) = cut.next(parts) {
            // The codec byte is stored but is not part of the snapshot itself.
            raw.update(&chunk[usize::from(offset == 0)..]);
            chunks.push(ChunkRef {
                index: u32::try_from(chunks.len()).map_err(|_| SnapshotError::BadLength)?,
                offset,
                len: chunk.len() as u32,
                blake3: *blake3::hash(chunk).as_bytes(),
            });
            offset += chunk.len() as u64;
        }
        let stored = u32::try_from(offset).map_err(|_| SnapshotError::BadLength)?;
        let manifest = SaveManifest {
            save_id: meta.save_id,
            schema: SNAPSHOT_SCHEMA,
            rule_version: meta.rule_version,
            wasm_hash: meta.wasm_hash,
            pack_hash: meta.pack_hash,
            seed: meta.seed,
            tick: meta.tick,
            rev: meta.rev,
            scenario: meta.scenario,
            mode: meta.mode,
            raw_len: stored - 1,
            zstd_len: stored,
            blake3: *raw.finalize().as_bytes(),
            chunks: chunks.into_boxed_slice(),
            created_at: meta.created_at,
            updated_at: meta.updated_at,
            parent_rev: meta.parent_rev,
        };
        let mut head = ByteWriter::new();
        head.write_raw(&profile.bundle_magic);
        head.write_blob(&manifest.encode(profile))?;
        head.write_u32(manifest.chunks.len() as u32);
        Ok(Self {
            head: Some(head.into_vec()),
            manifest,
            cut: Cutter::new(),
        })
    }

    pub fn manifest(&self) -> &SaveManifest {
        &self.manifest
    }

    /// The next piece of the file, or `None` when it is complete. The world must not change between
    /// pieces.
    pub fn next(&mut self, parts: &mut Part<'_>) -> Result<Option<Vec<u8>>, SnapshotError> {
        if let Some(head) = self.head.take() {
            return Ok(Some(head));
        }
        let Some(chunk) = self.cut.next(parts) else {
            return Ok(None);
        };
        let mut w = ByteWriter::with_capacity(chunk.len() + 4);
        w.write_blob(chunk)?;
        Ok(Some(w.into_vec()))
    }
}

/// Reads one save piece by piece, checking every chunk before its content is used. Pieces may be cut
/// anywhere.
pub struct SaveReader {
    profile: GameProfile,
    manifest: Option<SaveManifest>,
    pending: Vec<u8>,
    chunk: usize,
    raw: blake3::Hasher,
}

impl SaveReader {
    pub fn new(profile: GameProfile) -> Self {
        Self {
            profile,
            manifest: None,
            pending: Vec::new(),
            chunk: 0,
            raw: blake3::Hasher::new(),
        }
    }

    /// Known once the head of the file has arrived. Check it before using any content.
    pub fn manifest(&self) -> Option<&SaveManifest> {
        self.manifest.as_ref()
    }

    /// Take a piece of the file. `check` sees the manifest once, before any content; `sink` receives
    /// verified snapshot bytes in order.
    pub fn push(
        &mut self,
        bytes: &[u8],
        check: &mut dyn FnMut(&SaveManifest) -> Result<(), SnapshotError>,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), SnapshotError>,
    ) -> Result<(), SnapshotError> {
        self.pending.extend_from_slice(bytes);
        let mut at = 0;
        if self.manifest.is_none() {
            let mut r = ByteReader::new(&self.pending);
            let magic = r.read_raw(4);
            if matches!(&magic, Ok(m) if *m != self.profile.bundle_magic) {
                return Err(SnapshotError::BadMagic);
            }
            let (Ok(_), Ok(manifest), Ok(count)) = (magic, r.read_blob(), r.read_u32()) else {
                return Ok(());
            };
            let manifest = SaveManifest::decode(manifest, &self.profile)?;
            if count as usize != manifest.chunks.len() {
                return Err(SnapshotError::Mismatch("chunk count"));
            }
            let mut offset = 0;
            for (i, c) in manifest.chunks.iter().enumerate() {
                if (c.index as usize, c.offset) != (i, offset) {
                    return Err(SnapshotError::Corrupt("chunk index"));
                }
                offset += u64::from(c.len);
            }
            check(&manifest)?;
            at = r.position();
            self.manifest = Some(manifest);
        }
        let Some(manifest) = &self.manifest else {
            return Ok(());
        };
        while let Some(want) = manifest.chunks.get(self.chunk) {
            let mut r = ByteReader::new(&self.pending[at..]);
            let Ok(len) = r.read_u32() else { break };
            if len != want.len || len == 0 {
                return Err(SnapshotError::Mismatch("chunk length"));
            }
            let Ok(data) = r.read_raw(len as usize) else {
                break;
            };
            if *blake3::hash(data).as_bytes() != want.blake3 {
                return Err(SnapshotError::ChecksumMismatch);
            }
            let content = if self.chunk == 0 {
                if data[0] != CODEC_RAW {
                    return Err(SnapshotError::UnsupportedCodec(data[0]));
                }
                &data[1..]
            } else {
                data
            };
            self.raw.update(content);
            sink(content)?;
            at += r.position();
            self.chunk += 1;
        }
        self.pending.drain(..at);
        Ok(())
    }

    /// Call after the last piece: the file must be complete and match its overall checksum.
    pub fn finish(self) -> Result<SaveManifest, SnapshotError> {
        let manifest = self.manifest.ok_or(SnapshotError::Truncated)?;
        if self.chunk < manifest.chunks.len() || !self.pending.is_empty() {
            return Err(SnapshotError::Truncated);
        }
        if *self.raw.finalize().as_bytes() != manifest.blake3 {
            return Err(SnapshotError::ChecksumMismatch);
        }
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::{encode_bundle, encode_snapshot};
    use dzygar_core::DZYGAR_DEMO_PROFILE as PROFILE;

    fn raw(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7 % 251) as u8).collect()
    }

    /// Parts of an awkward size, so chunks and parts never line up.
    fn parts(raw: &[u8]) -> impl FnMut(u32, &mut Vec<u8>) -> bool + '_ {
        |n, w| {
            let part = raw.chunks(1_009).nth(n as usize);
            part.inspect(|p| w.extend_from_slice(p)).is_some()
        }
    }

    fn streamed(raw: &[u8]) -> Vec<Vec<u8>> {
        let meta = SnapshotMeta::synthetic(1, [9; 32], 42, 10, 9);
        let mut parts = parts(raw);
        let mut w = SaveWriter::new(&meta, &PROFILE, &mut parts).unwrap();
        core::iter::from_fn(|| w.next(&mut parts).unwrap()).collect()
    }

    fn read(file: &[u8], step: usize) -> Result<Vec<u8>, SnapshotError> {
        let (mut r, mut out) = (SaveReader::new(PROFILE), Vec::new());
        for piece in file.chunks(step) {
            r.push(piece, &mut |_| Ok(()), &mut |b| {
                out.extend_from_slice(b);
                Ok(())
            })?;
        }
        r.finish().map(|_| out)
    }

    #[test]
    fn pieces_make_the_same_file_as_one_write() {
        for len in [0, 1, CHUNK_SIZE - 1, CHUNK_SIZE, CHUNK_SIZE + 1, 200_000] {
            let raw = raw(len);
            let meta = SnapshotMeta::synthetic(1, [9; 32], 42, 10, 9);
            let (manifest, chunks) = encode_snapshot(&raw, &meta, 0).unwrap();
            let whole = encode_bundle(&manifest, &chunks, &PROFILE).unwrap();
            let pieces = streamed(&raw);
            assert_eq!(pieces.concat(), whole, "{len} bytes");
            assert!(pieces[1..].iter().all(|p| p.len() <= CHUNK_SIZE + 4));
            assert_eq!(read(&whole, 777).unwrap(), raw);
            assert_eq!(read(&whole, usize::MAX).unwrap(), raw);
        }
    }

    #[test]
    fn damage_is_found_wherever_it_is() {
        let file = streamed(&raw(150_000)).concat();
        // The head's timestamps are not checksummed (nor in a whole bundle); everything else is.
        for at in [0, 5, 200, file.len() / 2, file.len() - 1] {
            let mut bad = file.clone();
            bad[at] ^= 1;
            assert!(read(&bad, 4_096).is_err(), "byte {at}");
        }
        assert!(read(&file[..file.len() - 1], 4_096).is_err());
        assert!(read(&[&file[..], b"x"].concat(), 4_096).is_err());
    }
}
