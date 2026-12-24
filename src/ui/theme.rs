// Look: near-black with a faint cool tint, one turquoise accent, a yellow for what you hear, soft
// corners, Windows' own fonts. Amber stays the app's own colour: its icon and logo, and the
// warnings of the bottom bar.
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{CallWindowProcW, WM_SETTINGCHANGE, WNDPROC};
use windows::core::BOOL;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, Vec2, Visuals, epaint::text::FontTweak,
};

pub const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const BG: Color32 = hex(0x080909);
pub const SURFACE: Color32 = hex(0x111313);
pub const SURFACE_2: Color32 = hex(0x1a1c1c);
pub const SURFACE_3: Color32 = hex(0x232626);
pub const HOVER: Color32 = hex(0x313535);
pub const LINE: Color32 = hex(0x202323);
pub const LINE_STRONG: Color32 = hex(0x3a3e3e);
pub const TEXT: Color32 = hex(0xececec);
pub const TEXT_2: Color32 = hex(0xb4b4b4);
pub const TEXT_3: Color32 = hex(0x8e8e8e);
pub const ACCENT: Color32 = hex(0x22e1d3);
pub const ACCENT_TEXT: Color32 = hex(0x04201e);
pub const ACCENT_SOFT: Color32 = hex(0x1b3a38); // the accent at 15 % over SURFACE_2
/// What you hear (the headphones): the yellow of their faders and of the "Moi" buttons. The
/// accent is what the others hear.
pub const HEADPHONES: Color32 = hex(0xd8e83a);
pub const HEADPHONES_SOFT: Color32 = hex(0x2c2f0d);
/// The app's own colour: its icon and its logo; also what warns in the bottom bar.
pub const BRAND: Color32 = hex(0xe0a046);
pub const BRAND_TEXT: Color32 = hex(0x1c1407);
pub const DANGER: Color32 = hex(0xe2766a);
pub const WELL: Color32 = hex(0x040505); // text fields, slider rails, the track of a bar: under BG
/// The lit part of a bar you drag, over its rail (SURFACE_3).
pub const BAR_LIT: Color32 = hex(0x2c3030);
pub const OK: Color32 = hex(0x9fd8ae); // "all well": the same green as the covers' ink
/// The lit dots of a level meter.
pub const LED: Color32 = hex(0x62e22f);
pub const LED_OFF: Color32 = hex(0x2b2e2e);

pub const RAIL_WIDTH: f32 = 64.0; // the left rail: one tile a place
pub const STEPS_WIDTH: f32 = 208.0; // the steps of the installation, at the left of its window
pub const MICRO_WIDTH: f32 = 240.0;
pub const BAR_HEIGHT: f32 = 92.0; // the command bar at the bottom

// Covers of the sounds without a picture: dark fill, light initial.
pub const COVERS: [(Color32, Color32); 6] = [
    (hex(0x3a3123), hex(0xf0c27e)),
    (hex(0x1f3338), hex(0x8fd0de)),
    (hex(0x2d2a40), hex(0xbdb3f0)),
    (hex(0x24352a), hex(0x9fd8ae)),
    (hex(0x3a272b), hex(0xf0a9b4)),
    (hex(0x283042), hex(0xa6bdf0)),
];

pub const RADIUS: u8 = 8;
pub const GAP: f32 = 8.0;

// Segoe Fluent Icons (Windows 11), same code points in Segoe MDL2 Assets (Windows 10).
pub const I_SEARCH: &str = "\u{E721}";
pub const I_ADD: &str = "\u{E710}";
pub const I_SETTINGS: &str = "\u{E713}";
pub const I_STOP: &str = "\u{E71A}";
pub const I_PLAY: &str = "\u{E768}";
pub const I_PAUSE: &str = "\u{E769}";
pub const I_LOOP: &str = "\u{E8EE}";
pub const I_CLOSE: &str = "\u{E711}";
pub const I_STAR: &str = "\u{E735}";
pub const I_MORE: &str = "\u{E712}";
pub const I_WARNING: &str = "\u{E7BA}";
pub const I_CHECK: &str = "\u{E73E}";
pub const I_UPDATE: &str = "\u{E896}"; // download
pub const I_CHEVRON: &str = "\u{E70D}"; // down
pub const I_HEADPHONES: &str = "\u{E7F6}";
pub const I_GRID: &str = "\u{E80A}";
pub const I_STAR_OUTLINE: &str = "\u{E734}";
pub const I_GLOBE: &str = "\u{E774}";
pub const I_EQUALIZER: &str = "\u{E9E9}";
pub const I_MIC: &str = "\u{E720}";
pub const I_VOLUME: &str = "\u{E767}";
pub const I_MUTE: &str = "\u{E74F}";
pub const I_EDIT: &str = "\u{E70F}";
pub const I_KEYBOARD: &str = "\u{E765}";
pub const I_RESTART: &str = "\u{E72C}";
pub const I_LAYERS: &str = "\u{E81E}";
pub const I_CUT: &str = "\u{E8C6}";

