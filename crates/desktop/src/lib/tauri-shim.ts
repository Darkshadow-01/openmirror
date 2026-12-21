// Browser-preview fallback for Tauri v2 internals.
// Activates only when running outside the Tauri desktop shell (and when no
// test harness like Playwright's tauri-mock.ts has already installed one).

interface EventRecord {
  id: number;
  handler: number;
}

type CallbackFn = (event: unknown) => void;

function installTauriBrowserShim(): void {
  if (typeof window === "undefined") return;
  const win = window as unknown as Record<string, unknown>;
  if (win.__TAURI_INTERNALS__) return;

  let nextId = 1;
  const callbacks: Record<number, CallbackFn> = {};
  const listeners: Record<string, EventRecord[]> = {};

  const previewSettings: Record<string, string> = {
    theme_preference: JSON.stringify("system"),
    auto_connect_usb: JSON.stringify(true),
    default_scale_mode: JSON.stringify("fit"),
    audio_forwarding: JSON.stringify(false),
    audio_muted: JSON.stringify(false),
    audio_volume: JSON.stringify(80),
    audio_output_device: JSON.stringify(""),
    max_bitrate_kbps: JSON.stringify(16000),
  };

  win.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" } },
    invoke(cmd: string, args: Record<string, unknown> = {}): Promise<unknown> {
      switch (cmd) {
        case "list_devices":
          // No USB/ADB access in a standalone browser environment.
          return Promise.resolve([]);
        case "get_app_info":
          return Promise.resolve({ version: "0.2.0", platform: "web" });
        case "get_capabilities":
          // Web preview has no native audio output or keychain; LAN
          // continuity commands are available through the native shell.
          return Promise.resolve({
            lan: true,
            audio: false,
            clipboard_sync: false,
            notifications: false,
            file_transfer: false,
            ios_control: false,
            rotate: false,
          });
        case "get_app_settings":
          return Promise.resolve({
            theme_preference: JSON.parse(previewSettings.theme_preference),
            auto_connect_usb: JSON.parse(previewSettings.auto_connect_usb),
            default_scale_mode: JSON.parse(previewSettings.default_scale_mode),
            audio_forwarding: JSON.parse(previewSettings.audio_forwarding),
            audio_muted: JSON.parse(previewSettings.audio_muted),
            audio_volume: JSON.parse(previewSettings.audio_volume),
            audio_output_device: JSON.parse(previewSettings.audio_output_device),
            max_bitrate_kbps: JSON.parse(previewSettings.max_bitrate_kbps),
          });
        case "list_audio_output_devices":
          return Promise.resolve([]);
        case "set_app_setting": {
          const key = String(args.key ?? "");
          const value = String(args.value ?? "");
          if (!(key in previewSettings)) {
            return Promise.reject(new Error(`Unknown setting key: ${key}`));
          }
          previewSettings[key] = value;
          return Promise.resolve(null);
        }
        case "plugin:event|listen": {
          const event = String(args.event ?? "");
          const handler = Number(args.handler ?? 0);
          const rec: EventRecord = { id: nextId++, handler };
          (listeners[event] ||= []).push(rec);
          return Promise.resolve(rec.id);
        }
        case "plugin:event|unlisten": {
          const event = String(args.event ?? "");
          const eventId = Number(args.eventId ?? 0);
          const list = listeners[event] ?? [];
          listeners[event] = list.filter((item) => item.id !== eventId);
          return Promise.resolve();
        }
        case "forward_port":
        case "establish_forward":
        case "start_raw_session":
        case "stop_session":
        case "verify_fingerprint":
        case "reject_fingerprint":
        case "send_touch":
        case "send_key":
        case "send_keycode":
        case "send_scroll":
        case "send_rotate":
        case "take_screenshot":
          return Promise.reject(
            new Error("Mirroring and device control require the OpenMirror desktop app."),
          );
        default:
          return Promise.reject(
            new Error(`Unsupported command in web preview: ${cmd}`),
          );
      }
    },
    transformCallback(cb: CallbackFn): number {
      const id = nextId++;
      callbacks[id] = cb;
      return id;
    },
    unregisterCallback(id: number): void {
      delete callbacks[id];
    },
    convertFileSrc(path: string, protocol?: string): string {
      return protocol === "frame" ? `frame://localhost/${path}` : path;
    },
  };

  win.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener(): void {},
  };
}

installTauriBrowserShim();
