// Zero-app-seam Tauri v2 mock (Mirror View D3).
//
// Stubs `window.__TAURI_INTERNALS__` via addInitScript BEFORE any app script
// runs, so the real surface → connect → SessionView flow works unmodified:
//   - invoke(): full call log + canned responses per command
//   - transformCallback(): id → callback registry. @tauri-apps/api/event.js
//     routes events through invoke("plugin:event|listen", {event, handler}),
//     so the test fake-emits render:frame through the exact registered handlers.
//
// Settings live in the mock's in-memory SQLite-like backend
// (`get_app_settings` / `set_app_setting` read/write `settingsState`, exposed
// on `window.__TAURI_MOCK__`) — no localStorage seed. The mock mirrors
// settingsState into sessionStorage so a test's reload sees persisted values.

import type { Page } from "@playwright/test";
import type { DiagnosticsReport } from "../../src/bindings";
import {
  BACKEND_CAPABILITIES_WIRE,
  DEFAULT_DIAGNOSTICS_REPORT,
  DEFAULT_SETTINGS_STATE,
  SETTING_KEYS,
} from "../../src/lib/ipcFixture";

export type ScaleMode = "fit" | "native" | "integer";

export interface MockSeed {
  theme?: "light" | "dark" | "system";
  /** Reject start_raw_session so connStatus sticks in its retry loop. */
  failConnect?: boolean;
  /** Never resolve start_raw_session from this 1-based call index onward —
   *  pins the handshake phase deterministically (CR r4 🟡2). 1 = the first
   *  connect hangs (S3 before any frame); 2+ = a post-stall retry hangs
   *  (S7 with a frame already seen this session). */
  holdConnectFrom?: number;
  /** Discovery returns no devices at all (surface empty-state seed). */
  noDevices?: boolean;
  /** Make forward_port (USB connect) reject — HF 2 first-attempt-
   *  failure tests (auto-connect must attempt once and stop). */
  failPortForward?: boolean;
  /** Make pair_wireless_device reject with an actionable pairing error. */
  failWirelessPair?: boolean;
  /** Reject every control-command IPC so failure UI can be asserted. */
  failControls?: boolean;
  /** Seed settings.autoConnectUsb (default: true). false = no first-sighting
   *  auto-connect — the device card waits for a manual click (HF 2). */
  autoConnectUsb?: boolean;
  /** Seed a persisted audio output device (e.g. one that later disappeared). */
  audioOutputDevice?: string;
  /** Device platform reported by discovery (default android). */
  platform?: "android" | "ios";
  /** Hold `send_file` open so tests can drive `transfer:update` progress and
   *  resolve/reject the call deterministically via `pendingFileTransfers`. */
  holdFileTransfer?: boolean;
  /** Override backend capability flags (default matches the real desktop
   *  backend: LAN, audio, video, clipboard, notifications, file transfer and
   *  control wired). */
  capabilities?: Partial<{
    lan: boolean;
    audio: boolean;
    video: boolean;
    clipboard_sync: boolean;
    notifications: boolean;
    file_transfer: boolean;
    control: boolean;
    ios_control: boolean;
    rotate: boolean;
  }>;
  /** Seed the persistent paired-device registry (#91). */
  pairedDevices?: Array<{
    fingerprint: string;
    nickname: string;
    platform: "android" | "ios";
    lastSeenAt?: number;
    /** Per-device feature switches (#92); omitted keys default safe. */
    permissions?: Partial<{
      clipboard: boolean;
      notifications: boolean;
      file_transfer: boolean;
      control: boolean;
      audio: boolean;
      screen: boolean;
    }>;
    preferredCodec?: "h264" | "h265";
    preferredMaxSize?: number;
    preferredMaxFps?: number;
    preferredBitrateKbps?: number;
    /** #101 advertised encoder support for this device; absent = not yet reported. */
    videoCapabilities?: Array<{
      codec: "h264" | "h265";
      maxWidth: number;
      maxHeight: number;
      maxFps: number;
      minBitrateKbps: number;
      maxBitrateKbps: number;
    }>;
  }>;
  /** Canned redacted diagnostics report (#94). */
  diagnostics?: DiagnosticsReport;
  /** Mock `discover_lan_devices` results (untrusted metadata). */
  discoveredLanEndpoints?: Array<{
    fingerprint: string;
    label: string;
    platform: string;
    capabilities: number;
    host: string;
    port: number;
  }>;
  /** Seed saved LAN endpoint metadata rows. */
  savedLanEndpoints?: Array<{
    fingerprint: string;
    label: string;
    platform: string;
    capabilities: number;
    host: string;
    port: number;
  }>;
  /** Reject `discover_lan_devices`. */
  failLanDiscovery?: boolean;
  /** Reject `pair_lan_device` with this error message. */
  failLanPair?: boolean | string;
  /** Override the `pair_lan_device` result (defaults to an untrusted first pairing). */
  lanPairing?: {
    fingerprint?: string;
    label?: string;
    sas?: string;
    trusted?: boolean;
  };
  /** Hold `pair_lan_device` open until the test resolves
   *  `window.__TAURI_MOCK__.pendingLanPairs[n]`. */
  holdLanPair?: boolean;
  failVerifyFingerprint?: boolean;
  /** Hold `verify_fingerprint` open until the test resolves
   *  `window.__TAURI_MOCK__.pendingVerifyFingerprints[n]`. */
  holdVerifyFingerprint?: boolean;
  failRejectFingerprint?: boolean;
  /** Seed local session history (#91). */
  sessionHistory?: Array<{
    id?: number;
    deviceId: string;
    transport: "usb" | "lan";
    startedAt: number;
    endedAt?: number;
    disconnectReason?: string;
  }>;
}

