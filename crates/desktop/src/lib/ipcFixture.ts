// Single IPC fixture shared by the settings store, browser preview shim and
// Playwright mock. Wire defaults mirror Rust `AppSettingsValues::default()`
// (crates/core/src/storage/settings.rs) and `CapabilitiesPayload::current()`
// (crates/desktop/src/commands/settings.rs).

import type { AppSettingsValues, CapabilitiesPayload, DiagnosticsReport } from "../bindings";
import type { AppSettings, BackendCapabilities, ThemeMode } from "../types/settings";

export const SETTING_KEYS = [
  "theme_preference",
  "auto_connect_usb",
  "default_scale_mode",
  "auto_connect_lan",
  "usb_fallback_to_lan",
  "clipboard_sync",
  "clipboard_paused",
  "notification_mirroring",
  "drag_drop_transfer",
  "audio_forwarding",
  "audio_muted",
  "audio_volume",
  "audio_output_device",
  "max_bitrate_kbps",
] as const;

export type SettingKey = (typeof SETTING_KEYS)[number];

export const DEFAULT_WIRE_SETTINGS: AppSettingsValues = {
  theme_preference: "system",
  auto_connect_usb: true,
  default_scale_mode: "fit",
  auto_connect_lan: false,
  usb_fallback_to_lan: false,
  clipboard_sync: false,
  clipboard_paused: true,
  notification_mirroring: false,
  drag_drop_transfer: false,
  audio_forwarding: false,
  audio_muted: false,
  audio_volume: 80,
  audio_output_device: "",
  max_bitrate_kbps: 16000,
};

export const DEFAULT_SETTINGS_STATE: Record<SettingKey, string> = Object.fromEntries(
  SETTING_KEYS.map((key) => [key, JSON.stringify(DEFAULT_WIRE_SETTINGS[key])]),
) as Record<SettingKey, string>;

export const BACKEND_CAPABILITIES_WIRE: CapabilitiesPayload = {
  lan: true,
  audio: true,
  video: true,
  clipboard_sync: true,
  notifications: true,
  file_transfer: true,
  control: true,
  ios_control: false,
  rotate: false,
};

export const SAFE_CAPABILITIES: BackendCapabilities = {
  lan: false,
  audio: false,
  video: false,
  clipboardSync: false,
  notifications: false,
  fileTransfer: false,
  control: false,
  iosControl: false,
  rotate: false,
};

/** Browser-preview/mock fallback when no live session facts exist. */
export const DEFAULT_DIAGNOSTICS_REPORT: DiagnosticsReport = {
  version: 1,
  session: {
    connected: false,
    transport: null,
    port: null,
    route: null,
    key_epoch: null,
    sas_verified: null,
    rtt_ms: null,
    abr_bitrate_kbps: null,
    last_error: null,
  },
  checks: [
    { id: "adb", status: "unavailable", summary: "ADB is not available in this preview.", hint: null },
    { id: "keychain", status: "unavailable", summary: "Keychain is not available in this preview.", hint: null },
    { id: "mdns", status: "unavailable", summary: "mDNS is not available in this preview.", hint: null },
    { id: "lan_reachability", status: "unavailable", summary: "LAN reachability is not available in this preview.", hint: null },
    { id: "listening_port", status: "unavailable", summary: "Listening port is not available in this preview.", hint: null },
    { id: "firewall", status: "unavailable", summary: "Firewall status is not available in this preview.", hint: null },
    { id: "trust_pin", status: "unavailable", summary: "Trust pin check is not available in this preview.", hint: null },
  ],
};

export const AUDIO_VOLUME_RANGE = { min: 0, max: 100 } as const;
export const MAX_BITRATE_RANGE = { min: 1000, max: 25000 } as const;

export const DEFAULT_APP_SETTINGS: AppSettings = {
  theme: DEFAULT_WIRE_SETTINGS.theme_preference as ThemeMode,
  autoConnectUsb: DEFAULT_WIRE_SETTINGS.auto_connect_usb,
  autoConnectLan: DEFAULT_WIRE_SETTINGS.auto_connect_lan,
  usbFallbackToLan: DEFAULT_WIRE_SETTINGS.usb_fallback_to_lan,
  requireSasVerification: true,
  defaultScaleMode: DEFAULT_WIRE_SETTINGS.default_scale_mode as AppSettings["defaultScaleMode"],
  defaultCodec: "h264",
  maxBitrateKbps: DEFAULT_WIRE_SETTINGS.max_bitrate_kbps,
  audioForwarding: DEFAULT_WIRE_SETTINGS.audio_forwarding,
  audioMuted: DEFAULT_WIRE_SETTINGS.audio_muted,
  audioVolume: DEFAULT_WIRE_SETTINGS.audio_volume,
  audioOutputDevice: DEFAULT_WIRE_SETTINGS.audio_output_device,
  clipboardSync: DEFAULT_WIRE_SETTINGS.clipboard_sync,
  clipboardPaused: DEFAULT_WIRE_SETTINGS.clipboard_paused,
  notificationMirroring: DEFAULT_WIRE_SETTINGS.notification_mirroring,
  dragDropTransfer: DEFAULT_WIRE_SETTINGS.drag_drop_transfer,
  iosDeveloperModeControl: false,
};

