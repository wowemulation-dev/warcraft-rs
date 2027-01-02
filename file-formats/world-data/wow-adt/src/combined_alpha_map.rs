use crate::McnkChunk;

/// Builder / converter that assembles multiple per-layer alpha maps into a single 64x64 RGBA
/// texture where R/G/B contain terrain layer alphas (layers 1/2/3 respectively) and A is set to
/// 255 for visibility in tools.
///
/// Internal layout: `map[y][x][channel]` with `channel` in 0..=3 (R, G, B, A).
/// Pixels are written sequentially in row-major order (y outer, x inner) for each channel, then
/// iteration proceeds to the next channel. This ordering matches the progressive ingestion of
/// alpha bytes and avoids allocating separate buffers per channel.
///
/// `fix_alpha` mode: Some ADT data omits the final row/column (providing only 63x63 values).
/// To preserve sampling semantics we duplicate the preceding pixel when we hit x==63 or y==63
/// during `set_next_alpha` writes.
pub struct CombinedAlphaMap {
    map: [[[u8; 4]; 64]; 64],
    current_x: usize,
    current_y: usize,
    current_layer: usize,
    has_big_alpha: bool,
    fix_alpha: bool,
}

impl CombinedAlphaMap {
    /// Internal helper: allocate a blank alpha map accumulator.
    /// R/G/B channels initialized to 0, A to 255.
    fn blank(has_big_alpha: bool, fix_alpha: bool) -> Self {
        let mut map = [[[0u8; 4]; 64]; 64];
        // Alpha is unused, but we set it to 255 so the image is visible when viewed in debug UI.
        map.iter_mut().for_each(|layer| layer.fill([0, 0, 0, 255]));
        Self {
            map,
            current_x: 0,
            current_y: 0,
            current_layer: 0,
            has_big_alpha,
            fix_alpha,
        }
    }

    /// Construct and fully ingest the alpha layers of `chunk`.
    pub fn new(chunk: &McnkChunk, has_big_alpha: bool, fix_alpha: bool) -> Self {
        let mut s = Self::blank(has_big_alpha, fix_alpha);
        s.ingest_chunk_layers(chunk);
        s
    }

    /// Build the combined alpha map for a chunk using its stored layer layout.
    ///
    /// Detects whether uncompressed alpha maps use the 8-bit (big) layout and
    /// applies the pre-Cataclysm 63×63 alpha fixup when required.
    #[must_use]
    pub fn for_chunk(chunk: &McnkChunk) -> Self {
        let mut has_big_alpha = false;
        if let (Some(layers), Some(mcal)) = (&chunk.layers, &chunk.alpha) {
            for (index, layer) in layers.layers.iter().enumerate().skip(1) {
                if !layer.flags.use_alpha_map() {
                    continue;
                }
                if layer.flags.alpha_map_compressed() {
                    has_big_alpha = true;
                    break;
                }
                let offset = layer.offset_in_mcal as usize;
                let next = layers
                    .layers
                    .iter()
                    .skip(index + 1)
                    .map(|next| next.offset_in_mcal as usize)
                    .filter(|&next| next > offset)
                    .min()
                    .unwrap_or(mcal.data.len());
                if next.saturating_sub(offset) >= 4096 {
                    has_big_alpha = true;
                    break;
                }
            }
        }
        let fix_alpha = !has_big_alpha && !chunk.header.flags.do_not_fix_alpha_map();
        Self::new(chunk, has_big_alpha, fix_alpha)
    }

