import { create } from "zustand";
import { toast } from "sonner";
import { invoke } from "@/lib/ipc";
import type { AppSettings, BackendCapabilities, ThemeMode } from "@/types/settings";

const LEGACY_STORAGE_KEYS = [
  "openmirror-settings",
  "openmirror-continuity",
  "openmirror-ios-dev-checklist",
] as const;

const DEFAULT_CAPABILITIES: BackendCapabilities = {
  lan: false,
  audio: false,
  clipboardSync: false,
  notifications: false,
  fileTransfer: false,
  iosControl: false,
  rotate: false,
  nativeSurface: false,
};

function isThemeMode(value: string): value is ThemeMode {
  return value === "system" || value === "light" || value === "dark";
}

function isScaleMode(value: string): value is AppSettings["defaultScaleMode"] {
  return value === "fit" || value === "native" || value === "integer";
}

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

type PersistedSettingKey =
  | "theme_preference"
  | "auto_connect_usb"
  | "default_scale_mode"
  | "auto_connect_lan"
  | "usb_fallback_to_lan"
  | "clipboard_sync"
  | "clipboard_paused"
  | "notification_mirroring"
  | "drag_drop_transfer"
  | "audio_forwarding"
  | "audio_muted"
  | "audio_volume"
  | "audio_output_device"
  | "max_bitrate_kbps";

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

