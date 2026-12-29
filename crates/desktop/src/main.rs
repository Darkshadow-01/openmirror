// OpenMirror Host — Floating Capsule shell (variant B from prototype/desktop-android-ui).
// One minimal window: the phone screen with a floating bottom control capsule.
// Pairing and mirroring state are wired in the next slices; this file owns layout only.

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Vec2};

const STAGE: Color32 = Color32::from_rgb(238, 242, 247);
const CARD: Color32 = Color32::from_rgb(252, 253, 254);
const INK: Color32 = Color32::from_rgb(15, 23, 42);
const MUTED: Color32 = Color32::from_rgb(100, 116, 139);
const LINE: Color32 = Color32::from_rgb(219, 226, 234);
const CAPSULE: Color32 = Color32::from_rgb(15, 23, 42);

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([400.0, 720.0])
            .with_min_inner_size([300.0, 520.0])
            .with_title("OpenMirror"),
        ..Default::default()
    };
    eframe::run_native(
        "OpenMirror",
        options,
        Box::new(|_cc| Ok(Box::new(App::default()))),
    )
}

#[derive(Default)]
struct App {
    // False until the session engine reports a connected Mirror Session.
    connected: bool,
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(STAGE).inner_margin(Margin::same(20)))
            .show(ctx, |ui| {
                let width = ui.available_width().min(360.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(width, ui.available_height()),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        if self.connected {
                            self.mirror_view(ui, width);
                        } else {
                            self.pair_card(ui);
                        }
                    },
                );
            });
    }
}

impl App {
    fn pair_card(&self, ui: &mut egui::Ui) {
        ui.add_space(ui.available_height() * 0.28);
        Frame::new()
            .fill(CARD)
            .corner_radius(CornerRadius::same(22))
            .stroke(Stroke::new(1.0_f32, LINE))
            .inner_margin(Margin::same(22))
            .show(ui, |ui| {
                ui.set_width(236.0);
                ui.vertical_centered(|ui| {
                    let (qr_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(132.0), egui::Sense::hover());
                    paint_qr(ui, qr_rect, 21);
                    ui.add_space(14.0);
                    ui.label(
                        RichText::new("Pair with your desktop")
                            .size(16.0)
                            .strong()
                            .color(INK),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Scan this code from the OpenMirror app on your phone.")
                            .size(11.0)
                            .color(MUTED),
                    );
                    ui.add_space(14.0);
                    let usb = egui::Button::new(
                        RichText::new("Connect with USB cable")
                            .size(12.0)
                            .strong()
                            .color(INK),
                    )
                    .fill(CARD)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(CornerRadius::same(10))
                    .min_size(Vec2::new(ui.available_width(), 34.0));
                    let _ = ui.add(usb);
                });
            });
    }

