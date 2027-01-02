use crate::{
    Result,
    chunks::m2_track::{M2CompQuat, M2Track, M2TrackQuat, M2TrackVec3},
    common::{C3Vector, M2Array, M2Parse, read_array},
    io_ext::ReadExt,
};
use std::io::{Read, Seek, SeekFrom};

/// Resolver for M2Track animation data
/// This loads the actual keyframe data from M2Array offsets
pub struct M2TrackResolver;

impl M2TrackResolver {
    /// Resolve timestamp data for a track
    pub fn resolve_timestamps<R: Read + Seek>(
        reader: &mut R,
        track: &M2Track<impl Clone>,
    ) -> Result<Vec<u32>> {
        if track.timestamps.is_empty() {
            return Ok(Vec::new());
        }

        read_array(reader, &track.timestamps, |r| Ok(r.read_u32_le()?))
    }

    /// Resolve Vec3 track values (translation/scale)
    pub fn resolve_vec3_values<R: Read + Seek>(
        reader: &mut R,
        track: &M2TrackVec3,
    ) -> Result<Vec<C3Vector>> {
        if track.values.is_empty() {
            return Ok(Vec::new());
        }

        read_array(reader, &track.values, |r| C3Vector::parse(r))
    }

    /// Resolve quaternion track values (rotation)
    pub fn resolve_quat_values<R: Read + Seek>(
        reader: &mut R,
        track: &M2TrackQuat,
    ) -> Result<Vec<M2CompQuat>> {
        if track.values.is_empty() {
            return Ok(Vec::new());
        }

        read_array(reader, &track.values, |r| M2CompQuat::parse(r))
    }

    /// Resolve range data for pre-WotLK tracks
    /// Ranges are stored as pairs of u32 values (start, end)
    pub fn resolve_ranges<R: Read + Seek>(
        reader: &mut R,
        track: &M2Track<impl Clone>,
    ) -> Result<Option<Vec<u32>>> {
        if let Some(ref ranges) = track.ranges {
            if ranges.is_empty() {
                return Ok(Some(Vec::new()));
            }

            // Each range is a (first, last) pair; M2Array.count counts ranges,
            // not individual u32 values.
            reader.seek(SeekFrom::Start(ranges.offset as u64))?;
            let mut range_data = Vec::with_capacity(ranges.count as usize * 2);
            for _ in 0..ranges.count {
                range_data.push(reader.read_u32_le()?);
                range_data.push(reader.read_u32_le()?);
            }

            Ok(Some(range_data))
        } else {
            Ok(None)
        }
    }

    /// Read the outer M2Array-of-M2Array headers used by WotLK+ tracks.
    fn read_nested_headers<T, R: Read + Seek>(
        reader: &mut R,
        outer: &M2Array<T>,
    ) -> Result<Vec<M2Array<T>>> {
        if outer.is_empty() {
            return Ok(Vec::new());
        }
        reader.seek(SeekFrom::Start(outer.offset as u64))?;
        let mut headers = Vec::with_capacity(outer.count as usize);
        for _ in 0..outer.count {
            headers.push(M2Array::<T>::parse(reader)?);
        }
        Ok(headers)
    }

    /// Resolve per-sequence timestamp arrays from a nested `M2Array<M2Array<u32>>`.
    pub fn resolve_nested_timestamps_array<R: Read + Seek>(
        reader: &mut R,
        timestamps: &M2Array<u32>,
    ) -> Result<Vec<Vec<u32>>> {
        let headers = Self::read_nested_headers(reader, timestamps)?;
        let mut result = Vec::with_capacity(headers.len());
        for header in headers {
            if header.is_empty() || header.offset == 0 {
                result.push(Vec::new());
                continue;
            }
            reader.seek(SeekFrom::Start(header.offset as u64))?;
            let mut values = Vec::with_capacity(header.count as usize);
            for _ in 0..header.count {
                values.push(reader.read_u32_le()?);
            }
            result.push(values);
        }
        Ok(result)
    }

    /// Resolve per-sequence value arrays from a nested `M2Array<M2Array<T>>`.
    pub fn resolve_nested_values<T: M2Parse, R: Read + Seek>(
        reader: &mut R,
        outer: &M2Array<T>,
    ) -> Result<Vec<Vec<T>>> {
        let headers = Self::read_nested_headers(reader, outer)?;
        let mut result = Vec::with_capacity(headers.len());
        for header in headers {
            if header.is_empty() || header.offset == 0 {
                result.push(Vec::new());
                continue;
            }
            reader.seek(SeekFrom::Start(header.offset as u64))?;
            let mut values = Vec::with_capacity(header.count as usize);
            for _ in 0..header.count {
                values.push(T::parse(reader)?);
            }
            result.push(values);
        }
        Ok(result)
    }

    /// Resolve per-sequence timestamp arrays for a WotLK+ nested track.
    pub fn resolve_nested_timestamps<R: Read + Seek>(
        reader: &mut R,
        track: &M2Track<impl Clone>,
    ) -> Result<Vec<Vec<u32>>> {
        Self::resolve_nested_timestamps_array(reader, &track.timestamps)
    }

