// Browser-preview fallback for Tauri v2 internals.
// Activates only when running outside the Tauri desktop shell (and when no
// test harness like Playwright's tauri-mock.ts has already installed one).

import {
  BACKEND_CAPABILITIES_WIRE,
  DEFAULT_DIAGNOSTICS_REPORT,
  DEFAULT_SETTINGS_STATE,
  settingsPayloadFromState,
} from "./ipcFixture";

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
    ...DEFAULT_SETTINGS_STATE,
  };

  win.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" } },
    invoke(cmd: string, args: Record<string, unknown> = {}): Promise<unknown> {
      switch (cmd) {
        case "list_devices":
          // No USB/ADB access in a standalone browser environment.
          return Promise.resolve([]);
        case "discover_lan_devices":
        case "list_saved_lan_endpoints":
          return Promise.resolve([]);
        case "delete_saved_lan_endpoint":
          return Promise.resolve(false);
        case "get_app_info":
          return Promise.resolve({ version: "0.2.0", platform: "web" });
        case "get_capabilities":
          return Promise.resolve({ ...BACKEND_CAPABILITIES_WIRE });
        case "get_app_settings":
          return Promise.resolve(settingsPayloadFromState(previewSettings));
        case "list_audio_output_devices":
          return Promise.resolve([]);
        case "diagnose_connection":
          return Promise.resolve(DEFAULT_DIAGNOSTICS_REPORT);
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
        case "create_lan_pairing_qr":
        case "pair_lan_device":
        case "pair_lan_device_qr":
        case "cancel_lan_pairing":
        case "save_lan_endpoint":
        case "sync_clipboard":
        case "send_notification_reply":
        case "send_file":
        case "cancel_file_transfer":
        case "pause_file_transfer":
        case "resume_file_transfer":
          return Promise.reject(
            new Error("Continuity transfers require the OpenMirror desktop app and a paired LAN device."),
          );
        case "pair_wireless_device":
        case "forward_port":
        case "establish_forward":
        case "start_raw_session":
        case "stop_session":
        case "verify_fingerprint":
        case "reject_fingerprint":
        case "send_touch":
        case "send_multi_touch":
        case "send_key":
        case "send_text":
        case "send_keycode":
        case "send_scroll":
        case "send_device_control":
        case "send_input_mode":
        case "send_relative_mouse":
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
