import { create } from "zustand";
import { toast } from "sonner";
import { invoke } from "@/lib/ipc";
import {
  DEFAULT_APP_SETTINGS,
  SAFE_CAPABILITIES,
  SETTING_KEYS,
  clampAudioVolume,
  clampMaxBitrateKbps,
  parseWireCapabilities,
  parseWireSettings,
} from "@/lib/ipcFixture";
import type { AppSettings, BackendCapabilities, ThemeMode } from "@/types/settings";

const LEGACY_STORAGE_KEYS = [
  "openmirror-settings",
  "openmirror-continuity",
  "openmirror-ios-dev-checklist",
] as const;

function purgeLegacyLocalStorage(): void {
  if (typeof window === "undefined") return;
  try {
    for (const key of LEGACY_STORAGE_KEYS) {
      window.localStorage.removeItem(key);
    }
  } catch {
    // Ignore storage access errors in restricted webviews.
  }
}

async function fetchAppSettingsWithRetry() {
  for (let attempt = 0; attempt < 5; attempt++) {
    try {
      return await invoke("get_app_settings");
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (!msg.includes("not initialized") || attempt === 4) {
        throw err;
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }
  return null;
}

interface SettingsStore extends AppSettings {
  capabilities: BackendCapabilities;
  hydrated: boolean;
  hydrate: () => Promise<void>;
  setTheme: (theme: ThemeMode) => void;
  setAutoConnectUsb: (enabled: boolean) => void;
  setAutoConnectLan: (enabled: boolean) => void;
  setUsbFallbackToLan: (enabled: boolean) => void;
  setRequireSas: (enabled: boolean) => void;
  setDefaultScaleMode: (mode: AppSettings["defaultScaleMode"]) => void;
  setDefaultCodec: (codec: AppSettings["defaultCodec"]) => void;
  setAudioForwarding: (enabled: boolean) => void;
  setAudioMuted: (muted: boolean) => void;
  setAudioVolume: (volume: number) => void;
  setAudioOutputDevice: (device: string) => void;
  setMaxBitrateKbps: (kbps: number) => void;
  setClipboardSync: (enabled: boolean) => void;
  setClipboardPaused: (paused: boolean) => void;
  setNotificationMirroring: (enabled: boolean) => void;
  setDragDropTransfer: (enabled: boolean) => void;
  setIosDeveloperModeControl: (enabled: boolean) => void;
}

type PersistedSettingKey = (typeof SETTING_KEYS)[number];

function persistSqlSetting(
  key: PersistedSettingKey,
  value: string | boolean | number,
  rollback: () => void,
): void {
  void invoke("set_app_setting", {
    key,
    value: JSON.stringify(value),
  }).catch((err) => {
    console.error(`set_app_setting(${key}):`, err);
    rollback();
    toast.error("Couldn't save setting");
  });
}

function persistField<K extends keyof AppSettings>(
  set: (partial: Partial<SettingsStore>) => void,
  get: () => SettingsStore,
  field: K,
  wireKey: PersistedSettingKey,
  value: AppSettings[K],
  requires?: keyof BackendCapabilities,
): void {
  if (requires && !get().capabilities[requires]) return;
  const prev = get()[field];
  set({ [field]: value } as Partial<SettingsStore>);
  persistSqlSetting(wireKey, value as string | boolean | number, () =>
    set({ [field]: prev } as Partial<SettingsStore>),
  );
}

export const useSettingsStore = create<SettingsStore>()((set, get) => ({
  ...DEFAULT_APP_SETTINGS,
  capabilities: { ...SAFE_CAPABILITIES },
  hydrated: false,

  hydrate: async () => {
    purgeLegacyLocalStorage();
    const [capsResult, settingsResult] = await Promise.allSettled([
      invoke("get_capabilities"),
      fetchAppSettingsWithRetry(),
    ]);

    const nextCapabilities: BackendCapabilities =
      capsResult.status === "fulfilled"
        ? parseWireCapabilities(capsResult.value)
        : { ...SAFE_CAPABILITIES };

    if (capsResult.status === "rejected") {
      console.warn("get_capabilities failed; defaulting to safe off:", capsResult.reason);
    }

    if (settingsResult.status === "fulfilled" && settingsResult.value) {
      set({
        ...parseWireSettings(settingsResult.value),
        capabilities: nextCapabilities,
        hydrated: true,
      });
    } else {
      if (settingsResult.status === "rejected") {
        console.warn("get_app_settings failed; using safe defaults:", settingsResult.reason);
      }
      set({
        ...DEFAULT_APP_SETTINGS,
        capabilities: nextCapabilities,
        hydrated: true,
      });
    }
  },

  setTheme: (theme) =>
    persistField(set, get, "theme", "theme_preference", theme),
  setAutoConnectUsb: (enabled) =>
    persistField(set, get, "autoConnectUsb", "auto_connect_usb", enabled),
  setAutoConnectLan: (enabled) =>
    persistField(set, get, "autoConnectLan", "auto_connect_lan", enabled, "lan"),
  setUsbFallbackToLan: (enabled) =>
    persistField(set, get, "usbFallbackToLan", "usb_fallback_to_lan", enabled, "lan"),
  // Locked always-on to match unconditional backend SAS gate.
  setRequireSas: () => set({ requireSasVerification: true }),
  setDefaultScaleMode: (mode) =>
    persistField(set, get, "defaultScaleMode", "default_scale_mode", mode),
  // Only H.264 is implemented until codec negotiation lands.
  setDefaultCodec: () => set({ defaultCodec: "h264" }),
  setAudioForwarding: (enabled) =>
    persistField(set, get, "audioForwarding", "audio_forwarding", enabled, "audio"),
  setAudioMuted: (muted) =>
    persistField(set, get, "audioMuted", "audio_muted", muted, "audio"),
  setAudioVolume: (volume) =>
    persistField(
      set,
      get,
      "audioVolume",
      "audio_volume",
      clampAudioVolume(volume),
      "audio",
    ),
  setAudioOutputDevice: (device) =>
    persistField(
      set,
      get,
      "audioOutputDevice",
      "audio_output_device",
      device,
      "audio",
    ),
  setMaxBitrateKbps: (kbps) =>
    persistField(
      set,
      get,
      "maxBitrateKbps",
      "max_bitrate_kbps",
      clampMaxBitrateKbps(kbps),
    ),
  setClipboardSync: (enabled) =>
    persistField(set, get, "clipboardSync", "clipboard_sync", enabled, "clipboardSync"),
  setClipboardPaused: (paused) =>
    persistField(
      set,
      get,
      "clipboardPaused",
      "clipboard_paused",
      paused,
      "clipboardSync",
    ),
  setNotificationMirroring: (enabled) =>
    persistField(
      set,
      get,
      "notificationMirroring",
      "notification_mirroring",
      enabled,
      "notifications",
    ),
  setDragDropTransfer: (enabled) =>
    persistField(
      set,
      get,
      "dragDropTransfer",
      "drag_drop_transfer",
      enabled,
      "fileTransfer",
    ),
  setIosDeveloperModeControl: (enabled) => {
    if (!get().capabilities.iosControl) return;
    set({ iosDeveloperModeControl: enabled });
  },
}));