/** Portrait frame tests feed: in native mode the frame is 540×960 CSS px. */
export const FRAME_W = 540;
export const FRAME_H = 960;
/** String(540 / 960) — how SessionView serializes --frame-ratio. */
export const PORTRAIT_RATIO = String(FRAME_W / FRAME_H);
export const LANDSCAPE_RATIO = String(FRAME_H / FRAME_W);

export interface RecordedTouch {
  action: string;
  x: number;
  y: number;
  pointer_id: number;
  width: number;
  height: number;
  frame_w: number;
  frame_h: number;
}

export interface RecordedMultiTouch {
  pointers: { action: string; x: number; y: number; pointer_id: number }[];
  width: number;
  height: number;
  frame_w: number;
  frame_h: number;
}

export interface TauriMockApi {
  calls: { cmd: string; args: any }[];
  touches: RecordedTouch[];
  multiTouches: RecordedMultiTouch[];
  keys: any[];
  texts: string[];
  scrolls: any[];
  relativeMice: any[];
  listeners: Record<string, { id: number; handler: number }[]>;
  settingsState: Record<string, string>;
  emit(event: string, payload: unknown): void;
  feedFrame(width: number, height: number): void;
  /** Phase 4 (#71): frame already presented by the native wgpu surface. */
  feedNativeFrame(width: number, height: number): void;
  /** Number of `frame://` fetches the WebView issued. */
  frameFetches: number;
  /** start_raw_session invocations so far (holdConnectFrom pins a call). */
  startCalls: number;
  /** Pending held send_file calls created by `holdFileTransfer`. */
  pendingFileTransfers: {
    args: any;
    resolve: () => void;
    reject: (message?: string) => void;
  }[];
  /** Pending held pair_lan_device calls created by `holdLanPair`. */
  pendingLanPairs: {
    args: any;
    resolve: (result?: {
      fingerprint?: string;
      label?: string;
      sas?: string;
      trusted?: boolean;
    }) => void;
    reject: (message?: string) => void;
  }[];
  /** Attempt tokens passed to cancel_lan_pairing. */
  cancelledLanPairings: string[];
  /** Pending held verify_fingerprint calls created by `holdVerifyFingerprint`. */
  pendingVerifyFingerprints: {
    resolve: () => void;
    reject: (message?: string) => void;
  }[];
  /** Simulate USB attach/detach for discovery/promotion flows. */
  setUsbAttached(attached: boolean): void;
}

declare global {
  interface Window {
    __TAURI_MOCK__: TauriMockApi;
  }
}

export interface FrameMetrics {
  scale: string;
  ratio: string;
  frameW: number;
  frameH: number;
  frameLeft: number;
  frameTop: number;
  contentLeft: number;
  contentTop: number;
  contentW: number;
  contentH: number;
  overflow: string;
  scrollableY: boolean;
  scrollableX: boolean;
  scrollTop: number;
  canvasBackingW: number;
}

