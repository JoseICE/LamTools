use crate::win32::{CapturedMonitor, draw_win32_text};
use slint::{Rgba8Pixel, SharedPixelBuffer};

pub fn build_magnifier_6x(cap: &CapturedMonitor, center_px: i32, center_py: i32) -> SharedPixelBuffer<Rgba8Pixel> {
    const SRC_SIZE: i32 = 20;
    const ZOOM: usize = 6;
    const OUT_SIZE: u32 = (SRC_SIZE as usize * ZOOM) as u32; // 120x120

    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(OUT_SIZE, OUT_SIZE);
    let dst = out.make_mut_slice();
    let src = cap.pixels.as_slice();
    let half = SRC_SIZE / 2;

    for sy in 0..SRC_SIZE {
        let img_y = center_py - half + sy;
        for sx in 0..SRC_SIZE {
            let img_x = center_px - half + sx;
            let pixel = if img_x >= 0
                && img_y >= 0
                && (img_x as u32) < cap.width
                && (img_y as u32) < cap.height
            {
                src[(img_y as u32 * cap.width + img_x as u32) as usize]
            } else {
                Rgba8Pixel::new(20, 20, 24, 255)
            };

            let base_y = sy as usize * ZOOM;
            let base_x = sx as usize * ZOOM;
            for dy in 0..ZOOM {
                let row_off = (base_y + dy) * OUT_SIZE as usize + base_x;
                for dx in 0..ZOOM {
                    dst[row_off + dx] = pixel;
                }
            }
        }
    }

    out
}

pub fn crop_rect(
    cap: &CapturedMonitor,
    px: i32,
    py: i32,
    pw: i32,
    ph: i32,
) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    if pw < 2 || ph < 2 {
        return None;
    }
    let x0 = px.max(0) as u32;
    let y0 = py.max(0) as u32;
    if x0 >= cap.width || y0 >= cap.height {
        return None;
    }
    let cw = (pw as u32).min(cap.width - x0);
    let ch = (ph as u32).min(cap.height - y0);
    if cw < 2 || ch < 2 {
        return None;
    }

    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(cw, ch);
    let dst = out.make_mut_slice();
    let src = cap.pixels.as_slice();

    for row in 0..ch {
        let s_start = ((y0 + row) * cap.width + x0) as usize;
        let d_start = (row * cw) as usize;
        dst[d_start..d_start + cw as usize]
            .copy_from_slice(&src[s_start..s_start + cw as usize]);
    }

    Some(out)
}

pub fn crop_circle_masked(
    cap: &CapturedMonitor,
    px: i32,
    py: i32,
    pw: i32,
    ph: i32,
) -> Option<(SharedPixelBuffer<Rgba8Pixel>, Vec<u8>)> {
    let buf = crop_rect(cap, px, py, pw, ph)?;
    let bw = buf.width();
    let bh = buf.height();
    let rx = (bw as f32 / 2.0).max(1.0);
    let ry = (bh as f32 / 2.0).max(1.0);
    let cx = bw as f32 / 2.0;
    let cy = bh as f32 / 2.0;

    let mut mask = vec![255u8; (bw * bh) as usize];
    for y in 0..bh {
        for x in 0..bw {
            let dx = (x as f32 + 0.5 - cx) / rx;
            let dy = (y as f32 + 0.5 - cy) / ry;
            if dx * dx + dy * dy > 1.0 {
                mask[(y * bw + x) as usize] = 0;
            }
        }
    }

    Some((buf, mask))
}

pub fn crop_freehand_masked(
    cap: &CapturedMonitor,
    points_logical: &[(f32, f32)],
    scale_factor: f32,
) -> Option<(SharedPixelBuffer<Rgba8Pixel>, Vec<u8>)> {
    if points_logical.len() < 3 {
        return None;
    }

    let poly: Vec<(f32, f32)> = points_logical
        .iter()
        .map(|(x, y)| (x * scale_factor, y * scale_factor))
        .collect();

    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for &(x, y) in &poly {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }

    let x0 = min_x.floor().max(0.0) as i32;
    let y0 = min_y.floor().max(0.0) as i32;
    let x1 = max_x.ceil().min(cap.width as f32) as i32;
    let y1 = max_y.ceil().min(cap.height as f32) as i32;

    let buf = crop_rect(cap, x0, y0, x1 - x0, y1 - y0)?;
    let w = buf.width();
    let h = buf.height();
    let mut mask = vec![255u8; (w * h) as usize];

    for py in 0..h {
        let fy = y0 as f32 + py as f32 + 0.5;
        for px in 0..w {
            let fx = x0 as f32 + px as f32 + 0.5;
            if !point_in_polygon(fx, fy, &poly) {
                mask[(py * w + px) as usize] = 0;
            }
        }
    }

    Some((buf, mask))
}

