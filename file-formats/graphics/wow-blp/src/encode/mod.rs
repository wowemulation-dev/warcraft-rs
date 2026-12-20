/// Error types for BLP encoding operations
pub mod error;
mod primitives;

use super::types::*;
use crate::path::make_mipmap_path;
use error::Error;
use log::*;
use primitives::push_le_u32;
use std::iter::zip;
use std::path::Path;

/// BLP file bytes with vector of external mipmaps encoded
pub struct BlpWithMipmaps {
    /// The main BLP file data
    pub blp_bytes: Vec<u8>,
    /// External mipmap data (for BLP0 format)
    pub blp_mipmaps: Vec<Vec<u8>>,
}

/// Save given BLP image to given path. For BLP0 it will create mipmaps
/// in the save directory with names like `<root_name>.b<num bitmap>`
pub fn save_blp<Q>(image: &BlpImage, path: Q) -> Result<(), Error>
where
    Q: AsRef<Path>,
{
    let BlpWithMipmaps {
        blp_bytes,
        blp_mipmaps,
    } = encode_blp_with_external(image)?;
    std::fs::write(&path, blp_bytes).map_err(|e| Error::FileSystem(path.as_ref().to_owned(), e))?;
    if !blp_mipmaps.is_empty() {
        for (i, image) in blp_mipmaps.iter().enumerate() {
            let mipmap_path = make_mipmap_path(&path, i)
                .ok_or_else(|| Error::FileNameInvalid(path.as_ref().to_owned()))?;
            std::fs::write(&mipmap_path, image)
                .map_err(|e| Error::FileSystem(mipmap_path.to_owned(), e))?;
        }
    }
    Ok(())
}

/// Encode BLP0 with external mipmaps
pub fn encode_blp0(image: &BlpImage) -> Result<BlpWithMipmaps, Error> {
    encode_blp_with_external(image)
}

fn validate_encoded_blp(image: &BlpImage, bytes: &[u8]) -> Result<(), Error> {
    let reparsed = crate::parser::parse_blp(bytes).map_err(|error| {
        Error::ValidationFailed(format!("encoded BLP failed to reparse: {error}"))
    })?;
    if reparsed != *image {
        if reparsed.header != image.header {
            return Err(Error::ValidationFailed(format!(
                "encoded BLP header changed after reparse: {:?} != {:?}",
                reparsed.header, image.header
            )));
        }
        return Err(Error::ValidationFailed(format!(
            "encoded BLP content changed after reparse: {:?} != {:?}",
            reparsed.content, image.content
        )));
    }
    Ok(())
}

/// Encode BLP1 or BLP2 into bytes after validating the encoded output by
/// reparsing it. BLP0 files with external mipmaps use the low-level
/// [`encode_blp0`] path because their mipmap data lives outside the main file.
pub fn encode_blp(image: &BlpImage) -> Result<Vec<u8>, Error> {
    let res = encode_blp_with_external(image)?;
    if res.blp_mipmaps.is_empty() {
        validate_encoded_blp(image, &res.blp_bytes)?;
    }
    Ok(res.blp_bytes)
}

/// Checked BLP encoding: rejects outputs that cannot be validated in memory or
/// that change after reparsing.
pub fn encode_blp_checked(image: &BlpImage) -> Result<Vec<u8>, Error> {
    let res = encode_blp_with_external(image)?;
    if !res.blp_mipmaps.is_empty() {
        return Err(Error::ValidationFailed(
            "BLP0 external mipmaps are not supported by the in-memory reparse gate".to_string(),
        ));
    }
    validate_encoded_blp(image, &res.blp_bytes)?;
    Ok(res.blp_bytes)
}

fn encode_blp_with_external(image: &BlpImage) -> Result<BlpWithMipmaps, Error> {
    let mut output = vec![];
    let mut mipmaps = vec![];
    trace!("Encode header");
    encode_header(&image.header, &mut output)?;
    trace!("Encode content");
    encode_content(&image.header, &image.content, &mut output, &mut mipmaps)?;
    Ok(BlpWithMipmaps {
        blp_bytes: output,
        blp_mipmaps: mipmaps,
    })
}