    /// Resolve per-sequence Vec3 value arrays for a WotLK+ nested track.
    pub fn resolve_nested_vec3_values<R: Read + Seek>(
        reader: &mut R,
        track: &M2TrackVec3,
    ) -> Result<Vec<Vec<C3Vector>>> {
        let headers = Self::read_nested_headers(reader, &track.values)?;
        let mut result = Vec::with_capacity(headers.len());
        for header in headers {
            if header.is_empty() || header.offset == 0 {
                result.push(Vec::new());
                continue;
            }
            reader.seek(SeekFrom::Start(header.offset as u64))?;
            let mut values = Vec::with_capacity(header.count as usize);
            for _ in 0..header.count {
                values.push(C3Vector::parse(reader)?);
            }
            result.push(values);
        }
        Ok(result)
    }

    /// Resolve per-sequence quaternion value arrays for a WotLK+ nested track.
    pub fn resolve_nested_quat_values<R: Read + Seek>(
        reader: &mut R,
        track: &M2TrackQuat,
    ) -> Result<Vec<Vec<M2CompQuat>>> {
        let headers = Self::read_nested_headers(reader, &track.values)?;
        let mut result = Vec::with_capacity(headers.len());
        for header in headers {
            if header.is_empty() || header.offset == 0 {
                result.push(Vec::new());
                continue;
            }
            reader.seek(SeekFrom::Start(header.offset as u64))?;
            let mut values = Vec::with_capacity(header.count as usize);
            for _ in 0..header.count {
                values.push(M2CompQuat::parse(reader)?);
            }
            result.push(values);
        }
        Ok(result)
    }
}

// Type aliases to reduce complexity
type Vec3TrackData = (Vec<u32>, Vec<C3Vector>, Option<Vec<u32>>);
type QuatTrackData = (Vec<u32>, Vec<M2CompQuat>, Option<Vec<u32>>);

/// Extension trait for M2TrackVec3 to resolve animation data
pub trait M2TrackVec3Ext {
    /// Load the actual animation data from the file
    fn resolve_data<R: Read + Seek>(&self, reader: &mut R) -> Result<Vec3TrackData>;
}

impl M2TrackVec3Ext for M2TrackVec3 {
    fn resolve_data<R: Read + Seek>(&self, reader: &mut R) -> Result<Vec3TrackData> {
        let timestamps = M2TrackResolver::resolve_timestamps(reader, self)?;
        let values = M2TrackResolver::resolve_vec3_values(reader, self)?;
        let ranges = M2TrackResolver::resolve_ranges(reader, self)?;
        Ok((timestamps, values, ranges))
    }
}

/// Extension trait for M2TrackQuat to resolve animation data  
pub trait M2TrackQuatExt {
    /// Load the actual animation data from the file
    fn resolve_data<R: Read + Seek>(&self, reader: &mut R) -> Result<QuatTrackData>;
}