/** Stub Tauri internals + seed settings; must be called before page.goto(). */
export async function installTauriMock(
  page: Page,
  defaultScaleMode: ScaleMode,
  seed: MockSeed = {},
): Promise<void> {
  await page.addInitScript(
    ([mode, s, fixture]: [
      string,
      MockSeed,
      {
        settingKeys: readonly string[];
        defaultSettingsState: Record<string, string>;
        defaultCapabilities: Record<string, boolean>;
        defaultDiagnostics: DiagnosticsReport;
      },
    ]) => {
    let usbAttached = !s.noDevices;
    const mock: any = {
      calls: [],
      touches: [],
      multiTouches: [],
      keys: [],
      texts: [],
      scrolls: [],
      relativeMice: [],
      listeners: {},
      frameFetches: 0,
      startCalls: 0,
      pendingFileTransfers: [],
      pendingLanPairs: [],
      cancelledLanPairings: [],
      pendingVerifyFingerprints: [],
      setUsbAttached(attached: boolean) {
        usbAttached = attached;
      },
      callbacks: {},
      nextId: 1,
      emit(event: string, payload: unknown) {
        for (const rec of mock.listeners[event] || []) {
          const cb = mock.callbacks[rec.handler];
          if (cb) cb({ event, id: rec.id, payload });
        }
      },
      feedFrame(width: number, height: number) {
        // Track C receive path: store the newest frame, then emit the tiny
        // {width,height} ping — exactly the production split (bytes are PULLED
        // over the stubbed `frame:` protocol fetch below, never event-carried).
        const n = width * height * 4;
        const bytes = new Uint8Array(n);
        for (let i = 0; i < n; i += 4) {
          bytes[i] = 40;
          bytes[i + 1] = 90;
          bytes[i + 2] = 180;
          bytes[i + 3] = 255;
        }
        mock.frameSlot = { width, height, bytes };
        mock.emit("render:frame", { width, height });
      },
      feedNativeFrame(width: number, height: number) {
        // Native wgpu surface presented it — no frame:// slot, no pull.
        mock.frameSlot = undefined;
        mock.emit("render:frame", { width, height, native_surface: true });
      },
    };
    window.__TAURI_MOCK__ = mock;

    // Track C: serve the `frame:` protocol fetch FROM THE IN-PAGE SLOT —
    // specs exercise the REAL receive path (fetch → arrayBuffer → ImageData →
    // putImageData) with no fallback branch keeping the old base64 decode
    // alive. Mirrors the Rust handler: take() newest-wins, 204 when empty,
    // same response headers (x-frame-w/h carry the dims).
    const realFetch = window.fetch.bind(window);
    window.fetch = ((input: any, init?: any) => {
      const url = typeof input === "string" ? input : String(input?.url ?? "");
      if (!url.startsWith("frame://")) return realFetch(input, init);
      mock.frameFetches++;
      const slot = mock.frameSlot;
      if (!slot) return Promise.resolve(new Response(null, { status: 204 }));
      mock.frameSlot = undefined; // take() — slot cleared, next GET = 204
      return Promise.resolve(
        new Response(slot.bytes, {
          status: 200,
          headers: {
            "content-type": "application/octet-stream",
            "x-frame-w": String(slot.width),
            "x-frame-h": String(slot.height),
          },
        }),
      );
    }) as typeof window.fetch;

    const failPortForward = s.failPortForward ?? false;
    // Simulates the SQLite settings table surviving an app reload.
    const SETTINGS_KEY = "openmirror_mock_settings";
    let persisted: Record<string, string> | null = null;
    try {
      persisted = JSON.parse(sessionStorage.getItem(SETTINGS_KEY) ?? "null");
    } catch {
      persisted = null;
    }
    const settingsState: Record<string, string> = {
      ...fixture.defaultSettingsState,
      theme_preference: JSON.stringify(s.theme ?? "system"),
      auto_connect_usb: JSON.stringify(s.autoConnectUsb ?? true),
      default_scale_mode: JSON.stringify(mode),
      audio_output_device: JSON.stringify(s.audioOutputDevice ?? ""),
      ...(persisted ?? {}),
    };
    mock.settingsState = settingsState;
    // Paired-device registry + session history (#91): in-memory SQLite-like
    // state seeded per test, mutated by the new commands.
    const defaultPermissions = {
      clipboard: false,
      notifications: false,
      file_transfer: false,
      control: true,
      audio: false,
      screen: true,
    };
    const videoCapabilitiesByFingerprint = new Map<string, any[]>();
    const pairedDevices: any[] = (s.pairedDevices ?? []).map((device) => {
      if (device.videoCapabilities) {
        videoCapabilitiesByFingerprint.set(device.fingerprint, device.videoCapabilities);
      }
      return {
        fingerprint: device.fingerprint,
        nickname: device.nickname,
        platform: device.platform,
        last_seen_at: device.lastSeenAt ?? Date.now(),
        preferred_codec: device.preferredCodec ?? "h264",
        preferred_max_size: device.preferredMaxSize ?? 0,
        preferred_max_fps: device.preferredMaxFps ?? 60,
        preferred_bitrate_kbps: device.preferredBitrateKbps ?? 16000,
        permissions: { ...defaultPermissions, ...((device as any).permissions ?? {}) },
      };
    });
    const savedLanEndpoints: any[] = (s.savedLanEndpoints ?? []).map((ep) => ({
      ...ep,
    }));
    const sessionHistory: any[] = (s.sessionHistory ?? []).map((entry, index) => ({
      id: entry.id ?? index + 1,
      device_id: entry.deviceId,
      transport: entry.transport,
      started_at: entry.startedAt,
      ended_at: entry.endedAt ?? null,
      disconnect_reason: entry.disconnectReason ?? null,
    }));
    const persistSettings = () => {
      try {
        sessionStorage.setItem(SETTINGS_KEY, JSON.stringify(settingsState));
      } catch {
        // Ignore storage failures in the mock.
      }
    };

    // Settings hydrate from get_app_settings asynchronously; hold the first
    // discovery result until then so the store sees seeded values (e.g.
    // autoConnectUsb: false) before the poll decides whether to auto-connect.
    let markSettingsReady: () => void = () => {};
    const settingsReady = new Promise<void>((resolve) => {
      markSettingsReady = resolve;
    });

    (window as any).__TAURI_INTERNALS__ = {
      // getCurrentWindow() reads `metadata.currentWindow.label` before its
      // first invoke — the U2 window-size presets hit that path.
      metadata: { currentWindow: { label: "main" } },
      invoke(cmd: string, args: any = {}) {
        mock.calls.push({ cmd, args });
        if (
          s.failControls &&
          [
            "send_touch",
            "send_multi_touch",
            "send_key",
            "send_keycode",
            "send_text",
            "send_scroll",
            "send_relative_mouse",
            "send_device_control",
            "send_input_mode",
            "send_rotate",
          ].includes(cmd)
        ) {
          return Promise.reject(new Error(`mock: ${cmd} failed`));
        }
        switch (cmd) {
          case "pair_wireless_device":
            return (s.failWirelessPair ?? failPortForward)
              ? Promise.reject(new Error("mock: pairing code was rejected. Reopen Pair device with pairing code and retry."))
              : Promise.resolve(`${args.host}:${args.connectPort}`);
          case "forward_port":
            return failPortForward
              ? Promise.reject(new Error("mock: forward_port failed"))
              : Promise.resolve({});
          case "list_devices":
            // noDevices seeds the surface empty state.
            return settingsReady
              .then(() => {
                // Let React flush the hydrate() state update (microtasks only:
                // page.clock pauses timers in render-storm tests).
                let flush = Promise.resolve();
                for (let i = 0; i < 20; i++) flush = flush.then(() => {});
                return flush;
              })
              .then(() =>
                !usbAttached
                  ? []
                  : [
                      {
                        serial: "MOCKUSB1",
                        state: "device",
                        platform: s.platform ?? "android",
                      },
                    ],
              );
          case "get_capabilities":
            return Promise.resolve({
              ...fixture.defaultCapabilities,
              ...(s.capabilities ?? {}),
            });
          case "get_app_settings": {
            markSettingsReady();
            const payload: Record<string, unknown> = {};
            for (const key of fixture.settingKeys) {
              payload[key] = JSON.parse(settingsState[key]);
            }
            return Promise.resolve(payload);
          }
          case "list_audio_output_devices":
            return Promise.resolve([
              { name: "Mock Speakers", is_default: true },
            ]);
          case "diagnose_connection":
            return Promise.resolve(s.diagnostics ?? fixture.defaultDiagnostics);
          case "discover_lan_devices":
            return s.failLanDiscovery
              ? Promise.reject(new Error("mock: LAN discovery failed"))
              : Promise.resolve(
                  (s.discoveredLanEndpoints ?? []).map((ep) => ({ ...ep })),
                );
          case "list_saved_lan_endpoints":
            return Promise.resolve(savedLanEndpoints.slice());
          case "save_lan_endpoint": {
            const endpoint = args.endpoint;
            if (!endpoint?.fingerprint) {
              return Promise.reject(new Error("mock: invalid LAN endpoint"));
            }
            const existing = savedLanEndpoints.findIndex(
              (ep) => ep.fingerprint === endpoint.fingerprint,
            );
            if (existing >= 0) savedLanEndpoints[existing] = { ...endpoint };
            else savedLanEndpoints.unshift({ ...endpoint });
            return Promise.resolve(null);
          }
          case "delete_saved_lan_endpoint": {
            const index = savedLanEndpoints.findIndex(
              (ep) => ep.fingerprint === args.fingerprint,
            );
            if (index < 0) return Promise.resolve(false);
            savedLanEndpoints.splice(index, 1);
            return Promise.resolve(true);
          }
          case "pair_lan_device":
          case "pair_lan_device_qr": {
            if (s.failLanPair) {
              return Promise.reject(
                new Error(
                  typeof s.failLanPair === "string"
                    ? s.failLanPair
                    : "mock: LAN pairing failed",
                ),
              );
            }
            const built = (overrides: Record<string, any> = {}) => {
              const pairing = { ...(s.lanPairing ?? {}), ...overrides };
              return {
                fingerprint: pairing.fingerprint ?? "0123456789abcdef",
                label: pairing.label ?? String(args.label ?? "LAN device"),
                sas: pairing.sas ?? "amber birch cedar delta ember frost",
                trusted: pairing.trusted ?? false,
              };
            };
            if (s.holdLanPair) {
              return new Promise((resolve, reject) => {
                mock.pendingLanPairs.push({
                  args,
                  resolve: (overrides) => resolve(built(overrides)),
                  reject: (message?: string) =>
                    reject(new Error(message ?? "mock: LAN pairing failed")),
                });
              });
            }
            return Promise.resolve(built());
          }
          case "cancel_lan_pairing":
            mock.cancelledLanPairings.push(String(args.attemptToken ?? ""));
            return Promise.resolve(null);
          case "verify_fingerprint":
            if (s.holdVerifyFingerprint) {
              return new Promise((resolve, reject) => {
                mock.pendingVerifyFingerprints.push({
                  resolve: () => resolve(null),
                  reject: (message?: string) =>
                    reject(
                      new Error(message ?? "mock: verify_fingerprint failed"),
                    ),
                });
              });
            }
            return s.failVerifyFingerprint
              ? Promise.reject(new Error("mock: verify_fingerprint failed"))
              : Promise.resolve(null);
          case "reject_fingerprint":
            if (s.failRejectFingerprint) {
              return Promise.reject(new Error("mock: reject_fingerprint failed"));
            }
            mock.emit("session:rejected", args.serial);
            return Promise.resolve(null);
          case "list_paired_devices":
            return Promise.resolve(pairedDevices.slice());
          case "rename_paired_device": {
            const device = pairedDevices.find(
              (d) => d.fingerprint === args.fingerprint,
            );
            if (!device) return Promise.reject(new Error("mock: device not found"));
            const nickname = String(args.nickname ?? "").trim();
            if (!nickname) return Promise.reject(new Error("mock: empty nickname"));
            device.nickname = nickname;
            return Promise.resolve({ ...device });
          }
          case "get_device_video_capabilities": {
            const codecs = videoCapabilitiesByFingerprint.get(String(args.fingerprint));
            if (!codecs) return Promise.resolve(null);
            return Promise.resolve({
              fingerprint: args.fingerprint,
              serial: null,
              codecs,
            });
          }
          case "set_paired_device_prefs": {
            const device = pairedDevices.find(
              (d) => d.fingerprint === args.fingerprint,
            );
            if (!device) return Promise.reject(new Error("mock: device not found"));
            const codec = String(args.codec);
            const maxSize = Number(args.maxSize);
            const maxFps = Number(args.maxFps);
            const bitrate = Number(args.bitrateKbps);
            if (!["h264", "h265"].includes(codec)) {
              return Promise.reject(new Error("mock: unknown codec"));
            }
            if (maxSize !== 0 && (maxSize < 64 || maxSize > 8192)) {
              return Promise.reject(new Error("mock: maxSize out of range"));
            }
            if (maxFps < 1 || maxFps > 120) {
              return Promise.reject(new Error("mock: maxFps out of range"));
            }
            if (bitrate < 1000 || bitrate > 25000) {
              return Promise.reject(new Error("mock: bitrate out of range"));
            }
            const codecs = videoCapabilitiesByFingerprint.get(String(args.fingerprint));
            if (codecs) {
              const support = codecs.find((c) => c.codec === codec);
              if (!support) {
                return Promise.reject(new Error("mock: video codec not supported by device"));
              }
              if (maxFps > support.maxFps) {
                return Promise.reject(new Error("mock: video fps not supported by device"));
              }
              if (bitrate < support.minBitrateKbps || bitrate > support.maxBitrateKbps) {
                return Promise.reject(new Error("mock: video bitrate not supported by device"));
              }
              if (
                maxSize !== 0 &&
                maxSize > Math.max(support.maxWidth, support.maxHeight)
              ) {
                return Promise.reject(
                  new Error("mock: video max_size exceeds device encoder"),
                );
              }
            }
            device.preferred_codec = codec;
            device.preferred_max_size = maxSize;
            device.preferred_max_fps = maxFps;
            device.preferred_bitrate_kbps = bitrate;
            return Promise.resolve({ ...device });
          }
          case "set_paired_device_permissions": {
            const device = pairedDevices.find(
              (d) => d.fingerprint === args.fingerprint,
            );
            if (!device) return Promise.reject(new Error("mock: device not found"));
            device.permissions = {
              ...device.permissions,
              ...(args.permissions ?? {}),
            };
            return Promise.resolve({ ...device });
          }
          case "forget_paired_device": {
            const index = pairedDevices.findIndex(
              (d) => d.fingerprint === args.fingerprint,
            );
            if (index < 0) return Promise.resolve(false);
            pairedDevices.splice(index, 1);
            return Promise.resolve(true);
          }
          case "list_session_history":
            return Promise.resolve(
              sessionHistory.slice(0, Number(args.limit ?? 50)),
            );
          case "send_file":
            if (s.holdFileTransfer) {
              return new Promise((resolve, reject) => {
                mock.pendingFileTransfers.push({
                  args,
                  resolve: () => resolve(null),
                  reject: (message?: string) =>
                    reject(new Error(message ?? "mock: send_file failed")),
                });
              });
            }
            return Promise.resolve(null);
          case "cancel_file_transfer":
          case "pause_file_transfer":
          case "resume_file_transfer":
            return Promise.resolve(null);
          case "sync_clipboard":
          case "send_notification_reply":
            return Promise.resolve(null);
          case "set_app_setting":
            if (args.key in settingsState) {
              settingsState[args.key] = String(args.value);
              persistSettings();
              return Promise.resolve(null);
            }
            return Promise.reject(new Error(`mock: unknown setting ${args.key}`));
          case "plugin:event|listen": {
            const rec = { id: mock.nextId++, handler: args.handler };
            (mock.listeners[args.event] ||= []).push(rec);
            return Promise.resolve(rec.id);
          }
          case "plugin:event|unlisten": {
            const list: any[] = mock.listeners[args.event] || [];
            mock.listeners[args.event] = list.filter((l) => l.id !== args.eventId);
            return Promise.resolve();
          }
          case "send_touch":
            mock.touches.push(args.input);
            return Promise.resolve();
          case "send_multi_touch":
            mock.multiTouches.push(args.input);
            return Promise.resolve();
          case "send_key":
            mock.keys.push(args);
            return Promise.resolve();
          case "send_text":
            mock.texts.push(args.text as string);
            return Promise.resolve();
          case "send_scroll":
            mock.scrolls.push(args);
            return Promise.resolve();
          case "send_relative_mouse":
            mock.relativeMice.push(args);
            return Promise.resolve();
          case "start_raw_session": {
            // CR r4 🟡2: a test can pin the handshake phase by holding the
            // call open — call 1 = S3 before any frame, call 2+ = the retry
            // loop re-entered after a stall.
            mock.startCalls = (mock.startCalls ?? 0) + 1;
            if (s.holdConnectFrom != null && mock.startCalls >= s.holdConnectFrom)
              return new Promise(() => {});
            return s.failConnect
              ? Promise.reject(new Error("mock: start_raw_session disabled"))
              : Promise.resolve({});
          }
          default:
            // stop_session, screenshots … — all benignly succeed.
            return Promise.resolve({});
        }
      },
      transformCallback(cb: (e: unknown) => void) {
        const id = mock.nextId++;
        mock.callbacks[id] = cb;
        return id;
      },
      unregisterCallback(id: number) {
        delete mock.callbacks[id];
      },
      convertFileSrc(path: string, protocol?: string) {
        // The frame: protocol URL must survive unmodified so the fetch stub
        // above can match it; every other call site keeps the passthrough.
        return protocol === "frame" ? `frame://localhost/${path}` : path;
      },
    };
    (window as any).__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    },
    [
      defaultScaleMode,
      seed,
      {
        settingKeys: SETTING_KEYS,
        defaultSettingsState: DEFAULT_SETTINGS_STATE,
        defaultCapabilities: BACKEND_CAPABILITIES_WIRE,
        defaultDiagnostics: DEFAULT_DIAGNOSTICS_REPORT,
      },
    ] as const,
  );
}

