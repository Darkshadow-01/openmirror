import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useDeviceStore } from "@/stores/deviceStore";
import { useSettingsStore } from "@/stores/settingsStore";
import type { AdbDevice } from "@/types/device";

interface WifiDeviceEvent {
  name: string;
  hostname: string;
  port: number;
  addresses: string[];
}

interface IosDeviceInfo {
  device_id: number;
  serial: string;
  product_id: number;
}

export function useDeviceDiscovery() {
  const { setDevices, addWifiDevice, removeWifiDevice, setPolling, setError, devices } = useDeviceStore();
  const { settings } = useSettingsStore();
  const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null);
  const knownDevicesRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    let cancelled = false;

    // Auto-start WiFi discovery if enabled in settings
    if (settings.wifiDiscoveryEnabled) {
      invoke("start_wifi_discovery").catch((e) =>
        console.error("[wifi] failed to start discovery:", e)
      );
    }

    async function poll() {
      setPolling(true);
      try {
        const [adbDevices, iosDevices]: [AdbDevice[], IosDeviceInfo[]] = await Promise.all([
          invoke("list_devices"),
          invoke("list_ios_devices").catch(() => []), // iOS may not be available
        ]);
        if (cancelled) return;

        const newDevices = [
          ...adbDevices.map((d: AdbDevice) => ({
            id: d.serial,
            serial: d.serial,
            platform: "android" as const,
            displayName: null,
            model: null,
            manufacturer: null,
            osVersion: null,
            transport: "usb" as const,
            status: "available" as const,
            lastSeenAt: Date.now(),
            trusted: false,
          })),
          ...iosDevices.map((d: IosDeviceInfo) => ({
            id: d.serial,
            serial: d.serial,
            platform: "ios" as const,
            displayName: null,
            model: null,
            manufacturer: "Apple",
            osVersion: null,
            transport: "usb" as const,
            status: "available" as const,
            lastSeenAt: Date.now(),
            trusted: false,
          })),
        ];

        // Auto-connect to new devices if enabled
        if (settings.autoConnectUsb && newDevices.length > 0) {
          for (const device of newDevices) {
            if (!knownDevicesRef.current.has(device.serial)) {
              // New device detected, auto-connect
              console.log(`[auto-connect] New device detected: ${device.serial}`);
              knownDevicesRef.current.add(device.serial);
              // Trigger connection via navigate or event
              window.dispatchEvent(new CustomEvent("auto-connect", { detail: device }));
            }
          }
        }

        // Track current devices for next poll
        knownDevicesRef.current = new Set(newDevices.map(d => d.serial));

        setDevices(newDevices);
      } catch (e) {
        if (!cancelled) setError(String(e));
      } finally {
        if (!cancelled) setPolling(false);
      }
    }

    poll();
    intervalRef.current = setInterval(poll, 500);

    const unlistenFound = listen<WifiDeviceEvent>("wifi:device-found", (e) => {
      if (!cancelled) {
        addWifiDevice(e.payload);
      }
    });

    const unlistenLost = listen<string>("wifi:device-lost", (e) => {
      if (!cancelled) {
        removeWifiDevice(e.payload);
      }
    });

    return () => {
      cancelled = true;
      if (intervalRef.current) clearInterval(intervalRef.current);
      unlistenFound.then((f) => f());
      unlistenLost.then((f) => f());
      // Stop WiFi discovery on unmount
      if (settings.wifiDiscoveryEnabled) {
        invoke("stop_wifi_discovery").catch((e) =>
          console.error("[wifi] failed to stop discovery:", e)
        );
      }
    };
  // ponytail: settings.wifiDiscoveryEnabled read inside effect body, no need to re-run
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
}