fn point_in_polygon(x: f32, y: f32, poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let intersect = ((yi > y) != (yj > y))
            && (x < (xj - xi) * (y - yi) / ((yj - yi) + 1e-6) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditorTool {
    Select,
    Pen,
    Arrow,
    ArrowDouble,
    ArrowCurved,
    Line,
    Rect,
    RectDashed,
    RectRounded,
    Ellipse,
    Cloud,
    Text,
    Highlight,
    Pixelate,
    Crop,
}

impl EditorTool {
    pub fn from_str(s: &str) -> Self {
        match s {
            "select" => Self::Select,
            "pen" => Self::Pen,
            "arrow" | "arrow-single" => Self::Arrow,
            "arrow-double" => Self::ArrowDouble,
            "arrow-curved" => Self::ArrowCurved,
            "line" => Self::Line,
            "rect" => Self::Rect,
            "rect-dashed" => Self::RectDashed,
            "rect-rounded" => Self::RectRounded,
            "ellipse" => Self::Ellipse,
            "cloud" => Self::Cloud,
            "text" => Self::Text,
            "highlight" => Self::Highlight,
            "pixelate" => Self::Pixelate,
            "crop" => Self::Crop,
            _ => Self::Arrow,
        }
    }
}

#[derive(Clone)]
pub struct Annotation {
    pub tool: EditorTool,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub cx: f32,
    pub cy: f32,
    pub points: Vec<(f32, f32)>,
    pub color: [u8; 4],
    pub fill_color: Option<[u8; 4]>,
    pub drop_shadow: bool,
    pub thickness: f32,
    pub text: String,
    pub font_family: String,
    pub font_size: f32,
}

impl Annotation {
    pub fn hit_control_point(&self, x: f32, y: f32) -> bool {
        self.tool == EditorTool::ArrowCurved && (x - self.cx).hypot(y - self.cy) <= 14.0
    }

    pub fn hit_test(&self, x: f32, y: f32) -> bool {
        if self.tool == EditorTool::Pen && !self.points.is_empty() {
            return self
                .points
                .iter()
                .any(|&(px, py)| (px - x).hypot(py - y) <= self.thickness + 8.0);
        }
        if self.hit_control_point(x, y) {
            return true;
        }
        if self.tool == EditorTool::Text {
            let tw = (self.text.chars().count().max(2) as f32) * (self.font_size * 0.68) + 20.0;
            let th = self.font_size * 1.5 + 16.0;
            return x >= self.x1 - 10.0
                && x <= self.x1 + tw
                && y >= self.y1 - 10.0
                && y <= self.y1 + th;
        }
        let min_x = self.x1.min(self.x2).min(self.cx) - 8.0;
        let max_x = self.x1.max(self.x2).max(self.cx) + 8.0;
        let min_y = self.y1.min(self.y2).min(self.cy) - 8.0;
        let max_y = self.y1.max(self.y2).max(self.cy) + 8.0;
        x >= min_x && x <= max_x && y >= min_y && y <= max_y
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.x1 += dx;
        self.y1 += dy;
        self.x2 += dx;
        self.y2 += dy;
        self.cx += dx;
        self.cy += dy;
        for p in &mut self.points {
            p.0 += dx;
            p.1 += dy;
        }
    }
}

#[derive(Clone)]
struct EditorSnapshot {
    base_pixels: SharedPixelBuffer<Rgba8Pixel>,
    annotations: Vec<Annotation>,
}

pub struct EditorState {
    pub base_pixels: SharedPixelBuffer<Rgba8Pixel>,
    pub shape_mask: Option<Vec<u8>>,
    pub annotations: Vec<Annotation>,
    pub editing_text_idx: Option<usize>,
    undo_stack: Vec<EditorSnapshot>,
    pub preview: Option<Annotation>,
}

impl EditorState {
    pub fn new(base_pixels: SharedPixelBuffer<Rgba8Pixel>, shape_mask: Option<Vec<u8>>) -> Self {
        Self {
            base_pixels,
            shape_mask,
            annotations: Vec::new(),
            editing_text_idx: None,
            undo_stack: Vec::new(),
            preview: None,
        }
    }

    pub fn push_undo(&mut self) {
        self.undo_stack.push(EditorSnapshot {
            base_pixels: self.base_pixels.clone(),
            annotations: self.annotations.clone(),
        });
    }

    pub fn clear_all(&mut self) {
        self.undo_stack.clear();
        self.undo_stack.shrink_to_fit();
        self.annotations.clear();
        self.annotations.shrink_to_fit();
        self.shape_mask = None;
        self.preview = None;
    }

    pub fn undo(&mut self) -> bool {
        if let Some(snap) = self.undo_stack.pop() {
            self.base_pixels = snap.base_pixels;
            self.annotations = snap.annotations;
            self.preview = None;
            true
        } else {
            false
        }
    }

    pub fn apply_crop(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) -> bool {
        let w = self.base_pixels.width() as i32;
        let h = self.base_pixels.height() as i32;
        let cx0 = x1.min(x2).round().clamp(0.0, w as f32) as i32;
        let cy0 = y1.min(y2).round().clamp(0.0, h as f32) as i32;
        let cx1 = x1.max(x2).round().clamp(0.0, w as f32) as i32;
        let cy1 = y1.max(y2).round().clamp(0.0, h as f32) as i32;
        let cw = (cx1 - cx0) as u32;
        let ch = (cy1 - cy0) as u32;
        if cw < 4 || ch < 4 {
            return false;
        }

        self.push_undo();
        let composited = self.render_composited();
        let src = composited.as_slice();
        let orig_w = composited.width();
        let mut next = SharedPixelBuffer::<Rgba8Pixel>::new(cw, ch);
        let dst = next.make_mut_slice();

        for row in 0..ch {
            let s_start = ((cy0 as u32 + row) * orig_w + cx0 as u32) as usize;
            let d_start = (row * cw) as usize;
            dst[d_start..d_start + cw as usize]
                .copy_from_slice(&src[s_start..s_start + cw as usize]);
        }

        self.base_pixels = next;
        self.annotations.clear();
        self.preview = None;
        true
    }

    pub fn render_composited(&self) -> SharedPixelBuffer<Rgba8Pixel> {
        self.render_internal(false)
    }

    pub fn render_for_export(&self) -> SharedPixelBuffer<Rgba8Pixel> {
        self.render_internal(true)
    }

    fn render_internal(&self, transparent_outside: bool) -> SharedPixelBuffer<Rgba8Pixel> {
        let mut out = self.base_pixels.clone();
        let w = out.width() as i32;
        let h = out.height() as i32;
        let buf = out.make_mut_slice();

        for (idx, ann) in self.annotations.iter().chain(self.preview.iter()).enumerate() {
            if !transparent_outside && self.editing_text_idx == Some(idx) && ann.tool == EditorTool::Text {
                continue;
            }
            match ann.tool {
                EditorTool::Pixelate => apply_pixelate(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2),
                EditorTool::Highlight => {
                    let yellow = [255, 235, 59, 110];
                    draw_filled_rect(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, yellow);
                }
                EditorTool::Pen => {
                    for win in ann.points.windows(2) {
                        draw_thick_line(
                            buf,
                            w,
                            h,
                            win[0].0,
                            win[0].1,
                            win[1].0,
                            win[1].1,
                            ann.color,
                            ann.thickness,
                        );
                    }
                }
                EditorTool::Rect => {
                    if let Some(fill) = ann.fill_color {
                        draw_filled_rect(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, fill);
                    }
                    draw_rect_outline(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, ann.color, ann.thickness);
                }
                EditorTool::RectDashed => {
                    if let Some(fill) = ann.fill_color {
                        draw_filled_rect(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, fill);
                    }
                    draw_rect_dashed(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, ann.color, ann.thickness);
                }
                EditorTool::RectRounded => {
                    draw_rect_rounded(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, ann.color, ann.fill_color, ann.thickness);
                }
                EditorTool::Ellipse => {
                    if let Some(fill) = ann.fill_color {
                        draw_ellipse_filled(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, fill);
                    }
                    draw_ellipse_outline(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, ann.color, ann.thickness);
                }
                EditorTool::Cloud => {
                    if let Some(fill) = ann.fill_color {
                        draw_filled_rect(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, fill);
                    }
                    draw_cloud_outline(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, ann.color, ann.thickness);
                }
                EditorTool::Line => {
                    draw_thick_line(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, ann.color, ann.thickness);
                }
                EditorTool::Arrow => {
                    draw_arrow(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, ann.color, ann.thickness);
                }
                EditorTool::ArrowDouble => {
                    draw_arrow(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, ann.color, ann.thickness);
                    draw_arrow(buf, w, h, ann.x2, ann.y2, ann.x1, ann.y1, ann.color, ann.thickness);
                }
                EditorTool::ArrowCurved => {
                    draw_curved_arrow(
                        buf, w, h, ann.x1, ann.y1, ann.cx, ann.cy, ann.x2, ann.y2, ann.color,
                        ann.thickness, !transparent_outside,
                    );
                }
                EditorTool::Text => {
                    if !ann.text.is_empty() {
                        draw_win32_text(
                            buf,
                            w,
                            h,
                            ann.x1 as i32,
                            ann.y1 as i32,
                            &ann.text,
                            ann.color,
                            ann.fill_color,
                            ann.drop_shadow,
                            ann.font_size.round() as i32,
                            &ann.font_family,
                        );
                    }
                }
                EditorTool::Crop => {
                    draw_rect_outline(buf, w, h, ann.x1, ann.y1, ann.x2, ann.y2, [255, 255, 255, 220], 2.0);
                }
                EditorTool::Select => {}
            }
        }

        // Recortar estrictamente cualquier dibujo fuera del polígono/círculo
        if let Some(mask) = &self.shape_mask {
            let base = self.base_pixels.as_slice();
            for (i, px) in buf.iter_mut().enumerate() {
                if mask.get(i).copied().unwrap_or(255) == 0 {
                    if transparent_outside {
                        *px = Rgba8Pixel::new(0, 0, 0, 0);
                    } else {
                        // Sombra oscura rgba(0, 0, 0, 0.65) sobre el fondo original sin trazos
                        let b = base[i];
                        *px = Rgba8Pixel::new(
                            ((b.r as f32) * 0.35).round() as u8,
                            ((b.g as f32) * 0.35).round() as u8,
                            ((b.b as f32) * 0.35).round() as u8,
                            255,
                        );
                    }
                }
            }
        }

        out
    }

    pub fn save_to_file(&self, path: &str) -> Result<(), String> {
        let composited = self.render_for_export();
        let w = composited.width();
        let h = composited.height();
        let raw: Vec<u8> = composited
            .as_slice()
            .iter()
            .flat_map(|p| [p.r, p.g, p.b, p.a])
            .collect();

        let rgba_img = image::RgbaImage::from_raw(w, h, raw)
            .ok_or_else(|| "Buffer inválido".to_string())?;

        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
            let rgb_img = image::DynamicImage::ImageRgba8(rgba_img).to_rgb8();
            rgb_img
                .save_with_format(path, image::ImageFormat::Jpeg)
                .map_err(|e| e.to_string())
        } else {
            rgba_img
                .save_with_format(path, image::ImageFormat::Png)
                .map_err(|e| e.to_string())
        }
    }
}

fn blend_pixel(dst: &mut Rgba8Pixel, c: [u8; 4]) {
    let a = c[3] as f32 / 255.0;
    let inv = 1.0 - a;
    dst.r = (c[0] as f32 * a + dst.r as f32 * inv).round() as u8;
    dst.g = (c[1] as f32 * a + dst.g as f32 * inv).round() as u8;
    dst.b = (c[2] as f32 * a + dst.b as f32 * inv).round() as u8;
    dst.a = dst.a.max(c[3]);
}

fn plot_disk(buf: &mut [Rgba8Pixel], w: i32, h: i32, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
    let r = (radius / 2.0).max(0.75);
    let r2 = r * r;
    let x0 = (cx - r).floor().max(0.0) as i32;
    let x1 = (cx + r).ceil().min((w - 1) as f32) as i32;
    let y0 = (cy - r).floor().max(0.0) as i32;
    let y1 = (cy + r).ceil().min((h - 1) as f32) as i32;

    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            if dx * dx + dy * dy <= r2 {
                blend_pixel(&mut buf[(y * w + x) as usize], color);
            }
        }
    }
}

