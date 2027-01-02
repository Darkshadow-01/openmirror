// OpenMirror Host — Floating Capsule shell (variant B from prototype/desktop-android-ui).
// One minimal window: the phone screen with a floating bottom control capsule.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Vec2};
use openmirror_core::wire::{ControlEvent, NavAction, TouchAction};
use openmirror_desktop::host::{HostSnapshot, HostStatus};
use openmirror_desktop::input::{
    keyboard_actions, map_mirror_point, map_mirror_point_clamped, scroll_event, shortcut_for,
    touch_event, KeyboardAction,
};
use openmirror_desktop::qr::{format_qr_countdown, QrExpiryState, QrLayout, QrMatrix};
use openmirror_desktop::runtime::{HostRuntime, VideoUpdate};
use openmirror_desktop::video::{
    capsule_rect, desired_window_size, max_window_size, min_window_size, overflow_rect,
    rendered_phone_rect, CapsuleReveal, DecodedFrame, CAPSULE_BOTTOM_MARGIN, CAPSULE_SIDE_MARGIN,
    CAPSULE_SIZE, DEFAULT_WINDOW_SIZE, MIN_WINDOW_SIZE, OVERFLOW_SIZE,
};

const STAGE: Color32 = Color32::from_rgb(238, 242, 247);
const CARD: Color32 = Color32::from_rgb(252, 253, 254);
const INK: Color32 = Color32::from_rgb(15, 23, 42);
const MUTED: Color32 = Color32::from_rgb(100, 116, 139);
const LINE: Color32 = Color32::from_rgb(219, 226, 234);
const CAPSULE: Color32 = Color32::from_rgb(15, 23, 42);
const CAPSULE_TEXT: Color32 = Color32::from_rgb(203, 213, 225);
const CAPSULE_TEXT_BRIGHT: Color32 = Color32::from_rgb(248, 250, 252);
const DANGER: Color32 = Color32::from_rgb(185, 28, 28);
const WARN: Color32 = Color32::from_rgb(180, 83, 9);
const ACCENT: Color32 = Color32::from_rgb(37, 99, 235);
const ACCENT_SOFT: Color32 = Color32::from_rgb(239, 246, 255);
const DANGER_SOFT: Color32 = Color32::from_rgb(254, 242, 242);
const DANGER_LINE: Color32 = Color32::from_rgb(254, 202, 202);

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1])
            .with_min_inner_size([MIN_WINDOW_SIZE.0, MIN_WINDOW_SIZE.1])
            .with_title("OpenMirror"),
        clipboard_shortcuts: false,
        ..Default::default()
    };
    eframe::run_native(
        "OpenMirror",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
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
    capsule_more_open: bool,
    capsule_reveal: CapsuleReveal,
    window_focused: bool,
    active_touch: Option<(u32, f32, f32)>,
    fitted_geometry: Option<(u32, u32, u8, u32)>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let repaint_ctx = cc.egui_ctx.clone();
        let window_focused = cc.egui_ctx.input(|input| input.focused);
        match HostRuntime::start(move || repaint_ctx.request_repaint()) {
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
                capsule_more_open: false,
                capsule_reveal: CapsuleReveal::new(),
                window_focused,
                active_touch: None,
                fitted_geometry: None,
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
                capsule_more_open: false,
                capsule_reveal: CapsuleReveal::new(),
                window_focused,
                active_touch: None,
                fitted_geometry: None,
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
            self.capsule_more_open = false;
            self.capsule_reveal.reset();
            self.active_touch = None;
        }
        if self.video_frame.is_none() {
            self.video_texture = None;
            self.video_texture_key = None;
            self.fitted_geometry = None;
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
    fn handle_keyboard(&mut self, ctx: &egui::Context) {
        let can_send = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.can_send_control);
        if !can_send {
            return;
        }
        let events = ctx.input(|input| input.events.clone());
        let modifiers = ctx.input(|input| input.modifiers);
        let now_ms = (ctx.input(|input| input.time) * 1000.0) as u64;
        let mut outgoing = Vec::new();
        for event in events {
            if matches!(
                &event,
                egui::Event::Key {
                    key: egui::Key::Escape,
                    ..
                }
            ) && self.capsule_more_open
            {
                if matches!(&event, egui::Event::Key { pressed: true, .. }) {
                    self.capsule_more_open = false;
                }
                continue;
            }
            if let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = &event
            {
                if shortcut_for(*key, modifiers).is_some() {
                    self.capsule_reveal.poke(now_ms);
                }
            }
            for action in keyboard_actions(&event, &modifiers) {
                match action {
                    KeyboardAction::Control(event) => outgoing.push(event),
                    KeyboardAction::ToggleMore => {
                        self.capsule_more_open = !self.capsule_more_open;
                    }
                }
            }
        }
        if let Some(runtime) = &self.runtime {
            for event in outgoing {
                runtime.send_control(event);
            }
        }
    }

    fn fit_window_to_video(&mut self, ctx: &egui::Context) {
        let Some(frame) = &self.video_frame else {
            return;
        };
        let scale = ctx.pixels_per_point();
        let geometry = (
            frame.width,
            frame.height,
            frame.rotation_quarter_turns,
            scale.to_bits(),
        );
        if self.fitted_geometry == Some(geometry) {
            return;
        }
        let frame_size = (frame.width, frame.height);
        let available = ctx
            .input(|input| input.viewport().monitor_size)
            .map(|size| (size.x, size.y));
        let (width, height) = desired_window_size(frame_size, scale, available);
        let (max_w, max_h) = max_window_size(frame_size, scale);
        let (min_w, min_h) = min_window_size(frame_size, scale);
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(min_w, min_h)));
        ctx.send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(Vec2::new(max_w, max_h)));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(width, height)));
        self.fitted_geometry = Some(geometry);
    }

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
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.pump();
        let now_ms = (ctx.input(|input| input.time) * 1000.0) as u64;
        let focused = ctx.input(|input| input.focused);
        if focused && !self.window_focused {
            self.capsule_reveal.poke(now_ms);
        }
        self.window_focused = focused;
        self.handle_keyboard(&ctx);
        self.fit_window_to_video(&ctx);
        self.sync_video_texture(&ctx);
        egui::CentralPanel::default()
            .frame(Frame::new().fill(STAGE).inner_margin(Margin::same(20)))
            .show(ui, |ui| {
                let width = ui.available_width();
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
        // Frame and state changes wake the UI from the worker; only the QR expiry
        // countdown needs a slow idle tick while disconnected.
        if self.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.status == HostStatus::Disconnected && snapshot.qr_expires_at.is_some()
        }) {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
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
        ui.add_space((ui.available_height() * 0.12).min(96.0));
        let mut refresh_clicked = false;
        let mut forget_key = None;
        let mut reconnect_key = None;
        let qr_matrix = self.qr_cache.as_ref().map(|(_, matrix)| matrix.clone());
        let qr_error = self.qr_error.clone();
        let runtime = self.runtime.as_ref();
        let now = now_unix();
        card(ui, |ui| {
            if let Some(matrix) = qr_matrix {
                let layout = QrLayout::fit(232.0, matrix.width, ui.ctx().pixels_per_point());
                let (qr_rect, _) =
                    ui.allocate_exact_size(Vec2::splat(layout.tile_size), egui::Sense::hover());
                paint_qr(ui, qr_rect, &matrix, layout);
            } else {
                let (placeholder, _) =
                    ui.allocate_exact_size(Vec2::splat(232.0), egui::Sense::hover());
                ui.painter().rect_filled(
                    placeholder,
                    CornerRadius::same(14),
                    Color32::from_rgb(241, 245, 249),
                );
            }
            ui.add_space(14.0);
            ui.label(
                RichText::new("Pair with your phone")
                    .size(16.0)
                    .strong()
                    .color(INK),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("Scan this QR code from the OpenMirror app on your phone.")
                    .size(11.0)
                    .color(MUTED),
            );
            if let Some(err) = qr_error.as_deref().or(snapshot.error.as_deref()) {
                if error_panel(ui, err) {
                    refresh_clicked = true;
                }
            }
            if let Some(expires_at) = snapshot.qr_expires_at {
                let expiry = QrExpiryState::from(expires_at, now);
                let color = match expiry {
                    QrExpiryState::Active {
                        expiring_soon: false,
                        ..
                    } => MUTED,
                    QrExpiryState::Active {
                        expiring_soon: true,
                        ..
                    } => WARN,
                };
                ui.add_space(12.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(232.0, 28.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.label(
                            RichText::new(format_qr_countdown(expiry))
                                .size(11.0)
                                .color(color),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let refresh = egui::Button::new(
                                RichText::new("Refresh").size(10.5).strong().color(ACCENT),
                            )
                            .fill(ACCENT_SOFT)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(10))
                            .min_size(Vec2::new(64.0, 24.0));
                            if ui.add(refresh).clicked() {
                                refresh_clicked = true;
                            }
                        });
                    },
                );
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
                if let Some(runtime) = runtime {
                    runtime.resume_reconnect();
                }
            }
            if self.usb_notice {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Plug in your Android phone with a USB cable. AOA opens automatically; with USB debugging enabled, OpenMirror uses the ADB fallback. If it does not appear, install the one-time WinUSB driver with Zadig on Windows or add the udev rule on Linux (see docs/usb-link.md and docs/adb-link.md).",
                    )
                    .size(10.0)
                    .color(MUTED),
                );
            }
            if let Some(status) = &snapshot.adb_status {
                ui.add_space(6.0);
                ui.label(RichText::new(status).size(10.0).color(MUTED));
            }
            if !snapshot.trusted_peers.is_empty() {
                ui.add_space(12.0);
                ui.label(
                    RichText::new("Trusted phones")
                        .size(10.5)
                        .strong()
                        .color(MUTED),
                );
                for peer in &snapshot.trusted_peers {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&peer.name).size(11.0).color(INK));
                        let reconnect = egui::Button::new(
                            RichText::new("Reconnect")
                                .size(10.0)
                                .strong()
                                .color(Color32::from_rgb(37, 99, 235)),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(reconnect).clicked() {
                            reconnect_key = Some(peer.public_key);
                        }
                        let forget = egui::Button::new(
                            RichText::new("Forget").size(10.0).strong().color(DANGER),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(forget).clicked() {
                            forget_key = Some(peer.public_key);
                        }
                    });
                }
            }
        });
        if refresh_clicked {
            if let Some(runtime) = runtime {
                runtime.refresh_qr();
            }
        }
        if let Some(key) = forget_key {
            if let Some(runtime) = runtime {
                runtime.forget_trust(key);
            }
        }
        if let Some(key) = reconnect_key {
            if let Some(runtime) = runtime {
                runtime.reconnect_trusted(key);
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
        let mut reject_clicked = false;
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
                RichText::new("Check this 6-digit SAS matches your phone.")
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
                    RichText::new("Confirm SAS")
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
            let reject =
                egui::Button::new(RichText::new("Reject").size(11.0).strong().color(DANGER))
                    .fill(Color32::WHITE)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(ui.available_width(), 32.0));
            if ui.add(reject).clicked() {
                reject_clicked = true;
            }
            if let Some(err) = &snapshot.error {
                ui.add_space(6.0);
                ui.label(RichText::new(err).size(10.5).color(DANGER));
            }
        });
        if confirm_clicked {
            if let Some(runtime) = &self.runtime {
                runtime.confirm_sas();
            }
        }
        if reject_clicked {
            if let Some(runtime) = &self.runtime {
                runtime.reject_sas();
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
        let host_height = ui.available_height();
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
        let end_rect = egui::Rect::from_center_size(
            egui::pos2(host_rect.right() - 74.0, top_y),
            Vec2::new(34.0, 22.0),
        );
        let forget_rect = egui::Rect::from_center_size(
            egui::pos2(host_rect.right() - 30.0, top_y),
            Vec2::new(46.0, 22.0),
        );
        let end_response = ui.interact(
            end_rect,
            ui.scope_id().with("host-end"),
            egui::Sense::click(),
        );
        let forget_response = ui.interact(
            forget_rect,
            ui.scope_id().with("host-forget"),
            egui::Sense::click(),
        );
        painter.text(
            end_rect.center(),
            egui::Align2::CENTER_CENTER,
            "End",
            egui::FontId::proportional(10.0),
            MUTED,
        );
        painter.text(
            forget_rect.center(),
            egui::Align2::CENTER_CENTER,
            "Forget",
            egui::FontId::proportional(10.0),
            DANGER,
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
                self.paint_connected_screen(ui, &painter, screen_rect, snapshot);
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
                let retry = snapshot.retry_in_ms.map(format_retry_delay);
                let base = snapshot
                    .error
                    .as_deref()
                    .or(snapshot.adb_status.as_deref())
                    .unwrap_or("Waiting for your phone to reconnect.");
                let detail = match retry {
                    Some(retry) => format!("{base} {retry}"),
                    None => base.to_string(),
                };
                paint_status(&painter, screen_rect, "Reconnecting…", &detail);
            }
        }
        if end_response.clicked() {
            if let Some(runtime) = &self.runtime {
                runtime.end_session();
            }
        }
        if forget_response.clicked() {
            if let Some(runtime) = &self.runtime {
                runtime.forget_current_trust();
            }
        }
    }

    fn paint_connected_screen(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        screen_rect: egui::Rect,
        snapshot: &HostSnapshot,
    ) {
        let mut video_rect = None;
        let painted_video = match (&self.video_frame, &self.video_texture) {
            (Some(frame), Some(texture)) => {
                let (left, top, w, h) = rendered_phone_rect(
                    (frame.width, frame.height),
                    ui.ctx().pixels_per_point(),
                    (screen_rect.width(), screen_rect.height()),
                );
                let rect = egui::Rect::from_min_size(
                    screen_rect.min + Vec2::new(left, top),
                    Vec2::new(w, h),
                );
                painter.image(
                    texture.id(),
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                video_rect = Some(rect);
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

        let notifications_rect = self.show_notifications(ui, screen_rect, snapshot);
        let anchor_rect = video_rect.unwrap_or(screen_rect);
        let rendered = (
            anchor_rect.left(),
            anchor_rect.top(),
            anchor_rect.width(),
            anchor_rect.height(),
        );
        let avoid =
            notifications_rect.map(|rect| (rect.left(), rect.top(), rect.width(), rect.height()));
        let placed = capsule_rect(rendered, CAPSULE_SIZE, CAPSULE_BOTTOM_MARGIN, avoid);
        if placed.is_none() {
            self.capsule_more_open = false;
        }
        let capsule_rect =
            placed.map(|(x, y, w, h)| egui::Rect::from_min_size(egui::pos2(x, y), Vec2::new(w, h)));
        let bounds = (
            screen_rect.left(),
            screen_rect.top(),
            screen_rect.width(),
            screen_rect.height(),
        );
        let more_rect = capsule_rect.and_then(|capsule| {
            if !self.capsule_more_open {
                return None;
            }
            let capsule_tuple = (
                capsule.left(),
                capsule.top(),
                capsule.width(),
                capsule.height(),
            );
            let overflow = overflow_rect(capsule_tuple, OVERFLOW_SIZE, bounds, 10.0);
            Some(egui::Rect::from_min_size(
                egui::pos2(overflow.0, overflow.1),
                Vec2::new(overflow.2, overflow.3),
            ))
        });

        let now_ms = (ui.input(|input| input.time) * 1000.0) as u64;
        let pointer_pos = ui.input(|input| input.pointer.hover_pos());
        let pointer_moved = ui.input(|input| {
            input.pointer.delta() != Vec2::ZERO
                || input.pointer.any_pressed()
                || input.pointer.any_click()
        });
        let over_capsule = pointer_pos.is_some_and(|pos| {
            capsule_rect.is_some_and(|rect| rect.contains(pos))
                || more_rect.is_some_and(|rect| rect.contains(pos))
        });
        let activity = over_capsule
            || (pointer_moved && pointer_pos.is_some_and(|pos| screen_rect.contains(pos)));
        let keep_visible = over_capsule || self.capsule_more_open;
        let revealed = self.capsule_reveal.update(now_ms, activity, keep_visible);
        if revealed && !keep_visible {
            let wait = self.capsule_reveal.ms_until_hide(now_ms).max(1);
            ui.ctx().request_repaint_after(Duration::from_millis(wait));
        }
        self.handle_mirror_input(
            ui,
            video_rect,
            if revealed { capsule_rect } else { None },
            if self.capsule_more_open {
                more_rect
            } else {
                None
            },
            notifications_rect,
        );

        let reveal_t =
            ui.ctx()
                .animate_bool_with_time(ui.scope_id().with("capsule-reveal"), revealed, 0.16);
        let mut clicked_action = None;
        if let Some(capsule_rect) = capsule_rect {
            if reveal_t > 0.001 {
                let offset = (1.0 - reveal_t) * 10.0;
                let visual = capsule_rect.translate(Vec2::new(0.0, offset));
                let radius = (visual.height() / 2.0).round().clamp(1.0, 24.0) as u8;
                let mut capsule_painter = painter.clone();
                capsule_painter.set_opacity(reveal_t);
                capsule_painter.rect_filled(
                    visual.translate(Vec2::new(0.0, 4.0)).expand(1.0),
                    CornerRadius::same(radius.saturating_add(1).min(25)),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 30),
                );
                capsule_painter.rect_filled(
                    visual.translate(Vec2::new(0.0, 2.0)),
                    CornerRadius::same(radius),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 24),
                );
                capsule_painter.rect_filled(visual, CornerRadius::same(radius), CAPSULE);
                capsule_painter.rect_stroke(
                    visual,
                    CornerRadius::same(radius),
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 38)),
                    egui::StrokeKind::Inside,
                );

                let labels = ["Home", "Back", "Recents", "Lock", "Rotate", "More"];
                let actions: [Option<ControlEvent>; 6] = [
                    Some(ControlEvent::Nav(NavAction::Home)),
                    Some(ControlEvent::Nav(NavAction::Back)),
                    Some(ControlEvent::Nav(NavAction::Recents)),
                    Some(ControlEvent::Nav(NavAction::Lock)),
                    Some(ControlEvent::Rotate(90)),
                    None,
                ];
                let more_index = labels.len() - 1;
                let inner = visual.shrink2(Vec2::new(CAPSULE_SIDE_MARGIN - 2.0, 6.0));
                let step = inner.width() / labels.len() as f32;
                for (i, label) in labels.iter().enumerate() {
                    let center =
                        egui::pos2(inner.left() + step * (i as f32 + 0.5), inner.center().y);
                    let button_rect = egui::Rect::from_center_size(
                        center,
                        Vec2::new((step - 4.0).min(40.0), inner.height()),
                    );
                    let is_more = i == more_index;
                    let active = is_more && self.capsule_more_open;
                    let (_, _, clicked) = paint_capsule_button(
                        ui,
                        &capsule_painter,
                        revealed,
                        ui.scope_id().with(("capsule", i)),
                        button_rect,
                        label,
                        active,
                    );
                    if clicked {
                        if is_more {
                            self.capsule_more_open = !self.capsule_more_open;
                        } else {
                            clicked_action = actions[i].clone();
                            self.capsule_more_open = false;
                        }
                    }
                }

                if let Some(rect) = more_rect {
                    let more_t = ui.ctx().animate_bool_with_time(
                        ui.scope_id().with("capsule-more"),
                        self.capsule_more_open,
                        0.12,
                    );
                    if more_t > 0.001 {
                        let visual = rect.translate(Vec2::new(0.0, (1.0 - more_t) * 6.0));
                        let radius = (visual.height() / 2.0).round().clamp(1.0, 22.0) as u8;
                        let mut overflow_painter = painter.clone();
                        overflow_painter.set_opacity(reveal_t * more_t);
                        overflow_painter.rect_filled(
                            visual.translate(Vec2::new(0.0, 3.0)),
                            CornerRadius::same(radius),
                            Color32::from_rgba_unmultiplied(0, 0, 0, 24),
                        );
                        overflow_painter.rect_filled(visual, CornerRadius::same(radius), CAPSULE);
                        overflow_painter.rect_stroke(
                            visual,
                            CornerRadius::same(radius),
                            Stroke::new(
                                1.0_f32,
                                Color32::from_rgba_unmultiplied(255, 255, 255, 38),
                            ),
                            egui::StrokeKind::Inside,
                        );
                        let labels = ["Notifications", "Quick Settings", "Volume +", "Volume -"];
                        let actions = [
                            ControlEvent::Nav(NavAction::Notifications),
                            ControlEvent::Nav(NavAction::QuickSettings),
                            ControlEvent::VolumeUp,
                            ControlEvent::VolumeDown,
                        ];
                        let inner = visual.shrink2(Vec2::new(4.0, 4.0));
                        let step = inner.width() / labels.len() as f32;
                        for (i, label) in labels.iter().enumerate() {
                            let center = egui::pos2(
                                inner.left() + step * (i as f32 + 0.5),
                                inner.center().y,
                            );
                            let button_rect = egui::Rect::from_center_size(
                                center,
                                Vec2::new(step - 2.0, inner.height()),
                            );
                            let (_, _, clicked) = paint_capsule_button(
                                ui,
                                &overflow_painter,
                                self.capsule_more_open,
                                ui.scope_id().with(("capsule-more", i)),
                                button_rect,
                                label,
                                false,
                            );
                            if clicked {
                                clicked_action = Some(actions[i].clone());
                                self.capsule_more_open = false;
                            }
                        }
                    }
                }
            }
        }

        if let Some(action) = clicked_action {
            if let Some(runtime) = &self.runtime {
                runtime.send_control(action);
            }
        }
    }

    fn show_notifications(
        &mut self,
        ui: &mut egui::Ui,
        screen_rect: egui::Rect,
        snapshot: &HostSnapshot,
    ) -> Option<egui::Rect> {
        if snapshot.notifications.is_empty() {
            return None;
        }
        let width = (screen_rect.width() - 24.0).clamp(120.0, 280.0);
        let position = egui::pos2(screen_rect.right() - width - 12.0, screen_rect.top() + 12.0);
        let mut dismiss_id = None;
        let area = egui::Area::new(egui::Id::unique("mirror-notifications"))
            .order(egui::Order::Foreground)
            .fixed_pos(position)
            .show(ui.ctx(), |ui| {
                ui.set_width(width);
                for notification in &snapshot.notifications {
                    let frame = Frame::new()
                        .fill(CARD)
                        .corner_radius(CornerRadius::same(12))
                        .stroke(Stroke::new(1.0_f32, LINE))
                        .inner_margin(Margin::same(10));
                    frame.show(ui, |ui| {
                        ui.set_width(width - 20.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&notification.app_label)
                                    .size(9.5)
                                    .strong()
                                    .color(MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let dismiss = egui::Button::new(
                                        RichText::new("Dismiss").size(9.0).color(MUTED),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(4));
                                    if ui.add(dismiss).clicked() {
                                        dismiss_id = Some(notification.id);
                                    }
                                },
                            );
                        });
                        ui.label(
                            RichText::new(&notification.title)
                                .size(11.5)
                                .strong()
                                .color(INK),
                        );
                        if !notification.text.is_empty() {
                            ui.label(RichText::new(&notification.text).size(10.5).color(MUTED));
                        }
                    });
                    ui.add_space(6.0);
                }
            });
        if let Some(id) = dismiss_id {
            if let Some(runtime) = &self.runtime {
                runtime.dismiss_notification(id);
            }
        }
        Some(area.response.rect)
    }

    fn handle_mirror_input(
        &mut self,
        ui: &egui::Ui,
        video_rect: Option<egui::Rect>,
        capsule_rect: Option<egui::Rect>,
        more_rect: Option<egui::Rect>,
        notifications_rect: Option<egui::Rect>,
    ) {
        let can_send = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.can_send_control);
        if !can_send {
            self.active_touch = None;
            return;
        }
        let Some(frame) = self
            .video_frame
            .as_ref()
            .map(|frame| (frame.width, frame.height))
        else {
            return;
        };
        let Some(rect) = video_rect else {
            return;
        };
        let area = (rect.width(), rect.height());
        let (pressed, down, released, pointer_pos, scroll, focused) = ui.input(|input| {
            (
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.pointer.primary_released(),
                input.pointer.interact_pos(),
                input.smooth_scroll_delta,
                input.focused,
            )
        });
        let blocked = |pos: egui::Pos2| {
            capsule_rect.is_some_and(|rect| rect.contains(pos))
                || more_rect.is_some_and(|rect| rect.contains(pos))
                || notifications_rect.is_some_and(|rect| rect.contains(pos))
        };
        let local = |pos: egui::Pos2| (pos.x - rect.left(), pos.y - rect.top());
        let mut outgoing = Vec::new();
        if !focused {
            if let Some((_id, lx, ly)) = self.active_touch.take() {
                outgoing.push(touch_event(TouchAction::Cancel, lx, ly));
            }
        } else if let Some(pos) = pointer_pos {
            if !blocked(pos) {
                if pressed && self.active_touch.is_none() {
                    if let Some((x, y)) = map_mirror_point(frame, area, local(pos)) {
                        self.active_touch = Some((0, x, y));
                        outgoing.push(touch_event(TouchAction::Down, x, y));
                    }
                } else if down {
                    if let Some((_id, lx, ly)) = self.active_touch.as_mut() {
                        let (x, y) = map_mirror_point_clamped(frame, area, local(pos));
                        if (x - *lx).abs() > 0.0001 || (y - *ly).abs() > 0.0001 {
                            *lx = x;
                            *ly = y;
                            outgoing.push(touch_event(TouchAction::Move, x, y));
                        }
                    }
                }
            }
            if released {
                if let Some((_id, lx, ly)) = self.active_touch.take() {
                    let (x, y) = map_mirror_point_clamped(frame, area, local(pos));
                    let (x, y) = if (x - lx).abs() < 0.0001 && (y - ly).abs() < 0.0001 {
                        (lx, ly)
                    } else {
                        (x, y)
                    };
                    outgoing.push(touch_event(TouchAction::Up, x, y));
                }
            }
            if !blocked(pos) && scroll.length_sq() > 0.0 && self.active_touch.is_none() && !pressed
            {
                if let Some(event) = scroll_event(frame, area, local(pos), (scroll.x, scroll.y)) {
                    outgoing.push(ControlEvent::Scroll(event));
                }
            }
        } else if released {
            if let Some((_id, lx, ly)) = self.active_touch.take() {
                outgoing.push(touch_event(TouchAction::Up, lx, ly));
            }
        }
        if let Some(runtime) = &self.runtime {
            for event in outgoing {
                runtime.send_control(event);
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

fn paint_capsule_button(
    ui: &egui::Ui,
    painter: &egui::Painter,
    enabled: bool,
    id: egui::Id,
    rect: egui::Rect,
    label: &str,
    active: bool,
) -> (bool, bool, bool) {
    let mut hovered = false;
    let mut pressed = false;
    let mut clicked = false;
    if enabled {
        let response = ui.interact(rect, id, egui::Sense::click());
        hovered = response.hovered();
        pressed = response.is_pointer_button_down_on();
        clicked = response.clicked();
    }
    if hovered || active {
        painter.rect_filled(
            rect,
            CornerRadius::same((rect.height() / 2.0).round() as u8),
            if pressed || active {
                Color32::from_rgba_unmultiplied(255, 255, 255, 56)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 34)
            },
        );
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(8.8),
        if hovered || active {
            CAPSULE_TEXT_BRIGHT
        } else {
            CAPSULE_TEXT
        },
    );
    (hovered, pressed, clicked)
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

fn error_panel(ui: &mut egui::Ui, message: &str) -> bool {
    let mut retry_clicked = false;
    ui.add_space(10.0);
    Frame::new()
        .fill(DANGER_SOFT)
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::new(1.0_f32, DANGER_LINE))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(228.0);
            ui.label(RichText::new(message).size(10.5).color(DANGER));
            ui.add_space(6.0);
            let retry =
                egui::Button::new(RichText::new("Try again").size(10.5).strong().color(DANGER))
                    .fill(Color32::WHITE)
                    .stroke(Stroke::new(1.0_f32, DANGER_LINE))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(ui.available_width(), 28.0));
            if ui.add(retry).clicked() {
                retry_clicked = true;
            }
        });
    retry_clicked
}

