import { useEffect, useRef } from "react";
import { invoke } from "../lib/ipc";
import { useDeviceStore } from "@/stores/deviceStore";
import { useSettingsStore } from "@/stores/settingsStore";
import type { AdbDevice } from "@/types/device";

/** Auto-connect candidate handed to the caller on first sighting. */
export interface AutoConnectCandidate {
  serial: string;
  platform: "android" | "ios";
}

// First-sighting state lives at module scope so it survives remounts.
let prevPollSerials = new Set<string>();

export function useDeviceDiscovery(onAutoConnect?: (d: AutoConnectCandidate) => void) {
  const { setDevices, setPolling, setError } = useDeviceStore();
  const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null);
  const autoConnectRef = useRef(onAutoConnect);
  autoConnectRef.current = onAutoConnect;

  useEffect(() => {
    let cancelled = false;

    async function poll() {
      setPolling(true);
      try {
        const adbDevices = await invoke("list_devices");
        if (cancelled) return;

        const newDevices = adbDevices.map((d: AdbDevice) => ({
          id: d.serial,
          serial: d.serial,
          platform: (d.platform === "ios" ? "ios" : "android") as "android" | "ios",
          displayName: null,
          model: null,
          manufacturer: null,
          osVersion: null,
          // Wireless ADB devices report serials like `192.168.1.50:5555`.
          transport: (d.serial.includes(":") ? "lan" : "usb") as "usb" | "lan",
          status: "available" as const,
          lastSeenAt: Date.now(),
          trusted: false,
        }));

        if (useSettingsStore.getState().autoConnectUsb && newDevices.length > 0) {
          const fresh = newDevices.find((d) => !prevPollSerials.has(d.serial));
          if (fresh) {
            console.log(`[auto-connect] first sighting: ${fresh.serial}`);
            autoConnectRef.current?.({ serial: fresh.serial, platform: fresh.platform });
          }
        }
        prevPollSerials = new Set(newDevices.map((d) => d.serial));

        setDevices(newDevices);
      } catch (e) {
        if (!cancelled) setError(String(e));
      } finally {
        if (!cancelled) setPolling(false);
      }
    }

    poll();
    intervalRef.current = setInterval(poll, 500);

    return () => {
      cancelled = true;
      if (intervalRef.current) clearInterval(intervalRef.current);
    };
  }, [setDevices, setError, setPolling]);
}
