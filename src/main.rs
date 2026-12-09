// Ocultar la ventana de consola en compilaciones release para Windows 11
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod editor;
mod win32;

use editor::{
    Annotation, EditorState, EditorTool, ScrollStitcher, build_hue_bar, build_magnifier_6x,
    build_sv_gradient, color_shades, crop_circle_masked, crop_freehand_masked, crop_rect,
    hsv_to_rgb, parse_hex_color, rgb_to_cmyk, rgb_to_hsl, rgb_to_hsv, sanitize_static_text,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use win32::{
    CapturedMonitor, ScrollBorderOverlay, SingleInstanceGuard, WindowBounds,
    apply_window_icon_wm_seticon, capture_monitor_at_cursor, capture_screen_rect,
    center_window_on_cursor_monitor, copy_rgba_to_clipboard, copy_text_to_clipboard,
    disable_windows_snipping_printscreen, enumerate_visible_windows, force_window_foreground,
    get_cursor_pos, is_windows_light_theme,
    open_windows_emoji_panel, pick_save_image_path, run_windows_ocr, set_overlay_active,
    start_print_screen_listener,
};

slint::include_modules!();

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThemeMode {
    System,
    Light,
    Dark,
}

impl ThemeMode {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Light,
            2 => Self::Dark,
            _ => Self::System,
        }
    }

    fn to_u8(self) -> u8 {
        match self {
            Self::System => 0,
            Self::Light => 1,
            Self::Dark => 2,
        }
    }

    fn mode_key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn from_key(s: &str) -> Self {
        match s {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }

    fn is_light(self) -> bool {
        match self {
            Self::System => is_windows_light_theme(),
            Self::Light => true,
            Self::Dark => false,
        }
    }
}

fn load_embedded_icon_rgba() -> (Vec<u8>, u32, u32) {
    const ICO_BYTES: &[u8] = include_bytes!("../assets/icon.ico");
    if let Ok(img) = image::load_from_memory_with_format(ICO_BYTES, image::ImageFormat::Ico) {
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        return (rgba.into_raw(), w, h);
    }

    // Fallback mínimo si fallara la lectura
    let size = 32u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for px in rgba.chunks_exact_mut(4) {
        px.copy_from_slice(&[155, 89, 182, 255]);
    }
    (rgba, size, size)
}

fn create_tray_icon() -> Result<Icon, tray_icon::BadIcon> {
    let (rgba, w, h) = load_embedded_icon_rgba();
    Icon::from_rgba(rgba, w, h)
}

fn create_slint_window_icon() -> slint::Image {
    let (rgba, w, h) = load_embedded_icon_rgba();
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
    let dst = buf.make_mut_slice();
    for (i, px) in dst.iter_mut().enumerate() {
        let base = i * 4;
        *px = slint::Rgba8Pixel::new(rgba[base], rgba[base + 1], rgba[base + 2], rgba[base + 3]);
    }
    slint::Image::from_rgba8(buf)
}

fn show_and_center(ui: &AppWindow, theme: ThemeMode) {
    ui.set_is_light_theme(theme.is_light());
    ui.set_theme_mode(theme.mode_key().into());
    ui.set_theme_dropdown_open(false);
    ui.set_folder_open(false);
    ui.set_tooltip_visible(false);
    center_window_on_cursor_monitor(ui.window());
    let _ = ui.show();
    center_window_on_cursor_monitor(ui.window());
    let (rgba, w, h) = load_embedded_icon_rgba();
    apply_window_icon_wm_seticon("LamTools", &rgba, w, h);
    force_window_foreground("LamTools");
    ui.invoke_focus_main();
}

fn update_overlay_probe(
    ov: &OverlayWindow,
    cap: &CapturedMonitor,
    windows: &[WindowBounds],
    lx: f32,
    ly: f32,
) {
    if lx < 0.0 || ly < 0.0 || ov.get_editing() || ov.get_color_card_open() || ov.get_ocr_panel_open() {
        return;
    }

    let scale = ov.window().scale_factor().max(1.0);
    let px = ((lx * scale).round() as i32).clamp(0, cap.width.saturating_sub(1) as i32);
    let py = ((ly * scale).round() as i32).clamp(0, cap.height.saturating_sub(1) as i32);

    ov.set_coord_x(cap.left + px);
    ov.set_coord_y(cap.top + py);
    ov.set_magnifier_image(slint::Image::from_rgba8(build_magnifier_6x(cap, px, py)));

    let mode = ov.get_mode();
    if mode == "color-picker" {
        let idx = (py as u32 * cap.width + px as u32) as usize;
        if let Some(pixel) = cap.pixels.as_slice().get(idx) {
            let hex = format!("#{:02X}{:02X}{:02X}", pixel.r, pixel.g, pixel.b);
            let rgb = format!("{}, {}, {}", pixel.r, pixel.g, pixel.b);
            ov.set_picked_color(slint::Color::from_rgb_u8(pixel.r, pixel.g, pixel.b));
            ov.set_picked_hex(hex.into());
            ov.set_picked_rgb(rgb.into());
        }
    } else if mode == "capture-window" {
        let gx = cap.left + px;
        let gy = cap.top + py;
        if let Some(win) = windows
            .iter()
            .find(|w| gx >= w.left && gx < w.right && gy >= w.top && gy < w.bottom)
        {
            ov.set_has_window_rect(true);
            ov.set_win_x((win.left - cap.left) as f32 / scale);
            ov.set_win_y((win.top - cap.top) as f32 / scale);
            ov.set_win_w((win.right - win.left) as f32 / scale);
            ov.set_win_h((win.bottom - win.top) as f32 / scale);
        } else {
            ov.set_has_window_rect(false);
        }
    }
}

struct OverlayResources {
    overlay: Rc<RefCell<Option<OverlayWindow>>>,
    scroll_ctrl: Rc<RefCell<Option<ScrollControlWindow>>>,
    scroll_border: Rc<RefCell<Option<ScrollBorderOverlay>>>,
    scroll_stitcher: Rc<RefCell<Option<ScrollStitcher>>>,
    scroll_finish_fn: Rc<RefCell<Option<Box<dyn Fn()>>>>,
    capture: Rc<RefCell<Option<CapturedMonitor>>>,
    editor_state: Rc<RefCell<Option<EditorState>>>,
    freehand_points: Rc<RefCell<Vec<(f32, f32)>>>,
    freehand_path: Rc<RefCell<String>>,
    detected_windows: Rc<RefCell<Vec<WindowBounds>>>,
    active_monitor_bounds: Rc<RefCell<(i32, i32, u32, u32)>>,
    cursor_timer: Rc<slint::Timer>,
    scroll_timer: Rc<slint::Timer>,
}

impl Clone for OverlayResources {
    fn clone(&self) -> Self {
        Self {
            overlay: Rc::clone(&self.overlay),
            scroll_ctrl: Rc::clone(&self.scroll_ctrl),
            scroll_border: Rc::clone(&self.scroll_border),
            scroll_stitcher: Rc::clone(&self.scroll_stitcher),
            scroll_finish_fn: Rc::clone(&self.scroll_finish_fn),
            capture: Rc::clone(&self.capture),
            editor_state: Rc::clone(&self.editor_state),
            freehand_points: Rc::clone(&self.freehand_points),
            freehand_path: Rc::clone(&self.freehand_path),
            detected_windows: Rc::clone(&self.detected_windows),
            active_monitor_bounds: Rc::clone(&self.active_monitor_bounds),
            cursor_timer: Rc::clone(&self.cursor_timer),
            scroll_timer: Rc::clone(&self.scroll_timer),
        }
    }
}