/**
 * Open the SINGLE surface (`/`) and ride the app's REAL connect path
 * (redesign §1 — no more /dashboard route): discovery sees the mocked USB
 * device → first-sighting auto-connect → forward_port → setActiveSession →
 * SessionView swaps in. Returns the pageerror collector to assert "no crash".
 */
export async function openMirrorSession(
  page: Page,
  mode: ScaleMode,
  seed: MockSeed = {},
): Promise<Error[]> {
  const pageErrors: Error[] = [];
  page.on("pageerror", (e) => pageErrors.push(e));
  await page.setViewportSize({ width: 1280, height: 720 });
  await installTauriMock(page, mode, seed);
  await page.goto("/");
  await waitForSessionPage(page);
  return pageErrors;
}

export async function waitForSessionPage(page: Page): Promise<void> {
  // Canvas renders only once activeSession is set; the render:frame listener is
  // registered in the same SessionView mount.
  await page.waitForSelector("#mirror-canvas", { state: "attached", timeout: 15000 });
  await page.waitForFunction(
    () => (window.__TAURI_MOCK__?.listeners["render:frame"]?.length ?? 0) > 0,
    undefined,
    { timeout: 15000 },
  );
}

/** Feed a frame and wait until SessionView consumed it (--frame-ratio applied). */
export async function feedFrame(page: Page, w: number, h: number): Promise<void> {
  await page.evaluate(
    ([width, height]) => window.__TAURI_MOCK__.feedFrame(width as number, height as number),
    [w, h],
  );
  const ratio = String(w / h);
  await page.waitForFunction((r: string) => {
    const f = document.querySelector(".device-frame") as HTMLElement | null;
    return !!f && f.style.getPropertyValue("--frame-ratio") === r;
  }, ratio);
}