fn encode_header(header: &BlpHeader, output: &mut Vec<u8>) -> Result<(), Error> {
    output.extend(header.version.to_magic());
    push_le_u32(header.content.into(), output);
    match header.flags {
        BlpFlags::Old { alpha_bits, .. } => {
            push_le_u32(alpha_bits, output);
        }
        BlpFlags::Blp2 {
            compression,
            alpha_bits,
            alpha_type,
            has_mipmaps,
        } => {
            output.push(compression.into());
            output.push(alpha_bits);
            output.push(alpha_type.into());
            output.push(has_mipmaps);
        }
    }

    if header.width > BLP_MAX_WIDTH {
        return Err(Error::WidthTooHigh(header.width));
    }
    push_le_u32(header.width, output);
    if header.height > BLP_MAX_HEIGHT {
        return Err(Error::WidthTooHigh(header.height));
    }
    push_le_u32(header.height, output);

    if let BlpFlags::Old {
        extra, has_mipmaps, ..
    } = header.flags
    {
        push_le_u32(extra, output);
        push_le_u32(has_mipmaps, output);
    }

    match header.mipmap_locator {
        MipmapLocator::Internal { offsets, sizes } => {
            for offset in offsets {
                push_le_u32(offset, output);
            }
            for size in sizes {
                push_le_u32(size, output);
            }
        }
        MipmapLocator::External => {
            if header.version > BlpVersion::Blp0 {
                error!("External mipmaps are not supported for versions higher than BLP0!");
                return Err(Error::ExternalMipmapsNotSupported(header.version));
            }
        }
    }
    Ok(())
}

fn encode_content(
    header: &BlpHeader,
    content: &BlpContent,
    output: &mut Vec<u8>,
    mipmaps: &mut Vec<Vec<u8>>,
) -> Result<(), Error> {
    match content {
        BlpContent::Jpeg(jpeg_content) => encode_jpeg(header, jpeg_content, output, mipmaps),
        BlpContent::Raw1(raw1_content) => encode_raw1(header, raw1_content, output, mipmaps),
        BlpContent::Raw3(raw3_content) => encode_raw3(header, raw3_content, output, mipmaps),
        BlpContent::Dxt1(dxt1_content) => {
            encode_dxtn(header, &dxt1_content.cmap, &dxt1_content.images, output)
        }
        BlpContent::Dxt3(dxt3_content) => {
            encode_dxtn(header, &dxt3_content.cmap, &dxt3_content.images, output)
        }
        BlpContent::Dxt5(dxt5_content) => {
            encode_dxtn(header, &dxt5_content.cmap, &dxt5_content.images, output)
        }
    }
}

/// Append mipmap bytes at the header-declared offset.
///
/// Some BLP files (notably BLP1) repeat the same offset/size for all mipmap
/// slots when only the base image is stored. Those duplicate entries point at
/// already-written bytes. Accept an existing identical range and only append
/// the not-yet-written tail; reject genuine overlaps with different contents.
fn write_mipmap_at(
    output: &mut Vec<u8>,
    offset: usize,
    declared_size: usize,
    bytes: &[u8],
    mipmap: usize,
) -> Result<(), Error> {
    if bytes.len() > declared_size {
        return Err(Error::InvalidMipmapSize {
            mipmap,
            in_header: declared_size,
            actual: bytes.len(),
        });
    }

    if offset > output.len() {
        output.resize(offset, 0);
    }

    if offset == output.len() {
        output.extend_from_slice(bytes);
    } else {
        let end = offset + bytes.len();
        let overlap_end = end.min(output.len());
        let overlap_len = overlap_end - offset;
        if output[offset..overlap_end] != bytes[..overlap_len] {
            return Err(Error::InvalidOffset {
                mipmap,
                offset,
                filled: output.len(),
            });
        }
        output.extend_from_slice(&bytes[overlap_len..]);
    }

    // The header's declared size is what bounded readers validate against.
    let declared_end = offset + declared_size;
    if output.len() < declared_end {
        output.resize(declared_end, 0);
    }
    Ok(())
}

fn encode_jpeg(
    header: &BlpHeader,
    content: &BlpJpeg,
    output: &mut Vec<u8>,
    mipmaps: &mut Vec<Vec<u8>>,
) -> Result<(), Error> {
    // To produce identical files, reproducting bug that leads to leave 2 bytes
    // of header uncovered by length
    push_le_u32((content.header.len() - 2) as u32, output);
    output.extend(content.header.iter());

    match header.mipmap_locator {
        MipmapLocator::External => {
            for image in content.images.iter() {
                mipmaps.push(image.clone())
            }
        }
        MipmapLocator::Internal { offsets, sizes } => {
            let mut pairs: Vec<(u32, u32)> = zip(offsets, sizes)
                .take(header.mipmaps_count() + 1)
                .filter(|(_, size)| *size > 0)
                .collect();
            pairs.sort_unstable_by(|a, b| a.0.partial_cmp(&b.0).expect("number cmp"));

            trace!(
                "Mipmaps ordered: {:?}, images count: {}",
                pairs,
                content.images.len()
            );
            for (i, ((offset, size), image)) in zip(pairs, content.images.iter()).enumerate() {
                trace!("Writing mipmap {i}");
                write_mipmap_at(output, offset as usize, size as usize, image, i)?;
            }
        }
    }
    Ok(())
}

