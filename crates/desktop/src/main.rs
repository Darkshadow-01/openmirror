// OpenMirror Host — Floating Capsule shell (variant B from prototype/desktop-android-ui).
// One minimal window: the phone screen with a floating bottom control capsule.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Vec2};
use openmirror_core::wire::{ControlEvent, NavAction};
use openmirror_desktop::host::{HostSnapshot, HostStatus};
use openmirror_desktop::qr::QrMatrix;
use openmirror_desktop::runtime::{HostRuntime, VideoUpdate};
use openmirror_desktop::video::{aspect_fit_size, DecodedFrame};

const STAGE: Color32 = Color32::from_rgb(238, 242, 247);
const CARD: Color32 = Color32::from_rgb(252, 253, 254);
const INK: Color32 = Color32::from_rgb(15, 23, 42);
const MUTED: Color32 = Color32::from_rgb(100, 116, 139);
const LINE: Color32 = Color32::from_rgb(219, 226, 234);
const CAPSULE: Color32 = Color32::from_rgb(15, 23, 42);
const DANGER: Color32 = Color32::from_rgb(185, 28, 28);

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([400.0, 720.0])
            .with_min_inner_size([320.0, 560.0])
            .with_title("OpenMirror"),
        ..Default::default()
    };
    eframe::run_native(
        "OpenMirror",
        options,
        Box::new(|_cc| Ok(Box::new(App::new()))),
    )
}

struct App {
    runtime: Option<HostRuntime>,
    startup_error: Option<String>,
    snapshot: Option<HostSnapshot>,
    qr_cache: Option<(String, QrMatrix)>,
    qr_error: Option<String>,
    usb_notice: bool,
    video_frame: Option<Arc<DecodedFrame>>,
    video_generation: u64,
    video_texture: Option<egui::TextureHandle>,
    video_texture_key: Option<u64>,
}

impl App {
    fn new() -> Self {
        match HostRuntime::start() {
            Ok(runtime) => Self {
                runtime: Some(runtime),
                startup_error: None,
                snapshot: None,
                qr_cache: None,
                qr_error: None,
                usb_notice: false,
                video_frame: None,
                video_generation: 0,
                video_texture: None,
                video_texture_key: None,
            },
            Err(err) => Self {
                runtime: None,
                startup_error: Some(err),
                snapshot: None,
                qr_cache: None,
                qr_error: None,
                usb_notice: false,
                video_frame: None,
                video_generation: 0,
                video_texture: None,
                video_texture_key: None,
            },
        }
    }

    fn pump(&mut self) {
        if let Some(runtime) = &self.runtime {
            if let Some(snapshot) = runtime.drain_updates() {
                self.snapshot = Some(snapshot);
            }
            match runtime.drain_video() {
                Some(VideoUpdate::Frame { frame, generation }) => {
                    self.video_frame = Some(frame);
                    self.video_generation = generation;
                }
                Some(VideoUpdate::Cleared) => self.video_frame = None,
                None => {}
            }
        }
        let connected = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.status == HostStatus::Connected);
        if !connected {
            self.video_frame = None;
        }
        if self.video_frame.is_none() {
            self.video_texture = None;
            self.video_texture_key = None;
        }
        let qr_json = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.qr_json.clone());
        match qr_json {
            Some(qr_json) => {
                let stale = self
                    .qr_cache
                    .as_ref()
                    .is_none_or(|(cached, _)| cached != &qr_json);
                if stale {
                    match QrMatrix::encode(&qr_json) {
                        Ok(matrix) => {
                            self.qr_cache = Some((qr_json, matrix));
                            self.qr_error = None;
                        }
                        Err(err) => {
                            self.qr_cache = None;
                            self.qr_error = Some(format!("Could not draw QR code: {err}"));
                        }
                    }
                }
            }
            None => self.qr_cache = None,
        }
    }
}

