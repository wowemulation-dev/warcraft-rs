//! Real-file round-trip verification for BLP files.

use std::fs;
use std::path::{Path, PathBuf};

use wow_blp::encode::encode_blp;
use wow_blp::parser::parse_blp;

fn test_data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test-data")
}

#[test]
fn test_real_blp_files_round_trip() {
    let dir = test_data_dir();
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .expect("read test-data dir")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("blp"))
        .collect();
    entries.sort();
    assert!(!entries.is_empty());

    for path in entries {
        let data = fs::read(&path).expect("read BLP fixture");
        let parsed = parse_blp(&data).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
        let encoded =
            encode_blp(&parsed).unwrap_or_else(|e| panic!("encode {}: {e}", path.display()));
        assert_eq!(
            encoded,
            data,
            "BLP write is not byte-identical for {}",
            path.display()
        );
        let reparsed =
            parse_blp(&encoded).unwrap_or_else(|e| panic!("reparse {}: {e}", path.display()));
        assert_eq!(
            parsed,
            reparsed,
            "round-trip mismatch for {}",
            path.display()
        );
    }
}

#[test]
fn test_real_blp2_fixture_round_trip() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/wotlk/ForestTrollMaleFaceLower00_00.blp");
    if !path.exists() {
        eprintln!("skipping missing BLP2 fixture: {}", path.display());
        return;
    }
    let data = fs::read(&path).expect("read BLP2 fixture");
    let parsed = parse_blp(&data).unwrap();
    let encoded = encode_blp(&parsed).unwrap();
    assert_eq!(encoded, data, "BLP2 fixture write is not byte-identical");
    let reparsed = parse_blp(&encoded).unwrap();
    assert_eq!(parsed, reparsed);
}

fn pixel_error(a: &image::RgbaImage, b: &image::RgbaImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let mut sum = 0u64;
    let mut count = 0u64;
    for (pa, pb) in a.pixels().zip(b.pixels()) {
        for c in 0..4 {
            sum += u64::from(pa[c].abs_diff(pb[c]));
            count += 1;
        }
    }
    sum as f64 / count.max(1) as f64
}

#[test]
fn test_real_blp_conversions() {
    use wow_blp::convert::{
        AlphaBits, Blp2Format, BlpOldFormat, BlpTarget, FilterType, blp_to_image, image_to_blp,
    };

    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data");
    let sources = [
        "vanilla/DwarfMaleSkin00_00.blp",
        "tbc/BloodElfMaleSkin00_00.blp",
        "wotlk/BrokenMaleFaceLower00_00.blp",
        "wotlk/ForestTrollMaleFaceLower00_00.blp",
    ];
    let mut tested = 0usize;
    for rel in sources {
        let path = dir.join(rel);
        if !path.exists() {
            eprintln!("skipping missing BLP fixture: {}", path.display());
            continue;
        }
        let data = fs::read(&path).unwrap();
        let source = parse_blp(&data).unwrap_or_else(|e| panic!("parse {rel}: {e}"));
        let base = blp_to_image(&source, 0).unwrap().to_rgba8();
        let (w, h) = base.dimensions();
        let source_has_alpha = source.header.alpha_bits() > 0;
        let targets = [
            (
                "blp1/raw1",
                BlpTarget::Blp1(BlpOldFormat::Raw1 {
                    alpha_bits: if source_has_alpha {
                        AlphaBits::Bit8
                    } else {
                        AlphaBits::NoAlpha
                    },
                }),
            ),
            (
                "blp1/jpeg",
                BlpTarget::Blp1(BlpOldFormat::Jpeg {
                    has_alpha: source_has_alpha,
                }),
            ),
            ("blp2/raw3", BlpTarget::Blp2(Blp2Format::Raw3)),
            (
                "blp2/dxt1",
                BlpTarget::Blp2(Blp2Format::Dxt1 {
                    has_alpha: false,
                    compress_algorithm: Default::default(),
                }),
            ),
            (
                "blp2/dxt5",
                BlpTarget::Blp2(Blp2Format::Dxt5 {
                    has_alpha: true,
                    compress_algorithm: Default::default(),
                }),
            ),
        ];
        for (label, target) in targets {
            let expected_version = match &target {
                BlpTarget::Blp1(_) => wow_blp::types::BlpVersion::Blp1,
                BlpTarget::Blp2(_) => wow_blp::types::BlpVersion::Blp2,
                BlpTarget::Blp0(_) => wow_blp::types::BlpVersion::Blp0,
            };
            let encoded = image_to_blp(
                image::DynamicImage::ImageRgba8(base.clone()),
                true,
                target,
                FilterType::Nearest,
            )
            .unwrap_or_else(|e| panic!("{rel} -> {label}: convert failed: {e}"));
            let bytes =
                encode_blp(&encoded).unwrap_or_else(|e| panic!("{rel} -> {label}: encode: {e}"));
            let reparsed = parse_blp(&bytes)
                .unwrap_or_else(|e| panic!("{rel} -> {label}: reparse failed: {e}"));
            assert_eq!(
                reparsed.header.version, expected_version,
                "{rel} -> {label}: version"
            );
            assert_eq!(reparsed.header.width, w, "{rel} -> {label}: width");
            assert_eq!(reparsed.header.height, h, "{rel} -> {label}: height");
            assert!(
                reparsed.header.has_mipmaps(),
                "{rel} -> {label}: mipmaps flag"
            );
            assert!(
                reparsed.image_count() > 1,
                "{rel} -> {label}: expected generated mipmaps, got {}",
                reparsed.image_count()
            );
            let decoded = blp_to_image(&reparsed, 0)
                .unwrap_or_else(|e| panic!("{rel} -> {label}: decode failed: {e}"))
                .to_rgba8();
            let error = pixel_error(&base, &decoded);
            let threshold = match label {
                "blp2/raw3" => 0.0,
                "blp1/raw1" => 12.0,
                _ => 24.0,
            };
            assert!(
                error <= threshold,
                "{rel} -> {label}: mean channel error {error:.2} exceeds {threshold}"
            );
            // Mipmap chain must decode too.
            let small = blp_to_image(&reparsed, 1)
                .unwrap_or_else(|e| panic!("{rel} -> {label}: mipmap 1 decode failed: {e}"));
            assert_eq!(
                small.width(),
                (w / 2).max(1),
                "{rel} -> {label}: mip1 width"
            );
            assert_eq!(
                small.height(),
                (h / 2).max(1),
                "{rel} -> {label}: mip1 height"
            );
            tested += 1;
        }
    }
    if tested == 0 {
        eprintln!("no real BLP fixtures present under {}", dir.display());
    }
}

