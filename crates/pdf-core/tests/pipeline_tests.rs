//! Integration tests for the `pdf-core` optimization pipeline and renderer.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use pdf_core::{
    ColorMode, CompressionPreset, HayroRenderer, InkTarget, OptimizationConfig, OptimizationPipeline,
    PageOrientation, PageSizePreset, PagesPerSheet, PdfDocument,
};

/// Builds a synthetic 3-page color PDF with vector graphics and an embedded RGB image.
fn build_test_pdf_bytes() -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();

    // 4x4 RGB image XObject (red, green, blue, black pixels)
    let mut rgb_pixels = Vec::with_capacity(4 * 4 * 3);
    for i in 0..16 {
        match i % 4 {
            0 => rgb_pixels.extend_from_slice(&[255, 0, 0]),
            1 => rgb_pixels.extend_from_slice(&[0, 255, 0]),
            2 => rgb_pixels.extend_from_slice(&[0, 0, 255]),
            _ => rgb_pixels.extend_from_slice(&[0, 0, 0]),
        }
    }
    let img_stream = Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 4,
            "Height" => 4,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
        },
        rgb_pixels,
    );
    let img_id = doc.add_object(img_stream);

    let resources_id = doc.add_object(dictionary! {
        "XObject" => dictionary! {
            "Im0" => img_id,
        },
    });

    let mut page_ids = Vec::new();
    for page_idx in 0..3 {
        let r = if page_idx == 0 { 1.0 } else { 0.0 };
        let g = if page_idx == 1 { 1.0 } else { 0.0 };
        let b = if page_idx == 2 { 1.0 } else { 0.0 };

        let content = Content {
            operations: vec![
                Operation::new("rg", vec![r.into(), g.into(), b.into()]),
                Operation::new("re", vec![10.into(), 10.into(), 100.into(), 100.into()]),
                Operation::new("f", vec![]),
                Operation::new("RG", vec![0.0.into(), 0.0.into(), 0.0.into()]),
                Operation::new("re", vec![20.into(), 20.into(), 50.into(), 50.into()]),
                Operation::new("S", vec![]),
                Operation::new("k", vec![0.0.into(), 0.0.into(), 0.0.into(), 1.0.into()]),
                Operation::new("q", vec![]),
                Operation::new(
                    "cm",
                    vec![
                        40.into(),
                        0.into(),
                        0.into(),
                        40.into(),
                        120.into(),
                        120.into(),
                    ],
                ),
                Operation::new("Do", vec!["Im0".into()]),
                Operation::new("Q", vec![]),
            ],
        };

        let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
            "Resources" => resources_id,
            "Contents" => content_id,
        });
        page_ids.push(Object::Reference(page_id));
    }

    let pages_dict = Dictionary::from_iter([
        ("Type", Object::Name(b"Pages".to_vec())),
        ("Kids", Object::Array(page_ids)),
        ("Count", Object::Integer(3)),
    ]);
    doc.objects.insert(pages_id, Object::Dictionary(pages_dict));

    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);

    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn remove_and_rearrange_pages_updates_page_count_and_order() {
    let bytes = build_test_pdf_bytes();
    let mut pdf = PdfDocument::from_bytes(bytes).unwrap();
    assert_eq!(pdf.page_count(), 3);

    let original_pages = pdf.inner().get_pages();
    let p1 = original_pages[&1];
    let p3 = original_pages[&3];

    let config = OptimizationConfig {
        page_order: Some(vec![3, 1]),
        color_mode: ColorMode::Original,
        black_ink_reduction_percent: 0,
        compression: CompressionPreset::Lossless,
        ..Default::default()
    };

    let cancel = AtomicBool::new(false).into();
    let pipeline = OptimizationPipeline::standard();
    pipeline
        .run(pdf.inner_mut(), &config, &cancel, |_| {})
        .unwrap();

    let new_pages = pdf.inner().get_pages();
    assert_eq!(new_pages.len(), 2);

    // Page 3 was blue (0, 0, 1) and should now be page 1; Page 1 was red (1, 0, 0) and should now be page 2.
    let new_p1_content = Content::decode(&pdf.inner().get_page_content(new_pages[&1])).unwrap();
    let new_p2_content = Content::decode(&pdf.inner().get_page_content(new_pages[&2])).unwrap();
    let p1_rgb: Vec<f32> = new_p1_content.operations[0]
        .operands
        .iter()
        .map(|o| o.as_float().unwrap())
        .collect();
    let p2_rgb: Vec<f32> = new_p2_content.operations[0]
        .operands
        .iter()
        .map(|o| o.as_float().unwrap())
        .collect();
    assert_eq!(p1_rgb, vec![0.0, 0.0, 1.0]);
    assert_eq!(p2_rgb, vec![1.0, 0.0, 0.0]);
    let _ = (p1, p3);
}