    /// Ingest all (up to 3) alpha layers for a single ADT terrain chunk into this combined map.
    ///
    /// High-level overview:
    /// - Terrain chunks can have up to 4 texture layers; layer 0 is fully opaque and has no alpha map.
    /// - Layers 1..=3 each provide a 64x64 alpha map in one of three encodings:
    ///   * Big (8-bit) uncompressed: 4096 bytes.
    ///   * Small (4-bit) uncompressed: 2048 bytes, two pixels per byte (low nibble then high).
    ///   * RLE compressed (flag bit 9 set): variable length, Blizzard variant (row-limited runs).
    /// - `has_big_alpha` determines whether uncompressed data uses big (8-bit) or small (4-bit) form.
    /// - Each decoded layer is written into one of R, G, B channels respectively. A channel is set
    ///   to 255 for visibility in tools and is otherwise unused.
    /// - If `fix_alpha` (set at construction) is true, the source data is interpreted as 63x63 and
    ///   we synthesize the final row/column by duplicating previous pixels while writing.
    ///
    /// This method encapsulates the selection of decoding routine based on the per-layer flags
    /// and offsets stored in `McnkChunk::layers`.
    fn ingest_chunk_layers(&mut self, chunk: &McnkChunk) {
        // Get texture layers from MCLY chunk
        let Some(mcly) = &chunk.layers else {
            return; // No texture layers
        };

        // Get alpha map data from MCAL chunk
        let Some(mcal) = &chunk.alpha else {
            return; // No alpha map data
        };

        for layer in mcly.layers.iter().skip(1) {
            // Skip base layer (no alpha)
            let is_compressed = layer.flags.alpha_map_compressed();
            let offset = layer.offset_in_mcal as usize;
            if is_compressed {
                self.ingest_layer_compressed(&mcal.data, offset);
            } else if self.has_big_alpha {
                self.ingest_layer_big(&mcal.data, offset);
            } else {
                self.ingest_layer_small(&mcal.data, offset);
            }
        }
    }

    /// Ingest a full 64x64 layer of already decompressed (8-bit) alpha values.
    /// Feed already expanded 8-bit alpha bytes (exact order: left→right, top→bottom) for the
    /// current channel until we have consumed a full 64x64 plane (or input runs out).
    fn ingest_alphas(&mut self, alphas: &[u8]) {
        for &a in alphas.iter() {
            if !self.set_next_alpha(a) {
                break;
            }
        }
    }

    fn next_layer(&mut self) {
        self.current_layer += 1;
        self.current_x = 0;
        self.current_y = 0;
    }

    /// Ingest a layer stored raw as 4096 8-bit values.
    /// Ingest a raw (uncompressed) 64x64 layer containing 8-bit alpha values.
    /// Advances `offset` by 4096 on success; aborts gracefully if insufficient data remains.
    fn ingest_layer_big(&mut self, raw: &[u8], offset: usize) {
        const LAYER_SIZE: usize = 64 * 64; // 4096
        if offset + LAYER_SIZE <= raw.len() {
            self.ingest_alphas(&raw[offset..offset + LAYER_SIZE]);
        }
        self.next_layer();
    }

    /// Ingest a layer stored as 2048 bytes of two 4-bit values (low nibble first, then high nibble).
    /// Ingest a raw (uncompressed) 4-bit/pixel layer packed two pixels per byte.
    /// Each nibble is scaled (×16) to map 0..15 -> 0..240 for consistency with 8-bit layers.
    fn ingest_layer_small(&mut self, raw: &[u8], offset: usize) {
        const PACKED_SIZE: usize = 64 * 64 / 2; // 2048
        if offset + PACKED_SIZE <= raw.len() {
            for &packed in &raw[offset..offset + PACKED_SIZE] {
                if !self.set_next_alpha((packed & 0x0F) * 16) {
                    break;
                }
                if !self.set_next_alpha(((packed >> 4) & 0x0F) * 16) {
                    break;
                }
            }
        }
        self.next_layer();
    }