fn draw_thick_line(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: [u8; 4],
    thickness: f32,
) {
    let steps = ((x2 - x1).hypot(y2 - y1).ceil() as i32).max(1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = x1 + (x2 - x1) * t;
        let y = y1 + (y2 - y1) * t;
        plot_disk(buf, w, h, x, y, thickness, color);
    }
}

fn draw_arrow(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: [u8; 4],
    thickness: f32,
) {
    draw_thick_line(buf, w, h, x1, y1, x2, y2, color, thickness);
    let angle = (y2 - y1).atan2(x2 - x1);
    let head_len = (thickness * 3.8).max(14.0);
    let spread = 0.48_f32;

    let ax = x2 - head_len * (angle - spread).cos();
    let ay = y2 - head_len * (angle - spread).sin();
    let bx = x2 - head_len * (angle + spread).cos();
    let by = y2 - head_len * (angle + spread).sin();

    draw_thick_line(buf, w, h, x2, y2, ax, ay, color, thickness);
    draw_thick_line(buf, w, h, x2, y2, bx, by, color, thickness);
}

fn draw_filled_rect(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: [u8; 4],
) {
    let x0 = x1.min(x2).round().max(0.0) as i32;
    let y0 = y1.min(y2).round().max(0.0) as i32;
    let x1i = x1.max(x2).round().min((w - 1) as f32) as i32;
    let y1i = y1.max(y2).round().min((h - 1) as f32) as i32;

    for y in y0..=y1i {
        for x in x0..=x1i {
            blend_pixel(&mut buf[(y * w + x) as usize], color);
        }
    }
}

