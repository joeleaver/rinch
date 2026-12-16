//! Image fixtures: `object-fit` and sizing.

use rinch::prelude::*;

/// Generate a small test PNG as a data URI.
/// Creates a colored rectangle with a diagonal line pattern for easy visual identification.
fn make_test_image_data_uri(width: u32, height: u32) -> String {
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            // Gradient: red increases left→right, blue increases top→bottom
            let r = (x * 255 / width.max(1)) as u8;
            let g = 80u8;
            let b = (y * 255 / height.max(1)) as u8;
            // Diagonal stripe pattern every 16px
            let on_stripe = ((x + y) / 8) % 2 == 0;
            if on_stripe {
                pixels[i] = r;
                pixels[i + 1] = g;
                pixels[i + 2] = b;
            } else {
                pixels[i] = r.saturating_add(40);
                pixels[i + 1] = g.saturating_add(40);
                pixels[i + 2] = b.saturating_add(40);
            }
            pixels[i + 3] = 255;
        }
    }

    // Encode to PNG
    let mut png_data = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_data, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("PNG header");
        writer.write_image_data(&pixels).expect("PNG data");
    }

    // Base64 encode
    let mut b64 = String::new();
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut i = 0;
    while i < png_data.len() {
        let b0 = png_data[i] as u32;
        let b1 = if i + 1 < png_data.len() {
            png_data[i + 1] as u32
        } else {
            0
        };
        let b2 = if i + 2 < png_data.len() {
            png_data[i + 2] as u32
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        b64.push(alphabet[((triple >> 18) & 0x3F) as usize] as char);
        b64.push(alphabet[((triple >> 12) & 0x3F) as usize] as char);
        if i + 1 < png_data.len() {
            b64.push(alphabet[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            b64.push('=');
        }
        if i + 2 < png_data.len() {
            b64.push(alphabet[(triple & 0x3F) as usize] as char);
        } else {
            b64.push('=');
        }
        i += 3;
    }

    format!("data:image/png;base64,{}", b64)
}

pub(super) fn test_image_object_fit(__scope: &mut RenderScope) -> NodeHandle {
    // Use a 100x60 source image in various 120x120 containers to test all object-fit modes
    let data_uri = make_test_image_data_uri(100, 60);
    let tall_uri = make_test_image_data_uri(60, 100);

    // Helper to create a labeled image cell
    let make_cell = |scope: &mut RenderScope, label: &str, fit: &str, src: &str| {
        let __scope = scope;
        let img_style = format!("width: 120px; height: 120px; object-fit: {};", fit);
        let img_node = rsx! { img {} };
        img_node.set_attribute("style", &img_style);
        img_node.set_attribute("src", src);
        rsx! {
            div {
                style: "display: flex; flex-direction: column; align-items: center; gap: 4px;",
                div { style: "font-size: 12px; text-align: center;", {label} }
                div {
                    style: "width: 120px; height: 120px; border: 1px solid #dee2e6;",
                    {img_node}
                }
            }
        }
    };

    let mut row1_cells: Vec<NodeHandle> = Vec::new();
    for (label, fit) in [
        ("fill", "fill"),
        ("contain", "contain"),
        ("cover", "cover"),
        ("none", "none"),
        ("scale-down", "scale-down"),
    ] {
        row1_cells.push(make_cell(__scope, label, fit, &data_uri));
    }

    let mut row2_cells: Vec<NodeHandle> = Vec::new();
    for (label, fit) in [
        ("fill (tall)", "fill"),
        ("contain (tall)", "contain"),
        ("cover (tall)", "cover"),
        ("none (tall)", "none"),
        ("scale-down (tall)", "scale-down"),
    ] {
        row2_cells.push(make_cell(__scope, label, fit, &tall_uri));
    }

    rsx! {
        div {
            style: "display: flex; flex-direction: column; gap: 12px; padding: 12px; background: #f8f9fa;",
            div { style: "display: flex; gap: 12px;", {row1_cells} }
            div { style: "display: flex; gap: 12px;", {row2_cells} }
        }
    }
}

pub(super) fn test_image_sizing(__scope: &mut RenderScope) -> NodeHandle {
    let data_uri = make_test_image_data_uri(200, 120);

    let make_case = |scope: &mut RenderScope, label: &str, img_style: &str, src: &str| {
        let __scope = scope;
        let img_node = rsx! { img {} };
        if !img_style.is_empty() {
            img_node.set_attribute("style", img_style);
        }
        img_node.set_attribute("src", src);
        rsx! {
            div {
                style: "display: flex; flex-direction: column; gap: 4px;",
                div { style: "font-size: 12px;", {label} }
                div { style: "border: 1px solid #dee2e6;", {img_node} }
            }
        }
    };

    let r1c1 = make_case(
        __scope,
        "width: 100px (auto height)",
        "width: 100px;",
        &data_uri,
    );
    let r1c2 = make_case(
        __scope,
        "height: 80px (auto width)",
        "height: 80px;",
        &data_uri,
    );
    let r1c3 = make_case(__scope, "no size (intrinsic)", "", &data_uri);
    let r2c1 = make_case(
        __scope,
        "100x100 (fill)",
        "width: 100px; height: 100px;",
        &data_uri,
    );
    let r2c2 = make_case(
        __scope,
        "100x100 (contain)",
        "width: 100px; height: 100px; object-fit: contain;",
        &data_uri,
    );
    let r2c3 = make_case(
        __scope,
        "100x100 (cover)",
        "width: 100px; height: 100px; object-fit: cover;",
        &data_uri,
    );

    rsx! {
        div {
            style: "display: flex; flex-direction: column; gap: 12px; padding: 12px; background: #f8f9fa;",
            div {
                style: "display: flex; gap: 16px; align-items: flex-start;",
                {r1c1} {r1c2} {r1c3}
            }
            div {
                style: "display: flex; gap: 16px; align-items: flex-start;",
                {r2c1} {r2c2} {r2c3}
            }
        }
    }
}
