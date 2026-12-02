//! Brand shield vector/icon rendering, QR code generation, and bounded circular avatar cache.

use std::collections::{HashMap, VecDeque};

use biliguard_contract::{Cancel, Handle, QrChallenge};
use egui::{Color32, ColorImage, Pos2, Shape, Stroke, TextureHandle, TextureOptions, Vec2};
use qrcode::{Color as QrColor, QrCode};

use crate::theme::{BRAND_CHECK, BRAND_MINT};

/// Paints the BiliGuard 8-point shield emblem with checkmark.
pub fn paint_brand_shield(ui: &mut egui::Ui, size: Vec2) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();
    let p = |fx: f32, fy: f32| Pos2::new(rect.left() + rect.width() * fx, rect.top() + rect.height() * fy);

    let polygon = vec![
        p(0.50, 0.00),
        p(0.96, 0.16),
        p(0.92, 0.66),
        p(0.70, 0.91),
        p(0.50, 1.00),
        p(0.30, 0.91),
        p(0.08, 0.66),
        p(0.04, 0.16),
    ];
    painter.add(Shape::convex_polygon(polygon, BRAND_MINT, Stroke::NONE));

    let stroke = Stroke::new((size.x * 0.09).max(2.0), BRAND_CHECK);
    let c1 = p(0.28, 0.50);
    let c2 = p(0.45, 0.68);
    let c3 = p(0.74, 0.36);
    painter.line_segment([c1, c2], stroke);
    painter.line_segment([c2, c3], stroke);

    response
}

/// Rasterizes a crisp 32x32 RGBA shield icon for window titlebar and system tray.
pub fn build_app_icon_rgba() -> (Vec<u8>, u32, u32) {
    const SIZE: u32 = 32;
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    let poly: &[(f32, f32)] = &[
        (0.50, 0.04),
        (0.94, 0.18),
        (0.90, 0.66),
        (0.70, 0.90),
        (0.50, 0.98),
        (0.30, 0.90),
        (0.10, 0.66),
        (0.06, 0.18),
    ];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = (x as f32 + 0.5) / SIZE as f32;
            let fy = (y as f32 + 0.5) / SIZE as f32;
            if point_in_polygon(fx, fy, poly) {
                let on_check = dist_to_segment(fx, fy, 0.28, 0.52, 0.45, 0.69) < 0.065
                    || dist_to_segment(fx, fy, 0.45, 0.69, 0.74, 0.37) < 0.065;
                let color = if on_check { BRAND_CHECK } else { BRAND_MINT };
                let idx = ((y * SIZE + x) * 4) as usize;
                rgba[idx] = color.r();
                rgba[idx + 1] = color.g();
                rgba[idx + 2] = color.b();
                rgba[idx + 3] = 255;
            }
        }
    }
    (rgba, SIZE, SIZE)
}

fn point_in_polygon(x: f32, y: f32, poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let intersect = ((yi > y) != (yj > y))
            && (x < (xj - xi) * (y - yi) / (yj - yi + f32::EPSILON) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let len_sq = abx * abx + aby * aby;
    if len_sq <= f32::EPSILON {
        return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / len_sq).clamp(0.0, 1.0);
    let cx = ax + t * abx;
    let cy = ay + t * aby;
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

/// Generates a sharp QR `ColorImage` from `challenge.url`, falling back to `challenge.png`.
pub fn qr_color_image(challenge: &QrChallenge) -> Result<ColorImage, String> {
    if !challenge.url.trim().is_empty()
        && let Ok(code) = QrCode::new(challenge.url.as_bytes())
    {
        let width = code.width();
        let quiet = 4usize;
        let modules = width + quiet * 2;
        let scale = (240 / modules).max(4);
        let img_size = modules * scale;
        let mut pixels = vec![Color32::WHITE; img_size * img_size];

        for y in 0..width {
            for x in 0..width {
                if code[(x, y)] == QrColor::Dark {
                    let ox = (x + quiet) * scale;
                    let oy = (y + quiet) * scale;
                    for dy in 0..scale {
                        for dx in 0..scale {
                            pixels[(oy + dy) * img_size + (ox + dx)] = Color32::BLACK;
                        }
                    }
                }
            }
        }
        return Ok(ColorImage {
            size: [img_size, img_size],
            pixels,
        });
    }

    if !challenge.png.is_empty() {
        let dyn_img = image::load_from_memory(&challenge.png)
            .map_err(|e| format!("二维码 PNG 解码失败：{e}"))?;
        let rgba = dyn_img.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        return Ok(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()));
    }

    Err("二维码内容为空".to_string())
}

/// Decodes raw avatar bytes, center-crops to square, resizes to 58x58, and applies a circular mask.
pub fn decode_circular_avatar(bytes: &[u8]) -> Result<ColorImage, String> {
    let dyn_img = image::load_from_memory(bytes).map_err(|e| format!("头像解码失败：{e}"))?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return Err("头像尺寸无效".to_string());
    }
    let side = w.min(h);
    let x0 = (w - side) / 2;
    let y0 = (h - side) / 2;
    let cropped = image::imageops::crop_imm(&rgba, x0, y0, side, side).to_image();
    let target = 58u32;
    let mut resized =
        image::imageops::resize(&cropped, target, target, image::imageops::FilterType::Triangle);

    let center = (target as f32 - 1.0) * 0.5;
    let radius = target as f32 * 0.5;
    for y in 0..target {
        for x in 0..target {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let px = resized.get_pixel_mut(x, y);
            if dist > radius {
                px[3] = 0;
            } else if dist > radius - 1.2 {
                let coverage = ((radius - dist) / 1.2).clamp(0.0, 1.0);
                px[3] = (px[3] as f32 * coverage) as u8;
            }
        }
    }

    Ok(ColorImage::from_rgba_unmultiplied(
        [target as usize, target as usize],
        resized.as_raw(),
    ))
}