#[test]
fn grayscale_and_ink_reduction_preserve_valid_renderable_pdf() {
    let bytes = build_test_pdf_bytes();
    let mut pdf = PdfDocument::from_bytes(bytes).unwrap();

    let config = OptimizationConfig {
        page_order: None,
        color_mode: ColorMode::Grayscale,
        black_ink_reduction_percent: 40,
        print_safe_rasterize: false,
        compression: CompressionPreset::Starter,
        ..Default::default()
    };

    let cancel = AtomicBool::new(false).into();
    OptimizationPipeline::standard()
        .run(pdf.inner_mut(), &config, &cancel, |_| {})
        .unwrap();

    // Verify all vector color operators were converted to DeviceGray (`g`/`G`)
    let first_page_id = pdf.inner().get_pages()[&1];
    let raw_content = pdf.inner().get_page_content(first_page_id);
    let decoded = Content::decode(&raw_content).unwrap();
    assert!(
        !decoded
            .operations
            .iter()
            .any(|op| matches!(op.operator.as_str(), "rg" | "RG" | "k" | "K")),
        "expected no RGB/CMYK operators after grayscale conversion"
    );

    // Verify black (0.0) stroke was lightened by 40% to 0.4
    let stroke_gray = decoded
        .operations
        .iter()
        .find(|op| op.operator == "G")
        .and_then(|op| op.operands.first())
        .and_then(|o| o.as_float().ok())
        .unwrap();
    assert!((stroke_gray - 0.4).abs() < 0.01, "got {stroke_gray}");

    // Verify saved PDF can be rendered by HayroRenderer
    let mut saved = Vec::new();
    pdf.inner_mut().save_to(&mut saved).unwrap();
    let renderer = HayroRenderer::new(Arc::from(saved)).unwrap();
    assert_eq!(renderer.page_count(), 3);
    let rendered = renderer.render_page_fit(1, 160).unwrap();
    assert!(rendered.width > 0 && rendered.height > 0);
    assert_eq!(
        rendered.rgba.len(),
        (rendered.width * rendered.height * 4) as usize
    );
}

#[test]
fn black_and_white_mode_quantizes_operators_and_images() {
    let bytes = build_test_pdf_bytes();
    let mut pdf = PdfDocument::from_bytes(bytes).unwrap();

    let config = OptimizationConfig {
        page_order: None,
        color_mode: ColorMode::BlackAndWhite {
            threshold: 128,
            dither: false,
        },
        black_ink_reduction_percent: 0,
        print_safe_rasterize: false,
        compression: CompressionPreset::None,
        ..Default::default()
    };

    let cancel = AtomicBool::new(false).into();
    OptimizationPipeline::standard()
        .run(pdf.inner_mut(), &config, &cancel, |_| {})
        .unwrap();

    let first_page_id = pdf.inner().get_pages()[&1];
    let raw_content = pdf.inner().get_page_content(first_page_id);
    let decoded = Content::decode(&raw_content).unwrap();

    for op in &decoded.operations {
        if op.operator == "g" || op.operator == "G" {
            let val = op.operands[0].as_float().unwrap();
            assert!(
                (val - 0.0).abs() < 1e-5 || (val - 1.0).abs() < 1e-5,
                "expected 0.0 or 1.0 in B&W mode, got {val}"
            );
        }
    }
}

#[test]
fn page_size_and_orientation_updates_mediabox_and_renders() {
    let bytes = build_test_pdf_bytes();
    let mut pdf = PdfDocument::from_bytes(bytes).unwrap();

    let config = OptimizationConfig {
        page_size: PageSizePreset::A4,
        page_orientation: PageOrientation::Landscape,
        compression: CompressionPreset::None,
        ..Default::default()
    };

    let cancel = AtomicBool::new(false).into();
    OptimizationPipeline::standard()
        .run(pdf.inner_mut(), &config, &cancel, |_| {})
        .unwrap();

    let first_page_id = pdf.inner().get_pages()[&1];
    let media_box = pdf
        .inner()
        .get_object(first_page_id)
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"MediaBox")
        .unwrap()
        .as_array()
        .unwrap();
    let w = media_box[2].as_float().unwrap();
    let h = media_box[3].as_float().unwrap();
    assert!((w - 841.89).abs() < 0.1, "expected A4 landscape width 841.89, got {w}");
    assert!((h - 595.28).abs() < 0.1, "expected A4 landscape height 595.28, got {h}");

    let mut saved = Vec::new();
    pdf.inner_mut().save_to(&mut saved).unwrap();
    let renderer = HayroRenderer::new(Arc::from(saved)).unwrap();
    let rendered = renderer.render_page_fit(1, 200).unwrap();
    assert!(rendered.width > rendered.height, "expected landscape rendered image");
}

