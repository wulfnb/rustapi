//! RustAPI - A fast, file-based API testing client inspired by Bruno
//!
//! Features:
//! - Collections stored as JSON files (Git-friendly)
//! - Environment variables with {{variable}} syntax
//! - Support for GET, POST, PUT, DELETE, PATCH, HEAD, OPTIONS
//! - Headers, query params, body (JSON, text, form data, URL encoded)
//! - Authentication (Bearer Token, Basic Auth, API Key)
//! - Code generation (cURL, Python, JavaScript, Rust)
//! - Request history
//! - Multiple tabs support
//! - Light and dark themes
// The theme is one large `json!` value.
#![recursion_limit = "256"]

mod app;
mod ui;

#[cfg(test)]
#[path = "../tests/support/gpui.rs"]
mod test_support;

use app::RustApiApp;
use gpui_kit::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use rustapi::{http, models, storage};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match rustapi::cli::dispatch(&args) {
        Ok(Some(code)) => std::process::exit(code),
        Ok(None) => {}
        Err(e) => {
            eprintln!("{e:#}");
            std::process::exit(2);
        }
    }
    let smoke_test = args.first().is_some_and(|arg| arg == "--smoke-test");
    // Set once the window has drawn, so that a window which never appears is a failure.
    let drawn = Arc::new(AtomicBool::new(false));
    let seen = drawn.clone();
    gpui_kit::application()
        .with_assets(ui::theme::Icons)
        .run(move |cx| {
            // GPUI would otherwise wait for ever behind a window nobody can see.
            if cx.compositor_name() == "headless" {
                eprintln!("Error: there is no display to open a window on. See rustapi --help for commands that need none.");
                std::process::exit(1);
            }
            gpui_kit::init(cx);
            open_main_window(smoke_test.then_some(seen), cx);
        });
    // macOS ends the program without coming back here.
    if smoke_test && !drawn.load(Ordering::Relaxed) {
        eprintln!("RustAPI desktop smoke test failed: the window was never drawn");
        std::process::exit(1);
    }
}

/// Opens the window and leaves the program once it closes. With `smoke`, closes it again
/// after a few frames.
fn open_main_window(smoke: Option<Arc<AtomicBool>>, cx: &mut App) {
    // macOS takes the Dock icon from the bundle and Windows from the executable.
    let icon = image::load_from_memory(include_bytes!("../assets/icons/rustapi-icon-256.png"))
        .ok()
        .map(|icon| Arc::new(icon.to_rgba8()));
    let bounds = Bounds::centered(None, size(px(1400.), px(900.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(800.), px(600.))),
        titlebar: Some(TitlebarOptions {
            title: Some("RustAPI - API Testing Client".into()),
            ..Default::default()
        }),
        // Wayland ignores window icons; launchers match this to rustapi.desktop.
        app_id: Some("rustapi".into()),
        icon,
        ..Default::default()
    };
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| {
            let mut app = RustApiApp::default();
            if let Some(drawn) = smoke {
                let request = models::ApiRequest::new("Startup smoke test");
                app.tab_manager.open_tab(request, None);
                close_after_frames(3, drawn, window);
            }
            app.attach(window, cx);
            app
        })
    });
    cx.spawn(async move |_| {
        if let Err(error) = opened.await {
            eprintln!("Error: could not open the window: {error:#}");
            std::process::exit(1);
        }
    })
    .detach();
}
fn close_after_frames(frames: u8, drawn: Arc<AtomicBool>, window: &mut gpui_kit::Window) {
    window.on_next_frame(move |window, _| {
        if frames == 0 {
            drawn.store(true, Ordering::Relaxed);
            println!("RustAPI desktop smoke test passed");
            window.remove_window();
        } else {
            window.refresh();
            close_after_frames(frames - 1, drawn, window);
        }
    });
}