function isThemeMode(value: string): value is ThemeMode {
  return value === "system" || value === "light" || value === "dark";
}

function isScaleMode(value: string): value is AppSettings["defaultScaleMode"] {
  return value === "fit" || value === "native" || value === "integer";
}

function clampRound(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, Math.round(value)));
}

export function clampAudioVolume(volume: number): number {
  return clampRound(volume, AUDIO_VOLUME_RANGE.min, AUDIO_VOLUME_RANGE.max);
}

export function clampMaxBitrateKbps(kbps: number): number {
  return clampRound(kbps, MAX_BITRATE_RANGE.min, MAX_BITRATE_RANGE.max);
}

export function parseWireSettings(raw: Partial<AppSettingsValues>): AppSettings {
  const defaults = DEFAULT_APP_SETTINGS;
  return {
    theme:
      typeof raw.theme_preference === "string" && isThemeMode(raw.theme_preference)
        ? raw.theme_preference
        : defaults.theme,
    autoConnectUsb:
      typeof raw.auto_connect_usb === "boolean"
        ? raw.auto_connect_usb
        : defaults.autoConnectUsb,
    autoConnectLan:
      typeof raw.auto_connect_lan === "boolean"
        ? raw.auto_connect_lan
        : defaults.autoConnectLan,
    usbFallbackToLan:
      typeof raw.usb_fallback_to_lan === "boolean"
        ? raw.usb_fallback_to_lan
        : defaults.usbFallbackToLan,
    requireSasVerification: true,
    defaultScaleMode:
      typeof raw.default_scale_mode === "string" && isScaleMode(raw.default_scale_mode)
        ? raw.default_scale_mode
        : defaults.defaultScaleMode,
    defaultCodec: "h264",
    maxBitrateKbps:
      typeof raw.max_bitrate_kbps === "number"
        ? clampMaxBitrateKbps(raw.max_bitrate_kbps)
        : defaults.maxBitrateKbps,
    audioForwarding:
      typeof raw.audio_forwarding === "boolean"
        ? raw.audio_forwarding
        : defaults.audioForwarding,
    audioMuted:
      typeof raw.audio_muted === "boolean" ? raw.audio_muted : defaults.audioMuted,
    audioVolume:
      typeof raw.audio_volume === "number"
        ? clampAudioVolume(raw.audio_volume)
        : defaults.audioVolume,
    audioOutputDevice:
      typeof raw.audio_output_device === "string"
        ? raw.audio_output_device
        : defaults.audioOutputDevice,
    clipboardSync:
      typeof raw.clipboard_sync === "boolean"
        ? raw.clipboard_sync
        : defaults.clipboardSync,
    clipboardPaused:
      typeof raw.clipboard_paused === "boolean"
        ? raw.clipboard_paused
        : defaults.clipboardPaused,
    notificationMirroring:
      typeof raw.notification_mirroring === "boolean"
        ? raw.notification_mirroring
        : defaults.notificationMirroring,
    dragDropTransfer:
      typeof raw.drag_drop_transfer === "boolean"
        ? raw.drag_drop_transfer
        : defaults.dragDropTransfer,
    iosDeveloperModeControl: false,
  };
}

export function parseWireCapabilities(
  raw: Partial<CapabilitiesPayload>,
): BackendCapabilities {
  return {
    lan: !!raw.lan,
    audio: !!raw.audio,
    video: !!raw.video,
    clipboardSync: !!raw.clipboard_sync,
    notifications: !!raw.notifications,
    fileTransfer: !!raw.file_transfer,
    control: !!raw.control,
    iosControl: !!raw.ios_control,
    rotate: !!raw.rotate,
  };
}

/** Decode the mock/shim's JSON-string settings state into the Rust IPC payload. */
export function settingsPayloadFromState(
  state: Record<string, string>,
): AppSettingsValues {
  const parse = <K extends SettingKey>(key: K): AppSettingsValues[K] =>
    JSON.parse(state[key] ?? JSON.stringify(DEFAULT_WIRE_SETTINGS[key]));
  return {
    theme_preference: parse("theme_preference"),
    auto_connect_usb: parse("auto_connect_usb"),
    default_scale_mode: parse("default_scale_mode"),
    auto_connect_lan: parse("auto_connect_lan"),
    usb_fallback_to_lan: parse("usb_fallback_to_lan"),
    clipboard_sync: parse("clipboard_sync"),
    clipboard_paused: parse("clipboard_paused"),
    notification_mirroring: parse("notification_mirroring"),
    drag_drop_transfer: parse("drag_drop_transfer"),
    audio_forwarding: parse("audio_forwarding"),
    audio_muted: parse("audio_muted"),
    audio_volume: parse("audio_volume"),
    audio_output_device: parse("audio_output_device"),
    max_bitrate_kbps: parse("max_bitrate_kbps"),
  };
}