pub fn strong() -> FontFamily {
    FontFamily::Name("strong".into())
}

pub fn icons() -> FontFamily {
    FontFamily::Name("icons".into())
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, icons())
}

/// The app's icon, drawn: three dark sound bars on an amber rounded square. RGBA, `size` × `size`,
/// edges smoothed by 4 × 4 samples per pixel.
pub fn app_icon(size: u32) -> Vec<u8> {
    let n = size as f32;
    let radius = n * 0.22;
    let bar_width = n * 0.13;
    let bars = [(0.29, 0.40), (0.50, 0.64), (0.71, 0.40)]; // (center x, height), of the size
    let in_square = |x: f32, y: f32| {
        let dx = (radius - x).max(x - (n - radius)).max(0.0);
        let dy = (radius - y).max(y - (n - radius)).max(0.0);
        dx * dx + dy * dy <= radius * radius
    };
    let in_bar = |x: f32, y: f32| {
        bars.iter().any(|&(cx, h)| {
            (x - cx * n).abs() <= bar_width / 2.0 && (y - n / 2.0).abs() <= h * n / 2.0
        })
    };
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut square, mut bar) = (0u32, 0u32);
            for s in 0..16 {
                let x = px as f32 + ((s % 4) as f32 + 0.5) / 4.0;
                let y = py as f32 + ((s / 4) as f32 + 0.5) / 4.0;
                if in_square(x, y) {
                    square += 1;
                    bar += u32::from(in_bar(x, y));
                }
            }
            let t = if square > 0 {
                bar as f32 / square as f32
            } else {
                0.0
            };
            let mix = |a: u8, b: u8| (f32::from(a) * (1.0 - t) + f32::from(b) * t).round() as u8;
            rgba.extend([
                mix(BRAND.r(), BRAND_TEXT.r()),
                mix(BRAND.g(), BRAND_TEXT.g()),
                mix(BRAND.b(), BRAND_TEXT.b()),
                (square * 255 / 16) as u8,
            ]);
        }
    }
    rgba
}

fn system_font(names: &[&str]) -> Option<Vec<u8>> {
    let dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:\\Windows".into())
        .join("Fonts");
    names.iter().find_map(|n| std::fs::read(dir.join(n)).ok())
}

/// A dark title bar, whatever the Windows theme (light app mode included), in the colour of the
/// window where Windows allows it.
///
/// egui asks winit for a dark window (ThemePreference::Dark in `install`), but winit forgets it
/// and puts the system's theme back on every WM_SETTINGCHANGE Windows broadcasts: the window
/// procedure is chained to set it dark again after.
pub fn dark_title_bar(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWLP_WNDPROC, GetWindowLongPtrW, SetWindowLongPtrW,
    };
    if let Ok(handle) = cc.window_handle()
        && let RawWindowHandle::Win32(h) = handle.as_raw()
    {
        let hwnd = HWND(h.hwnd.get() as _);
        set_dark(hwnd);
        unsafe {
            PREVIOUS_WNDPROC.store(GetWindowLongPtrW(hwnd, GWLP_WNDPROC), Ordering::Relaxed);
            SetWindowLongPtrW(hwnd, GWLP_WNDPROC, keep_dark as *const () as isize);
        }
    }
}

static PREVIOUS_WNDPROC: AtomicIsize = AtomicIsize::new(0);

