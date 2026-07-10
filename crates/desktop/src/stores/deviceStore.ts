import { create } from "zustand";
import type { Device } from "@/types/device";

interface WifiDeviceInfo {
  name: string;
  hostname: string;
  port: number;
  addresses: string[];
}

interface DeviceStore {
  devices: Device[];
  polling: boolean;
  error: string | null;
  lastUsbDevices: string[];
  setDevices: (devices: Device[]) => void;
  addWifiDevice: (device: WifiDeviceInfo) => void;
  removeWifiDevice: (name: string) => void;
  setPolling: (polling: boolean) => void;
  setError: (error: string | null) => void;
  updateDeviceStatus: (serial: string, status: Device["status"]) => void;
}

export const useDeviceStore = create<DeviceStore>((set, get) => ({
  devices: [],
  polling: false,
  error: null,
  lastUsbDevices: [],
  setDevices: (devices) => {
    const state = get();
    const usbSerials = devices.map((d) => d.serial);
    const prevUsb = new Set(state.lastUsbDevices);

    const merged = devices.map((usbDevice) => {
      const existingWifi = state.devices.find(
        (d) => d.serial === usbDevice.serial && d.transport === "wifi"
      );
      if (existingWifi) {
        return { ...usbDevice, status: "available" as const };
      }
      return usbDevice;
    });

    const wifiOnly = state.devices.filter(
      (d) => d.transport === "wifi" && !usbSerials.includes(d.serial)
    );

    // Auto-fallback: detect USB disconnect and check for WiFi availability
    const disconnectedUsb = [...prevUsb].filter((s) => !usbSerials.includes(s));
    if (disconnectedUsb.length > 0) {
      for (const serial of disconnectedUsb) {
        const wifiAvailable = wifiOnly.find((d) => d.serial === serial);
        if (wifiAvailable) {
          console.log(`[auto-fallback] USB device ${serial} disconnected, WiFi available`);
        }
      }
    }

    set({ devices: [...merged, ...wifiOnly], error: null, lastUsbDevices: usbSerials });
  },
  addWifiDevice: (wifiDevice) => {
    const state = get();
    const existing = state.devices.find(
      (d) => d.serial === wifiDevice.name && d.transport === "wifi"
    );
    if (existing) return;

    const usbDuplicate = state.devices.find(
      (d) => d.serial === wifiDevice.name && d.transport === "usb"
    );
    if (usbDuplicate) return;

    const newDevice: Device = {
      id: `wifi-${wifiDevice.name}`,
      serial: wifiDevice.name,
      platform: "android",
      displayName: wifiDevice.name,
      model: null,
      manufacturer: null,
      osVersion: null,
      transport: "wifi",
      status: "available",
      lastSeenAt: Date.now(),
      trusted: false,
    };

    set({ devices: [...state.devices, newDevice] });
  },
  removeWifiDevice: (name) => {
    set((state) => ({
      devices: state.devices.filter(
        (d) => !(d.serial === name && d.transport === "wifi")
      ),
    }));
  },
  setPolling: (polling) => set({ polling }),
  setError: (error) => set({ error }),
  updateDeviceStatus: (serial, status) =>
    set((state) => ({
      devices: state.devices.map((d) =>
        d.serial === serial ? { ...d, status } : d,
      ),
    })),
}));