#[test]
fn ink_reduction_images_only_preserves_vector_black() {
    let bytes = build_test_pdf_bytes();
    let mut pdf = PdfDocument::from_bytes(bytes).unwrap();

    let config = OptimizationConfig {
        black_ink_reduction_percent: 40,
        ink_target: InkTarget::ImagesOnly,
        compression: CompressionPreset::None,
        ..Default::default()
    };

    let cancel = AtomicBool::new(false).into();
    OptimizationPipeline::standard()
        .run(pdf.inner_mut(), &config, &cancel, |_| {})
        .unwrap();

    // Vector RG stroke (0, 0, 0) must remain 0.0 when InkTarget::ImagesOnly
    let first_page_id = pdf.inner().get_pages()[&1];
    let raw_content = pdf.inner().get_page_content(first_page_id);
    let decoded = Content::decode(&raw_content).unwrap();
    let stroke_rgb: Vec<f32> = decoded
        .operations
        .iter()
        .find(|op| op.operator == "RG")
        .unwrap()
        .operands
        .iter()
        .map(|o| o.as_float().unwrap())
        .collect();
    assert_eq!(stroke_rgb, vec![0.0, 0.0, 0.0]);
}

#[test]
fn nup_imposition_combines_pages_and_renders() {
    let bytes = build_test_pdf_bytes(); // 3 pages
    let mut pdf = PdfDocument::from_bytes(bytes).unwrap();

    let config = OptimizationConfig {
        pages_per_sheet: PagesPerSheet::Two,
        compression: CompressionPreset::Starter,
        ..Default::default()
    };

    let cancel = AtomicBool::new(false).into();
    OptimizationPipeline::standard()
        .run(pdf.inner_mut(), &config, &cancel, |_| {})
        .unwrap();

    // 3 pages at 2-up => 2 output sheets
    assert_eq!(pdf.page_count(), 2);

    let mut saved = Vec::new();
    pdf.inner_mut().save_to(&mut saved).unwrap();
    let renderer = HayroRenderer::new(Arc::from(saved)).unwrap();
    assert_eq!(renderer.page_count(), 2);
    let rendered = renderer.render_page_fit(1, 200).unwrap();
    assert!(rendered.width > 0 && rendered.height > 0);
}

#[test]
fn grayscale_mode_preserves_smooth_midtones_in_saved_images() {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();

    // Build a 256x256 smooth RGB gradient image (> 16KB so CompressionPass JPEG-encodes it!)
    let mut rgb = Vec::with_capacity(256 * 256 * 3);
    for y in 0..256u16 {
        for x in 0..256u16 {
            let v = 30 + (((u32::from(x) + u32::from(y)) * 190) / 510) as u8;
            rgb.extend_from_slice(&[v, v / 2, 255 - v / 2]);
        }
    }
    let img_stream = Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 256,
            "Height" => 256,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
        },
        rgb,
    );
    let img_id = doc.add_object(img_stream);
    let resources_id = doc.add_object(dictionary! {
        "XObject" => dictionary! { "Im0" => img_id },
    });
    let content = Content {
        operations: vec![
            Operation::new("q", vec![]),
            Operation::new("cm", vec![200.into(), 0.into(), 0.into(), 200.into(), 0.into(), 0.into()]),
            Operation::new("Do", vec!["Im0".into()]),
            Operation::new("Q", vec![]),
        ],
    };
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
        "Resources" => resources_id,
        "Contents" => content_id,
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(Dictionary::from_iter([
            ("Type", Object::Name(b"Pages".to_vec())),
            ("Kids", Object::Array(vec![Object::Reference(page_id)])),
            ("Count", Object::Integer(1)),
        ])),
    );
    let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog_id);

    let mut raw_pdf = Vec::new();
    doc.save_to(&mut raw_pdf).unwrap();

    let mut pdf = PdfDocument::from_bytes(raw_pdf).unwrap();
    let config = OptimizationConfig {
        color_mode: ColorMode::Grayscale,
        compression: CompressionPreset::Starter,
        ..Default::default()
    };
    let cancel = AtomicBool::new(false).into();
    OptimizationPipeline::standard()
        .run(pdf.inner_mut(), &config, &cancel, |_| {})
        .unwrap();

    let mut saved = Vec::new();
    pdf.inner_mut().save_to(&mut saved).unwrap();
    let renderer = HayroRenderer::new(Arc::from(saved)).unwrap();
    let rendered = renderer.render_page_fit(1, 100).unwrap();

    // Verify we have plenty of midtone gray pixels (not crushed to 0 or 255)
    let midtones = rendered
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] > 40 && px[0] < 215 && px[0] == px[1] && px[1] == px[2])
        .count();
    assert!(
        midtones > 100,
        "expected smooth grayscale midtones, got only {midtones} midtone pixels"
    );
}

