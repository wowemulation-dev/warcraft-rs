//! Integration tests for BLP file parsing and encoding

use wow_blp::convert::{AlphaBits, BlpOldFormat, BlpTarget, FilterType, blp_to_image, image_to_blp};
use wow_blp::parser::load_blp;
use wow_blp::types::BlpVersion;

#[test]
fn test_round_trip_blp1_raw1() {
    use image::DynamicImage;

    // Create a test image
    let test_image = DynamicImage::new_rgba8(64, 64);

    // Convert to BLP
    let make_mipmaps = false;
    let target = BlpTarget::Blp1(BlpOldFormat::Raw1 {
        alpha_bits: AlphaBits::NoAlpha,
    });

    let blp = image_to_blp(
        test_image.clone(),
        make_mipmaps,
        target,
        FilterType::Nearest,
    )
    .expect("Failed to convert image to BLP");

    // Save to memory buffer
    let buffer = wow_blp::encode::encode_blp(&blp).expect("Failed to encode BLP");

    // Load back from buffer
    let loaded_blp = wow_blp::parser::parse_blp(&buffer).expect("Failed to parse BLP");

    // Convert back to image
    let result_image = blp_to_image(&loaded_blp, 0).expect("Failed to convert BLP to image");

    // Basic validation
    assert_eq!(result_image.width(), 64);
    assert_eq!(result_image.height(), 64);
}

#[test]
fn test_raw1_1bit_alpha_scaling() {
    use image::DynamicImage;

    // Create a test image with checkerboard alpha pattern
    let mut img = image::RgbaImage::new(64, 64);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let alpha = if (x + y) % 2 == 0 { 255 } else { 0 };
        *pixel = image::Rgba([128, 128, 128, alpha]);
    }
    let test_image = DynamicImage::ImageRgba8(img);

    // Convert to BLP with 1-bit alpha
    let make_mipmaps = false;
    let target = BlpTarget::Blp1(BlpOldFormat::Raw1 {
        alpha_bits: AlphaBits::Bit1,
    });

    let blp = image_to_blp(
        test_image.clone(),
        make_mipmaps,
        target,
        FilterType::Nearest,
    )
    .expect("Failed to convert image to BLP");

    // Save to memory buffer
    let buffer = wow_blp::encode::encode_blp(&blp).expect("Failed to encode BLP");

    // Load back from buffer
    let loaded_blp = wow_blp::parser::parse_blp(&buffer).expect("Failed to parse BLP");

    // Convert back to image
    let result_image = blp_to_image(&loaded_blp, 0).expect("Failed to convert BLP to image");
    let result_rgba = result_image.to_rgba8();

    // Verify alpha is scaled to 0 or 255
    for (x, y, pixel) in result_rgba.enumerate_pixels() {
        let expected_alpha = if (x + y) % 2 == 0 { 255 } else { 0 };
        assert_eq!(
            pixel[3], expected_alpha,
            "Alpha at ({}, {}) should be {} but was {}",
            x, y, expected_alpha, pixel[3]
        );
    }
}

#[test]
fn test_raw1_4bit_alpha_scaling() {
    use image::DynamicImage;

    // Create a test image with various alpha values
    let mut img = image::RgbaImage::new(64, 64);
    for (x, _, pixel) in img.enumerate_pixels_mut() {
        // Create a gradient of alpha values
        let alpha = ((x as u16 * 255) / 63) as u8;
        *pixel = image::Rgba([128, 128, 128, alpha]);
    }
    let test_image = DynamicImage::ImageRgba8(img);

    // Convert to BLP with 4-bit alpha
    let make_mipmaps = false;
    let target = BlpTarget::Blp1(BlpOldFormat::Raw1 {
        alpha_bits: AlphaBits::Bit4,
    });

    let blp = image_to_blp(
        test_image.clone(),
        make_mipmaps,
        target,
        FilterType::Nearest,
    )
    .expect("Failed to convert image to BLP");

    // Save to memory buffer
    let buffer = wow_blp::encode::encode_blp(&blp).expect("Failed to encode BLP");

    // Load back from buffer
    let loaded_blp = wow_blp::parser::parse_blp(&buffer).expect("Failed to parse BLP");

    // Convert back to image
    let result_image = blp_to_image(&loaded_blp, 0).expect("Failed to convert BLP to image");
    let result_rgba = result_image.to_rgba8();

    // Verify alpha is scaled properly (4-bit -> 8-bit via multiplying by 17)
    for (x, _, pixel) in result_rgba.enumerate_pixels() {
        // The original alpha was quantized to 4 bits, then scaled back up
        // We should get values like 0, 17, 34, 51, 68, ... 255
        // Check that alpha is a valid scaled 4-bit value
        let alpha = pixel[3];
        assert!(
            alpha % 17 == 0,
            "Alpha {} at x={} is not a valid scaled 4-bit value",
            alpha,
            x
        );
    }
}

