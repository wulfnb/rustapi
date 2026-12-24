//! Colours, type and icons, and the two GPUI themes built from them.
//!
//! The surface is carbon in the dark and paper in the light. Ember, the colour of the
//! app icon, is kept for the primary action, the current place, and where a drag lands,
//! so it always means "here" or "go". Methods and statuses have their own hues.
use gpui_kit::{
    assets::{icon_assets, Assets},
    component::{Theme, ThemeConfig, ThemeMode},
    App, AssetSource, Hsla, Result, SharedString, WindowAppearance,
};
use rustapi::{models::HttpMethod, storage::ThemeChoice};
use std::{borrow::Cow, rc::Rc};

/// Colour roles for one scheme, as `0xRRGGBB`.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// Behind editors and content.
    pub canvas: u32,
    /// Behind navigation and toolbars.
    pub panel: u32,
    /// Menus, dialogs, and hovered rows.
    pub raised: u32,
    pub line: u32,
    pub ink: u32,
    /// Secondary text; still readable on every surface.
    pub dim: u32,
    pub ember: u32,
    pub on_ember: u32,
    /// Behind the current item in a list.
    pub selected: u32,
    pub ok: u32,
    pub info: u32,
    pub warn: u32,
    pub danger: u32,
    pub danger_surface: u32,
    pub patch: u32,
    pub head: u32,
    pub options: u32,
    pub custom: u32,
}

pub const DARK: Palette = Palette {
    canvas: 0x1B1C21,
    panel: 0x222329,
    raised: 0x2A2C33,
    line: 0x363841,
    ink: 0xE8E6E3,
    dim: 0xA3A2A9,
    ember: 0xFF9A3D,
    on_ember: 0x2A1600,
    selected: 0x33343D,
    ok: 0x8CC98A,
    info: 0x6FB5F0,
    warn: 0xE4BE72,
    danger: 0xF08A8A,
    danger_surface: 0x432427,
    patch: 0xC79AE8,
    head: 0x6CC7CF,
    options: 0xB4B6BE,
    custom: 0xE0A070,
};

pub const LIGHT: Palette = Palette {
    canvas: 0xFBFBFC,
    panel: 0xF1F2F4,
    raised: 0xFFFFFF,
    line: 0xD9DBE0,
    ink: 0x1D1E22,
    dim: 0x5C5F69,
    ember: 0xB34700,
    on_ember: 0xFFFFFF,
    selected: 0xE2E4E9,
    ok: 0x246B2D,
    info: 0x1A66AE,
    warn: 0x8A5A00,
    danger: 0xB3261E,
    danger_surface: 0xFBE3E1,
    patch: 0x7A3FB0,
    head: 0x10707A,
    options: 0x5C5F69,
    custom: 0x8F4A12,
};

