import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { AppSettings, ThemeMode } from "@/types/settings";

interface SettingsStore extends AppSettings {
  setTheme: (theme: ThemeMode) => void;
  setAutoConnectUsb: (enabled: boolean) => void;
  setRequireSas: (enabled: boolean) => void;
  setDefaultScaleMode: (mode: AppSettings["defaultScaleMode"]) => void;
  setDefaultCodec: (codec: AppSettings["defaultCodec"]) => void;
}

export const useSettingsStore = create<SettingsStore>()(
  persist(
    (set) => ({
      theme: "system",
      autoConnectUsb: true,
      requireSasVerification: true,
      defaultScaleMode: "fit",
      defaultCodec: "h264",
      maxBitrateKbps: 20000,

      setTheme: (theme) => set({ theme }),
      setAutoConnectUsb: (enabled) => set({ autoConnectUsb: enabled }),
      setRequireSas: (enabled) => set({ requireSasVerification: enabled }),
      setDefaultScaleMode: (mode) => set({ defaultScaleMode: mode }),
      setDefaultCodec: (codec) => set({ defaultCodec: codec }),
    }),
    { name: "openmirror-settings" },
  ),
);