// Regression test for issue #54: the BLP palette is stored as BGRX on disk
// (byte 0 = B, byte 2 = R), so a little-endian u32 reads as 0x00RRGGBB.
// Decoding must yield the correct RGB channels. A yellow aura must come out
// yellow (R >= B), not cyan (B > R).
#[test]
fn test_blp1_palette_color_channels_issue_54() {
    use image::Rgba;

    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/test-data/yellowaura.blp");
    let blp = load_blp(path).expect("Failed to load yellowaura.blp");

    // Header sanity: BLP1, 256x256, 8-bit alpha, direct (Raw1) content.
    assert_eq!(blp.header.version, BlpVersion::Blp1);
    assert_eq!(blp.header.width, 256);
    assert_eq!(blp.header.height, 256);

    let image = blp_to_image(&blp, 0).expect("Failed to convert BLP to image");
    let rgba = image.to_rgba8();

    let mut yellow_pixels = 0usize;
    let mut cyan_pixels = 0usize;
    let mut visible_pixels = 0usize;

    for pixel in rgba.pixels() {
        let Rgba([r, g, b, a]) = *pixel;
        if a == 0 {
            continue;
        }
        // Ignore pure-black pixels (the aura background).
        if r == 0 && g == 0 && b == 0 {
            continue;
        }
        visible_pixels += 1;
        if r >= b {
            yellow_pixels += 1;
        } else {
            cyan_pixels += 1;
        }
    }

    // There must be visible (non-black, opaque) pixels.
    assert!(visible_pixels > 0, "expected visible pixels in yellowaura");

    // The aura is yellow: R must dominate over B. If the palette were read
    // with R and B swapped, the image would be cyan (B > R).
    assert!(
        yellow_pixels > cyan_pixels,
        "expected yellow (R>=B) pixels to dominate, got {yellow_pixels} yellow vs {cyan_pixels} cyan"
    );
}

// Regression test for issue #72: a mip whose offset + size overflows u32
// must be rejected as OutOfBounds, not panic. Previously `check_bounds`
// computed `offset + size` in u32, which panicked in debug builds
// ("attempt to add with overflow") and in release builds the wrapped sum
// passed the check and the slice panicked.
/// A BLP2 file ("direct" content, palette block present but unused) with the given mip levels.
/// `encoding`: 1 palettized, 2 DXT, 3 uncompressed BGRA. `preferred_format`: the byte after alpha depth.
fn blp2(
    encoding: u8,
    alpha_depth: u8,
    preferred_format: u8,
    (w, h): (u32, u32),
    levels: &[Vec<u8>],
) -> Vec<u8> {
    const DATA_OFFSET: usize = 148 + 256 * 4; // header, then a 256-entry palette
    let mut out = b"BLP2".to_vec();
    out.extend_from_slice(&1u32.to_le_bytes()); // content: direct
    out.extend_from_slice(&[
        encoding,
        alpha_depth,
        preferred_format,
        u8::from(levels.len() > 1),
    ]);
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    let (mut offsets, mut sizes, mut cursor) = ([0u32; 16], [0u32; 16], DATA_OFFSET);
    for (i, level) in levels.iter().enumerate() {
        (offsets[i], sizes[i]) = (cursor as u32, level.len() as u32);
        cursor += level.len();
    }
    out.extend(offsets.iter().chain(&sizes).flat_map(|v| v.to_le_bytes()));
    out.resize(DATA_OFFSET, 0);
    for level in levels {
        out.extend_from_slice(level);
    }
    out
}

/// True if `e` is an `Error::OutOfBounds`, unwrapping `Error::Context` layers.
fn is_out_of_bounds(e: &wow_blp::parser::Error) -> bool {
    match e {
        wow_blp::parser::Error::OutOfBounds { .. } => true,
        wow_blp::parser::Error::Context(_, inner) => is_out_of_bounds(inner),
        _ => false,
    }
}

