//! Closer looks at a response: coloured source, JSON tree, bytes, and images.
use super::{kit::*, theme::colour};
use crate::models::ApiResponse;
use anyhow::{ensure, Result};
use gpui_kit::{
    assets::IconName,
    component::{label::Label, scroll::ScrollableElement, Icon},
    div, img,
    prelude::*,
    px, relative, AnyElement, RenderImage, Role, TestSupportExt,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// The last image shown, so it is decoded once and not in every frame.
pub struct ImagePreview {
    digest: Vec<u8>,
    result: Result<Arc<RenderImage>, String>,
}

/// Decodes a PNG or JPEG within limits that keep a hostile image from exhausting memory.
pub fn decode_response_image(bytes: &[u8]) -> Result<image::RgbaImage> {
    ensure!(
        bytes.len() <= 8 * 1024 * 1024,
        "Image preview input exceeds 8 MiB"
    );
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    ensure!(
        matches!(
            reader.format(),
            Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
        ),
        "Preview supports PNG and JPEG images"
    );
    let (width, height) = reader.into_dimensions()?;
    ensure!(
        width <= 4096 && height <= 4096 && (width as u64) * (height as u64) <= 4 * 1024 * 1024,
        "Image dimensions exceed preview limits"
    );
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?.into_rgba8())
}
fn texture(mut image: image::RgbaImage) -> Arc<RenderImage> {
    // GPUI draws BGRA.
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(image)]))
}

pub fn response_hex(bytes: &[u8]) -> String {
    bytes[..bytes.len().min(4096)]
        .chunks(16)
        .enumerate()
        .map(|(index, chunk)| {
            let line: Vec<_> = chunk.iter().map(|byte| format!("{byte:02x}")).collect();
            format!("{:08x}  {}", index * 16, line.join(" "))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Coloured source that fills the pane, up to the size colouring stays quick for.
pub fn code(ui: &mut Ui, body: &str, language: &'static str) -> AnyElement {
    let text = rustapi::utils::truncate_str(body, 64 * 1024);
    let cut = text.len() < body.len();
    let editor = ui
        .viewer("Response body", language, 100., text.to_string())
        .appearance(false)
        .h(relative(1.));
    col()
        .size_full()
        .children(cut.then(|| {
            div()
                .flex_none()
                .px_3()
                .py_1()
                .child(ui.hint("Coloured view limited to 64 KiB; use Raw or Download for more."))
        }))
        .child(div().flex_1().min_h_0().child(editor))
        .into_any_element()
}

pub fn tree(ui: &mut Ui, response: &ApiResponse) -> AnyElement {
    let key = ui.id("pointer");
    ui.app.view.drafts.entry(key.clone()).or_default();
    let pointer = ui.app.view.drafts[&key].clone();
    let filter = ui.input(
        "JSON Pointer",
        "Start at, e.g. /items/0",
        Lens::new(move |app| app.view.drafts.get_mut(&key)),
    );
    let content = match serde_json::from_str::<serde_json::Value>(&response.body) {
        Err(error) => ui
            .hint(format!("This is not complete, valid JSON: {error}"))
            .into_any_element(),
        Ok(value) => match value.pointer(&pointer) {
            None => ui.hint("No value at this JSON Pointer.").into_any_element(),
            Some(value) => {
                let mut budget = 1000;
                let mut rows = vec![];
                branch(ui, &mut rows, &pointer, "$", value, 0, &mut budget);
                col()
                    .children(rows)
                    .children((budget == 0).then(|| {
                        ui.hint("Showing the first 1000 values. Narrow it with a JSON Pointer.")
                    }))
                    .into_any_element()
            }
        },
    };
    col()
        .gap_2()
        .child(div().w(px(300.)).child(filter))
        .child(content)
        .into_any_element()
}
fn branch(
    ui: &Ui,
    rows: &mut Vec<AnyElement>,
    path: &str,
    key: &str,
    value: &serde_json::Value,
    depth: usize,
    budget: &mut usize,
) {
    use serde_json::Value;
    if *budget == 0 || depth > 32 {
        return;
    }
    *budget -= 1;
    let p = ui.palette();
    let indent = px(16. * depth as f32);
    let children: Vec<(String, &Value)> = match value {
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| (key.clone(), value))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, value)| (index.to_string(), value))
            .collect(),
        _ => {
            let tint = match value {
                Value::String(_) => p.ok,
                Value::Number(_) => p.custom,
                _ => p.patch,
            };
            let text = value.to_string();
            rows.push(
                row()
                    .items_start()
                    .pl(indent + px(18.))
                    .py_0p5()
                    .gap_1()
                    .child(ui.mono(format!("{key}:")).text_color(colour(p.info)))
                    .child(
                        div().min_w_0().child(
                            ui.mono(rustapi::utils::truncate_str(&text, 512).to_string())
                                .text_color(colour(tint)),
                        ),
                    )
                    .into_any_element(),
            );
            return;
        }
    };
    let count = children.len();
    let summary = match (value.is_array(), count) {
        (true, 1) => "[1 item]".to_owned(),
        (true, n) => format!("[{n} items]"),
        (false, 1) => "{1 field}".to_owned(),
        (false, n) => format!("{{{n} fields}}"),
    };
    let name = format!("node{path}");
    let open = ui.is_open(&name, depth == 0);
    rows.push(
        pressable(
            ui.element_id(&name),
            format!("{key} {summary}"),
            Role::Button,
        )
        .aria_expanded(open)
        .on_click(ui.toggle(&name, open))
        .pl(indent)
        .py_0p5()
        .gap_1()
        .child(
            Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .size(px(13.))
            .text_color(ui.dim()),
        )
        .child(ui.mono(key.to_owned()).text_color(colour(p.info)))
        .child(ui.mono(summary).text_color(ui.dim()))
        .test_support()
        .into_any_element(),
    );
    if open {
        for (key, value) in children {
            let step = key.replace('~', "~0").replace('/', "~1");
            branch(
                ui,
                rows,
                &format!("{path}/{step}"),
                &key,
                value,
                depth + 1,
                budget,
            );
        }
    }
}

