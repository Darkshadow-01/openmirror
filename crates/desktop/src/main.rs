// OpenMirror desktop: one window that is just the phone screen when connected.
// V1 scaffold: empty shell with a centered connect prompt; no toolbar or overlays.

use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([390.0, 844.0])
            .with_min_inner_size([240.0, 480.0])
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
struct App;

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(egui::Color32::from_rgb(15, 23, 42)))
            .show(ctx, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.label(egui::RichText::new("Connect your phone").weak());
                });
            });
    }
}