enum AvatarEntry {
    Loading,
    Ready(TextureHandle),
    Failed,
}

/// Bounded LRU avatar texture cache with async deduplicated fetching via `Handle::fetch_avatar`.
pub struct AvatarCache {
    capacity: usize,
    entries: HashMap<String, AvatarEntry>,
    order: VecDeque<String>,
    tx: tokio::sync::mpsc::UnboundedSender<(String, Result<ColorImage, String>)>,
    rx: tokio::sync::mpsc::UnboundedReceiver<(String, Result<ColorImage, String>)>,
}

impl AvatarCache {
    pub fn new(capacity: usize) -> Self {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        Self {
            capacity: capacity.max(16),
            entries: HashMap::new(),
            order: VecDeque::new(),
            tx,
            rx,
        }
    }

    /// Drains decoded avatars from background workers and uploads textures to egui.
    pub fn poll_uploads(&mut self, ctx: &egui::Context) {
        while let Ok((url, result)) = self.rx.try_recv() {
            match result {
                Ok(img) => {
                    let tex = ctx.load_texture(
                        format!("avatar:{url}"),
                        img,
                        TextureOptions::LINEAR,
                    );
                    self.entries.insert(url.clone(), AvatarEntry::Ready(tex));
                    self.touch(&url);
                    self.evict_if_needed();
                }
                Err(_) => {
                    self.entries.insert(url, AvatarEntry::Failed);
                }
            }
        }
    }

    /// Returns a cached texture if ready, or schedules an async fetch once.
    pub fn get_or_request(
        &mut self,
        url: &str,
        handle: &Handle,
        runtime: &tokio::runtime::Handle,
        ctx: &egui::Context,
    ) -> Option<TextureHandle> {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return None;
        }
        match self.entries.get(trimmed) {
            Some(AvatarEntry::Ready(tex)) => {
                let cloned = tex.clone();
                self.touch(trimmed);
                return Some(cloned);
            }
            Some(AvatarEntry::Loading | AvatarEntry::Failed) => return None,
            None => {}
        }

        self.entries
            .insert(trimmed.to_string(), AvatarEntry::Loading);
        self.touch(trimmed);
        self.evict_if_needed();

        let handle = handle.clone();
        let tx = self.tx.clone();
        let url_owned = trimmed.to_string();
        let repaint_ctx = ctx.clone();
        runtime.spawn(async move {
            let fetched = handle.fetch_avatar(url_owned.clone(), Cancel::new()).await;
            let decoded = match fetched {
                Ok(bytes) => decode_circular_avatar(&bytes),
                Err(err) => Err(err.message),
            };
            let _ = tx.send((url_owned, decoded));
            repaint_ctx.request_repaint();
        });
        None
    }

    fn touch(&mut self, url: &str) {
        if let Some(pos) = self.order.iter().position(|u| u == url) {
            self.order.remove(pos);
        }
        self.order.push_back(url.to_string());
    }

    fn evict_if_needed(&mut self) {
        while self.entries.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
    }
}