pub fn preview(ui: &mut Ui, response: &ApiResponse) -> AnyElement {
    let mime = response
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("content-type"))
        .map_or("", |(_, value)| value.as_str());
    if mime.starts_with("image/") {
        return image_preview(ui, response);
    }
    if mime.contains("json") || response.body.trim_start().starts_with(['{', '[']) {
        let tree = tree(ui, response);
        return col()
            .p_3()
            .child(tree)
            .size_full()
            .overflow_y_scrollbar()
            .id(ui.element_id("scroll"))
            .into_any_element();
    }
    let language = if mime.contains("html") {
        "html"
    } else if mime.contains("xml") {
        "xml"
    } else {
        "text"
    };
    let source = code(ui, &response.body, language);
    col()
        .size_full()
        .child(div().flex_none().px_3().py_1().child(
            ui.hint("Shown as source. Nothing in it runs, and nothing it links to is loaded."),
        ))
        .child(div().flex_1().min_h_0().child(source))
        .into_any_element()
}
fn image_preview(ui: &mut Ui, response: &ApiResponse) -> AnyElement {
    let bytes = if response.raw_body.is_empty() {
        response.body.as_bytes()
    } else {
        &response.raw_body
    };
    let digest = Sha256::digest(bytes).to_vec();
    if ui
        .app
        .view
        .image
        .as_ref()
        .is_none_or(|image| image.digest != digest)
    {
        let result = decode_response_image(bytes)
            .map(texture)
            .map_err(|error| error.to_string());
        ui.app.view.image = Some(ImagePreview { digest, result });
    }
    match &ui.app.view.image.as_ref().expect("just decoded").result {
        Ok(texture) => {
            let size = texture.size(0);
            let label = format!("{} × {} pixels", size.width.0, size.height.0);
            col()
                .size_full()
                .p_3()
                .gap_2()
                .child(Label::new(label).text_size(px(12.)).text_color(ui.dim()))
                .child(
                    div().flex_1().min_h_0().child(
                        img(texture.clone())
                            .size_full()
                            .object_fit(gpui_kit::ObjectFit::ScaleDown),
                    ),
                )
                .into_any_element()
        }
        Err(error) => div()
            .p_3()
            .child(ui.error(format!(
                "{error}. Download the response to open it elsewhere."
            )))
            .into_any_element(),
    }
}