/** Feed a frame the native wgpu surface already presented (no frame:// fetch). */
export async function feedNativeFrame(page: Page, w: number, h: number): Promise<void> {
  await page.evaluate(
    ([width, height]) =>
      window.__TAURI_MOCK__.feedNativeFrame(width as number, height as number),
    [w, h],
  );
  const ratio = String(w / h);
  await page.waitForFunction((r: string) => {
    const f = document.querySelector(".device-frame") as HTMLElement | null;
    return !!f && f.style.getPropertyValue("--frame-ratio") === r;
  }, ratio);
}

/** D4: ratio/mode swaps morph over 150ms — assert final geometry only after
 * the CSS size transition settles. No transition ever started → getAnimations()
 * is empty on the first check (which itself forces the style recalc that would
 * create it), so this returns immediately on instant-layout paths. */
export async function waitForFrameSettle(page: Page): Promise<void> {
  await page.waitForFunction(() => {
    const f = document.querySelector(".device-frame") as HTMLElement | null;
    const c = document.querySelector("#mirror-canvas") as HTMLCanvasElement | null;
    if (!f || !c || f.getAnimations().length !== 0) return false;
    // The transition can disappear before its transitionend handler syncs
    // the backing; wait for the actual canvas invariant, not just the clock.
    const r = f.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    return (
      c.width === Math.floor(r.width * dpr) &&
      c.height === Math.floor(r.height * dpr)
    );
  });
}

