import { create } from "zustand";
import type { Device } from "@/types/device";

interface DeviceStore {
  devices: Device[];
  polling: boolean;
  error: string | null;
  setDevices: (devices: Device[]) => void;
  setPolling: (polling: boolean) => void;
  setError: (error: string | null) => void;
  updateDeviceStatus: (serial: string, status: Device["status"]) => void;
}

export const useDeviceStore = create<DeviceStore>((set) => ({
  devices: [],
  polling: false,
  error: null,
  setDevices: (devices) => set({ devices, error: null }),
  setPolling: (polling) => set({ polling }),
  setError: (error) => set({ error }),
  updateDeviceStatus: (serial, status) =>
    set((state) => ({
      devices: state.devices.map((d) =>
        d.serial === serial ? { ...d, status } : d,
      ),
    })),
}));