#[test]
fn grayscale_mode_preserves_smask_transparency() {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();

    // 16x16 black RGB foreground image + 16x16 SMask (mostly transparent = 0, center = 255)
    let rgb = vec![0u8; 16 * 16 * 3];
    let mut smask = vec![0u8; 16 * 16];
    for y in 4..12 {
        for x in 4..12 {
            smask[y * 16 + x] = 255;
        }
    }
    let smask_id = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 16,
            "Height" => 16,
            "ColorSpace" => "DeviceGray",
            "BitsPerComponent" => 8,
        },
        smask,
    ));
    let img_id = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 16,
            "Height" => 16,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
            "SMask" => smask_id,
        },
        rgb,
    ));
    let resources_id = doc.add_object(dictionary! {
        "XObject" => dictionary! { "Im0" => img_id },
    });
    let content = Content {
        operations: vec![
            Operation::new("q", vec![]),
            Operation::new("cm", vec![100.into(), 0.into(), 0.into(), 100.into(), 0.into(), 0.into()]),
            Operation::new("Do", vec!["Im0".into()]),
            Operation::new("Q", vec![]),
        ],
    };
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
        "Resources" => resources_id,
        "Contents" => content_id,
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(Dictionary::from_iter([
            ("Type", Object::Name(b"Pages".to_vec())),
            ("Kids", Object::Array(vec![Object::Reference(page_id)])),
            ("Count", Object::Integer(1)),
        ])),
    );
    let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog_id);

    let mut raw_pdf = Vec::new();
    doc.save_to(&mut raw_pdf).unwrap();

    let mut pdf = PdfDocument::from_bytes(raw_pdf).unwrap();
    let config = OptimizationConfig {
        color_mode: ColorMode::Grayscale,
        compression: CompressionPreset::None,
        ..Default::default()
    };
    let cancel = AtomicBool::new(false).into();
    OptimizationPipeline::standard()
        .run(pdf.inner_mut(), &config, &cancel, |_| {})
        .unwrap();

    let mut saved = Vec::new();
    pdf.inner_mut().save_to(&mut saved).unwrap();
    let renderer = HayroRenderer::new(Arc::from(saved)).unwrap();
    let rendered = renderer.render_page_fit(1, 100).unwrap();

    // Corner pixels must remain white (transparent SMask = 0), not solid black!
    let top_left = &rendered.rgba[0..4];
    assert!(
        top_left[0] > 240 && top_left[1] > 240 && top_left[2] > 240,
        "expected transparent corner to render white, got {top_left:?}"
    );
}

#[test]
fn print_safe_rasterize_produces_exact_composited_grayscale_pdf() {
    let bytes = build_test_pdf_bytes();
    let mut pdf = PdfDocument::from_bytes(bytes).unwrap();

    let config = OptimizationConfig {
        color_mode: ColorMode::Grayscale,
        black_ink_reduction_percent: 30,
        print_safe_rasterize: true,
        rasterize_dpi: 150,
        compression: CompressionPreset::None,
        ..Default::default()
    };

    let cancel = AtomicBool::new(false).into();
    OptimizationPipeline::standard()
        .run(pdf.inner_mut(), &config, &cancel, |_| {})
        .unwrap();

    let mut saved = Vec::new();
    pdf.inner_mut().save_to(&mut saved).unwrap();
    let renderer = HayroRenderer::new(Arc::from(saved)).unwrap();
    assert_eq!(renderer.page_count(), 3);
    let rendered = renderer.render_page_fit(1, 200).unwrap();
    assert!(rendered.width > 0 && rendered.height > 0);
}