fn destroy_overlay_and_free_ram(res: &OverlayResources) {
    set_overlay_active(false);
    res.cursor_timer.stop();
    res.scroll_timer.stop();
    *res.scroll_finish_fn.borrow_mut() = None;

    if let Some(sb) = res.scroll_border.borrow_mut().take() {
        drop(sb);
    }
    if let Some(sc) = res.scroll_ctrl.borrow_mut().take() {
        let _ = sc.hide();
        drop(sc);
    }
    if let Some(st) = res.scroll_stitcher.borrow_mut().take() {
        drop(st);
    }

    if let Some(ov) = res.overlay.borrow_mut().take() {
        ov.set_editing(false);
        ov.set_text_box_active(false);
        ov.set_color_card_open(false);
        ov.set_ocr_panel_open(false);
        ov.set_color_popover_open(false);
        ov.set_thickness_popover_open(false);
        ov.set_arrows_menu_open(false);
        ov.set_shapes_menu_open(false);
        ov.set_font_menu_open(false);
        ov.set_dragging(false);
        ov.set_has_window_rect(false);
        ov.set_cursor_x(-1.0);
        ov.set_cursor_y(-1.0);
        ov.set_freehand_commands("".into());
        ov.set_text_to_place("".into());
        ov.set_ocr_extracted_text("".into());
        ov.set_sv_gradient_image(slint::Image::default());
        ov.set_hue_gradient_image(slint::Image::default());
        ov.set_edited_image(slint::Image::default());
        ov.set_magnifier_image(slint::Image::default());
        ov.set_screen_snapshot(slint::Image::default());
        let _ = ov.hide();
        drop(ov);
    }

    if let Some(cap) = res.capture.borrow_mut().take() {
        drop(cap);
    }
    if let Some(mut st) = res.editor_state.borrow_mut().take() {
        st.clear_all();
        drop(st);
    }

    let mut pts = res.freehand_points.borrow_mut();
    pts.clear();
    pts.shrink_to_fit();

    let mut path = res.freehand_path.borrow_mut();
    path.clear();
    path.shrink_to_fit();

    let mut wins = res.detected_windows.borrow_mut();
    wins.clear();
    wins.shrink_to_fit();
}

fn enter_inplace_editing(
    ov: &OverlayWindow,
    res: &OverlayResources,
    captured: slint::SharedPixelBuffer<slint::Rgba8Pixel>,
    shape_mask: Option<Vec<u8>>,
    crop_lx: f32,
    crop_ly: f32,
    crop_lw: f32,
    crop_lh: f32,
) {
    res.cursor_timer.stop();
    if let Some(cap) = res.capture.borrow_mut().take() {
        drop(cap);
    }
    ov.set_magnifier_image(slint::Image::default());

    let img_w = captured.width() as i32;
    let img_h = captured.height() as i32;
    let state = EditorState::new(captured, shape_mask);
    let rendered = state.render_composited();

    *res.editor_state.borrow_mut() = Some(state);

    ov.set_crop_x(crop_lx);
    ov.set_crop_y(crop_ly);
    ov.set_crop_w(crop_lw);
    ov.set_crop_h(crop_lh);
    ov.set_crop_img_w(img_w);
    ov.set_crop_img_h(img_h);
    ov.set_edited_image(slint::Image::from_rgba8(rendered));
    ov.set_dragging(false);
    ov.set_editing(true);
}

fn start_controlled_scroll_session(
    res: &OverlayResources,
    mon_left: i32,
    mon_top: i32,
    mon_w: u32,
    mon_h: u32,
    gx: i32,
    gy: i32,
    gw: u32,
    gh: u32,
    is_light: bool,
) {
    // Liberar overlay temporalmente para que la rueda del mouse llegue a la ventana debajo
    res.cursor_timer.stop();
    if let Some(ov) = res.overlay.borrow_mut().take() {
        ov.set_screen_snapshot(slint::Image::default());
        ov.set_magnifier_image(slint::Image::default());
        let _ = ov.hide();
        drop(ov);
    }
    if let Some(cap) = res.capture.borrow_mut().take() {
        drop(cap);
    }

    let Some(first) = capture_screen_rect(gx, gy, gw, gh) else {
        destroy_overlay_and_free_ram(res);
        return;
    };
    let stitcher = ScrollStitcher::new(first);
    let init_w = stitcher.width as i32;
    let init_h = stitcher.total_height() as i32;
    *res.scroll_stitcher.borrow_mut() = Some(stitcher);

    // Marco lila brillante con WS_EX_TRANSPARENT para que el scroll del mouse pase directo
    *res.scroll_border.borrow_mut() = Some(ScrollBorderOverlay::show(gx, gy, gw as i32, gh as i32));

    let Ok(sc) = ScrollControlWindow::new() else {
        destroy_overlay_and_free_ram(res);
        return;
    };
    sc.set_is_light_theme(is_light);
    sc.set_capturing_scroll(true);
    sc.set_stitched_width(init_w);
    sc.set_stitched_height(init_h);

    let scale = sc.window().scale_factor().max(1.0);
    let bar_pw = (340.0 * scale) as i32;
    let bar_ph = (70.0 * scale) as i32;
    let bar_x = gx.clamp(mon_left + 8, (mon_left + mon_w as i32 - bar_pw - 8).max(mon_left + 8));
    let bar_y = if gy >= mon_top + bar_ph + 14 {
        gy - bar_ph - 10
    } else {
        (gy + gh as i32 + 10).min(mon_top + mon_h as i32 - bar_ph - 8)
    };
    sc.window()
        .set_position(slint::PhysicalPosition::new(bar_x, bar_y));

    let sc_au = sc.as_weak();
    sc.on_toggle_capture(move || {
        if let Some(sc) = sc_au.upgrade() {
            sc.set_capturing_scroll(!sc.get_capturing_scroll());
        }
    });

    let res_fn = res.clone();
    let finish_fn: Rc<dyn Fn()> = Rc::new(move || {
        res_fn.scroll_timer.stop();
        *res_fn.scroll_finish_fn.borrow_mut() = None;
        if let Some(sb) = res_fn.scroll_border.borrow_mut().take() {
            drop(sb);
        }
        if let Some(sc_win) = res_fn.scroll_ctrl.borrow_mut().take() {
            let _ = sc_win.hide();
            drop(sc_win);
        }
        let Some(stitcher) = res_fn.scroll_stitcher.borrow_mut().take() else {
            destroy_overlay_and_free_ram(&res_fn);
            return;
        };
        let buf = stitcher.into_buffer();
        let Some(bg_cap) = capture_screen_rect(mon_left, mon_top, mon_w, mon_h) else {
            destroy_overlay_and_free_ram(&res_fn);
            return;
        };
        let Ok(ov) = OverlayWindow::new() else {
            destroy_overlay_and_free_ram(&res_fn);
            return;
        };

        let ov_scale = ov.window().scale_factor().max(1.0);
        ov.set_is_light_theme(is_light);
        ov.set_screen_snapshot(slint::Image::from_rgba8(bg_cap));
        wire_overlay_callbacks(&ov, &res_fn);

        let max_lw = (mon_w as f32 / ov_scale) * 0.72;
        let max_lh = (mon_h as f32 / ov_scale) * 0.78;
        let img_lw = buf.width() as f32 / ov_scale;
        let img_lh = buf.height() as f32 / ov_scale;
        let fit = (max_lw / img_lw.max(1.0)).min(max_lh / img_lh.max(1.0)).min(1.0);
        let disp_w = img_lw * fit;
        let disp_h = img_lh * fit;
        let disp_x = ((mon_w as f32 / ov_scale) - disp_w) / 2.0;
        let disp_y = ((mon_h as f32 / ov_scale) - disp_h) / 2.0;

        ov.window()
            .set_position(slint::PhysicalPosition::new(mon_left, mon_top));
        ov.window()
            .set_size(slint::PhysicalSize::new(mon_w, mon_h));
        let _ = ov.show();
        ov.window()
            .set_position(slint::PhysicalPosition::new(mon_left, mon_top));
        enter_inplace_editing(&ov, &res_fn, buf, None, disp_x, disp_y, disp_w, disp_h);
        *res_fn.overlay.borrow_mut() = Some(ov);
    });

    let finish_btn = Rc::clone(&finish_fn);
    sc.on_finish_and_edit(move || {
        finish_btn();
    });

    let finish_esc = Rc::clone(&finish_fn);
    *res.scroll_finish_fn.borrow_mut() = Some(Box::new(move || {
        finish_esc();
    }));

    let _ = sc.show();
    sc.window()
        .set_position(slint::PhysicalPosition::new(bar_x, bar_y));

    let sc_poll = sc.as_weak();
    *res.scroll_ctrl.borrow_mut() = Some(sc);

    // Captura pasiva mientras el usuario gira la rueda de su propio mouse
    let res_poll = res.clone();
    res.scroll_timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(160),
        move || {
            let Some(sc) = sc_poll.upgrade() else {
                return;
            };
            if !sc.get_capturing_scroll() {
                return;
            }
            if let Some(next) = capture_screen_rect(gx, gy, gw, gh) {
                if let Some(st) = res_poll.scroll_stitcher.borrow_mut().as_mut() {
                    if st.push_frame(next) {
                        sc.set_stitched_height(st.total_height() as i32);
                    }
                }
            }
        },
    );
}

