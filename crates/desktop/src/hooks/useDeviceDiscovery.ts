import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useDeviceStore } from "@/stores/deviceStore";
import type { AdbDevice } from "@/types/device";

export function useDeviceDiscovery() {
  const { setDevices, setPolling, setError } = useDeviceStore();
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

    return () => {
      cancelled = true;
      if (intervalRef.current) clearInterval(intervalRef.current);
    };
  }, []);
}
