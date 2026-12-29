# Pure Rust desktop UI

The Host is a single native window written in Rust with `eframe`/`egui` and `wgpu`, not Tauri/React/WebView and not a Qt or other native toolkit. The product promise is an Apple-grade minimal, memory-efficient single-window mirror; a WebView adds memory and a second UI stack, and the previous Tauri/React tree was removed as part of the v1 reset.

## Considered Options

- Tauri + React: fast to build, but heavier memory and a web UI fighting the native feel.
- iced / gpui: viable, more styling or churn; `egui` + `wgpu` is the smallest code for a video-first single window.