impl App {
    fn sync_video_texture(&mut self, ctx: &egui::Context) {
        let Some(frame) = &self.video_frame else {
            return;
        };
        let key = self.video_generation;
        if self.video_texture_key == Some(key) && self.video_texture.is_some() {
            return;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [frame.width as usize, frame.height as usize],
            &frame.rgba,
        );
        match &mut self.video_texture {
            Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
            None => {
                self.video_texture =
                    Some(ctx.load_texture("mirror-video", image, egui::TextureOptions::LINEAR));
            }
        }
        self.video_texture_key = Some(key);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump();
        self.sync_video_texture(ctx);
        egui::CentralPanel::default()
            .frame(Frame::new().fill(STAGE).inner_margin(Margin::same(20)))
            .show(ctx, |ui| {
                let width = ui.available_width().min(360.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(width, ui.available_height()),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        if let Some(err) = self.startup_error.clone() {
                            self.startup_error_card(ui, &err);
                        } else if let Some(snapshot) = self.snapshot.clone() {
                            match snapshot.status.clone() {
                                HostStatus::Disconnected => self.pair_card(ui, &snapshot),
                                HostStatus::PairingSas {
                                    sas_digits,
                                    sas_words,
                                    host_confirmed,
                                } => self.sas_card(
                                    ui,
                                    &snapshot,
                                    &sas_digits,
                                    &sas_words,
                                    host_confirmed,
                                ),
                                HostStatus::Connecting => {
                                    self.host_shell(ui, width, &snapshot, ShellMode::Connecting)
                                }
                                HostStatus::Connected => {
                                    self.host_shell(ui, width, &snapshot, ShellMode::Connected)
                                }
                                HostStatus::Reconnecting => {
                                    self.host_shell(ui, width, &snapshot, ShellMode::Reconnecting)
                                }
                            }
                        } else {
                            self.pair_card_loading(ui);
                        }
                    },
                );
            });
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

impl App {
    fn startup_error_card(&mut self, ui: &mut egui::Ui, err: &str) {
        ui.add_space(ui.available_height() * 0.24);
        card(ui, |ui| {
            ui.label(
                RichText::new("OpenMirror couldn't start")
                    .size(16.0)
                    .strong()
                    .color(INK),
            );
            ui.add_space(6.0);
            ui.label(RichText::new(err).size(11.0).color(DANGER));
        });
    }

    fn pair_card_loading(&mut self, ui: &mut egui::Ui) {
        ui.add_space(ui.available_height() * 0.28);
        card(ui, |ui| {
            ui.add_space(30.0);
            ui.label(RichText::new("Starting Host…").size(13.0).color(MUTED));
            ui.add_space(30.0);
        });
    }