/** Open the dock popovers (redesign §1.2) — the pill click path tests use.
 *  Each is idempotent-ish: click the pill, wait for the destination. */
export async function openConnectPopover(page: Page): Promise<void> {
  await page.locator('[data-key="connect"]').click();
  await page.locator('[role="dialog"][aria-label="Connect a device"]').waitFor();
}

export async function openSessionMenu(page: Page): Promise<void> {
  await page.locator('[data-key="connect"]').click();
  await page.locator('[role="dialog"][aria-label="Session menu"]').waitFor();
}

export async function openSettingsSheet(page: Page): Promise<void> {
  await page.locator('[data-key="settings"]').click();
  await page.getByRole("dialog", { name: "Settings" }).waitFor();
}

/** Click the session-menu Scale row (redesign §2 — Scale moved from the old
 *  Toolbar into the session menu, anchored to the Connect pill). Idempotent:
 *  the menu stays open across a scale click, and the Connect pill would
 *  TOGGLE it closed — so only open it when it isn't already up. */
export async function clickScaleButton(page: Page): Promise<void> {
  const menu = page.locator('[role="dialog"][aria-label="Session menu"]');
  if ((await menu.count()) === 0) await openSessionMenu(page);
  await page.locator('button[title="Scale"]').click();
  // The row does not close its own menu (it is an in-place cycle) — dismiss it
  // so later canvas interactions are not aimed through an open popover.
  if ((await menu.count()) > 0) await page.keyboard.press("Escape");
}

