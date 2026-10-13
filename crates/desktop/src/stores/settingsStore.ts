import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { AppSettings, ThemeMode } from "@/types/settings";

interface SettingsStore extends AppSettings {
  setTheme: (theme: ThemeMode) => void;
  setAutoConnectUsb: (enabled: boolean) => void;
  setWifiDiscovery: (enabled: boolean) => void;
  setRequireSas: (enabled: boolean) => void;
  setDefaultScaleMode: (mode: AppSettings["defaultScaleMode"]) => void;
  setDefaultCodec: (codec: AppSettings["defaultCodec"]) => void;
}

export const useSettingsStore = create<SettingsStore>()(
  persist(
    (set) => ({
      theme: "system",
      autoConnectUsb: true,
      wifiDiscoveryEnabled: true,
      requireSasVerification: true,
      defaultScaleMode: "fit",
      defaultCodec: "h264",
      maxBitrateKbps: 20000,

      setTheme: (theme) => set({ theme }),
      setAutoConnectUsb: (enabled) => set({ autoConnectUsb: enabled }),
      setWifiDiscovery: (enabled) => set({ wifiDiscoveryEnabled: enabled }),
      setRequireSas: (enabled) => set({ requireSasVerification: enabled }),
      setDefaultScaleMode: (mode) => set({ defaultScaleMode: mode }),
      setDefaultCodec: (codec) => set({ defaultCodec: codec }),
    }),
    {
      name: "openmirror-settings",
      // Privacy flags moved to SQLite (single source) — strip the stale
      // localStorage copy that upgraded installs still carry, instead of
      // persist's default merge re-reading it forever (privacy reviewer
      // 💭7; nothing reads it, but it must not linger as a second copy).
      merge: (persisted, current) => {
        const { controlEventsLogging: _stale, ...rest } = (persisted ??
          {}) as Record<string, unknown>;
        return { ...current, ...rest } as SettingsStore;
      },
    },
  ),
);