    /// Ingest a compressed layer using Blizzard's RLE scheme.
    /// Format per control byte (token):
    ///   bit7 = 0 -> copy, next (count) literal bytes
    ///   bit7 = 1 -> fill, next single byte is repeated (count) times
    ///   bits0..6 = count (0..127)
    /// Runs may span row boundaries - we decompress into a flat 4096-byte buffer.
    /// Corrupted data that would produce >4096 bytes is truncated; shorter output is zero-padded.
    fn ingest_layer_compressed(&mut self, raw: &[u8], mut offset: usize) {
        const TARGET: usize = 64 * 64; // 4096
        let mut output = Vec::with_capacity(TARGET);

        while output.len() < TARGET {
            if offset >= raw.len() {
                break;
            }
            let token = raw[offset];
            offset += 1;
            let mode_fill = (token & 0x80) != 0;
            let count = (token & 0x7F) as usize; // 0..127

            if count == 0 {
                continue;
            }

            if mode_fill {
                // Fill mode: repeat single value count times
                if offset >= raw.len() {
                    break;
                }
                let value = raw[offset];
                offset += 1;
                for _ in 0..count {
                    if output.len() >= TARGET {
                        break;
                    }
                    output.push(value);
                }
            } else {
                // Copy mode: copy count literal bytes
                for _ in 0..count {
                    if offset >= raw.len() || output.len() >= TARGET {
                        break;
                    }
                    let value = raw[offset];
                    offset += 1;
                    output.push(value);
                }
            }
        }

        // Pad or truncate to exactly 4096 bytes
        output.resize(TARGET, 0);
        self.ingest_alphas(&output);
        self.next_layer();
    }

    /// Directly set one channel value without advancing internal iteration state.
    fn set_alpha(&mut self, x: usize, y: usize, layer: usize, alpha: u8) {
        if y < 64 && x < 64 && layer < 4 {
            self.map[y][x][layer] = alpha;
        }
    }

    /// Get one channel value.
    fn get_alpha(&self, x: usize, y: usize, layer: usize) -> u8 {
        if y < 64 && x < 64 && layer < 4 {
            self.map[y][x][layer]
        } else {
            0
        }
    }

    /// Write the next alpha value at the current (x,y,channel) and advance the cursor.
    /// In `fix_alpha` mode we mirror the previous pixel for the last row/column to synthesize
    /// a 64x64 plane from 63x63 source data.
    fn set_next_alpha(&mut self, mut alpha: u8) -> bool {
        if self.fix_alpha {
            // If we are at the last row or column and fix_alpha is true,
            // duplicate the last value to fill the 64x64 texture
            if self.current_x == 63 {
                alpha = self.get_alpha(self.current_x - 1, self.current_y, self.current_layer);
            }
            if self.current_y == 63 {
                alpha = self.get_alpha(self.current_x, self.current_y - 1, self.current_layer);
            }
        }
        self.set_alpha(self.current_x, self.current_y, self.current_layer, alpha);
        self.advance()
    }

    /// Advance write cursor: increment x, wrap to next row.
    /// Returns false if we have filled the entire 64x64 plane.
    fn advance(&mut self) -> bool {
        self.current_x += 1;
        if self.current_x >= 64 {
            self.current_x = 0;
            self.current_y += 1;
        }
        self.current_y < 64
    }

    /// Whether the source alpha maps use the 8-bit (big) weight layout.
    #[must_use]
    pub fn has_big_alpha(&self) -> bool {
        self.has_big_alpha
    }

    /// Whether the small-alpha 63×63 edge fixup was applied.
    #[must_use]
    pub fn fix_alpha(&self) -> bool {
        self.fix_alpha
    }

    /// View underlying RGBA bytes.
    pub fn as_slice(&self) -> &[u8] {
        unsafe {
            std::slice::from_raw_parts(
                self.map.as_ptr() as *const u8,
                std::mem::size_of_val(&self.map),
            )
        }
    }
}

/// A single decoded terrain blend-layer alpha plane (`64 x 64` bytes).
pub type AlphaPlane = Vec<u8>;

/// Decoded per-layer alpha planes for a terrain chunk.
///
/// Unlike [`CombinedAlphaMap`], which packs up to three blend layers into
/// RGB channels for legacy 4-layer terrain, this keeps one independent 64x64
/// plane per blend layer so 1.60.1 chunks with up to eight MCLY records
/// (`7` blend layers) are represented without channel-packing loss.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChunkAlphaPlanes {
    /// Whether uncompressed alpha planes use 8-bit weights.
    pub has_big_alpha: bool,
    /// Whether the small-alpha 63x63 edge fixup was applied.
    pub fix_alpha: bool,
    /// One 64x64 plane per blend layer (MCLY layers `1..=7`, capped at 7).
    pub planes: Vec<AlphaPlane>,
}