impl Palette {
    pub fn method(&self, method: &HttpMethod) -> u32 {
        match method {
            HttpMethod::GET => self.info,
            HttpMethod::POST => self.ok,
            HttpMethod::PUT => self.warn,
            HttpMethod::PATCH => self.patch,
            HttpMethod::DELETE => self.danger,
            HttpMethod::HEAD => self.head,
            HttpMethod::OPTIONS => self.options,
            HttpMethod::Custom(_) => self.custom,
        }
    }
    /// Colour of a response status; `0` is a request that never got an answer.
    pub fn status(&self, status: u16) -> u32 {
        match status {
            200..=299 => self.ok,
            300..=399 => self.info,
            400..=499 => self.warn,
            100..=199 => self.dim,
            _ => self.danger,
        }
    }
    fn config(&self, name: &str, mode: ThemeMode) -> Rc<ThemeConfig> {
        let hex = |c: u32| format!("#{c:06X}");
        let clear = |c: u32, alpha: u8| format!("#{c:06X}{alpha:02X}");
        let (canvas, panel, raised) = (hex(self.canvas), hex(self.panel), hex(self.raised));
        let (line, ink, dim) = (hex(self.line), hex(self.ink), hex(self.dim));
        let (ember, on_ember) = (hex(self.ember), hex(self.on_ember));
        let (selected, danger) = (hex(self.selected), hex(self.danger));
        let colour = |c: u32| serde_json::json!({ "color": hex(c) });
        let config = serde_json::json!({
            "name": name,
            "mode": if mode.is_dark() { "dark" } else { "light" },
            "font.size": 13.0,
            "mono_font.size": 12.5,
            "radius": 6,
            "radius.lg": 10,
            "shadow": false,
            "colors": {
                "background": canvas, "foreground": ink, "border": line, "input.border": line,
                "ring": ember, "caret": ember, "selection.background": clear(self.info, 0x55),
                "primary.background": ember, "primary.foreground": on_ember,
                "primary.hover.background": clear(self.ember, 0xE0),
                "primary.active.background": clear(self.ember, 0xC8),
                "button.primary.background": ember, "button.primary.foreground": on_ember,
                "button.primary.hover.background": clear(self.ember, 0xE0),
                "button.primary.active.background": clear(self.ember, 0xC8),
                "secondary.background": raised, "secondary.foreground": ink,
                "secondary.hover.background": selected, "secondary.active.background": selected,
                "button.background": raised, "button.foreground": ink,
                "button.hover.background": selected, "button.active.background": selected,
                "muted.background": panel, "muted.foreground": dim,
                "accent.background": selected, "accent.foreground": ink,
                "popover.background": raised, "popover.foreground": ink,
                "danger.background": danger, "danger.foreground": canvas,
                "danger.hover.background": clear(self.danger, 0xE0),
                "danger.active.background": clear(self.danger, 0xC8),
                "button.danger.background": danger, "button.danger.foreground": canvas,
                "button.danger.hover.background": clear(self.danger, 0xE0),
                "button.danger.active.background": clear(self.danger, 0xC8),
                "success.background": hex(self.ok), "success.foreground": canvas,
                "warning.background": hex(self.warn), "warning.foreground": canvas,
                "info.background": hex(self.info), "info.foreground": canvas,
                "link": hex(self.info), "link.hover": hex(self.info), "link.active": hex(self.info),
                "list.background": canvas, "list.hover.background": raised,
                "list.active.background": selected, "list.active.border": ember,
                "drag.border": ember, "drop_target.background": clear(self.ember, 0x22),
                "scrollbar.background": "#00000000",
                "scrollbar.thumb.background": clear(self.dim, 0x66),
                "scrollbar.thumb.hover.background": clear(self.dim, 0xAA),
                "title_bar.background": panel, "title_bar.border": line, "window.border": line,
                "overlay": if mode.is_dark() { "#00000099" } else { "#1D1E2266" },
            },
            "highlight": {
                "editor.background": canvas, "editor.foreground": ink,
                "editor.active_line.background": panel,
                "editor.line_number": dim, "editor.active_line_number": ink,
                "syntax": {
                    "string": colour(self.ok), "string.escape": colour(self.head),
                    "string.regex": colour(self.head), "string.special": colour(self.ok),
                    "text.literal": colour(self.ok), "number": colour(self.custom),
                    "boolean": colour(self.patch), "constant": colour(self.patch),
                    "keyword": colour(self.patch), "comment": colour(self.dim),
                    "comment.doc": colour(self.dim), "function": colour(self.warn),
                    "property": colour(self.info), "attribute": colour(self.warn),
                    "tag": colour(self.info), "type": colour(self.head),
                    "constructor": colour(self.head), "title": colour(self.warn),
                    "variable.special": colour(self.danger),
                },
            },
        });
        Rc::new(serde_json::from_value(config).expect("the built-in theme is valid"))
    }
}

/// `0xRRGGBB` as a GPUI colour.
pub fn colour(value: u32) -> Hsla {
    gpui_kit::rgb(value).into()
}

/// The palette of the scheme in use.
pub fn palette(cx: &App) -> &'static Palette {
    if Theme::global(cx).mode.is_dark() {
        &DARK
    } else {
        &LIGHT
    }
}

/// Switches to the chosen scheme; `System` follows `appearance`.
pub fn apply_theme(choice: ThemeChoice, appearance: WindowAppearance, cx: &mut App) {
    let dark = match choice {
        ThemeChoice::Dark => true,
        ThemeChoice::Light => false,
        ThemeChoice::System => matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    };
    let theme = Theme::global_mut(cx);
    theme.dark_theme = DARK.config("RustAPI dark", ThemeMode::Dark);
    theme.light_theme = LIGHT.config("RustAPI light", ThemeMode::Light);
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
}

icon_assets!(
    ExtraIcons,
    [Braces, Cookie, Clock, Download, Pencil, Radio, Send, Upload, Users, Workflow, Wrench, Zap]
);

/// The component library's icons plus the few only this app uses.
#[derive(Clone, Copy)]
pub struct Icons;
impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // An icon set reports a path it lacks as an error.
        match ExtraIcons.load(path) {
            Ok(Some(icon)) => Ok(Some(icon)),
            _ => Assets.load(path),
        }
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut icons = ExtraIcons.list(path).unwrap_or_default();
        icons.extend(Assets.list(path)?);
        Ok(icons)
    }
}