fn wire_overlay_callbacks(ov: &OverlayWindow, res: &OverlayResources) {
    let current_tool = Rc::new(RefCell::new(EditorTool::Arrow));
    let fg_color = Rc::new(RefCell::new([255u8, 0, 0, 255]));
    let bg_color = Rc::new(RefCell::new([255u8, 255, 255, 255]));
    let fill_shapes = Rc::new(RefCell::new(false));
    let current_thickness = Rc::new(RefCell::new(4.0f32));
    let drag_start = Rc::new(RefCell::new(None::<(f32, f32)>));
    let pen_points = Rc::new(RefCell::new(Vec::<(f32, f32)>::new()));
    let selected_idx = Rc::new(RefCell::new(None::<usize>));
    let dragging_ctrl_pt = Rc::new(RefCell::new(false));
    let active_text_idx = Rc::new(RefCell::new(None::<usize>));
    let last_move = Rc::new(RefCell::new((0.0f32, 0.0f32)));
    let move_pushed_undo = Rc::new(RefCell::new(false));
    let last_click = Rc::new(RefCell::new(None::<(std::time::Instant, f32, f32, usize)>));

    let res_c = res.clone();
    ov.on_cancel(move || {
        destroy_overlay_and_free_ram(&res_c);
    });

    let ov_r = ov.as_weak();
    let res_r = res.clone();
    ov.on_freehand_reset(move || {
        res_r.freehand_points.borrow_mut().clear();
        res_r.freehand_path.borrow_mut().clear();
        if let Some(ov) = ov_r.upgrade() {
            ov.set_freehand_commands("".into());
        }
    });

    let ov_p = ov.as_weak();
    let res_p = res.clone();
    ov.on_freehand_point(move |x, y| {
        let mut pts = res_p.freehand_points.borrow_mut();
        if let Some(&(px, py)) = pts.last() {
            if (x - px) * (x - px) + (y - py) * (y - py) < 16.0 {
                return;
            }
        }
        pts.push((x, y));

        let mut p = res_p.freehand_path.borrow_mut();
        if p.is_empty() {
            p.push_str(&format!("M {x:.1} {y:.1}"));
        } else {
            p.push_str(&format!(" L {x:.1} {y:.1}"));
        }
        if let Some(ov) = ov_p.upgrade() {
            ov.set_freehand_commands(p.as_str().into());
        }
    });

    let ov_m = ov.as_weak();
    let res_m = res.clone();
    ov.on_pointer_moved_at(move |x, y| {
        if let Some(ov) = ov_m.upgrade() {
            if let Some(cap) = res_m.capture.borrow().as_ref() {
                update_overlay_probe(&ov, cap, &res_m.detected_windows.borrow(), x, y);
            }
        }
    });

    let ov_cp = ov.as_weak();
    let res_cp = res.clone();
    ov.on_color_picked(move || {
        res_cp.cursor_timer.stop();
        if let Some(ov) = ov_cp.upgrade() {
            let scale = ov.window().scale_factor().max(1.0);
            if let Some(cap) = res_cp.capture.borrow().as_ref() {
                let (px, py) = if let Some((gx, gy)) = get_cursor_pos() {
                    (
                        ((gx - cap.left).max(0) as u32).min(cap.width.saturating_sub(1)),
                        ((gy - cap.top).max(0) as u32).min(cap.height.saturating_sub(1)),
                    )
                } else {
                    let lx = ov.get_cursor_x().max(0.0);
                    let ly = ov.get_cursor_y().max(0.0);
                    (
                        ((lx * scale).round() as u32).min(cap.width.saturating_sub(1)),
                        ((ly * scale).round() as u32).min(cap.height.saturating_sub(1)),
                    )
                };

                if let Some(pixel) = cap.pixels.as_slice().get((py * cap.width + px) as usize) {
                    let (h, s, l) = rgb_to_hsl(pixel.r, pixel.g, pixel.b);
                    let (hv, sv, vv) = rgb_to_hsv(pixel.r, pixel.g, pixel.b);
                    let (c, m, y, k) = rgb_to_cmyk(pixel.r, pixel.g, pixel.b);
                    let shades = color_shades(pixel.r, pixel.g, pixel.b);
                    let hex = format!("#{:02X}{:02X}{:02X}", pixel.r, pixel.g, pixel.b);
                    let rgb = format!("{}, {}, {}", pixel.r, pixel.g, pixel.b);
                    let rgba = format!("{}, {}, {}, {}", pixel.r, pixel.g, pixel.b, pixel.a);
                    let hsl = format!("{h}°, {s}%, {l}%");
                    let hsv = format!("{hv}°, {sv}%, {vv}%");
                    let cmyk = format!("{c}%, {m}%, {y}%, {k}%");

                    ov.set_picked_color(slint::Color::from_rgb_u8(pixel.r, pixel.g, pixel.b));
                    ov.set_picked_hex(hex.clone().into());
                    ov.set_picked_rgb(rgb.into());
                    ov.set_picked_rgba(rgba.into());
                    ov.set_picked_hsl(hsl.into());
                    ov.set_picked_hsv(hsv.into());
                    ov.set_picked_cmyk(cmyk.into());

                    let to_color = |col: [u8; 3]| slint::Color::from_rgb_u8(col[0], col[1], col[2]);
                    let to_hex = |col: [u8; 3]| format!("#{:02X}{:02X}{:02X}", col[0], col[1], col[2]);

                    ov.set_shade_0(to_color(shades[0]));
                    ov.set_shade_0_hex(to_hex(shades[0]).into());
                    ov.set_shade_1(to_color(shades[1]));
                    ov.set_shade_1_hex(to_hex(shades[1]).into());
                    ov.set_shade_2(to_color(shades[2]));
                    ov.set_shade_2_hex(to_hex(shades[2]).into());
                    ov.set_shade_3(to_color(shades[3]));
                    ov.set_shade_3_hex(to_hex(shades[3]).into());
                    ov.set_shade_4(to_color(shades[4]));
                    ov.set_shade_4_hex(to_hex(shades[4]).into());

                    copy_text_to_clipboard(&hex);
                    ov.set_color_card_status(format!("HEX {hex} copiado al portapapeles").into());
                }
            }
            ov.set_magnifier_image(slint::Image::default());
            ov.set_color_card_open(true);
        }
    });

    ov.on_copy_text_requested(|txt| {
        copy_text_to_clipboard(txt.as_str());
    });

    let ov_w = ov.as_weak();
    let res_w = res.clone();
    ov.on_window_clicked(move || {
        let Some(ov) = ov_w.upgrade() else {
            return;
        };
        if !ov.get_has_window_rect() {
            return;
        }
        let scale = ov.window().scale_factor().max(1.0);
        let lx = ov.get_win_x();
        let ly = ov.get_win_y();
        let lw = ov.get_win_w();
        let lh = ov.get_win_h();
        let px = (lx * scale).round() as i32;
        let py = (ly * scale).round() as i32;
        let pw = (lw * scale).round() as i32;
        let ph = (lh * scale).round() as i32;

        let buf = res_w
            .capture
            .borrow()
            .as_ref()
            .and_then(|cap| crop_rect(cap, px, py, pw, ph));

        if let Some(buf) = buf {
            enter_inplace_editing(&ov, &res_w, buf, None, lx, ly, lw, lh);
        }
    });

    let ov_f = ov.as_weak();
    let res_f = res.clone();
    ov.on_selection_finished(move |x, y, w, h| {
        let Some(ov) = ov_f.upgrade() else {
            return;
        };
        let mode = ov.get_mode().to_string();
        let scale = ov.window().scale_factor().max(1.0);
        let px = (x * scale).round() as i32;
        let py = (y * scale).round() as i32;
        let pw = (w * scale).round() as i32;
        let ph = (h * scale).round() as i32;

        if mode == "capture-scroll" {
            let (mon_left, mon_top, mon_w, mon_h) = match res_f.capture.borrow().as_ref() {
                Some(cap) => (cap.left, cap.top, cap.width, cap.height),
                None => return,
            };
            if pw < 10 || ph < 10 {
                destroy_overlay_and_free_ram(&res_f);
                return;
            }
            let is_light = ov.get_is_light_theme();
            start_controlled_scroll_session(
                &res_f,
                mon_left,
                mon_top,
                mon_w,
                mon_h,
                mon_left + px,
                mon_top + py,
                pw as u32,
                ph as u32,
                is_light,
            );
            return;
        }

        if mode == "ocr-text" {
            let buf = res_f.capture.borrow().as_ref().and_then(|cap| crop_rect(cap, px, py, pw, ph));
            res_f.cursor_timer.stop();
            if let Some(cap) = res_f.capture.borrow_mut().take() {
                drop(cap);
            }
            ov.set_magnifier_image(slint::Image::default());
            if let Some(buf) = buf {
                let txt = run_windows_ocr(&buf).unwrap_or_default();
                ov.set_ocr_extracted_text(txt.into());
                ov.set_ocr_panel_open(true);
            } else {
                destroy_overlay_and_free_ram(&res_f);
            }
            return;
        }

        let (buf, mask) = match res_f.capture.borrow().as_ref() {
            Some(cap) => match mode.as_str() {
                "capture-circle" => match crop_circle_masked(cap, px, py, pw, ph) {
                    Some((b, m)) => (Some(b), Some(m)),
                    None => (None, None),
                },
                "capture-free" => match crop_freehand_masked(cap, &res_f.freehand_points.borrow(), scale) {
                    Some((b, m)) => (Some(b), Some(m)),
                    None => (None, None),
                },
                _ => (crop_rect(cap, px, py, pw, ph), None),
            },
            None => (None, None),
        };

        let (lx, ly, lw, lh) = if mode == "capture-free" {
            let pts = res_f.freehand_points.borrow();
            let mut min_x = f32::MAX;
            let mut min_y = f32::MAX;
            let mut max_x = f32::MIN;
            let mut max_y = f32::MIN;
            for &(fx, fy) in pts.iter() {
                min_x = min_x.min(fx);
                min_y = min_y.min(fy);
                max_x = max_x.max(fx);
                max_y = max_y.max(fy);
            }
            (min_x, min_y, (max_x - min_x).max(4.0), (max_y - min_y).max(4.0))
        } else {
            (x, y, w, h)
        };

        if let Some(buf) = buf {
            enter_inplace_editing(&ov, &res_f, buf, mask, lx, ly, lw, lh);
        } else {
            destroy_overlay_and_free_ram(&res_f);
        }
    });

    // Herramientas, texto, relleno y Emoji nativo (Win + .)
    let t_ref = Rc::clone(&current_tool);
    let ov_t = ov.as_weak();
    let res_t = res.clone();
    let txt_t = Rc::clone(&active_text_idx);
    ov.on_edit_tool_changed(move |t| {
        let parsed = EditorTool::from_str(t.as_str());
        *t_ref.borrow_mut() = parsed;
        if parsed != EditorTool::Text {
            *txt_t.borrow_mut() = None;
            if let Some(st) = res_t.editor_state.borrow_mut().as_mut() {
                st.editing_text_idx = None;
                if let Some(ov) = ov_t.upgrade() {
                    ov.set_text_box_active(false);
                    ov.set_text_to_place("".into());
                    ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
                }
            }
        }
    });

    let fill_ref = Rc::clone(&fill_shapes);
    ov.on_edit_fill_changed(move |f| *fill_ref.borrow_mut() = f);

    let ov_em_panel = ov.as_weak();
    let res_em_panel = res.clone();
    let fg_em_panel = Rc::clone(&fg_color);
    let bg_em_panel = Rc::clone(&bg_color);
    let txt_em_panel = Rc::clone(&active_text_idx);
    ov.on_open_emoji_panel(move || {
        if let Some(ov) = ov_em_panel.upgrade() {
            if !ov.get_text_box_active() {
                if let Some(st) = res_em_panel.editor_state.borrow_mut().as_mut() {
                    let cx = st.base_pixels.width() as f32 * 0.4;
                    let cy = st.base_pixels.height() as f32 * 0.45;
                    let bg = if ov.get_text_has_bg() { Some(*bg_em_panel.borrow()) } else { None };
                    st.push_undo();
                    st.annotations.push(Annotation {
                        tool: EditorTool::Text,
                        x1: cx,
                        y1: cy,
                        x2: cx,
                        y2: cy,
                        cx,
                        cy,
                        points: Vec::new(),
                        color: *fg_em_panel.borrow(),
                        fill_color: bg,
                        drop_shadow: ov.get_text_shadow(),
                        thickness: 4.0,
                        text: String::new(),
                        font_family: ov.get_text_font_family().to_string(),
                        font_size: ov.get_text_font_size() as f32,
                    });
                    let new_idx = st.annotations.len() - 1;
                    st.editing_text_idx = Some(new_idx);
                    *txt_em_panel.borrow_mut() = Some(new_idx);
                    let sx = ov.get_crop_w() / ov.get_crop_img_w().max(1) as f32;
                    let sy = ov.get_crop_h() / ov.get_crop_img_h().max(1) as f32;
                    ov.set_text_box_x(cx * sx);
                    ov.set_text_box_y(cy * sy);
                    ov.set_text_to_place("".into());
                    ov.set_text_box_active(true);
                }
            }
            ov.invoke_focus_canvas_text();
        }
        slint::Timer::single_shot(Duration::from_millis(60), || {
            open_windows_emoji_panel();
        });
    });

    let th_ref = Rc::clone(&current_thickness);
    ov.on_edit_thickness_changed(move |px| *th_ref.borrow_mut() = px as f32);

    // Edición en tiempo real de texto, fuente, tamaño, fondo y sombra
    let ov_tx = ov.as_weak();
    let res_tx = res.clone();
    let bg_tx = Rc::clone(&bg_color);
    let idx_tx = Rc::clone(&active_text_idx);
    ov.on_edit_text_changed(move |txt, font, sz, has_bg, shadow| {
        let clean = sanitize_static_text(txt.as_str());
        let Some(idx) = *idx_tx.borrow() else {
            return;
        };
        let mut guard = res_tx.editor_state.borrow_mut();
        if let Some(st) = guard.as_mut() {
            if let Some(ann) = st.annotations.get_mut(idx) {
                ann.text = clean.clone();
                ann.font_family = font.to_string();
                ann.font_size = sz as f32;
                ann.fill_color = if has_bg { Some(*bg_tx.borrow()) } else { None };
                ann.drop_shadow = shadow;
                if let Some(ov) = ov_tx.upgrade() {
                    if clean != txt.as_str() {
                        ov.set_text_to_place(clean.into());
                    }
                    ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
                }
            }
        }
    });

    // Selector Photoshop: Invertir (⇄ / X) y Reset (D)
    let ov_sw = ov.as_weak();
    let fg_sw = Rc::clone(&fg_color);
    let bg_sw = Rc::clone(&bg_color);
    ov.on_swap_colors(move || {
        let mut fg = fg_sw.borrow_mut();
        let mut bg = bg_sw.borrow_mut();
        std::mem::swap(&mut *fg, &mut *bg);
        if let Some(ov) = ov_sw.upgrade() {
            ov.set_fg_color(slint::Color::from_rgb_u8(fg[0], fg[1], fg[2]));
            ov.set_fg_hex(format!("#{:02X}{:02X}{:02X}", fg[0], fg[1], fg[2]).into());
            ov.set_bg_color(slint::Color::from_rgb_u8(bg[0], bg[1], bg[2]));
            ov.set_bg_hex(format!("#{:02X}{:02X}{:02X}", bg[0], bg[1], bg[2]).into());
        }
    });

    let ov_rs = ov.as_weak();
    let fg_rs = Rc::clone(&fg_color);
    let bg_rs = Rc::clone(&bg_color);
    ov.on_reset_colors(move || {
        *fg_rs.borrow_mut() = [255, 0, 0, 255];
        *bg_rs.borrow_mut() = [255, 255, 255, 255];
        if let Some(ov) = ov_rs.upgrade() {
            ov.set_fg_color(slint::Color::from_rgb_u8(255, 0, 0));
            ov.set_fg_hex("#FF0000".into());
            ov.set_bg_color(slint::Color::from_rgb_u8(255, 255, 255));
            ov.set_bg_hex("#FFFFFF".into());
        }
    });

    // Paleta de Colores Completa (para color frontal o secundario)
    let ov_pop = ov.as_weak();
    ov.on_toggle_color_popover(move |open| {
        if let Some(ov) = ov_pop.upgrade() {
            if open {
                let hue = ov.get_picker_hue();
                ov.set_sv_gradient_image(slint::Image::from_rgba8(build_sv_gradient(hue)));
                ov.set_hue_gradient_image(slint::Image::from_rgba8(build_hue_bar()));
            } else {
                ov.set_sv_gradient_image(slint::Image::default());
                ov.set_hue_gradient_image(slint::Image::default());
            }
        }
    });

    let apply_picked_rgb = |ov: &OverlayWindow,
                            r: u8,
                            g: u8,
                            b: u8,
                            fg_ref: &Rc<RefCell<[u8; 4]>>,
                            bg_ref: &Rc<RefCell<[u8; 4]>>,
                            txt_idx: &Rc<RefCell<Option<usize>>>,
                            res_ref: &OverlayResources| {
        let hex = format!("#{:02X}{:02X}{:02X}", r, g, b);
        let col = slint::Color::from_rgb_u8(r, g, b);
        if ov.get_editing_fg() {
            *fg_ref.borrow_mut() = [r, g, b, 255];
            ov.set_fg_color(col);
            ov.set_fg_hex(hex.into());
            if let Some(idx) = *txt_idx.borrow() {
                if let Some(st) = res_ref.editor_state.borrow_mut().as_mut() {
                    if let Some(ann) = st.annotations.get_mut(idx) {
                        ann.color = [r, g, b, 255];
                        ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
                    }
                }
            }
        } else {
            *bg_ref.borrow_mut() = [r, g, b, 255];
            ov.set_bg_color(col);
            ov.set_bg_hex(hex.into());
        }
    };

    let ov_sv = ov.as_weak();
    let fg_sv = Rc::clone(&fg_color);
    let bg_sv = Rc::clone(&bg_color);
    let txt_sv = Rc::clone(&active_text_idx);
    let res_sv = res.clone();
    ov.on_spectrum_sv_picked(move |s, v| {
        if let Some(ov) = ov_sv.upgrade() {
            ov.set_picker_sat(s);
            ov.set_picker_val(v);
            let [r, g, b] = hsv_to_rgb(ov.get_picker_hue(), s, v);
            apply_picked_rgb(&ov, r, g, b, &fg_sv, &bg_sv, &txt_sv, &res_sv);
        }
    });

    let ov_hu = ov.as_weak();
    let fg_hu = Rc::clone(&fg_color);
    let bg_hu = Rc::clone(&bg_color);
    let txt_hu = Rc::clone(&active_text_idx);
    let res_hu = res.clone();
    ov.on_spectrum_hue_picked(move |h| {
        if let Some(ov) = ov_hu.upgrade() {
            ov.set_picker_hue(h);
            ov.set_sv_gradient_image(slint::Image::from_rgba8(build_sv_gradient(h)));
            let [r, g, b] = hsv_to_rgb(h, ov.get_picker_sat(), ov.get_picker_val());
            apply_picked_rgb(&ov, r, g, b, &fg_hu, &bg_hu, &txt_hu, &res_hu);
        }
    });

    let ov_hx = ov.as_weak();
    let fg_hx = Rc::clone(&fg_color);
    let bg_hx = Rc::clone(&bg_color);
    let txt_hx = Rc::clone(&active_text_idx);
    let res_hx = res.clone();
    ov.on_spectrum_hex_edited(move |txt| {
        if let Some([r, g, b]) = parse_hex_color(txt.as_str()) {
            if let Some(ov) = ov_hx.upgrade() {
                apply_picked_rgb(&ov, r, g, b, &fg_hx, &bg_hx, &txt_hx, &res_hx);
            }
        }
    });

    // Dibujo y selección en lienzo
    let ov_ed = ov.as_weak();
    let res_ed = res.clone();
    let t_ed = Rc::clone(&current_tool);
    let fg_ed = Rc::clone(&fg_color);
    let bg_ed = Rc::clone(&bg_color);
    let st_ed = Rc::clone(&drag_start);
    let pen_ed = Rc::clone(&pen_points);
    let sel_ed = Rc::clone(&selected_idx);
    let ctrl_ed = Rc::clone(&dragging_ctrl_pt);
    let txt_ed = Rc::clone(&active_text_idx);
    let last_ed = Rc::clone(&last_move);
    let undo_ed = Rc::clone(&move_pushed_undo);
    let dbl_ed = Rc::clone(&last_click);
    ov.on_edit_down(move |x, y| {
        let tool = *t_ed.borrow();
        let mut guard = res_ed.editor_state.borrow_mut();
        let Some(st) = guard.as_mut() else {
            return;
        };

        if let Some(ctrl_idx) = st.annotations.iter().rposition(|a| a.hit_control_point(x, y)) {
            *sel_ed.borrow_mut() = Some(ctrl_idx);
            *ctrl_ed.borrow_mut() = true;
            *last_ed.borrow_mut() = (x, y);
            *undo_ed.borrow_mut() = false;
            *st_ed.borrow_mut() = None;
            return;
        }

        if tool == EditorTool::Text {
            if let Some(ov) = ov_ed.upgrade() {
                let existing = st
                    .annotations
                    .iter()
                    .rposition(|a| a.tool == EditorTool::Text && a.hit_test(x, y));
                let sx = ov.get_crop_w() / ov.get_crop_img_w().max(1) as f32;
                let sy = ov.get_crop_h() / ov.get_crop_img_h().max(1) as f32;

                if let Some(idx) = existing {
                    st.editing_text_idx = Some(idx);
                    *txt_ed.borrow_mut() = Some(idx);
                    let ann = &st.annotations[idx];
                    ov.set_text_box_x(ann.x1 * sx);
                    ov.set_text_box_y(ann.y1 * sy);
                    ov.set_text_to_place(ann.text.as_str().into());
                    ov.set_text_font_family(ann.font_family.as_str().into());
                    ov.set_text_font_size(ann.font_size.round() as i32);
                    ov.set_text_has_bg(ann.fill_color.is_some());
                    ov.set_text_shadow(ann.drop_shadow);
                    ov.set_text_box_active(true);
                    ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
                    ov.invoke_focus_canvas_text();
                } else {
                    let bg = if ov.get_text_has_bg() { Some(*bg_ed.borrow()) } else { None };
                    st.push_undo();
                    st.annotations.push(Annotation {
                        tool: EditorTool::Text,
                        x1: x,
                        y1: y,
                        x2: x,
                        y2: y,
                        cx: x,
                        cy: y,
                        points: Vec::new(),
                        color: *fg_ed.borrow(),
                        fill_color: bg,
                        drop_shadow: ov.get_text_shadow(),
                        thickness: 4.0,
                        text: String::new(),
                        font_family: ov.get_text_font_family().to_string(),
                        font_size: ov.get_text_font_size() as f32,
                    });
                    let new_idx = st.annotations.len() - 1;
                    st.editing_text_idx = Some(new_idx);
                    *txt_ed.borrow_mut() = Some(new_idx);
                    ov.set_text_box_x(x * sx);
                    ov.set_text_box_y(y * sy);
                    ov.set_text_to_place("".into());
                    ov.set_text_box_active(true);
                    ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
                    ov.invoke_focus_canvas_text();
                }
            }
            return;
        }

        if tool == EditorTool::Select {
            let hit = st.annotations.iter().rposition(|a| a.hit_test(x, y));
            *sel_ed.borrow_mut() = hit;
            *last_ed.borrow_mut() = (x, y);
            *undo_ed.borrow_mut() = false;
            if let Some(idx) = hit {
                *ctrl_ed.borrow_mut() = st.annotations[idx].hit_control_point(x, y);
                if st.annotations[idx].tool == EditorTool::Text {
                    let now = std::time::Instant::now();
                    let is_double_click = {
                        let prev = *dbl_ed.borrow();
                        matches!(
                            prev,
                            Some((t0, px, py, p_idx))
                                if p_idx == idx
                                    && now.duration_since(t0).as_millis() <= 450
                                    && (x - px).hypot(y - py) <= 10.0
                        )
                    };
                    *dbl_ed.borrow_mut() = if is_double_click {
                        None
                    } else {
                        Some((now, x, y, idx))
                    };

                    if is_double_click {
                        if let Some(ov) = ov_ed.upgrade() {
                            st.editing_text_idx = Some(idx);
                            *txt_ed.borrow_mut() = Some(idx);
                            let ann = &st.annotations[idx];
                            let sx = ov.get_crop_w() / ov.get_crop_img_w().max(1) as f32;
                            let sy = ov.get_crop_h() / ov.get_crop_img_h().max(1) as f32;
                            ov.set_text_box_x(ann.x1 * sx);
                            ov.set_text_box_y(ann.y1 * sy);
                            ov.set_text_to_place(ann.text.as_str().into());
                            ov.set_text_font_family(ann.font_family.as_str().into());
                            ov.set_text_font_size(ann.font_size.round() as i32);
                            ov.set_text_has_bg(ann.fill_color.is_some());
                            ov.set_text_shadow(ann.drop_shadow);
                            ov.set_text_box_active(true);
                            ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
                            ov.invoke_focus_canvas_text();
                        }
                    } else {
                        st.editing_text_idx = None;
                        *txt_ed.borrow_mut() = None;
                        if let Some(ov) = ov_ed.upgrade() {
                            ov.set_text_box_active(false);
                            ov.set_text_to_place("".into());
                            ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
                        }
                    }
                } else {
                    st.editing_text_idx = None;
                    *txt_ed.borrow_mut() = None;
                    if let Some(ov) = ov_ed.upgrade() {
                        ov.set_text_box_active(false);
                        ov.set_text_to_place("".into());
                        ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
                    }
                }
            } else {
                *ctrl_ed.borrow_mut() = false;
                st.editing_text_idx = None;
                *txt_ed.borrow_mut() = None;
                if let Some(ov) = ov_ed.upgrade() {
                    ov.set_text_box_active(false);
                    ov.set_text_to_place("".into());
                    ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
                }
            }
            return;
        }

        if tool == EditorTool::Pen {
            let mut pts = pen_ed.borrow_mut();
            pts.clear();
            pts.push((x, y));
        }

        *st_ed.borrow_mut() = Some((x, y));
    });

    let ov_em = ov.as_weak();
    let res_em = res.clone();
    let t_em = Rc::clone(&current_tool);
    let fg_em = Rc::clone(&fg_color);
    let bg_em = Rc::clone(&bg_color);
    let fill_em = Rc::clone(&fill_shapes);
    let th_em = Rc::clone(&current_thickness);
    let st_em = Rc::clone(&drag_start);
    let pen_em = Rc::clone(&pen_points);
    let sel_em = Rc::clone(&selected_idx);
    let ctrl_em = Rc::clone(&dragging_ctrl_pt);
    let last_em = Rc::clone(&last_move);
    let undo_em = Rc::clone(&move_pushed_undo);
    ov.on_edit_move(move |x, y| {
        let tool = *t_em.borrow();
        let mut guard = res_em.editor_state.borrow_mut();
        let Some(st) = guard.as_mut() else {
            return;
        };

        if tool == EditorTool::Select || *ctrl_em.borrow() {
            if let Some(idx) = *sel_em.borrow() {
                if !*undo_em.borrow() {
                    st.push_undo();
                    *undo_em.borrow_mut() = true;
                }
                let (lx, ly) = *last_em.borrow();
                if let Some(ann) = st.annotations.get_mut(idx) {
                    if *ctrl_em.borrow() {
                        ann.cx += x - lx;
                        ann.cy += y - ly;
                    } else {
                        ann.translate(x - lx, y - ly);
                        if ann.tool == EditorTool::Text {
                            if let Some(ov) = ov_em.upgrade() {
                                let sx = ov.get_crop_w() / ov.get_crop_img_w().max(1) as f32;
                                let sy = ov.get_crop_h() / ov.get_crop_img_h().max(1) as f32;
                                ov.set_text_box_x(ann.x1 * sx);
                                ov.set_text_box_y(ann.y1 * sy);
                            }
                        }
                    }
                }
                *last_em.borrow_mut() = (x, y);
                if let Some(ov) = ov_em.upgrade() {
                    ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
                }
            }
            return;
        }

        if tool == EditorTool::Pen && st_em.borrow().is_some() {
            let mut pts = pen_em.borrow_mut();
            if let Some(&(px, py)) = pts.last() {
                if (x - px) * (x - px) + (y - py) * (y - py) >= 9.0 {
                    pts.push((x, y));
                }
            }
            st.preview = Some(Annotation {
                tool: EditorTool::Pen,
                x1: 0.0,
                y1: 0.0,
                x2: 0.0,
                y2: 0.0,
                cx: 0.0,
                cy: 0.0,
                points: pts.clone(),
                color: *fg_em.borrow(),
                fill_color: None,
                drop_shadow: false,
                thickness: *th_em.borrow(),
                text: String::new(),
                font_family: String::new(),
                font_size: 16.0,
            });
            if let Some(ov) = ov_em.upgrade() {
                ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
            }
            return;
        }

        if let Some((sx, sy)) = *st_em.borrow() {
            let fill = if *fill_em.borrow() { Some(*bg_em.borrow()) } else { None };
            let mid_x = (sx + x) * 0.5;
            let mid_y = (sy + y) * 0.5 - 32.0;
            st.preview = Some(Annotation {
                tool,
                x1: sx,
                y1: sy,
                x2: x,
                y2: y,
                cx: mid_x,
                cy: mid_y,
                points: Vec::new(),
                color: *fg_em.borrow(),
                fill_color: fill,
                drop_shadow: false,
                thickness: *th_em.borrow(),
                text: String::new(),
                font_family: String::new(),
                font_size: 16.0,
            });
            if let Some(ov) = ov_em.upgrade() {
                ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
            }
        }
    });

    let ov_eu = ov.as_weak();
    let res_eu = res.clone();
    let t_eu = Rc::clone(&current_tool);
    let fg_eu = Rc::clone(&fg_color);
    let bg_eu = Rc::clone(&bg_color);
    let fill_eu = Rc::clone(&fill_shapes);
    let th_eu = Rc::clone(&current_thickness);
    let st_eu = Rc::clone(&drag_start);
    let pen_eu = Rc::clone(&pen_points);
    let sel_eu = Rc::clone(&selected_idx);
    let ctrl_eu = Rc::clone(&dragging_ctrl_pt);
    ov.on_edit_up(move |x, y| {
        let tool = *t_eu.borrow();
        let mut guard = res_eu.editor_state.borrow_mut();
        let Some(st) = guard.as_mut() else {
            return;
        };

        if tool == EditorTool::Select || *ctrl_eu.borrow() {
            *sel_eu.borrow_mut() = None;
            *ctrl_eu.borrow_mut() = false;
            return;
        }

        if let Some((sx, sy)) = st_eu.borrow_mut().take() {
            st.preview = None;
            if tool == EditorTool::Pen {
                let pts = std::mem::take(&mut *pen_eu.borrow_mut());
                if pts.len() >= 2 {
                    st.push_undo();
                    st.annotations.push(Annotation {
                        tool: EditorTool::Pen,
                        x1: 0.0,
                        y1: 0.0,
                        x2: 0.0,
                        y2: 0.0,
                        cx: 0.0,
                        cy: 0.0,
                        points: pts,
                        color: *fg_eu.borrow(),
                        fill_color: None,
                        drop_shadow: false,
                        thickness: *th_eu.borrow(),
                        text: String::new(),
                        font_family: String::new(),
                        font_size: 16.0,
                    });
                }
            } else if (x - sx).hypot(y - sy) >= 3.0 {
                let fill = if *fill_eu.borrow() { Some(*bg_eu.borrow()) } else { None };
                let mid_x = (sx + x) * 0.5;
                let mid_y = (sy + y) * 0.5 - 32.0;
                st.push_undo();
                st.annotations.push(Annotation {
                    tool,
                    x1: sx,
                    y1: sy,
                    x2: x,
                    y2: y,
                    cx: mid_x,
                    cy: mid_y,
                    points: Vec::new(),
                    color: *fg_eu.borrow(),
                    fill_color: fill,
                    drop_shadow: false,
                    thickness: *th_eu.borrow(),
                    text: String::new(),
                    font_family: String::new(),
                    font_size: 16.0,
                });
            }

            if let Some(ov) = ov_eu.upgrade() {
                ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
            }
        }
    });

    let ov_un = ov.as_weak();
    let res_un = res.clone();
    ov.on_edit_undo(move || {
        let mut guard = res_un.editor_state.borrow_mut();
        if let Some(st) = guard.as_mut() {
            if st.undo() {
                if let Some(ov) = ov_un.upgrade() {
                    ov.set_edited_image(slint::Image::from_rgba8(st.render_composited()));
                }
            }
        }
    });

    let res_copy = res.clone();
    ov.on_edit_copy(move || {
        if let Some(st) = res_copy.editor_state.borrow().as_ref() {
            copy_rgba_to_clipboard(&st.render_for_export());
        }
        destroy_overlay_and_free_ram(&res_copy);
    });

    // Guardar sin congelar: ocultar overlay y desactivar always-on-top antes de abrir diálogo nativo
    let res_save = res.clone();
    ov.on_edit_save(move || {
        set_overlay_active(false);
        if let Some(ov) = res_save.overlay.borrow().as_ref() {
            ov.set_text_box_active(false);
            ov.set_screen_snapshot(slint::Image::default());
            ov.set_edited_image(slint::Image::default());
            let _ = ov.hide();
        }
        if let Some(st) = res_save.editor_state.borrow_mut().as_mut() {
            st.editing_text_idx = None;
        }

        let (ml, mt, mw, mh) = *res_save.active_monitor_bounds.borrow();
        if let Some(path) = pick_save_image_path(ml, mt, mw, mh) {
            if let Some(st) = res_save.editor_state.borrow().as_ref() {
                let _ = st.save_to_file(&path);
            }
        }
        destroy_overlay_and_free_ram(&res_save);
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let single_instance = Rc::new(SingleInstanceGuard::acquire_or_exit());
    disable_windows_snipping_printscreen();

    std::panic::set_hook(Box::new(|info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic".to_string()
        };
        let line = format!("[LamTools PANIC] {loc} -> {msg}\n");
        eprintln!("{line}");
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let log_path = dir.join("crash.log");
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(log_path)
                {
                    use std::io::Write;
                    let _ = f.write_all(line.as_bytes());
                }
            }
        }
    }));

    let ui = AppWindow::new()?;
    ui.set_app_icon(create_slint_window_icon());
    let theme_mode = Arc::new(AtomicU8::new(ThemeMode::System.to_u8()));
    let esc_requested = Arc::new(AtomicBool::new(false));

    let res = OverlayResources {
        overlay: Rc::new(RefCell::new(None)),
        scroll_ctrl: Rc::new(RefCell::new(None)),
        scroll_border: Rc::new(RefCell::new(None)),
        scroll_stitcher: Rc::new(RefCell::new(None)),
        scroll_finish_fn: Rc::new(RefCell::new(None)),
        capture: Rc::new(RefCell::new(None)),
        editor_state: Rc::new(RefCell::new(None)),
        freehand_points: Rc::new(RefCell::new(Vec::new())),
        freehand_path: Rc::new(RefCell::new(String::new())),
        detected_windows: Rc::new(RefCell::new(Vec::new())),
        active_monitor_bounds: Rc::new(RefCell::new((0, 0, 1920, 1080))),
        cursor_timer: Rc::new(slint::Timer::default()),
        scroll_timer: Rc::new(slint::Timer::default()),
    };

    let tray_menu = Menu::new();
    let open_item = MenuItem::new("Abrir LamTools (Impr Pant)", true, None);
    let quit_item = MenuItem::new("Salir", true, None);
    let open_id = open_item.id().clone();
    let quit_id = quit_item.id().clone();

    tray_menu.append(&open_item)?;
    tray_menu.append(&PredefinedMenuItem::separator())?;
    tray_menu.append(&quit_item)?;

    let icon = create_tray_icon()?;
    let _tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip("LamTools - Presiona Impr Pant")
        .with_icon(icon)
        .build()?;

    let ui_hide = ui.as_weak();
    ui.on_hide_requested(move || {
        if let Some(ui) = ui_hide.upgrade() {
            let _ = ui.hide();
        }
    });

    ui.on_quit_requested(|| {
        let _ = slint::quit_event_loop();
    });

    let ui_theme = ui.as_weak();
    let theme_set = Arc::clone(&theme_mode);
    ui.on_set_theme_mode(move |mode| {
        let next = ThemeMode::from_key(mode.as_str());
        theme_set.store(next.to_u8(), Ordering::Relaxed);
        if let Some(ui) = ui_theme.upgrade() {
            ui.set_is_light_theme(next.is_light());
            ui.set_theme_mode(next.mode_key().into());
        }
    });

    let ui_close = ui.as_weak();
    ui.window().on_close_requested(move || {
        if let Some(ui) = ui_close.upgrade() {
            let _ = ui.hide();
        }
        slint::CloseRequestResponse::HideWindow
    });

    let ui_tool = ui.as_weak();
    let res_tool = res.clone();
    let theme_tool = Arc::clone(&theme_mode);
    let launch_seq = Rc::new(std::cell::Cell::new(0u64));
    ui.on_tool_selected(move |tool| {
        if let Some(ui) = ui_tool.upgrade() {
            ui.set_tooltip_visible(false);
            ui.set_theme_dropdown_open(false);
            ui.set_folder_open(false);
            let _ = ui.hide();
        }

        let seq = launch_seq.get().wrapping_add(1);
        launch_seq.set(seq);
        let seq_chk = Rc::clone(&launch_seq);
        let ui_err = ui_tool.clone();
        let res_launch = res_tool.clone();
        let theme_launch = Arc::clone(&theme_tool);
        let tool_str = tool.clone();

        slint::Timer::single_shot(Duration::from_millis(90), move || {
            if seq_chk.get() != seq {
                return;
            }

            destroy_overlay_and_free_ram(&res_launch);

            let Some(cap) = capture_monitor_at_cursor() else {
                if let Some(ui) = ui_err.upgrade() {
                    show_and_center(&ui, ThemeMode::from_u8(theme_launch.load(Ordering::Relaxed)));
                }
                return;
            };
            let Ok(ov) = OverlayWindow::new() else {
                if let Some(ui) = ui_err.upgrade() {
                    show_and_center(&ui, ThemeMode::from_u8(theme_launch.load(Ordering::Relaxed)));
                }
                return;
            };

            let wins = if tool_str == "capture-window" {
                enumerate_visible_windows(cap.left, cap.top, cap.width, cap.height)
            } else {
                Vec::new()
            };
            *res_launch.detected_windows.borrow_mut() = wins;

            let img = slint::Image::from_rgba8(cap.pixels.clone());
            let left = cap.left;
            let top = cap.top;
            let width = cap.width;
            let height = cap.height;
            *res_launch.active_monitor_bounds.borrow_mut() = (left, top, width, height);
            let init_cx = cap.cursor_x;
            let init_cy = cap.cursor_y;

            *res_launch.capture.borrow_mut() = Some(cap);

            let scale = ov.window().scale_factor().max(1.0);
            let lx = (init_cx - left) as f32 / scale;
            let ly = (init_cy - top) as f32 / scale;

            ov.set_is_light_theme(
                ThemeMode::from_u8(theme_launch.load(Ordering::Relaxed)).is_light(),
            );
            ov.set_screen_snapshot(img);
            ov.set_mode(tool_str.clone());
            ov.set_editing(false);
            ov.set_color_card_open(false);
            ov.set_ocr_panel_open(false);
            ov.set_dragging(false);
            ov.set_has_window_rect(false);
            ov.set_freehand_commands("".into());
            ov.set_cursor_x(lx);
            ov.set_cursor_y(ly);

            wire_overlay_callbacks(&ov, &res_launch);

            ov.window()
                .set_position(slint::PhysicalPosition::new(left, top));
            ov.window()
                .set_size(slint::PhysicalSize::new(width, height));
            let _ = ov.show();
            ov.window()
                .set_position(slint::PhysicalPosition::new(left, top));

            set_overlay_active(true);

            if tool_str == "capture-full" {
                let full_buf = res_launch
                    .capture
                    .borrow()
                    .as_ref()
                    .map(|c| c.pixels.clone());
                if let Some(buf) = full_buf {
                    let lw = width as f32 / scale;
                    let lh = height as f32 / scale;
                    enter_inplace_editing(&ov, &res_launch, buf, None, 0.0, 0.0, lw, lh);
                    *res_launch.overlay.borrow_mut() = Some(ov);
                    return;
                }
            }

            if let Some(c) = res_launch.capture.borrow().as_ref() {
                update_overlay_probe(&ov, c, &res_launch.detected_windows.borrow(), lx, ly);
            }

            let ov_poll_weak = ov.as_weak();
            *res_launch.overlay.borrow_mut() = Some(ov);

            let res_poll = res_launch.clone();
            let last_cursor = Rc::new(RefCell::new((init_cx, init_cy)));
            res_launch.cursor_timer.start(
                slint::TimerMode::Repeated,
                Duration::from_millis(16),
                move || {
                    let Some(ov) = ov_poll_weak.upgrade() else {
                        return;
                    };
                    if ov.get_editing() || ov.get_color_card_open() || ov.get_ocr_panel_open() {
                        return;
                    }
                    let Some((gx, gy)) = get_cursor_pos() else {
                        return;
                    };
                    let mut prev = last_cursor.borrow_mut();
                    if *prev == (gx, gy) {
                        return;
                    }
                    *prev = (gx, gy);

                    if let Some(c) = res_poll.capture.borrow().as_ref() {
                        let scale = ov.window().scale_factor().max(1.0);
                        let lx = (gx - c.left) as f32 / scale;
                        let ly = (gy - c.top) as f32 / scale;
                        ov.set_cursor_x(lx);
                        ov.set_cursor_y(ly);
                        if ov.get_dragging() {
                            ov.set_end_x(lx);
                            ov.set_end_y(ly);
                        }
                        update_overlay_probe(&ov, c, &res_poll.detected_windows.borrow(), lx, ly);
                    }
                },
            );
        });
    });

    let ui_hotkey = ui.as_weak();
    let theme_hotkey = Arc::clone(&theme_mode);
    let esc_flag_hook = Arc::clone(&esc_requested);
    start_print_screen_listener(
        move || {
            let ui_handle = ui_hotkey.clone();
            let theme_val = ThemeMode::from_u8(theme_hotkey.load(Ordering::Relaxed));
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = ui_handle.upgrade() {
                    if ui.window().is_visible() {
                        ui.set_tooltip_visible(false);
                        ui.set_theme_dropdown_open(false);
                        ui.set_folder_open(false);
                        let _ = ui.hide();
                    } else {
                        show_and_center(&ui, theme_val);
                    }
                }
            });
        },
        move || {
            esc_flag_hook.store(true, Ordering::SeqCst);
        },
    );

    let ui_tray = ui.as_weak();
    let theme_tray = Arc::clone(&theme_mode);
    let res_tray = res.clone();
    let esc_flag_tray = Arc::clone(&esc_requested);
    let inst_tray = Rc::clone(&single_instance);
    let tray_timer = slint::Timer::default();
    tray_timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(80),
        move || {
            if inst_tray.poll_show_requested() {
                if let Some(ui) = ui_tray.upgrade() {
                    show_and_center(&ui, ThemeMode::from_u8(theme_tray.load(Ordering::Relaxed)));
                }
            }

            if esc_flag_tray.swap(false, Ordering::SeqCst) {
                let fin = res_tray.scroll_finish_fn.borrow_mut().take();
                if let Some(f) = fin {
                    f();
                } else {
                    destroy_overlay_and_free_ram(&res_tray);
                }
            }

            while let Ok(event) = MenuEvent::receiver().try_recv() {
                if event.id == open_id {
                    if let Some(ui) = ui_tray.upgrade() {
                        show_and_center(&ui, ThemeMode::from_u8(theme_tray.load(Ordering::Relaxed)));
                    }
                } else if event.id == quit_id {
                    let _ = slint::quit_event_loop();
                }
            }

            while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    if let Some(ui) = ui_tray.upgrade() {
                        show_and_center(&ui, ThemeMode::from_u8(theme_tray.load(Ordering::Relaxed)));
                    }
                }
            }
        },
    );

    show_and_center(&ui, ThemeMode::from_u8(theme_mode.load(Ordering::Relaxed)));

    slint::run_event_loop_until_quit()?;
    Ok(())
}