impl M2TrackQuatExt for M2TrackQuat {
    fn resolve_data<R: Read + Seek>(&self, reader: &mut R) -> Result<QuatTrackData> {
        let timestamps = M2TrackResolver::resolve_timestamps(reader, self)?;
        let values = M2TrackResolver::resolve_quat_values(reader, self)?;
        let ranges = M2TrackResolver::resolve_ranges(reader, self)?;
        Ok((timestamps, values, ranges))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::m2_track::M2TrackBase;
    use crate::common::M2Array;
    use std::io::Cursor;

    #[test]
    fn test_resolve_empty_track() {
        let track = M2TrackVec3 {
            base: M2TrackBase {
                interpolation_type: crate::chunks::animation::M2InterpolationType::None,
                global_sequence: 0xFFFF,
            },
            ranges: None,
            timestamps: M2Array::new(0, 0),
            values: M2Array::new(0, 0),
        };

        let data = vec![0u8; 100];
        let mut cursor = Cursor::new(data);

        let (timestamps, values, ranges) = track.resolve_data(&mut cursor).unwrap();
        assert!(timestamps.is_empty());
        assert!(values.is_empty());
        assert_eq!(ranges, None);
    }

    #[test]
    fn test_resolve_nested_wotlk_track() {
        let mut data = vec![0u8; 0x500];
        let put_u32 = |data: &mut Vec<u8>, offset: usize, value: u32| {
            data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        };
        let put_f32 = |data: &mut Vec<u8>, offset: usize, value: f32| {
            data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        };

        // Track header points at outer array of two M2Array headers each.
        let track = M2TrackVec3 {
            base: M2TrackBase {
                interpolation_type: crate::chunks::animation::M2InterpolationType::Linear,
                global_sequence: 0xFFFF,
            },
            ranges: None,
            timestamps: M2Array::new(2, 0x100),
            values: M2Array::new(2, 0x140),
        };

        // Outer timestamp headers: seq0 -> 2 timestamps at 0x180, seq1 -> 1 at 0x1A0
        put_u32(&mut data, 0x100, 2);
        put_u32(&mut data, 0x104, 0x180);
        put_u32(&mut data, 0x108, 1);
        put_u32(&mut data, 0x10C, 0x1A0);
        put_u32(&mut data, 0x180, 10);
        put_u32(&mut data, 0x184, 20);
        put_u32(&mut data, 0x1A0, 30);

        // Outer value headers: seq0 -> 2 vectors at 0x1C0, seq1 -> 1 at 0x200
        put_u32(&mut data, 0x140, 2);
        put_u32(&mut data, 0x144, 0x1C0);
        put_u32(&mut data, 0x148, 1);
        put_u32(&mut data, 0x14C, 0x200);
        put_f32(&mut data, 0x1C0, 1.0);
        put_f32(&mut data, 0x1C4, 2.0);
        put_f32(&mut data, 0x1C8, 3.0);
        put_f32(&mut data, 0x1CC, 4.0);
        put_f32(&mut data, 0x1D0, 5.0);
        put_f32(&mut data, 0x1D4, 6.0);
        put_f32(&mut data, 0x200, 7.0);
        put_f32(&mut data, 0x204, 8.0);
        put_f32(&mut data, 0x208, 9.0);

        let mut cursor = Cursor::new(data);
        let timestamps = M2TrackResolver::resolve_nested_timestamps(&mut cursor, &track).unwrap();
        assert_eq!(timestamps, vec![vec![10, 20], vec![30]]);

        let values = M2TrackResolver::resolve_nested_vec3_values(&mut cursor, &track).unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!(values[0].len(), 2);
        assert_eq!(values[0][1].x, 4.0);
        assert_eq!(values[1][0].z, 9.0);
    }

    #[test]
    fn test_resolve_track_with_data() {
        // Create test data with timestamps and values
        let mut data = vec![0u8; 1000];

        // Write timestamps at offset 100 (3 timestamps)
        let timestamp_offset = 100;
        data[timestamp_offset..timestamp_offset + 4].copy_from_slice(&10u32.to_le_bytes());
        data[timestamp_offset + 4..timestamp_offset + 8].copy_from_slice(&20u32.to_le_bytes());
        data[timestamp_offset + 8..timestamp_offset + 12].copy_from_slice(&30u32.to_le_bytes());

        // Write Vec3 values at offset 200 (3 vectors)
        let value_offset = 200;
        data[value_offset..value_offset + 4].copy_from_slice(&1.0f32.to_le_bytes());
        data[value_offset + 4..value_offset + 8].copy_from_slice(&2.0f32.to_le_bytes());
        data[value_offset + 8..value_offset + 12].copy_from_slice(&3.0f32.to_le_bytes());

        data[value_offset + 12..value_offset + 16].copy_from_slice(&4.0f32.to_le_bytes());
        data[value_offset + 16..value_offset + 20].copy_from_slice(&5.0f32.to_le_bytes());
        data[value_offset + 20..value_offset + 24].copy_from_slice(&6.0f32.to_le_bytes());

        data[value_offset + 24..value_offset + 28].copy_from_slice(&7.0f32.to_le_bytes());
        data[value_offset + 28..value_offset + 32].copy_from_slice(&8.0f32.to_le_bytes());
        data[value_offset + 32..value_offset + 36].copy_from_slice(&9.0f32.to_le_bytes());

        let track = M2TrackVec3 {
            base: M2TrackBase {
                interpolation_type: crate::chunks::animation::M2InterpolationType::None,
                global_sequence: 0xFFFF,
            },
            ranges: None,
            timestamps: M2Array::new(3, timestamp_offset as u32),
            values: M2Array::new(3, value_offset as u32),
        };

        let mut cursor = Cursor::new(data);
        let (timestamps, values, _ranges) = track.resolve_data(&mut cursor).unwrap();

        assert_eq!(timestamps, vec![10, 20, 30]);
        assert_eq!(values.len(), 3);
        assert_eq!(
            values[0],
            C3Vector {
                x: 1.0,
                y: 2.0,
                z: 3.0
            }
        );
        assert_eq!(
            values[1],
            C3Vector {
                x: 4.0,
                y: 5.0,
                z: 6.0
            }
        );
        assert_eq!(
            values[2],
            C3Vector {
                x: 7.0,
                y: 8.0,
                z: 9.0
            }
        );
    }

    #[test]
    fn test_resolve_ranges_reads_first_last_pairs() {
        let mut data = vec![0u8; 64];
        let range_offset = 16usize;
        for (i, value) in [0u32, 2, 4, 6].into_iter().enumerate() {
            data[range_offset + i * 4..range_offset + i * 4 + 4]
                .copy_from_slice(&value.to_le_bytes());
        }
        let track = M2TrackVec3 {
            base: M2TrackBase {
                interpolation_type: crate::chunks::animation::M2InterpolationType::Linear,
                global_sequence: 0xFFFF,
            },
            ranges: Some(M2Array::new(2, range_offset as u32)),
            timestamps: M2Array::new(0, 0),
            values: M2Array::new(0, 0),
        };

        let mut cursor = Cursor::new(data);
        let ranges = M2TrackResolver::resolve_ranges(&mut cursor, &track)
            .unwrap()
            .unwrap();
        assert_eq!(ranges, vec![0, 2, 4, 6]);
    }
}