#[test]
fn test_oversized_mip_size_is_an_error_not_a_panic_issue_72() {
    let pixel = vec![0x00, 0x00, 0xFF, 0xFF];
    let mut bytes = blp2(3, 8, 8, (1, 1), &[pixel]);
    bytes[84..88].copy_from_slice(&u32::MAX.to_le_bytes()); // mip 0 size; mip 0 offset is 1172
    let result = std::panic::catch_unwind(|| wow_blp::parser::parse_blp(&bytes).map(|_| ()));

    assert!(result.is_ok(), "parse_blp panicked");
    let err = result.unwrap().expect_err("oversized mip accepted");
    assert!(is_out_of_bounds(&err), "expected OutOfBounds, got {err:?}");
}

fn is_unsupported_blp2_preferred_format(e: &wow_blp::parser::Error, expected: u8) -> bool {
    match e {
        wow_blp::parser::Error::Blp2UnknownAlphaType(value) => *value == expected,
        wow_blp::parser::Error::Context(_, inner) => {
            is_unsupported_blp2_preferred_format(inner, expected)
        }
        _ => false,
    }
}

#[test]
fn test_blp2_dxt_rejects_non_dxt_preferred_formats() {
    // For ColorEncoding=DXT, preferredFormat only selects DXT1 (0), DXT3 (1),
    // or DXT5 (7). Other BLPPixelFormat values are not DXT formats and are
    // rejected, matching the 3.3.5a client's blit-format dispatch.
    let block = vec![0u8; 8]; // one DXT1 block
    for preferred_format in [2u8, 3, 4, 5, 6, 8, 9, 10, 11] {
        let bytes = blp2(2, 0, preferred_format, (4, 4), std::slice::from_ref(&block));
        let err = wow_blp::parser::parse_blp(&bytes).expect_err("DXT preferred format accepted");
        assert!(
            is_unsupported_blp2_preferred_format(&err, preferred_format),
            "preferred format {preferred_format}: unexpected error {err:?}"
        );
    }
}

#[test]
fn test_blp2_non_dxt_decodes_all_defined_preferred_formats() {
    use wow_blp::convert::blp_to_image;

    const PREFERRED_FORMATS: [u8; 11] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11];

    // Raw3 uses the compression byte, not preferredFormat, to select its
    // decoder. All defined preferred-format values must still decode.
    for preferred_format in PREFERRED_FORMATS {
        let pixel = vec![0x00, 0x00, 0xFF, 0xFF]; // BGRA opaque red
        let bytes = blp2(3, 8, preferred_format, (1, 1), &[pixel]);
        let parsed = wow_blp::parser::parse_blp(&bytes)
            .unwrap_or_else(|e| panic!("raw3 preferred format {preferred_format}: {e}"));
        let rgba = blp_to_image(&parsed, 0).unwrap().to_rgba8();
        assert_eq!(
            rgba.get_pixel(0, 0).0,
            [255, 0, 0, 255],
            "raw3 preferred format {preferred_format}"
        );
    }

    // Palettized textures likewise ignore preferredFormat for decoding.
    for preferred_format in PREFERRED_FORMATS {
        let mut bytes = blp2(1, 0, preferred_format, (1, 1), &[vec![0]]);
        bytes[148..152].copy_from_slice(&[0x00, 0x00, 0xFF, 0x00]); // BGRX red
        let parsed = wow_blp::parser::parse_blp(&bytes)
            .unwrap_or_else(|e| panic!("raw1 preferred format {preferred_format}: {e}"));
        let rgba = blp_to_image(&parsed, 0).unwrap().to_rgba8();
        assert_eq!(
            rgba.get_pixel(0, 0).0,
            [255, 0, 0, 255],
            "raw1 preferred format {preferred_format}"
        );
    }
}