fn draw_rect_outline(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: [u8; 4],
    thickness: f32,
) {
    let l = x1.min(x2);
    let r = x1.max(x2);
    let t = y1.min(y2);
    let b = y1.max(y2);
    draw_thick_line(buf, w, h, l, t, r, t, color, thickness);
    draw_thick_line(buf, w, h, r, t, r, b, color, thickness);
    draw_thick_line(buf, w, h, r, b, l, b, color, thickness);
    draw_thick_line(buf, w, h, l, b, l, t, color, thickness);
}

fn draw_ellipse_outline(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: [u8; 4],
    thickness: f32,
) {
    let cx = (x1 + x2) / 2.0;
    let cy = (y1 + y2) / 2.0;
    let rx = ((x2 - x1).abs() / 2.0).max(1.0);
    let ry = ((y2 - y1).abs() / 2.0).max(1.0);
    let perim = 2.0 * std::f32::consts::PI * ((rx * rx + ry * ry) / 2.0).sqrt();
    let steps = (perim.ceil() as i32).max(24);

    for i in 0..steps {
        let a = 2.0 * std::f32::consts::PI * (i as f32 / steps as f32);
        let px = cx + rx * a.cos();
        let py = cy + ry * a.sin();
        plot_disk(buf, w, h, px, py, thickness, color);
    }
}