    fn mirror_view(&self, ui: &mut egui::Ui, width: f32) {
        let host_height = ui.available_height().min(700.0);
        let host_size = Vec2::new(width, host_height);
        let (host_rect, _) = ui.allocate_exact_size(host_size, egui::Sense::hover());
        let painter = ui.painter();

        // Floating light host surface.
        painter.rect_filled(host_rect, CornerRadius::same(24), CARD);
        painter.rect_stroke(
            host_rect,
            CornerRadius::same(24),
            Stroke::new(1.0_f32, LINE),
            egui::StrokeKind::Inside,
        );

        // Window strip: traffic dots + device name.
        let top_y = host_rect.top() + 18.0;
        for (i, color) in [
            Color32::from_rgb(255, 95, 87),
            Color32::from_rgb(254, 188, 46),
            Color32::from_rgb(40, 200, 64),
        ]
        .into_iter()
        .enumerate()
        {
            painter.circle_filled(
                egui::pos2(host_rect.left() + 16.0 + i as f32 * 14.0, top_y),
                4.5,
                color,
            );
        }
        painter.text(
            egui::pos2(host_rect.center().x, top_y),
            egui::Align2::CENTER_CENTER,
            "Pixel 9",
            egui::FontId::proportional(11.0),
            MUTED,
        );

        // Mirror View placeholder (capture pipeline lands in a later slice).
        let screen_rect = egui::Rect::from_min_max(
            egui::pos2(host_rect.left(), host_rect.top() + 34.0),
            egui::pos2(host_rect.right(), host_rect.bottom()),
        );
        painter.rect_filled(
            screen_rect,
            CornerRadius::same(18),
            Color32::from_rgb(11, 17, 32),
        );
        painter.circle_filled(
            egui::pos2(screen_rect.left() + 90.0, screen_rect.top() + 110.0),
            120.0,
            Color32::from_rgba_unmultiplied(37, 99, 235, 70),
        );
        painter.circle_filled(
            egui::pos2(screen_rect.right() - 50.0, screen_rect.top() + 190.0),
            110.0,
            Color32::from_rgba_unmultiplied(124, 58, 237, 60),
        );
        painter.text(
            screen_rect.center(),
            egui::Align2::CENTER_CENTER,
            "Waiting for phone screen",
            egui::FontId::proportional(13.0),
            Color32::from_rgb(148, 163, 184),
        );

        // Floating bottom control capsule: concise primary set + overflow.
        let capsule_size = Vec2::new(292.0, 46.0);
        let capsule_rect = egui::Rect::from_center_size(
            egui::pos2(screen_rect.center().x, screen_rect.bottom() - 30.0),
            capsule_size,
        );
        painter.rect_filled(capsule_rect, CornerRadius::same(23), CAPSULE);
        painter.rect_stroke(
            capsule_rect,
            CornerRadius::same(23),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 46)),
            egui::StrokeKind::Inside,
        );

        let labels = ["Home", "Back", "Recents", "Lock", "Rotate", "More"];
        let step = capsule_rect.width() / labels.len() as f32;
        for (i, label) in labels.iter().enumerate() {
            let center = egui::pos2(
                capsule_rect.left() + step * (i as f32 + 0.5),
                capsule_rect.center().y,
            );
            let color = if *label == "Home" {
                Color32::from_rgb(15, 23, 42)
            } else {
                Color32::from_rgb(226, 232, 240)
            };
            if *label == "Home" {
                painter.circle_filled(center, 14.0, CARD);
            }
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                *label,
                egui::FontId::proportional(9.0),
                color,
            );
        }
    }
}

fn paint_qr(ui: &egui::Ui, rect: egui::Rect, cells: usize) {
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), Color32::WHITE);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, LINE),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(8.0);
    let cell = inner.width() / cells as f32;
    for r in 0..cells {
        for c in 0..cells {
            let in_finder = |r0: usize, c0: usize| r >= r0 && r < r0 + 7 && c >= c0 && c < c0 + 7;
            let finder = in_finder(0, 0) || in_finder(0, cells - 7) || in_finder(cells - 7, 0);
            let on = if finder {
                let local = |r0: usize, c0: usize| {
                    let y = r - r0;
                    let x = c - c0;
                    y == 0
                        || y == 6
                        || x == 0
                        || x == 6
                        || ((2..=4).contains(&y) && (2..=4).contains(&x))
                };
                if r < 7 && c < 7 {
                    local(0, 0)
                } else if r < 7 && c >= cells - 7 {
                    local(0, cells - 7)
                } else {
                    local(cells - 7, 0)
                }
            } else {
                ((r * 31 + c * 17 + 49) % 11) < 5
            };
            if on {
                let cell_rect = egui::Rect::from_min_size(
                    egui::pos2(
                        inner.left() + c as f32 * cell,
                        inner.top() + r as f32 * cell,
                    ),
                    Vec2::splat(cell),
                );
                painter.rect_filled(cell_rect, CornerRadius::ZERO, INK);
            }
        }
    }
}
