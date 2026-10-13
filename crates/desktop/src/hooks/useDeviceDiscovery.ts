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

/** HF finding 2 (device-choice hijack): the auto-connect candidate handed to
 *  the caller. USB poll only — WiFi devices never auto-connect (the setting
 *  is autoConnectUsb, and wifi:device-found events don't enter this poll; the
 *  old effect routed a WiFi device through the USB forwarder and looped). */
export interface AutoConnectCandidate {
  serial: string;
  platform: "android" | "ios";
  transport: "usb";
}

// HF finding 2: first-sighting state lives at MODULE scope so it survives
// remounts. With a hook-scoped ref, unmounting the Surface (the only mount
// today) and coming back re-seen every device and auto-connected again —
// the disconnect bounce (leave a session → Surface remounts → empty ref →
// devices[0] is a "first sighting" → straight back in). Cleared only by a
// page reload (= one app run). Value = serials from the PREVIOUS poll; a
// device absent for one poll re-arms (replug = a new sighting).
let prevPollSerials = new Set<string>();

export function useDeviceDiscovery(onAutoConnect?: (d: AutoConnectCandidate) => void) {
  const { setDevices, addWifiDevice, removeWifiDevice, setPolling, setError } = useDeviceStore();
  const settings = useSettingsStore();
  const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null);
  // Effect deps are deliberately suppressed (see below) — hold the latest
  // callback in a ref so the caller's identity churn never re-runs polling.
  const autoConnectRef = useRef(onAutoConnect);
  autoConnectRef.current = onAutoConnect;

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
        const [adbDevices, iosDevices] = await Promise.all([
          invoke<AdbDevice[]>("list_devices"),
          invoke<IosDeviceInfo[]>("list_ios_devices").catch(() => [] as IosDeviceInfo[]),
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

        // HF finding 2 (device-choice hijack): auto-connect fires ONCE per
        // sighting — the first previously-unseen device in this poll — and
        // only while the setting is on. The old effect keyed off the devices
        // array identity (a fresh object every 500 ms poll), so it re-fired
        // constantly, stole device choice, and hijacked every return to the
        // Dashboard. The callback (Dashboard) skips mid-session and routes by
        // transport; there is no retry loop — one attempt per sighting,
        // failure toasts. The setting is read live from the store (effect
        // deps are suppressed below — a runtime toggle must still land).
        if (useSettingsStore.getState().autoConnectUsb && newDevices.length > 0) {
          const fresh = newDevices.find(
            // HF verdict (U1 #3): Android ONLY — a first-sighting iOS serial
            // handed to handleConnect ran the ADB deploy path against an iOS
            // serial, manufacturing an "unable to install" error toast on
            // every first plugin. iOS is view-only Year 1: manual connect.
            (d) => d.platform === "android" && !prevPollSerials.has(d.serial),
          );
          if (fresh) {
            console.log(`[auto-connect] first sighting: ${fresh.serial}`);
            autoConnectRef.current?.({
              serial: fresh.serial,
              platform: fresh.platform,
              transport: "usb",
            });
          }
        }
        // Track current devices for next poll (replug re-arms: a serial that
        // disappears for one poll is "fresh" again on return).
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