fn chunk_has_big_alpha(chunk: &McnkChunk) -> bool {
    let (Some(layers), Some(mcal)) = (&chunk.layers, &chunk.alpha) else {
        return false;
    };
    for (index, layer) in layers.layers.iter().enumerate().skip(1) {
        if !layer.flags.use_alpha_map() {
            continue;
        }
        if layer.flags.alpha_map_compressed() {
            return true;
        }
        let offset = layer.offset_in_mcal as usize;
        let next = layers
            .layers
            .iter()
            .skip(index + 1)
            .map(|next| next.offset_in_mcal as usize)
            .filter(|&next| next > offset)
            .min()
            .unwrap_or(mcal.data.len());
        if next.saturating_sub(offset) >= 4096 {
            return true;
        }
    }
    false
}

fn decode_rle_plane(raw: &[u8], mut offset: usize) -> [u8; 4096] {
    let mut output = Vec::with_capacity(4096);
    while output.len() < 4096 {
        if offset >= raw.len() {
            break;
        }
        let token = raw[offset];
        offset += 1;
        let fill = token & 0x80 != 0;
        let count = usize::from(token & 0x7f);
        if count == 0 {
            continue;
        }
        if fill {
            if offset >= raw.len() {
                break;
            }
            let value = raw[offset];
            offset += 1;
            for _ in 0..count {
                if output.len() >= 4096 {
                    break;
                }
                output.push(value);
            }
        } else {
            for _ in 0..count {
                if offset >= raw.len() || output.len() >= 4096 {
                    break;
                }
                output.push(raw[offset]);
                offset += 1;
            }
        }
    }
    output.resize(4096, 0);
    let mut plane = [0u8; 4096];
    plane.copy_from_slice(&output);
    plane
}

fn decode_big_plane(raw: &[u8], offset: usize) -> [u8; 4096] {
    let mut plane = [0u8; 4096];
    if let Some(source) = raw.get(offset..offset.saturating_add(4096)) {
        plane.copy_from_slice(source);
    }
    plane
}

fn decode_small_plane(raw: &[u8], offset: usize) -> [u8; 4096] {
    let mut plane = [0u8; 4096];
    let Some(source) = raw.get(offset..offset.saturating_add(2048)) else {
        return plane;
    };
    let mut index = 0usize;
    for packed in source {
        plane[index] = (packed & 0x0f) * 16;
        plane[index + 1] = ((packed >> 4) & 0x0f) * 16;
        index += 2;
    }
    plane
}

fn apply_alpha_fixup(plane: &mut [u8; 4096]) {
    for y in 0..64 {
        for x in 0..64 {
            if x == 63 {
                plane[y * 64 + x] = plane[y * 64 + 62];
            }
            if y == 63 {
                plane[y * 64 + x] = plane[62 * 64 + x];
            }
        }
    }
}

impl ChunkAlphaPlanes {
    /// Decode all blend-layer alpha planes for `chunk` (up to seven).
    ///
    /// Uses the same RLE/big/small decoding and 63x63 edge fixup rules as
    /// [`CombinedAlphaMap::for_chunk`].
    #[must_use]
    pub fn for_chunk(chunk: &McnkChunk) -> Self {
        let has_big_alpha = chunk_has_big_alpha(chunk);
        let fix_alpha = !has_big_alpha && !chunk.header.flags.do_not_fix_alpha_map();
        let (Some(layers), Some(mcal)) = (&chunk.layers, &chunk.alpha) else {
            return Self {
                has_big_alpha,
                fix_alpha,
                planes: Vec::new(),
            };
        };
        let mut planes = Vec::new();
        for layer in layers.layers.iter().skip(1).take(7) {
            let offset = layer.offset_in_mcal as usize;
            let mut plane = if layer.flags.alpha_map_compressed() {
                decode_rle_plane(&mcal.data, offset)
            } else if has_big_alpha {
                decode_big_plane(&mcal.data, offset)
            } else {
                decode_small_plane(&mcal.data, offset)
            };
            if fix_alpha {
                apply_alpha_fixup(&mut plane);
            }
            planes.push(plane.to_vec());
        }
        Self {
            has_big_alpha,
            fix_alpha,
            planes,
        }
    }