#[test]
fn test_blp2_encoding_4_decodes_as_raw3() {
    use wow_blp::convert::blp_to_image;
    use wow_blp::types::{BlpContent, BlpFlags, Compression};

    let pixel = vec![0x00, 0x00, 0xFF, 0xFF]; // BGRA opaque red
    let bytes = blp2(4, 8, 2, (1, 1), &[pixel]);
    let parsed = wow_blp::parser::parse_blp(&bytes).expect("encoding 4 should parse");
    match parsed.header.flags {
        BlpFlags::Blp2 { compression, .. } => {
            assert_eq!(compression, Compression::Raw3Duplicate);
        }
        _ => panic!("expected BLP2 flags"),
    }
    assert!(matches!(parsed.content, BlpContent::Raw3(_)));
    let rgba = blp_to_image(&parsed, 0).unwrap().to_rgba8();
    assert_eq!(rgba.get_pixel(0, 0).0, [255, 0, 0, 255]);
    assert_eq!(wow_blp::encode::encode_blp(&parsed).unwrap(), bytes);
}

#[test]
fn test_blp2_alpha_depth_flags_normalize_to_effective_bits() {
    use wow_blp::convert::blp_to_image;

    // The client masks alphaFormat with 0x3F and treats 0x48 as 8-bit alpha.
    let mut bytes = blp2(1, 0x48, 8, (1, 1), &[vec![0x00, 0x80]]);
    bytes[148..152].copy_from_slice(&[0x00, 0x00, 0xFF, 0x00]); // BGRX red
    let parsed = wow_blp::parser::parse_blp(&bytes).expect("0x48 alpha depth should parse");
    assert_eq!(parsed.header.alpha_bits(), 8);
    assert_eq!(parsed.alpha_bit_depth(), 8);
    let rgba = blp_to_image(&parsed, 0).unwrap().to_rgba8();
    assert_eq!(rgba.get_pixel(0, 0).0, [255, 0, 0, 128]);
    assert_eq!(wow_blp::encode::encode_blp(&parsed).unwrap(), bytes);
}

#[test]
fn test_blp2_mipmap_flag_bits() {
    let pixel = vec![0x00, 0x00, 0xFF, 0xFF]; // BGRA opaque red
    let mut bytes = blp2(3, 8, 2, (1, 1), &[pixel]);
    bytes[11] = 0x10; // atlasable flag, no mip levels
    let parsed = wow_blp::parser::parse_blp(&bytes).unwrap();
    assert!(!parsed.header.has_mipmaps());
    assert!(parsed.header.is_atlasable());
    assert_eq!(parsed.header.mipmaps_count(), 0);
    assert_eq!(wow_blp::encode::encode_blp(&parsed).unwrap(), bytes);

    bytes[11] = 0x11; // atlasable + mip level 1
    let parsed = wow_blp::parser::parse_blp(&bytes).unwrap();
    assert!(parsed.header.has_mipmaps());
    assert!(parsed.header.is_atlasable());
    assert_eq!(wow_blp::encode::encode_blp(&parsed).unwrap(), bytes);
}

#[test]
fn test_blp2_cube_map_parse_stops_at_face_mip_count() {
    // 48x8 is a six-face cube strip with 8px faces, so the chain has four
    // levels (mip extras 0..=3). A trailing non-empty mip slot beyond the
    // face-derived chain must not be parsed.
    let levels = vec![
        vec![0u8; 48 * 8 * 4],
        vec![0u8; 24 * 4 * 4],
        vec![0u8; 12 * 2 * 4],
        vec![0u8; 6 * 4],
        vec![0u8; 8],
    ];
    let bytes = blp2(3, 8, 2, (48, 8), &levels);
    let parsed = wow_blp::parser::parse_blp(&bytes).unwrap();
    assert_eq!(parsed.image_count(), 4);
    assert_eq!(parsed.header.mipmaps_count(), 3);
}

#[test]
fn test_blp_checked_encode_gates_invalid_mutations() {
    use image::DynamicImage;
    use wow_blp::convert::{Blp2Format, BlpTarget, FilterType, image_to_blp};
    use wow_blp::encode::encode_blp_checked;

    let image = DynamicImage::new_rgba8(8, 8);
    let valid = image_to_blp(
        image,
        false,
        BlpTarget::Blp2(Blp2Format::Raw3),
        FilterType::Nearest,
    )
    .unwrap();
    let encoded = encode_blp_checked(&valid).unwrap();
    let reparsed = wow_blp::parser::parse_blp(&encoded).unwrap();
    assert_eq!(reparsed, valid);

    let mut invalid = valid.clone();
    invalid.header.width += 1;
    let err = encode_blp_checked(&invalid).unwrap_err();
    assert!(
        matches!(err, wow_blp::encode::error::Error::ValidationFailed(_)),
        "unexpected error: {err:?}"
    );
}