export async function getFrameMetrics(page: Page): Promise<FrameMetrics> {
  return page.evaluate(() => {
    const frame = document.querySelector(".device-frame") as HTMLElement;
    const container = frame.parentElement as HTMLElement;
    const canvas = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
    const cs = getComputedStyle(container);
    const fr = frame.getBoundingClientRect();
    const cr = container.getBoundingClientRect();
    const padL = parseFloat(cs.paddingLeft);
    const padR = parseFloat(cs.paddingRight);
    const padT = parseFloat(cs.paddingTop);
    const padB = parseFloat(cs.paddingBottom);
    // clientWidth/Height exclude scrollbars (getBoundingClientRect doesn't).
    return {
      scale: frame.dataset.scale ?? "",
      ratio: frame.style.getPropertyValue("--frame-ratio"),
      frameW: fr.width,
      frameH: fr.height,
      frameLeft: fr.left,
      frameTop: fr.top,
      contentLeft: cr.left + padL,
      contentTop: cr.top + padT,
      contentW: container.clientWidth - padL - padR,
      contentH: container.clientHeight - padT - padB,
      overflow: cs.overflow,
      scrollableY: container.scrollHeight > container.clientHeight,
      scrollableX: container.scrollWidth > container.clientWidth,
      scrollTop: container.scrollTop,
      canvasBackingW: canvas.width,
    };
  });
}

