import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { AppSettings, ThemeMode } from "@/types/settings";

interface SettingsStore extends AppSettings {
  setTheme: (theme: ThemeMode) => void;
  setAutoConnectUsb: (enabled: boolean) => void;
  setWifiDiscovery: (enabled: boolean) => void;
  setRequireSas: (enabled: boolean) => void;
  setDefaultScaleMode: (mode: AppSettings["defaultScaleMode"]) => void;
}

export const useSettingsStore = create<SettingsStore>()(
  persist(
    (set) => ({
      theme: "system",
      autoConnectUsb: true,
      wifiDiscoveryEnabled: true,
      requireSasVerification: false,
      defaultScaleMode: "fit",
      defaultCodec: "h264",
      maxBitrateKbps: 20000,
      controlEventsLogging: false,

      setTheme: (theme) => set({ theme }),
      setAutoConnectUsb: (enabled) => set({ autoConnectUsb: enabled }),
      setWifiDiscovery: (enabled) => set({ wifiDiscoveryEnabled: enabled }),
      setRequireSas: (enabled) => set({ requireSasVerification: enabled }),
      setDefaultScaleMode: (mode) => set({ defaultScaleMode: mode }),
    }),
    { name: "openmirror-settings" },
  ),
);