fn encode_raw<T, F>(
    header: &BlpHeader,
    cmap: &[u32],
    images: &[T],
    mut encoder: F,
    output: &mut Vec<u8>,
    mipmaps: &mut Vec<Vec<u8>>,
) -> Result<(), Error>
where
    F: FnMut(&T, &mut Vec<u8>),
{
    trace!("Header: {header:?}");

    for c in cmap.iter() {
        push_le_u32(*c, output);
    }

    match header.mipmap_locator {
        MipmapLocator::External => {
            for image in images.iter() {
                let mut image_bytes = vec![];
                encoder(image, &mut image_bytes);
                mipmaps.push(image_bytes);
            }
        }
        MipmapLocator::Internal { offsets, sizes } => {
            let mut pairs: Vec<(u32, u32)> = zip(offsets, sizes)
                .take(header.mipmaps_count() + 1)
                .filter(|(_, size)| *size > 0)
                .collect();
            pairs.sort_unstable_by(|a, b| a.0.partial_cmp(&b.0).expect("number cmp"));

            trace!(
                "Mipmaps ordered: {:?}, images count: {}",
                pairs,
                images.len()
            );
            for (i, ((offset, size), image)) in zip(pairs, images.iter()).enumerate() {
                trace!("Writing mipmap {i}");
                let mut image_bytes = vec![];
                encoder(image, &mut image_bytes);
                write_mipmap_at(output, offset as usize, size as usize, &image_bytes, i)?;
            }
        }
    }
    Ok(())
}

fn encode_raw1(
    header: &BlpHeader,
    content: &BlpRaw1,
    output: &mut Vec<u8>,
    mipmaps: &mut Vec<Vec<u8>>,
) -> Result<(), Error> {
    encode_raw(
        header,
        &content.cmap,
        &content.images,
        encode_raw1_image,
        output,
        mipmaps,
    )
}

fn encode_raw3(
    header: &BlpHeader,
    content: &BlpRaw3,
    output: &mut Vec<u8>,
    mipmaps: &mut Vec<Vec<u8>>,
) -> Result<(), Error> {
    encode_raw(
        header,
        &content.cmap,
        &content.images,
        encode_raw3_image,
        output,
        mipmaps,
    )
}

fn encode_raw1_image(image: &Raw1Image, output: &mut Vec<u8>) {
    output.extend(image.indexed_rgb.iter());
    output.extend(image.indexed_alpha.iter());
}

fn encode_raw3_image(image: &Raw3Image, output: &mut Vec<u8>) {
    for pixel in image.pixels.iter() {
        push_le_u32(*pixel, output);
    }
}

fn encode_dxtn(
    header: &BlpHeader,
    cmap: &[u32],
    images: &[DxtnImage],
    output: &mut Vec<u8>,
) -> Result<(), Error> {
    trace!("Header: {header:?}");
    for color in cmap.iter() {
        push_le_u32(*color, output);
    }
    let (offsets, sizes) = if let MipmapLocator::Internal { offsets, sizes } = header.mipmap_locator
    {
        (offsets, sizes)
    } else {
        return Err(Error::ExternalMipmapsNotSupported(BlpVersion::Blp2));
    };

    let mut pairs: Vec<(u32, u32)> = zip(offsets, sizes)
        .take(header.mipmaps_count() + 1)
        .filter(|(_, size)| *size > 0)
        .collect();
    pairs.sort_unstable_by(|a, b| a.0.partial_cmp(&b.0).expect("number cmp"));

    trace!(
        "Mipmaps ordered: {:?}, images count: {}",
        pairs,
        images.len()
    );

    for (i, ((offset, size), image)) in zip(pairs, images.iter()).enumerate() {
        trace!("Writing mipmap {i}");
        write_mipmap_at(output, offset as usize, size as usize, &image.content, i)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sorting() {
        let offsets = vec![356, 123, 567, 421];
        let sizes = vec![1, 2, 3, 4];
        let mut pairs: Vec<(u32, u32)> = zip(offsets, sizes).collect();
        pairs.sort_unstable_by(|a, b| a.0.partial_cmp(&b.0).expect("number cmp"));
        assert_eq!(pairs, vec![(123, 2), (356, 1), (421, 4), (567, 3)]);
    }
}