export const useSettingsStore = create<SettingsStore>()((set, get) => ({
  theme: "system",
  autoConnectUsb: true,
  autoConnectLan: false,
  usbFallbackToLan: false,
  // Backend enforces SAS verification unconditionally on all input commands.
  requireSasVerification: true,
  defaultScaleMode: "fit",
  defaultCodec: "h264",
  maxBitrateKbps: 16000,
  audioForwarding: false,
  audioMuted: false,
  audioVolume: 80,
  audioOutputDevice: "",
  clipboardSync: false,
  clipboardPaused: true,
  notificationMirroring: false,
  dragDropTransfer: false,
  iosDeveloperModeControl: false,

  capabilities: { ...DEFAULT_CAPABILITIES },
  hydrated: false,

  hydrate: async () => {
    purgeLegacyLocalStorage();
    const [capsResult, settingsResult] = await Promise.allSettled([
      invoke("get_capabilities"),
      fetchAppSettingsWithRetry(),
    ]);

    const nextCapabilities: BackendCapabilities =
      capsResult.status === "fulfilled"
        ? {
            lan: !!capsResult.value.lan,
            audio: !!capsResult.value.audio,
            clipboardSync: !!capsResult.value.clipboard_sync,
            notifications: !!capsResult.value.notifications,
            fileTransfer: !!capsResult.value.file_transfer,
            iosControl: !!capsResult.value.ios_control,
            rotate: !!capsResult.value.rotate,
            nativeSurface: !!capsResult.value.native_surface,
          }
        : { ...DEFAULT_CAPABILITIES };

    if (capsResult.status === "rejected") {
      console.warn("get_capabilities failed; defaulting to safe off:", capsResult.reason);
    }

    if (settingsResult.status === "fulfilled" && settingsResult.value) {
      const s = settingsResult.value;
      set({
        theme: isThemeMode(s.theme_preference) ? s.theme_preference : "system",
        autoConnectUsb:
          typeof s.auto_connect_usb === "boolean" ? s.auto_connect_usb : true,
        defaultScaleMode: isScaleMode(s.default_scale_mode)
          ? s.default_scale_mode
          : "fit",
        autoConnectLan:
          typeof s.auto_connect_lan === "boolean" ? s.auto_connect_lan : false,
        usbFallbackToLan:
          typeof s.usb_fallback_to_lan === "boolean" ? s.usb_fallback_to_lan : false,
        clipboardSync:
          typeof s.clipboard_sync === "boolean" ? s.clipboard_sync : false,
        clipboardPaused:
          typeof s.clipboard_paused === "boolean" ? s.clipboard_paused : true,
        notificationMirroring:
          typeof s.notification_mirroring === "boolean"
            ? s.notification_mirroring
            : false,
        dragDropTransfer:
          typeof s.drag_drop_transfer === "boolean" ? s.drag_drop_transfer : false,
        audioForwarding:
          typeof s.audio_forwarding === "boolean" ? s.audio_forwarding : false,
        audioMuted: typeof s.audio_muted === "boolean" ? s.audio_muted : false,
        audioVolume:
          typeof s.audio_volume === "number"
            ? Math.max(0, Math.min(100, Math.round(s.audio_volume)))
            : 80,
        audioOutputDevice:
          typeof s.audio_output_device === "string" ? s.audio_output_device : "",
        maxBitrateKbps:
          typeof s.max_bitrate_kbps === "number"
            ? Math.max(1000, Math.min(25000, Math.round(s.max_bitrate_kbps)))
            : 16000,
        requireSasVerification: true,
        capabilities: nextCapabilities,
        hydrated: true,
      });
    } else {
      if (settingsResult.status === "rejected") {
        console.warn("get_app_settings failed; using safe defaults:", settingsResult.reason);
      }
      set({
        requireSasVerification: true,
        capabilities: nextCapabilities,
        hydrated: true,
      });
    }
  },

  setTheme: (theme) => {
    const prev = get().theme;
    set({ theme });
    persistSqlSetting("theme_preference", theme, () => set({ theme: prev }));
  },
  setAutoConnectUsb: (enabled) => {
    const prev = get().autoConnectUsb;
    set({ autoConnectUsb: enabled });
    persistSqlSetting("auto_connect_usb", enabled, () =>
      set({ autoConnectUsb: prev }),
    );
  },
  setAutoConnectLan: (enabled) => {
    if (!get().capabilities.lan) return;
    const prev = get().autoConnectLan;
    set({ autoConnectLan: enabled });
    persistSqlSetting("auto_connect_lan", enabled, () =>
      set({ autoConnectLan: prev }),
    );
  },
  setUsbFallbackToLan: (enabled) => {
    if (!get().capabilities.lan) return;
    const prev = get().usbFallbackToLan;
    set({ usbFallbackToLan: enabled });
    persistSqlSetting("usb_fallback_to_lan", enabled, () =>
      set({ usbFallbackToLan: prev }),
    );
  },
  // Locked always-on to match unconditional backend SAS gate.
  setRequireSas: () => set({ requireSasVerification: true }),
  setDefaultScaleMode: (mode) => {
    const prev = get().defaultScaleMode;
    set({ defaultScaleMode: mode });
    persistSqlSetting("default_scale_mode", mode, () =>
      set({ defaultScaleMode: prev }),
    );
  },
  // Only H.264 is implemented until codec negotiation lands.
  setDefaultCodec: () => set({ defaultCodec: "h264" }),
  setAudioForwarding: (enabled) => {
    if (!get().capabilities.audio) return;
    const prev = get().audioForwarding;
    set({ audioForwarding: enabled });
    persistSqlSetting("audio_forwarding", enabled, () =>
      set({ audioForwarding: prev }),
    );
  },
  setAudioMuted: (muted) => {
    if (!get().capabilities.audio) return;
    const prev = get().audioMuted;
    set({ audioMuted: muted });
    persistSqlSetting("audio_muted", muted, () =>
      set({ audioMuted: prev }),
    );
  },
  setAudioVolume: (volume) => {
    if (!get().capabilities.audio) return;
    const prev = get().audioVolume;
    const next = Math.max(0, Math.min(100, Math.round(volume)));
    set({ audioVolume: next });
    persistSqlSetting("audio_volume", next, () =>
      set({ audioVolume: prev }),
    );
  },
  setAudioOutputDevice: (device) => {
    if (!get().capabilities.audio) return;
    const prev = get().audioOutputDevice;
    set({ audioOutputDevice: device });
    persistSqlSetting("audio_output_device", device, () =>
      set({ audioOutputDevice: prev }),
    );
  },
  setMaxBitrateKbps: (kbps) => {
    const prev = get().maxBitrateKbps;
    const next = Math.max(1000, Math.min(25000, Math.round(kbps)));
    set({ maxBitrateKbps: next });
    persistSqlSetting("max_bitrate_kbps", next, () =>
      set({ maxBitrateKbps: prev }),
    );
  },
  setClipboardSync: (enabled) => {
    if (!get().capabilities.clipboardSync) return;
    const prev = get().clipboardSync;
    set({ clipboardSync: enabled });
    persistSqlSetting("clipboard_sync", enabled, () =>
      set({ clipboardSync: prev }),
    );
  },
  setClipboardPaused: (paused) => {
    if (!get().capabilities.clipboardSync) return;
    const prev = get().clipboardPaused;
    set({ clipboardPaused: paused });
    persistSqlSetting("clipboard_paused", paused, () =>
      set({ clipboardPaused: prev }),
    );
  },
  setNotificationMirroring: (enabled) => {
    if (!get().capabilities.notifications) return;
    const prev = get().notificationMirroring;
    set({ notificationMirroring: enabled });
    persistSqlSetting("notification_mirroring", enabled, () =>
      set({ notificationMirroring: prev }),
    );
  },
  setDragDropTransfer: (enabled) => {
    if (!get().capabilities.fileTransfer) return;
    const prev = get().dragDropTransfer;
    set({ dragDropTransfer: enabled });
    persistSqlSetting("drag_drop_transfer", enabled, () =>
      set({ dragDropTransfer: prev }),
    );
  },
  setIosDeveloperModeControl: (enabled) => {
    if (!get().capabilities.iosControl) return;
    set({ iosDeveloperModeControl: enabled });
  },
}));
