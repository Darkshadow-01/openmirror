import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useDeviceStore } from "@/stores/deviceStore";
import type { AdbDevice } from "@/types/device";

interface WifiDeviceEvent {
  name: string;
  hostname: string;
  port: number;
  addresses: string[];
}

export function useDeviceDiscovery() {
  const { setDevices, addWifiDevice, removeWifiDevice, setPolling, setError } = useDeviceStore();
  const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null);

  useEffect(() => {
    let cancelled = false;

    async function poll() {
      setPolling(true);
      try {
        const adbDevices: AdbDevice[] = await invoke("list_devices");
        if (cancelled) return;

        setDevices(
          adbDevices.map((d: AdbDevice) => ({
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
        );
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
    };
  }, []);
}