    /// Number of decoded blend-layer planes (`MCLY` layers `1..`).
    #[must_use]
    pub fn layer_count(&self) -> usize {
        self.planes.len()
    }
}

// Tests for CombinedAlphaMap are integrated into the main mcal.rs tests.
// The RLE decompression algorithm is thoroughly tested in:
//   - file-formats/world-data/wow-adt/src/chunks/mcnk/mcal.rs
// The layer flags (compression bit) are tested in:
//   - file-formats/world-data/wow-adt/src/chunks/mcnk/mcly.rs

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::{McalChunk, MclyChunk, MclyFlags, MclyLayer};

    #[test]
    fn for_chunk_detects_big_alpha_layout() {
        let chunk = McnkChunk {
            layers: Some(MclyChunk {
                layers: vec![
                    MclyLayer::default(),
                    MclyLayer {
                        flags: MclyFlags { value: 0x100 },
                        ..MclyLayer::default()
                    },
                ],
            }),
            alpha: Some(McalChunk::new(vec![128; 4096])),
            ..Default::default()
        };
        let combined = CombinedAlphaMap::for_chunk(&chunk);
        assert!(combined.has_big_alpha());
        assert!(!combined.fix_alpha());
        assert_eq!(&combined.as_slice()[..4], &[128, 0, 0, 255]);
    }
    #[test]
    fn chunk_alpha_planes_decodes_seven_blend_layers() {
        let mut data = vec![0u8; 7 * 4096];
        for layer in 0..7 {
            let value = (layer as u8 + 1) * 32;
            data[layer * 4096..(layer + 1) * 4096].fill(value);
        }
        let layers = (0..8)
            .map(|index| {
                if index == 0 {
                    MclyLayer::default()
                } else {
                    MclyLayer {
                        texture_id: index as u32,
                        flags: MclyFlags { value: 0x100 },
                        offset_in_mcal: ((index - 1) * 4096) as u32,
                        effect_id: 0,
                    }
                }
            })
            .collect();
        let chunk = McnkChunk {
            layers: Some(MclyChunk { layers }),
            alpha: Some(McalChunk::new(data)),
            ..Default::default()
        };
        let planes = ChunkAlphaPlanes::for_chunk(&chunk);
        assert!(planes.has_big_alpha);
        assert!(!planes.fix_alpha);
        assert_eq!(planes.layer_count(), 7);
        for (index, plane) in planes.planes.iter().enumerate() {
            assert_eq!(plane.len(), 4096);
            assert!(plane.iter().all(|&value| value == (index as u8 + 1) * 32));
        }
    }

    #[test]
    fn chunk_alpha_planes_handles_small_alpha_fixup() {
        let mut data = vec![0u8; 2048];
        // 64x64 nibbles: mostly value 1, last row/column ignored by fixup.
        data.fill(0x11);
        let layers = vec![
            MclyLayer::default(),
            MclyLayer {
                texture_id: 1,
                flags: MclyFlags { value: 0x100 },
                offset_in_mcal: 0,
                effect_id: 0,
            },
        ];
        let chunk = McnkChunk {
            layers: Some(MclyChunk { layers }),
            alpha: Some(McalChunk::new(data)),
            ..Default::default()
        };
        let planes = ChunkAlphaPlanes::for_chunk(&chunk);
        assert!(!planes.has_big_alpha);
        assert!(planes.fix_alpha);
        assert_eq!(planes.layer_count(), 1);
        assert!(planes.planes[0].iter().all(|&value| value == 16));
    }
}