fn paint_qr(ui: &egui::Ui, rect: egui::Rect, matrix: &QrMatrix, layout: QrLayout) {
    let ppp = ui.ctx().pixels_per_point();
    let tile_min = egui::pos2(
        (rect.min.x * ppp).round() / ppp,
        (rect.min.y * ppp).round() / ppp,
    );
    let tile = egui::Rect::from_min_size(tile_min, Vec2::splat(layout.tile_size));
    let painter = ui.painter();
    painter.rect_filled(
        tile.translate(Vec2::new(0.0, 2.0)),
        CornerRadius::same(14),
        Color32::from_rgba_unmultiplied(15, 23, 42, 18),
    );
    painter.rect_filled(tile, CornerRadius::same(14), Color32::WHITE);
    painter.rect_stroke(
        tile,
        CornerRadius::same(14),
        Stroke::new(1.0_f32, LINE),
        egui::StrokeKind::Inside,
    );
    let origin = tile_min + Vec2::splat(layout.symbol_offset);
    let cell = layout.module_size;
    for y in 0..matrix.width {
        for x in 0..matrix.width {
            if matrix.is_dark(x, y) {
                let cell_rect = egui::Rect::from_min_size(
                    egui::pos2(origin.x + x as f32 * cell, origin.y + y as f32 * cell),
                    Vec2::splat(cell),
                );
                painter.rect_filled(cell_rect, CornerRadius::ZERO, Color32::BLACK);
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

fn format_retry_delay(ms: u64) -> String {
    if ms < 1000 {
        format!("Retry in {ms} ms.")
    } else if ms.is_multiple_of(1000) {
        format!("Retry in {}s.", ms / 1000)
    } else {
        format!("Retry in {:.1}s.", ms as f64 / 1000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_delay_text_preserves_subsecond_backoff() {
        assert_eq!(format_retry_delay(500), "Retry in 500 ms.");
        assert_eq!(format_retry_delay(1000), "Retry in 1s.");
        assert_eq!(format_retry_delay(1500), "Retry in 1.5s.");
    }
}