export async function setScrollTop(page: Page, value: number): Promise<number> {
  return page.evaluate((v: number) => {
    const c = (document.querySelector(".device-frame") as HTMLElement).parentElement as HTMLElement;
    c.scrollTop = v;
    return c.scrollTop;
  }, value);
}

export async function getScrollTop(page: Page): Promise<number> {
  return page.evaluate(() => {
    const c = (document.querySelector(".device-frame") as HTMLElement).parentElement as HTMLElement;
    return c.scrollTop;
  });
}

/** Click the canvas at an ELEMENT-relative point using raw mouse coords (no
 * Playwright scroll-into-view, which would fight the test's scroll setup). */
export async function clickCanvasAt(page: Page, ex: number, ey: number): Promise<void> {
  const pt = await page.evaluate(([x, y]) => {
    const r = (document.querySelector("#mirror-canvas") as HTMLCanvasElement).getBoundingClientRect();
    return { x: r.left + (x as number), y: r.top + (y as number) };
  }, [ex, ey]);
  await page.mouse.move(pt.x, pt.y);
  await page.mouse.down();
  await page.mouse.up();
}

export async function readTouches(page: Page): Promise<RecordedTouch[]> {
  return page.evaluate(() => window.__TAURI_MOCK__.touches.slice());
}

export async function readScrolls(page: Page): Promise<any[]> {
  return page.evaluate(() => window.__TAURI_MOCK__.scrolls.slice());
}

export async function readMultiTouches(page: Page): Promise<RecordedMultiTouch[]> {
  return page.evaluate(() => window.__TAURI_MOCK__.multiTouches.slice());
}

/** Verify the session SAS through the real overlay flow (mock verify resolves). */
export async function verifySas(page: Page): Promise<void> {
  await page.evaluate(() =>
    window.__TAURI_MOCK__.emit("session:fingerprint", "ABCD EFGH IJKL MNOP"),
  );
  await page.waitForSelector('.device-frame [data-overlay="sas"]');
  await page.getByRole("button", { name: "Verify now" }).click();
  await page.getByRole("button", { name: "I've verified this code" }).click();
  await page.waitForSelector('.device-frame [data-overlay="sas"]', { state: "detached" });
  await page.keyboard.press("Escape");
  await page.waitForSelector('[role="dialog"]', { state: "detached" });
}

export async function readPersistedSettings(page: Page): Promise<{
  theme: string;
  autoConnectUsb: boolean;
  defaultScaleMode: ScaleMode;
  audioForwarding: boolean;
  audioMuted: boolean;
  audioVolume: number;
  audioOutputDevice: string;
  maxBitrateKbps: number;
}> {
  return page.evaluate(() => {
    const raw = window.__TAURI_MOCK__.settingsState;
    return {
      theme: JSON.parse(raw.theme_preference),
      autoConnectUsb: JSON.parse(raw.auto_connect_usb),
      defaultScaleMode: JSON.parse(raw.default_scale_mode),
      audioForwarding: JSON.parse(raw.audio_forwarding),
      audioMuted: JSON.parse(raw.audio_muted),
      audioVolume: JSON.parse(raw.audio_volume),
      audioOutputDevice: JSON.parse(raw.audio_output_device),
      maxBitrateKbps: JSON.parse(raw.max_bitrate_kbps),
    };
  });
}