    fn pair_card(&mut self, ui: &mut egui::Ui, snapshot: &HostSnapshot) {
        ui.add_space(ui.available_height() * 0.18);
        let mut refresh_clicked = false;
        let qr_matrix = self.qr_cache.as_ref().map(|(_, matrix)| matrix.clone());
        let qr_error = self.qr_error.clone();
        let runtime = self.runtime.as_ref();
        card(ui, |ui| {
            if let Some(matrix) = qr_matrix {
                let (qr_rect, _) = ui.allocate_exact_size(Vec2::splat(168.0), egui::Sense::hover());
                paint_qr(ui, qr_rect, &matrix);
            } else {
                let (placeholder, _) =
                    ui.allocate_exact_size(Vec2::splat(168.0), egui::Sense::hover());
                ui.painter().rect_filled(
                    placeholder,
                    CornerRadius::same(8),
                    Color32::from_rgb(241, 245, 249),
                );
            }
            ui.add_space(12.0);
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
            if let Some(err) = &qr_error {
                ui.add_space(6.0);
                ui.label(RichText::new(err).size(10.5).color(DANGER));
            }
            if let Some(err) = &snapshot.error {
                ui.add_space(8.0);
                ui.label(RichText::new(err).size(10.5).color(DANGER));
                ui.add_space(4.0);
                let retry =
                    egui::Button::new(RichText::new("Try again").size(11.0).strong().color(INK))
                        .fill(Color32::WHITE)
                        .stroke(Stroke::new(1.0_f32, LINE))
                        .corner_radius(CornerRadius::same(8));
                if ui.add(retry).clicked() {
                    refresh_clicked = true;
                }
            }
            if let Some(expires_at) = snapshot.qr_expires_at {
                ui.add_space(8.0);
                let remaining = expires_at.saturating_sub(now_unix());
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    ui.label(
                        RichText::new(format!(
                            "New code in {}:{:02}",
                            remaining / 60,
                            remaining % 60
                        ))
                        .size(10.5)
                        .color(MUTED),
                    );
                    let refresh = egui::Button::new(
                        RichText::new("Refresh")
                            .size(10.5)
                            .strong()
                            .color(Color32::from_rgb(37, 99, 235)),
                    )
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(6));
                    if ui.add(refresh).clicked() {
                        refresh_clicked = true;
                    }
                });
            }
            ui.add_space(10.0);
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
            if ui.add(usb).clicked() {
                self.usb_notice = true;
            }
            if self.usb_notice {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("USB Link arrives in a later build. Pair over Wi-Fi for now.")
                        .size(10.0)
                        .color(MUTED),
                );
            }
        });
        if refresh_clicked {
            if let Some(runtime) = runtime {
                runtime.refresh_qr();
            }
        }
    }

    fn sas_card(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &HostSnapshot,
        sas_digits: &str,
        sas_words: &str,
        host_confirmed: bool,
    ) {
        ui.add_space(ui.available_height() * 0.2);
        let mut confirm_clicked = false;
        card(ui, |ui| {
            ui.add_space(6.0);
            ui.label(
                RichText::new("Confirm pairing")
                    .size(16.0)
                    .strong()
                    .color(INK),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("Check this code matches your phone.")
                    .size(11.0)
                    .color(MUTED),
            );
            ui.add_space(18.0);
            ui.label(
                RichText::new(space_digits(sas_digits))
                    .size(32.0)
                    .monospace()
                    .strong()
                    .color(INK),
            );
            ui.add_space(8.0);
            ui.label(RichText::new(sas_words).size(11.0).color(MUTED));
            ui.add_space(18.0);
            if host_confirmed {
                ui.label(
                    RichText::new("Waiting for your phone to confirm…")
                        .size(11.0)
                        .color(MUTED),
                );
                ui.add_space(10.0);
            } else {
                let confirm = egui::Button::new(
                    RichText::new("Confirm code")
                        .size(12.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(INK)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(10))
                .min_size(Vec2::new(ui.available_width(), 36.0));
                if ui.add(confirm).clicked() {
                    confirm_clicked = true;
                }
                ui.add_space(8.0);
            }
            if let Some(err) = &snapshot.error {
                ui.label(RichText::new(err).size(10.5).color(DANGER));
            }
        });
        if confirm_clicked {
            if let Some(runtime) = &self.runtime {
                runtime.confirm_sas();
            }
        }
    }

    fn host_shell(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        snapshot: &HostSnapshot,
        mode: ShellMode,
    ) {
        let host_height = ui.available_height().min(700.0);
        let host_size = Vec2::new(width, host_height);
        let (host_rect, _) = ui.allocate_exact_size(host_size, egui::Sense::hover());
        let painter = ui.painter().clone();

        painter.rect_filled(host_rect, CornerRadius::same(24), CARD);
        painter.rect_stroke(
            host_rect,
            CornerRadius::same(24),
            Stroke::new(1.0_f32, LINE),
            egui::StrokeKind::Inside,
        );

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
        let peer_name = snapshot.peer_name.as_deref().unwrap_or("Android phone");
        painter.text(
            egui::pos2(host_rect.center().x, top_y),
            egui::Align2::CENTER_CENTER,
            peer_name,
            egui::FontId::proportional(11.0),
            MUTED,
        );

        let screen_rect = egui::Rect::from_min_max(
            egui::pos2(host_rect.left(), host_rect.top() + 34.0),
            egui::pos2(host_rect.right(), host_rect.bottom()),
        );
        painter.rect_filled(
            screen_rect,
            CornerRadius::same(18),
            Color32::from_rgb(11, 17, 32),
        );

        match mode {
            ShellMode::Connected => {
                self.paint_connected_screen(ui, &painter, screen_rect);
            }
            ShellMode::Connecting => {
                paint_status(
                    &painter,
                    screen_rect,
                    "Connecting…",
                    "Establishing encrypted session with trusted phone.",
                );
            }
            ShellMode::Reconnecting => {
                let detail = snapshot
                    .error
                    .as_deref()
                    .unwrap_or("Waiting for your phone to reconnect.");
                paint_status(&painter, screen_rect, "Reconnecting…", detail);
            }
        }
    }

    fn paint_connected_screen(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        screen_rect: egui::Rect,
    ) {
        let painted_video = match (&self.video_frame, &self.video_texture) {
            (Some(frame), Some(texture)) => {
                let (w, h) = aspect_fit_size(
                    (frame.width, frame.height),
                    (screen_rect.width(), screen_rect.height()),
                );
                let rect = egui::Rect::from_center_size(screen_rect.center(), Vec2::new(w, h));
                painter.image(
                    texture.id(),
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                true
            }
            _ => false,
        };
        if !painted_video {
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
        }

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
        let actions: [Option<ControlEvent>; 6] = [
            Some(ControlEvent::Nav(NavAction::Home)),
            Some(ControlEvent::Nav(NavAction::Back)),
            Some(ControlEvent::Nav(NavAction::Recents)),
            Some(ControlEvent::Nav(NavAction::Lock)),
            None,
            None,
        ];
        let step = capsule_rect.width() / labels.len() as f32;
        let mut clicked_action = None;
        for (i, label) in labels.iter().enumerate() {
            let center = egui::pos2(
                capsule_rect.left() + step * (i as f32 + 0.5),
                capsule_rect.center().y,
            );
            let button_rect = egui::Rect::from_center_size(center, Vec2::splat(38.0));
            let response = ui.interact(
                button_rect,
                ui.id().with(("capsule", i)),
                egui::Sense::click(),
            );
            if response.hovered() {
                painter.circle_filled(
                    center,
                    16.0,
                    if *label == "Home" {
                        Color32::WHITE
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 34)
                    },
                );
            }
            if response.clicked() {
                clicked_action = actions[i].clone();
            }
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
        if let Some(action) = clicked_action {
            if let Some(runtime) = &self.runtime {
                runtime.send_control(action);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum ShellMode {
    Connecting,
    Connected,
    Reconnecting,
}

fn paint_status(painter: &egui::Painter, rect: egui::Rect, title: &str, detail: &str) {
    let title_pos = rect.center() - Vec2::new(0.0, 10.0);
    painter.text(
        title_pos,
        egui::Align2::CENTER_CENTER,
        title,
        egui::FontId::proportional(15.0),
        Color32::from_rgb(226, 232, 240),
    );
    painter.text(
        title_pos + Vec2::new(0.0, 24.0),
        egui::Align2::CENTER_CENTER,
        detail,
        egui::FontId::proportional(11.0),
        Color32::from_rgb(148, 163, 184),
    );
}

fn card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(22))
        .stroke(Stroke::new(1.0_f32, LINE))
        .inner_margin(Margin::same(22))
        .show(ui, |ui| {
            ui.set_width(248.0);
            ui.vertical_centered(|ui| add_contents(ui));
        });
}

fn paint_qr(ui: &egui::Ui, rect: egui::Rect, matrix: &QrMatrix) {
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), Color32::WHITE);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, LINE),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(10.0);
    let cell = inner.width() / matrix.width as f32;
    for y in 0..matrix.width {
        for x in 0..matrix.width {
            if matrix.is_dark(x, y) {
                let cell_rect = egui::Rect::from_min_size(
                    egui::pos2(
                        inner.left() + x as f32 * cell,
                        inner.top() + y as f32 * cell,
                    ),
                    Vec2::new(cell + 0.25, cell + 0.25),
                );
                painter.rect_filled(cell_rect, CornerRadius::ZERO, INK);
            }
        }
    }
}

fn space_digits(digits: &str) -> String {
    match digits.as_bytes() {
        [..] if digits.len() == 6 => format!("{} {} {}", &digits[..2], &digits[2..4], &digits[4..]),
        _ => digits.to_string(),
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}