#[test]
fn test_dxt_palette_roundtrip_preserved() {
    use image::{DynamicImage, RgbaImage};
    use wow_blp::convert::{
        Blp2Format, BlpTarget, DxtAlgorithm, FilterType, blp_to_image, image_to_blp,
    };
    use wow_blp::types::{BlpContent, BlpVersion};

    let mut img = RgbaImage::new(4, 4);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        *pixel = image::Rgba([(x * 64) as u8, (y * 64) as u8, ((x + y) * 32) as u8, 255]);
    }
    let palette: Vec<u32> = (0..256)
        .map(|i| {
            let i = i as u32;
            i | (i << 8) | (i << 16) | (i << 24)
        })
        .collect();
    for format in [
        Blp2Format::Dxt1 {
            has_alpha: false,
            compress_algorithm: DxtAlgorithm::RangeFit,
        },
        Blp2Format::Dxt3 {
            has_alpha: true,
            compress_algorithm: DxtAlgorithm::RangeFit,
        },
        Blp2Format::Dxt5 {
            has_alpha: true,
            compress_algorithm: DxtAlgorithm::RangeFit,
        },
    ] {
        let mut blp = image_to_blp(
            DynamicImage::ImageRgba8(img.clone()),
            false,
            BlpTarget::Blp2(format),
            FilterType::Nearest,
        )
        .unwrap();
        let original_pixels = blp_to_image(&blp, 0).unwrap().to_rgba8();
        match &mut blp.content {
            BlpContent::Dxt1(dxt) => dxt.cmap = palette.clone(),
            BlpContent::Dxt3(dxt) => dxt.cmap = palette.clone(),
            BlpContent::Dxt5(dxt) => dxt.cmap = palette.clone(),
            _ => panic!("expected DXT content"),
        }
        let bytes = encode_blp(&blp).unwrap();
        let reparsed = parse_blp(&bytes).unwrap();
        assert_eq!(reparsed.header.version, BlpVersion::Blp2);
        assert_eq!(reparsed, blp, "DXT palette must survive round-trip");
        let decoded = blp_to_image(&reparsed, 0).unwrap().to_rgba8();
        assert_eq!(decoded.as_raw(), original_pixels.as_raw());
    }
}