fn apply_pixelate(buf: &mut [Rgba8Pixel], w: i32, h: i32, x1: f32, y1: f32, x2: f32, y2: f32) {
    let x0 = x1.min(x2).round().max(0.0) as i32;
    let y0 = y1.min(y2).round().max(0.0) as i32;
    let x1i = x1.max(x2).round().min(w as f32) as i32;
    let y1i = y1.max(y2).round().min(h as f32) as i32;
    let block = 6;

    let mut by = y0;
    while by < y1i {
        let mut bx = x0;
        while bx < x1i {
            let bw = (x1i - bx).min(block);
            let bh = (y1i - by).min(block);
            let sample_x = (bx + bw / 2).min(w - 1);
            let sample_y = (by + bh / 2).min(h - 1);
            let color = buf[(sample_y * w + sample_x) as usize];
            for y in by..(by + bh) {
                for x in bx..(bx + bw) {
                    buf[(y * w + x) as usize] = color;
                }
            }
            bx += block;
        }
        by += block;
    }
}

fn draw_bitmap_text(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    text: &str,
    color: [u8; 4],
    scale: i32,
) {
    let mut cx = x;
    for ch in text.chars() {
        let glyph = glyph_5x7(ch);
        for (row_idx, &bits) in glyph.iter().enumerate() {
            for col_idx in 0..5 {
                if (bits & (1 << (4 - col_idx))) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = cx + col_idx * scale + sx;
                            let py = y + row_idx as i32 * scale + sy;
                            if px >= 0 && py >= 0 && px < w && py < h {
                                blend_pixel(&mut buf[(py * w + px) as usize], color);
                            }
                        }
                    }
                }
            }
        }
        cx += 6 * scale;
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100, 0b01000],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '?' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0b00000, 0b00100],
        '#' => [0b01010, 0b11111, 0b01010, 0b01010, 0b11111, 0b01010, 0b00000],
        ' ' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000],
        _ => [0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11111],
    }
}

fn draw_cloud_outline(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: [u8; 4],
    thickness: f32,
) {
    let l = x1.min(x2);
    let r = x1.max(x2);
    let t = y1.min(y2);
    let b = y1.max(y2);
    let bw = (r - l).max(16.0);
    let bh = (b - t).max(16.0);

    let arc_step = 24.0f32;
    let nx = ((bw / arc_step).round() as i32).max(2);
    let ny = ((bh / arc_step).round() as i32).max(2);

    let draw_bump_edge = |buf: &mut [Rgba8Pixel], sx: f32, sy: f32, ex: f32, ey: f32, count: i32| {
        let dx = (ex - sx) / count as f32;
        let dy = (ey - sy) / count as f32;
        let len = dx.hypot(dy).max(1.0);
        // Normal hacia afuera (sentido horario)
        let nx_out = dy / len;
        let ny_out = -dx / len;
        let amp = (len * 0.42).min(14.0);

        for i in 0..count {
            let ax = sx + dx * i as f32;
            let ay = sy + dy * i as f32;
            let bx = ax + dx;
            let by = ay + dy;
            let mid_x = (ax + bx) * 0.5 + nx_out * amp;
            let mid_y = (ay + by) * 0.5 + ny_out * amp;
            draw_thick_line(buf, w, h, ax, ay, mid_x, mid_y, color, thickness);
            draw_thick_line(buf, w, h, mid_x, mid_y, bx, by, color, thickness);
        }
    };

    draw_bump_edge(buf, l, t, r, t, nx);
    draw_bump_edge(buf, r, t, r, b, ny);
    draw_bump_edge(buf, r, b, l, b, nx);
    draw_bump_edge(buf, l, b, l, t, ny);
}

