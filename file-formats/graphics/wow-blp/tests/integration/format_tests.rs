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