#[test]
fn test_blp2_raw3_argb8888_header_roundtrip() {
    use image::{DynamicImage, RgbaImage};
    use wow_blp::convert::{Blp2Format, BlpTarget, FilterType, image_to_blp};
    use wow_blp::types::{AlphaType, BlpContent, BlpFlags, BlpVersion, Compression};

    let mut img = RgbaImage::new(4, 4);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        *pixel = image::Rgba([x as u8 * 40, y as u8 * 40, 128, 255 - x as u8 * 20]);
    }
    let mut blp = image_to_blp(
        DynamicImage::ImageRgba8(img),
        false,
        BlpTarget::Blp2(Blp2Format::Raw3),
        FilterType::Nearest,
    )
    .unwrap();
    blp.header.flags = BlpFlags::Blp2 {
        compression: Compression::Raw3,
        alpha_bits: 0,
        alpha_type: AlphaType::Argb8888,
        has_mipmaps: 0,
    };
    assert!(matches!(blp.content, BlpContent::Raw3(_)));
    let bytes = encode_blp(&blp).unwrap();
    let reparsed = parse_blp(&bytes).unwrap();
    assert_eq!(reparsed.header.version, BlpVersion::Blp2);
    assert_eq!(reparsed.header.alpha_type(), Some(AlphaType::Argb8888));
    assert_eq!(reparsed, blp);
    assert_eq!(AlphaType::try_from(2).unwrap(), AlphaType::Argb8888);
}

#[test]
fn test_blp2_preferred_format_values_are_accepted() {
    use image::{DynamicImage, RgbaImage};
    use wow_blp::convert::{Blp2Format, BlpTarget, FilterType, image_to_blp};
    use wow_blp::types::{AlphaType, BlpFlags, Compression};

    // Issue #71: the BLP2 preferred-format byte carries values beyond the
    // decoder-relevant set (wowdev.wiki: 3 ARGB1555, 4 ARGB4444, 5 RGB565,
    // 6 A8, 9 ARGB2565, 11 BC5). Parsing must accept all defined values and
    // preserve unmapped ones byte-identically.
    let img = RgbaImage::new(1, 1);
    let mut blp = image_to_blp(
        DynamicImage::ImageRgba8(img),
        false,
        BlpTarget::Blp2(Blp2Format::Raw3),
        FilterType::Nearest,
    )
    .unwrap();
    blp.header.flags = BlpFlags::Blp2 {
        compression: Compression::Raw3,
        alpha_bits: 0,
        alpha_type: AlphaType::EightBit,
        has_mipmaps: 0,
    };
    let base = encode_blp(&blp).unwrap();
    const PREFERRED_FORMAT_OFFSET: usize = 10; // magic(4) + content(4) + compression + alpha_bits
    assert_eq!(base[PREFERRED_FORMAT_OFFSET], 8);

    for preferred_format in [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11] {
        let mut bytes = base.clone();
        bytes[PREFERRED_FORMAT_OFFSET] = preferred_format;
        let reparsed = parse_blp(&bytes)
            .unwrap_or_else(|e| panic!("preferred format {preferred_format}: {e}"));
        let expected =
            AlphaType::try_from(preferred_format).unwrap_or(AlphaType::Unknown(preferred_format));
        assert_eq!(
            reparsed.header.alpha_type(),
            Some(expected),
            "preferred format {preferred_format}"
        );
        let reencoded = encode_blp(&reparsed).unwrap();
        assert_eq!(
            reencoded[PREFERRED_FORMAT_OFFSET], preferred_format,
            "preferred format {preferred_format} did not round-trip"
        );
    }
}

fn collect_blp_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_blp_files(&path, out);
        } else if path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case("blp"))
        {
            out.push(path);
        }
    }
}

#[test]
#[ignore = "requires extracted BLP corpus (WOW_BLP_CORPUS or /tmp/opencode/blpsweep/extracted)"]
fn test_real_blp_corpus_roundtrip() {
    let dirs: Vec<PathBuf> = if let Some(value) = std::env::var_os("WOW_BLP_CORPUS") {
        std::env::split_paths(&value)
            .filter(|path| path.is_dir())
            .collect()
    } else {
        let path = PathBuf::from("/tmp/opencode/blpsweep/extracted");
        path.is_dir().then_some(path).into_iter().collect()
    };
    if dirs.is_empty() {
        eprintln!("skipping BLP corpus test: no corpus directories found");
        return;
    }
    let mut files = Vec::new();
    for dir in &dirs {
        collect_blp_files(dir, &mut files);
    }
    files.sort();
    assert!(!files.is_empty(), "no BLP files found in corpus");
    for path in &files {
        let data = fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let parsed = parse_blp(&data).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
        let encoded =
            encode_blp(&parsed).unwrap_or_else(|e| panic!("encode {}: {e}", path.display()));
        assert_eq!(
            encoded,
            data,
            "BLP write not byte-identical for {}",
            path.display()
        );
        let reparsed =
            parse_blp(&encoded).unwrap_or_else(|e| panic!("reparse {}: {e}", path.display()));
        assert_eq!(
            parsed,
            reparsed,
            "round-trip mismatch for {}",
            path.display()
        );
    }
    eprintln!(
        "BLP corpus round-trip: {} files across {} director{} passed",
        files.len(),
        dirs.len(),
        if dirs.len() == 1 { "y" } else { "ies" }
    );
}