/// The attribute, then a redraw of the frame: DWM does not always repaint the caption by itself.
fn set_dark(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindowVisible, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SetWindowPos,
    };
    let on = BOOL(1);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const on).cast(),
            size_of::<BOOL>() as u32,
        );
        // Windows 11 only: the title bar takes the colour of the window; before, the call fails
        // and the bar stays the dark grey of the system.
        let caption =
            COLORREF(u32::from(BG.r()) | u32::from(BG.g()) << 8 | u32::from(BG.b()) << 16);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&raw const caption).cast(),
            size_of::<COLORREF>() as u32,
        );
        if IsWindowVisible(hwnd).as_bool() {
            let flags = SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER;
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags);
        }
    }
}

unsafe extern "system" fn keep_dark(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Set before this procedure was installed: never null here.
    let previous: WNDPROC =
        unsafe { std::mem::transmute(PREVIOUS_WNDPROC.load(Ordering::Relaxed)) };
    let result = unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) };
    if msg == WM_SETTINGCHANGE {
        set_dark(hwnd);
    }
    result
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, files: &[&str], tweak: FontTweak| -> bool {
        let Some(bytes) = system_font(files) else {
            return false;
        };
        fonts.font_data.insert(
            name.into(),
            Arc::new(FontData::from_owned(bytes).tweak(tweak)),
        );
        true
    };
    let body = add("segoe", &["segoeui.ttf"], FontTweak::default());
    let semibold = add(
        "segoe-sb",
        &["seguisb.ttf", "segoeuib.ttf"],
        FontTweak::default(),
    );
    let icon = add(
        "icons",
        &["SegoeIcons.ttf", "segmdl2.ttf"],
        FontTweak {
            y_offset_factor: 0.08,
            ..Default::default()
        },
    );
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    if body {
        proportional.insert(0, "segoe".into());
    }
    if icon {
        proportional.push("icons".into()); // icons inline in labels and buttons
    }
    let mut strong_list = fonts.families[&FontFamily::Proportional].clone();
    if semibold {
        strong_list.insert(0, "segoe-sb".into());
    }
    fonts.families.insert(strong(), strong_list);
    let mut icon_list = vec![];
    if icon {
        icon_list.push("icons".to_string());
    }
    icon_list.extend(fonts.families[&FontFamily::Proportional].clone());
    fonts.families.insert(icons(), icon_list);
    ctx.set_fonts(fonts);
    // Dark, not "follow the system": egui hands this choice on to the window's title bar.
    ctx.set_theme(egui::ThemePreference::Dark);

    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Heading, FontId::new(17.0, strong())),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = Vec2::new(GAP, 6.0);
        s.button_padding = Vec2::new(12.0, 5.0);
        s.interact_size = Vec2::new(28.0, 30.0);
        s.slider_width = 140.0;
        s.slider_rail_height = 4.0;
        s.combo_height = 320.0;
        s.window_margin = Margin::same(20);
        s.menu_margin = Margin::same(6);
        s.icon_width = 16.0;
        s.icon_width_inner = 10.0;
        style.visuals = visuals();
    });
}

fn visuals() -> Visuals {
    let mut v = Visuals::dark();
    let r = CornerRadius::same(RADIUS);
    v.override_text_color = None;
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.window_stroke = Stroke::new(1.0, LINE_STRONG);
    v.window_corner_radius = CornerRadius::same(10);
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };
    v.menu_corner_radius = r;
    v.faint_bg_color = SURFACE;
    v.extreme_bg_color = WELL;
    v.text_edit_bg_color = Some(WELL);
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = BRAND;
    v.error_fg_color = DANGER;
    v.selection.bg_fill = ACCENT_SOFT;
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.striped = false;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = SURFACE;
    w.noninteractive.weak_bg_fill = SURFACE;
    w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_2);
    w.noninteractive.corner_radius = r;
    for (state, fill, stroke, text) in [
        (&mut w.inactive, SURFACE_3, LINE, TEXT),
        (&mut w.hovered, HOVER, LINE_STRONG, TEXT),
        (&mut w.active, HOVER, ACCENT, TEXT),
        (&mut w.open, SURFACE_3, LINE_STRONG, TEXT),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, stroke);
        state.fg_stroke = Stroke::new(1.5, text);
        state.corner_radius = r;
        state.expansion = 0.0;
    }
    // Slider handles and check marks in the accent.
    w.inactive.fg_stroke = Stroke::new(1.5, TEXT);
    v
}