fn rows_similar(a: &[Rgba8Pixel], b: &[Rgba8Pixel]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let step = (a.len() / 64).max(1);
    let mut diffs = 0usize;
    let mut checks = 0usize;
    for i in (0..a.len()).step_by(step) {
        checks += 1;
        let dr = (a[i].r as i32 - b[i].r as i32).abs();
        let dg = (a[i].g as i32 - b[i].g as i32).abs();
        let db = (a[i].b as i32 - b[i].b as i32).abs();
        if dr + dg + db > 18 {
            diffs += 1;
        }
    }
    diffs * 100 <= checks * 2
}

fn find_vertical_overlap(prev: &SharedPixelBuffer<Rgba8Pixel>, next: &SharedPixelBuffer<Rgba8Pixel>) -> u32 {
    let w = prev.width() as usize;
    let ph = prev.height() as usize;
    let nh = next.height() as usize;
    if w != next.width() as usize || ph < 24 || nh < 24 {
        return 0;
    }

    let p_slice = prev.as_slice();
    let n_slice = next.as_slice();
    let max_ov = ph.min(nh).saturating_sub(8);

    for ov in (16..=max_ov).rev() {
        let mut matched = true;
        for k in 0..5 {
            let row_off = ((ov * k) / 4).min(ov - 1);
            let p_row_idx = ph - ov + row_off;
            let n_row_idx = row_off;
            let p_row = &p_slice[p_row_idx * w..(p_row_idx + 1) * w];
            let n_row = &n_slice[n_row_idx * w..(n_row_idx + 1) * w];
            if !rows_similar(p_row, n_row) {
                matched = false;
                break;
            }
        }
        if matched {
            return ov as u32;
        }
    }

    0
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ScrollDirection {
    Undecided,
    Down,
    Up,
}

pub struct ScrollStitcher {
    pub width: u32,
    direction: ScrollDirection,
    stitched: Vec<Rgba8Pixel>,
    last_frame: SharedPixelBuffer<Rgba8Pixel>,
}

impl ScrollStitcher {
    pub fn new(first: SharedPixelBuffer<Rgba8Pixel>) -> Self {
        let width = first.width();
        let stitched = first.as_slice().to_vec();
        Self {
            width,
            direction: ScrollDirection::Undecided,
            stitched,
            last_frame: first,
        }
    }

    pub fn total_height(&self) -> u32 {
        (self.stitched.len() / self.width.max(1) as usize) as u32
    }

    /// Detecta y bloquea el primer sentido (Down o Up); ignora cualquier retroceso en sentido contrario.
    pub fn push_frame(&mut self, next: SharedPixelBuffer<Rgba8Pixel>) -> bool {
        if self.last_frame.as_slice() == next.as_slice() {
            return false;
        }
        let h = self.last_frame.height().min(next.height());
        if h < 24 {
            return false;
        }

        let down_ov = find_vertical_overlap(&self.last_frame, &next);
        let up_ov = find_vertical_overlap(&next, &self.last_frame);
        let max_valid = h.saturating_sub(6);

        let down_valid = down_ov >= 20 && down_ov < max_valid;
        let up_valid = up_ov >= 20 && up_ov < max_valid;

        match self.direction {
            ScrollDirection::Undecided => {
                if down_valid && down_ov >= up_ov {
                    self.direction = ScrollDirection::Down;
                    return self.apply_down(next, down_ov);
                } else if up_valid && up_ov > down_ov {
                    self.direction = ScrollDirection::Up;
                    return self.apply_up(next, up_ov);
                }
                false
            }
            ScrollDirection::Down => {
                // Ignorar por completo cualquier desplazamiento hacia arriba
                if down_valid && down_ov >= up_ov {
                    self.apply_down(next, down_ov)
                } else {
                    false
                }
            }
            ScrollDirection::Up => {
                // Ignorar por completo cualquier desplazamiento hacia abajo
                if up_valid && up_ov >= down_ov {
                    self.apply_up(next, up_ov)
                } else {
                    false
                }
            }
        }
    }

    fn apply_down(&mut self, next: SharedPixelBuffer<Rgba8Pixel>, overlap: u32) -> bool {
        let w = self.width as usize;
        let new_rows_start = overlap as usize * w;
        if new_rows_start < next.as_slice().len() && self.total_height() < 12000 {
            self.stitched.extend_from_slice(&next.as_slice()[new_rows_start..]);
            self.last_frame = next;
            return true;
        }
        false
    }

    fn apply_up(&mut self, next: SharedPixelBuffer<Rgba8Pixel>, overlap: u32) -> bool {
        let w = self.width as usize;
        let new_rows_end = (next.height().saturating_sub(overlap)) as usize * w;
        if new_rows_end > 0 && new_rows_end <= next.as_slice().len() && self.total_height() < 12000 {
            let mut combined = Vec::with_capacity(new_rows_end + self.stitched.len());
            combined.extend_from_slice(&next.as_slice()[..new_rows_end]);
            combined.extend_from_slice(&self.stitched);
            self.stitched = combined;
            self.last_frame = next;
            return true;
        }
        false
    }

    pub fn into_buffer(self) -> SharedPixelBuffer<Rgba8Pixel> {
        let total_h = self.total_height().max(1);
        let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(self.width, total_h);
        out.make_mut_slice().copy_from_slice(&self.stitched);
        out
    }
}

pub fn sanitize_static_text(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains(".gif") || lower.starts_with("data:image/gif") {
        return String::new();
    }
    raw.chars()
        .filter(|&c| !c.is_control() || c == '\n' || c == '\r' || c == '\t')
        .collect()
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [
        ((r1 + m) * 255.0).round() as u8,
        ((g1 + m) * 255.0).round() as u8,
        ((b1 + m) * 255.0).round() as u8,
    ]
}

pub fn build_sv_gradient(hue: f32) -> SharedPixelBuffer<Rgba8Pixel> {
    const W: u32 = 160;
    const H: u32 = 130;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(W, H);
    let dst = buf.make_mut_slice();
    for y in 0..H {
        let v = 1.0 - (y as f32 / (H - 1) as f32);
        for x in 0..W {
            let s = x as f32 / (W - 1) as f32;
            let [r, g, b] = hsv_to_rgb(hue, s, v);
            dst[(y * W + x) as usize] = Rgba8Pixel::new(r, g, b, 255);
        }
    }
    buf
}

pub fn build_hue_bar() -> SharedPixelBuffer<Rgba8Pixel> {
    const W: u32 = 160;
    const H: u32 = 16;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(W, H);
    let dst = buf.make_mut_slice();
    for x in 0..W {
        let hue = (x as f32 / (W - 1) as f32) * 360.0;
        let [r, g, b] = hsv_to_rgb(hue, 1.0, 1.0);
        for y in 0..H {
            dst[(y * W + x) as usize] = Rgba8Pixel::new(r, g, b, 255);
        }
    }
    buf
}

pub fn parse_hex_color(s: &str) -> Option<[u8; 3]> {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

pub fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) / 2.0;

    if (max - min).abs() < 1e-5 {
        return (0, 0, (l * 100.0).round() as u8);
    }

    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };

    let mut h = if (max - rf).abs() < 1e-5 {
        (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-5 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h /= 6.0;

    (
        (h * 360.0).round() as u16,
        (s * 100.0).round() as u8,
        (l * 100.0).round() as u8,
    )
}

pub fn color_shades(r: u8, g: u8, b: u8) -> [[u8; 3]; 5] {
    let mix = |target: f32, factor: f32| -> [u8; 3] {
        [
            (r as f32 + (target - r as f32) * factor).round().clamp(0.0, 255.0) as u8,
            (g as f32 + (target - g as f32) * factor).round().clamp(0.0, 255.0) as u8,
            (b as f32 + (target - b as f32) * factor).round().clamp(0.0, 255.0) as u8,
        ]
    };
    [
        mix(255.0, 0.55),
        mix(255.0, 0.25),
        [r, g, b],
        mix(0.0, 0.25),
        mix(0.0, 0.55),
    ]
}

fn draw_dashed_line(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: [u8; 4],
    thickness: f32,
) {
    let dist = (x2 - x1).hypot(y2 - y1).max(1.0);
    let steps = dist.ceil() as i32;
    let dash_len = (thickness * 2.5).max(8.0);
    for i in 0..=steps {
        let d = i as f32;
        if ((d / dash_len).floor() as i32) % 2 == 0 {
            let t = d / dist;
            plot_disk(buf, w, h, x1 + (x2 - x1) * t, y1 + (y2 - y1) * t, thickness, color);
        }
    }
}

fn draw_rect_dashed(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: [u8; 4],
    thickness: f32,
) {
    let l = x1.min(x2);
    let r = x1.max(x2);
    let t = y1.min(y2);
    let b = y1.max(y2);
    draw_dashed_line(buf, w, h, l, t, r, t, color, thickness);
    draw_dashed_line(buf, w, h, r, t, r, b, color, thickness);
    draw_dashed_line(buf, w, h, r, b, l, b, color, thickness);
    draw_dashed_line(buf, w, h, l, b, l, t, color, thickness);
}

fn draw_rect_rounded(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: [u8; 4],
    fill_color: Option<[u8; 4]>,
    thickness: f32,
) {
    let l = x1.min(x2);
    let r = x1.max(x2);
    let t = y1.min(y2);
    let b = y1.max(y2);
    let rad = ((r - l).min(b - t) * 0.22).clamp(6.0, 22.0);

    if let Some(fill) = fill_color {
        draw_filled_rect(buf, w, h, l + 2.0, t + 2.0, r - 2.0, b - 2.0, fill);
    }

    // 4 segmentos rectos
    draw_thick_line(buf, w, h, l + rad, t, r - rad, t, color, thickness);
    draw_thick_line(buf, w, h, r, t + rad, r, b - rad, color, thickness);
    draw_thick_line(buf, w, h, r - rad, b, l + rad, b, color, thickness);
    draw_thick_line(buf, w, h, l, b - rad, l, t + rad, color, thickness);

    // 4 esquinas redondeadas
    let corners = [
        (r - rad, t + rad, -std::f32::consts::FRAC_PI_2, 0.0),
        (r - rad, b - rad, 0.0, std::f32::consts::FRAC_PI_2),
        (l + rad, b - rad, std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (l + rad, t + rad, std::f32::consts::PI, std::f32::consts::PI * 1.5),
    ];
    for (cx, cy, a0, a1) in corners {
        for i in 0..=14 {
            let a = a0 + (a1 - a0) * (i as f32 / 14.0);
            plot_disk(buf, w, h, cx + rad * a.cos(), cy + rad * a.sin(), thickness, color);
        }
    }
}

fn draw_ellipse_filled(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: [u8; 4],
) {
    let cx = (x1 + x2) / 2.0;
    let cy = (y1 + y2) / 2.0;
    let rx = ((x2 - x1).abs() / 2.0).max(1.0);
    let ry = ((y2 - y1).abs() / 2.0).max(1.0);
    let x0 = x1.min(x2).floor().max(0.0) as i32;
    let y0 = y1.min(y2).floor().max(0.0) as i32;
    let x1i = x1.max(x2).ceil().min((w - 1) as f32) as i32;
    let y1i = y1.max(y2).ceil().min((h - 1) as f32) as i32;

    for y in y0..=y1i {
        for x in x0..=x1i {
            let dx = (x as f32 - cx) / rx;
            let dy = (y as f32 - cy) / ry;
            if dx * dx + dy * dy <= 1.0 {
                blend_pixel(&mut buf[(y * w + x) as usize], color);
            }
        }
    }
}

fn draw_curved_arrow(
    buf: &mut [Rgba8Pixel],
    w: i32,
    h: i32,
    x1: f32,
    y1: f32,
    cx: f32,
    cy: f32,
    x2: f32,
    y2: f32,
    color: [u8; 4],
    thickness: f32,
    show_handle: bool,
) {
    let steps = (((x2 - x1).hypot(y2 - y1) * 1.4).ceil() as i32).max(24);
    let mut prev_x = x1;
    let mut prev_y = y1;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let inv = 1.0 - t;
        let px = inv * inv * x1 + 2.0 * inv * t * cx + t * t * x2;
        let py = inv * inv * y1 + 2.0 * inv * t * cy + t * t * y2;
        draw_thick_line(buf, w, h, prev_x, prev_y, px, py, color, thickness);
        prev_x = px;
        prev_y = py;
    }

    // Punta de flecha siguiendo la tangente en t = 1: 2 * (P2 - C)
    let angle = (y2 - cy).atan2(x2 - cx);
    let head_len = (thickness * 3.8).max(14.0);
    let spread = 0.48_f32;
    let ax = x2 - head_len * (angle - spread).cos();
    let ay = y2 - head_len * (angle - spread).sin();
    let bx = x2 - head_len * (angle + spread).cos();
    let by = y2 - head_len * (angle + spread).sin();
    draw_thick_line(buf, w, h, x2, y2, ax, ay, color, thickness);
    draw_thick_line(buf, w, h, x2, y2, bx, by, color, thickness);

    if show_handle {
        plot_disk(buf, w, h, cx, cy, 10.0, [255, 255, 255, 235]);
        plot_disk(buf, w, h, cx, cy, 6.0, [155, 89, 182, 255]);
    }
}

pub fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let v = (max * 100.0).round() as u8;
    let s = if max > 1e-5 { ((d / max) * 100.0).round() as u8 } else { 0 };
    let mut h = if d < 1e-5 {
        0.0
    } else if (max - rf).abs() < 1e-5 {
        (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-5 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h /= 6.0;
    ((h * 360.0).round() as u16, s, v)
}

pub fn rgb_to_cmyk(r: u8, g: u8, b: u8) -> (u8, u8, u8, u8) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let k = 1.0 - rf.max(gf).max(bf);
    if k >= 0.9999 {
        return (0, 0, 0, 100);
    }
    let c = ((1.0 - rf - k) / (1.0 - k) * 100.0).round() as u8;
    let m = ((1.0 - gf - k) / (1.0 - k) * 100.0).round() as u8;
    let y = ((1.0 - bf - k) / (1.0 - k) * 100.0).round() as u8;
    let kp = (k * 100.0).round() as u8;
    (c, m, y, kp)
}
