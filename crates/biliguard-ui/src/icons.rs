//! Pure vector icon system painted directly with `egui::Painter`.
//!
//! Every icon uses normalized `[0.0, 1.0]` coordinates scaled cleanly to the target rect,
//! ensuring crisp anti-aliased strokes and exact baseline alignment with CJK text.

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    // Brand & navigation
    Shield,
    Dashboard,
    Search,
    Radar,
    SparkFilter,
    UserAlert,
    Ban,
    UserCheck,
    UserPlus,
    ShieldCheck,
    Sliders,
    Terminal,
    QrCode,
    FileLog,
    Settings,

    // Actions & UI chrome
    ArrowLeft,
    ArrowRight,
    ExternalLink,
    Copy,
    Refresh,
    Folder,
    AlertTriangle,
    CheckCircle,
    Info,
    Sun,
    Moon,
    Play,
    Pause,
    Trash,
    Plus,
    Download,
    Upload,
    Database,
    Cpu,
    Power,
    Close,
    ChevronDown,
    ChevronRight,
    User,
    Clock,
}

/// Allocates a square icon box and paints the vector icon centered inside.
pub fn draw_icon(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    paint_icon(ui.painter(), rect, icon, color, (size * 0.10).clamp(1.3, 2.0));
    response
}

/// Paints an anti-aliased vector line icon inside `rect`.
pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32, stroke_width: f32) {
    let stroke = Stroke::new(stroke_width, color);
    let thin = Stroke::new((stroke_width * 0.85).max(1.1), color);
    let p = |fx: f32, fy: f32| {
        Pos2::new(
            rect.left() + rect.width() * fx,
            rect.top() + rect.height() * fy,
        )
    };
    let r_scale = rect.width().min(rect.height());

    match icon {
        Icon::Shield => {
            let pts = vec![
                p(0.50, 0.08),
                p(0.88, 0.22),
                p(0.84, 0.60),
                p(0.50, 0.92),
                p(0.16, 0.60),
                p(0.12, 0.22),
            ];
            painter.add(Shape::closed_line(pts, stroke));
        }

        Icon::Dashboard => {
            let gap = 0.08;
            let cell = 0.36;
            let r = CornerRadius::same((r_scale * 0.10).max(1.5) as u8);
            let rects = [
                Rect::from_min_max(p(0.10, 0.10), p(0.10 + cell, 0.10 + cell)),
                Rect::from_min_max(p(0.10 + cell + gap, 0.10), p(0.90, 0.10 + cell)),
                Rect::from_min_max(p(0.10, 0.10 + cell + gap), p(0.10 + cell, 0.90)),
                Rect::from_min_max(p(0.10 + cell + gap, 0.10 + cell + gap), p(0.90, 0.90)),
            ];
            for cell_rect in rects {
                painter.rect_stroke(cell_rect, r, stroke, egui::StrokeKind::Inside);
            }
        }

        Icon::Search => {
            painter.circle_stroke(p(0.43, 0.43), r_scale * 0.29, stroke);
            painter.line_segment([p(0.65, 0.65), p(0.88, 0.88)], stroke);
        }

        Icon::Radar => {
            // Scanning pulse / waveform bars inside a clean monitor frame
            painter.line_segment([p(0.10, 0.56), p(0.28, 0.56)], stroke);
            painter.line_segment([p(0.28, 0.56), p(0.40, 0.22)], stroke);
            painter.line_segment([p(0.40, 0.22), p(0.58, 0.80)], stroke);
            painter.line_segment([p(0.58, 0.80), p(0.72, 0.46)], stroke);
            painter.line_segment([p(0.72, 0.46), p(0.90, 0.46)], stroke);
        }

        Icon::SparkFilter => {
            // Funnel / filter icon
            let pts = vec![
                p(0.12, 0.16),
                p(0.88, 0.16),
                p(0.58, 0.52),
                p(0.58, 0.84),
                p(0.42, 0.76),
                p(0.42, 0.52),
            ];
            painter.add(Shape::closed_line(pts, stroke));
        }

        Icon::UserAlert => {
            // Person + exclamation indicator
            painter.circle_stroke(p(0.38, 0.30), r_scale * 0.17, stroke);
            painter.add(Shape::line(
                vec![p(0.12, 0.84), p(0.17, 0.66), p(0.38, 0.60), p(0.59, 0.66), p(0.64, 0.84)],
                stroke,
            ));
            painter.line_segment([p(0.82, 0.24), p(0.82, 0.52)], stroke);
            painter.circle_filled(p(0.82, 0.67), (stroke_width * 0.65).max(1.1), color);
        }

        Icon::Ban => {
            painter.circle_stroke(p(0.50, 0.50), r_scale * 0.38, stroke);
            painter.line_segment([p(0.24, 0.24), p(0.76, 0.76)], stroke);
        }

        Icon::UserCheck => {
            painter.circle_stroke(p(0.38, 0.30), r_scale * 0.17, stroke);
            painter.add(Shape::line(
                vec![p(0.12, 0.84), p(0.17, 0.66), p(0.38, 0.60), p(0.58, 0.66), p(0.62, 0.84)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(0.66, 0.48), p(0.76, 0.59), p(0.92, 0.36)],
                stroke,
            ));
        }

        Icon::UserPlus => {
            painter.circle_stroke(p(0.38, 0.30), r_scale * 0.17, stroke);
            painter.add(Shape::line(
                vec![p(0.12, 0.84), p(0.17, 0.66), p(0.38, 0.60), p(0.58, 0.66), p(0.62, 0.84)],
                stroke,
            ));
            painter.line_segment([p(0.78, 0.34), p(0.78, 0.62)], stroke);
            painter.line_segment([p(0.64, 0.48), p(0.92, 0.48)], stroke);
        }

        Icon::ShieldCheck => {
            let pts = vec![
                p(0.50, 0.08),
                p(0.88, 0.22),
                p(0.84, 0.60),
                p(0.50, 0.92),
                p(0.16, 0.60),
                p(0.12, 0.22),
            ];
            painter.add(Shape::closed_line(pts, stroke));
            painter.add(Shape::line(
                vec![p(0.34, 0.50), p(0.46, 0.63), p(0.68, 0.37)],
                stroke,
            ));
        }

        Icon::Sliders => {
            // 3 horizontal sliders with knobs
            painter.line_segment([p(0.12, 0.25), p(0.88, 0.25)], thin);
            painter.circle_filled(p(0.34, 0.25), r_scale * 0.095, color);
            painter.line_segment([p(0.12, 0.50), p(0.88, 0.50)], thin);
            painter.circle_filled(p(0.68, 0.50), r_scale * 0.095, color);
            painter.line_segment([p(0.12, 0.75), p(0.88, 0.75)], thin);
            painter.circle_filled(p(0.42, 0.75), r_scale * 0.095, color);
        }

        Icon::Terminal => {
            let box_rect = Rect::from_min_max(p(0.10, 0.16), p(0.90, 0.84));
            painter.rect_stroke(
                box_rect,
                CornerRadius::same((r_scale * 0.14).max(2.0) as u8),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.add(Shape::line(
                vec![p(0.26, 0.38), p(0.42, 0.52), p(0.26, 0.66)],
                stroke,
            ));
            painter.line_segment([p(0.50, 0.66), p(0.74, 0.66)], stroke);
        }

        Icon::QrCode => {
            let r = CornerRadius::same(1);
            // Top-left, top-right, bottom-left finder squares
            painter.rect_stroke(
                Rect::from_min_max(p(0.12, 0.12), p(0.44, 0.44)),
                r,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(0.56, 0.12), p(0.88, 0.44)),
                r,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(0.12, 0.56), p(0.44, 0.88)),
                r,
                stroke,
                egui::StrokeKind::Inside,
            );
            // Bottom-right data dots
            painter.rect_filled(Rect::from_min_max(p(0.56, 0.56), p(0.69, 0.69)), 1.0, color);
            painter.rect_filled(Rect::from_min_max(p(0.75, 0.56), p(0.88, 0.69)), 1.0, color);
            painter.rect_filled(Rect::from_min_max(p(0.56, 0.75), p(0.69, 0.88)), 1.0, color);
            painter.rect_filled(Rect::from_min_max(p(0.75, 0.75), p(0.88, 0.88)), 1.0, color);
        }

        Icon::FileLog => {
            let box_rect = Rect::from_min_max(p(0.16, 0.10), p(0.84, 0.90));
            painter.rect_stroke(
                box_rect,
                CornerRadius::same((r_scale * 0.12).max(2.0) as u8),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([p(0.32, 0.34), p(0.68, 0.34)], thin);
            painter.line_segment([p(0.32, 0.52), p(0.68, 0.52)], thin);
            painter.line_segment([p(0.32, 0.70), p(0.56, 0.70)], thin);
        }

        Icon::Settings => {
            let center = p(0.50, 0.50);
            painter.circle_stroke(center, r_scale * 0.17, stroke);
            painter.circle_stroke(center, r_scale * 0.33, thin);
            for i in 0..8 {
                let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
                let dir = Vec2::new(angle.cos(), angle.sin());
                let inner = center + dir * (r_scale * 0.31);
                let outer = center + dir * (r_scale * 0.43);
                painter.line_segment([inner, outer], stroke);
            }
        }

        Icon::ArrowLeft => {
            painter.line_segment([p(0.22, 0.50), p(0.80, 0.50)], stroke);
            painter.add(Shape::line(
                vec![p(0.46, 0.24), p(0.20, 0.50), p(0.46, 0.76)],
                stroke,
            ));
        }

        Icon::ArrowRight => {
            painter.line_segment([p(0.20, 0.50), p(0.78, 0.50)], stroke);
            painter.add(Shape::line(
                vec![p(0.54, 0.24), p(0.80, 0.50), p(0.54, 0.76)],
                stroke,
            ));
        }

        Icon::ExternalLink => {
            painter.add(Shape::line(
                vec![p(0.52, 0.18), p(0.18, 0.18), p(0.18, 0.82), p(0.82, 0.82), p(0.82, 0.48)],
                stroke,
            ));
            painter.line_segment([p(0.46, 0.54), p(0.84, 0.16)], stroke);
            painter.add(Shape::line(
                vec![p(0.60, 0.16), p(0.84, 0.16), p(0.84, 0.40)],
                stroke,
            ));
        }

        Icon::Copy => {
            let r = CornerRadius::same(2);
            painter.rect_stroke(
                Rect::from_min_max(p(0.32, 0.32), p(0.86, 0.86)),
                r,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.add(Shape::line(
                vec![p(0.68, 0.32), p(0.68, 0.14), p(0.14, 0.14), p(0.14, 0.68), p(0.32, 0.68)],
                thin,
            ));
        }

        Icon::Refresh => {
            let center = p(0.50, 0.50);
            let rad = r_scale * 0.34;
            let mut pts = Vec::with_capacity(18);
            for i in 0..=16 {
                let a = -0.3 + (i as f32 / 16.0) * std::f32::consts::PI * 1.55;
                pts.push(center + Vec2::new(a.cos(), a.sin()) * rad);
            }
            painter.add(Shape::line(pts, stroke));
            painter.add(Shape::line(
                vec![p(0.68, 0.16), p(0.84, 0.28), p(0.68, 0.40)],
                stroke,
            ));
        }

        Icon::Folder => {
            let pts = vec![
                p(0.12, 0.22),
                p(0.40, 0.22),
                p(0.50, 0.34),
                p(0.88, 0.34),
                p(0.88, 0.80),
                p(0.12, 0.80),
            ];
            painter.add(Shape::closed_line(pts, stroke));
        }

        Icon::AlertTriangle => {
            let pts = vec![p(0.50, 0.12), p(0.90, 0.86), p(0.10, 0.86)];
            painter.add(Shape::closed_line(pts, stroke));
            painter.line_segment([p(0.50, 0.38), p(0.50, 0.60)], stroke);
            painter.circle_filled(p(0.50, 0.73), (stroke_width * 0.65).max(1.1), color);
        }

        Icon::CheckCircle => {
            painter.circle_stroke(p(0.50, 0.50), r_scale * 0.38, stroke);
            painter.add(Shape::line(
                vec![p(0.33, 0.51), p(0.45, 0.63), p(0.68, 0.38)],
                stroke,
            ));
        }

        Icon::Info => {
            painter.circle_stroke(p(0.50, 0.50), r_scale * 0.38, stroke);
            painter.circle_filled(p(0.50, 0.33), (stroke_width * 0.65).max(1.1), color);
            painter.line_segment([p(0.50, 0.46), p(0.50, 0.70)], stroke);
        }

        Icon::Sun => {
            let center = p(0.50, 0.50);
            painter.circle_stroke(center, r_scale * 0.20, stroke);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let d = Vec2::new(a.cos(), a.sin());
                painter.line_segment([center + d * (r_scale * 0.31), center + d * (r_scale * 0.43)], stroke);
            }
        }

        Icon::Moon => {
            let pts = vec![
                p(0.62, 0.14),
                p(0.42, 0.20),
                p(0.28, 0.36),
                p(0.24, 0.56),
                p(0.34, 0.76),
                p(0.54, 0.86),
                p(0.76, 0.80),
                p(0.86, 0.64),
                p(0.68, 0.66),
                p(0.52, 0.56),
                p(0.48, 0.36),
            ];
            painter.add(Shape::closed_line(pts, stroke));
        }

        Icon::Play => {
            let pts = vec![p(0.28, 0.18), p(0.82, 0.50), p(0.28, 0.82)];
            painter.add(Shape::closed_line(pts, stroke));
        }

        Icon::Pause => {
            painter.line_segment([p(0.34, 0.20), p(0.34, 0.80)], stroke);
            painter.line_segment([p(0.66, 0.20), p(0.66, 0.80)], stroke);
        }

        Icon::Trash => {
            painter.line_segment([p(0.16, 0.26), p(0.84, 0.26)], stroke);
            painter.add(Shape::line(
                vec![p(0.36, 0.26), p(0.38, 0.14), p(0.62, 0.14), p(0.64, 0.26)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(0.24, 0.26), p(0.28, 0.86), p(0.72, 0.86), p(0.76, 0.26)],
                stroke,
            ));
            painter.line_segment([p(0.42, 0.42), p(0.42, 0.72)], thin);
            painter.line_segment([p(0.58, 0.42), p(0.58, 0.72)], thin);
        }

        Icon::Plus => {
            painter.line_segment([p(0.50, 0.18), p(0.50, 0.82)], stroke);
            painter.line_segment([p(0.18, 0.50), p(0.82, 0.50)], stroke);
        }

        Icon::Download => {
            painter.line_segment([p(0.50, 0.16), p(0.50, 0.66)], stroke);
            painter.add(Shape::line(
                vec![p(0.30, 0.48), p(0.50, 0.68), p(0.70, 0.48)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(0.16, 0.68), p(0.16, 0.84), p(0.84, 0.84), p(0.84, 0.68)],
                stroke,
            ));
        }

        Icon::Upload => {
            painter.line_segment([p(0.50, 0.68), p(0.50, 0.18)], stroke);
            painter.add(Shape::line(
                vec![p(0.30, 0.36), p(0.50, 0.16), p(0.70, 0.36)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(0.16, 0.68), p(0.16, 0.84), p(0.84, 0.84), p(0.84, 0.68)],
                stroke,
            ));
        }

        Icon::Database => {
            let rx = r_scale * 0.34;
            let ry = r_scale * 0.11;
            draw_ellipse_stroke(painter, p(0.50, 0.24), rx, ry, stroke);
            painter.line_segment([p(0.16, 0.24), p(0.16, 0.76)], stroke);
            painter.line_segment([p(0.84, 0.24), p(0.84, 0.76)], stroke);
            draw_bottom_arc(painter, p(0.50, 0.50), rx, ry, thin);
            draw_bottom_arc(painter, p(0.50, 0.76), rx, ry, stroke);
        }

        Icon::Cpu => {
            let inner = Rect::from_min_max(p(0.24, 0.24), p(0.76, 0.76));
            painter.rect_stroke(inner, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(
                Rect::from_min_max(p(0.38, 0.38), p(0.62, 0.62)),
                CornerRadius::same(1),
                thin,
                egui::StrokeKind::Inside,
            );
            for pos in [0.38_f32, 0.62] {
                painter.line_segment([p(pos, 0.10), p(pos, 0.24)], thin);
                painter.line_segment([p(pos, 0.76), p(pos, 0.90)], thin);
                painter.line_segment([p(0.10, pos), p(0.24, pos)], thin);
                painter.line_segment([p(0.76, pos), p(0.90, pos)], thin);
            }
        }

        Icon::Power => {
            let center = p(0.50, 0.54);
            let rad = r_scale * 0.32;
            let mut pts = Vec::with_capacity(18);
            for i in 0..=16 {
                let a = -0.95 + (i as f32 / 16.0) * (std::f32::consts::TAU - 1.24);
                pts.push(center + Vec2::new(a.cos(), a.sin()) * rad);
            }
            painter.add(Shape::line(pts, stroke));
            painter.line_segment([p(0.50, 0.14), p(0.50, 0.48)], stroke);
        }

        Icon::Close => {
            painter.line_segment([p(0.24, 0.24), p(0.76, 0.76)], stroke);
            painter.line_segment([p(0.76, 0.24), p(0.24, 0.76)], stroke);
        }

        Icon::ChevronDown => {
            painter.add(Shape::line(
                vec![p(0.24, 0.38), p(0.50, 0.64), p(0.76, 0.38)],
                stroke,
            ));
        }

        Icon::ChevronRight => {
            painter.add(Shape::line(
                vec![p(0.38, 0.24), p(0.64, 0.50), p(0.38, 0.76)],
                stroke,
            ));
        }

        Icon::User => {
            painter.circle_stroke(p(0.50, 0.32), r_scale * 0.18, stroke);
            painter.add(Shape::line(
                vec![p(0.18, 0.84), p(0.25, 0.64), p(0.50, 0.58), p(0.75, 0.64), p(0.82, 0.84)],
                stroke,
            ));
        }

        Icon::Clock => {
            painter.circle_stroke(p(0.50, 0.50), r_scale * 0.38, stroke);
            painter.line_segment([p(0.50, 0.50), p(0.50, 0.28)], stroke);
            painter.line_segment([p(0.50, 0.50), p(0.68, 0.58)], stroke);
        }
    }
}

fn draw_ellipse_stroke(painter: &Painter, center: Pos2, rx: f32, ry: f32, stroke: Stroke) {
    let mut pts = Vec::with_capacity(20);
    for i in 0..20 {
        let a = (i as f32 / 20.0) * std::f32::consts::TAU;
        pts.push(Pos2::new(center.x + a.cos() * rx, center.y + a.sin() * ry));
    }
    painter.add(Shape::closed_line(pts, stroke));
}

fn draw_bottom_arc(painter: &Painter, center: Pos2, rx: f32, ry: f32, stroke: Stroke) {
    let mut pts = Vec::with_capacity(11);
    for i in 0..=10 {
        let a = (i as f32 / 10.0) * std::f32::consts::PI;
        pts.push(Pos2::new(center.x + a.cos() * rx, center.y + a.sin() * ry));
    }
    painter.add(Shape::line(pts, stroke));
}
