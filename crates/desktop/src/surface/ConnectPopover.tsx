import { useCallback, useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { DeviceCard } from "@/components/DeviceCard";
import { useDeviceStore } from "@/stores/deviceStore";
import { useSessionStore } from "@/stores/sessionStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { usePopoverAnchor, usePopoverDismiss } from "./usePopover";
import { CONNECT_POPOVER_ID } from "./overlayIds";

/** Why a connect attempt failed — `transport` lets Retry re-run the SAME
 *  path (USB `forward_port` vs WiFi `connect_wifi`), not just any connect. */
export interface ConnectError {
  serial: string;
  message: string;
  transport: "usb" | "wifi";
}

interface ConnectPopoverProps {
  /** S3: this serial's attempt is in flight — its row shows a spinner. */
  connectingSerial: string | null;
  connectError: ConnectError | null;
  onConnect: (serial: string, platform?: "android" | "ios") => void;
  onWifiConnect: (serial: string) => void;
  onForget: (serial: string) => void;
  /** Empty state → §5 iOS setup guide overlay. */
  onIosGuide: () => void;
  /** Esc / click-out → S1 (popover closed, surface unchanged). */
  onClose: () => void;
}

const POPOVER_W = 360;

function SectionLabel({ children }: { children: React.ReactNode }) {
  return (
    <h2 className="mb-1.5 mt-2.5 px-1.5 text-[11px] font-semibold uppercase tracking-wider text-[rgb(var(--color-text-secondary))] first:mt-1">
      {children}
    </h2>
  );
}

/** §1.2 S2 — the device-picker popover anchored under the Connect pill.
 *  Sections: USB (500 ms refresh — discovery's poll) / On this network
 *  (hidden when `wifiDiscoveryEnabled` off) / Recent (last 5, display-only
 *  — §9 cut the Dashboard's Recent list as a destination, the picker keeps
 *  it as a glance). Rows reuse `DeviceCard` (§1.2 "rows = former
 *  DeviceCard": icon, name, badges, status dot, Connect/Mirror, `…` Forget
 *  → `revoke_trusted_peer`). Empty state carries the §5 iOS entry. */
export function ConnectPopover({
  connectingSerial,
  connectError,
  onConnect,
  onWifiConnect,
  onForget,
  onIosGuide,
  onClose,
}: ConnectPopoverProps) {
  const devices = useDeviceStore((s) => s.devices);
  const adbError = useDeviceStore((s) => s.error);
  const recent = useSessionStore((s) => s.recentSessions);
  const wifiDiscoveryEnabled = useSettingsStore((s) => s.wifiDiscoveryEnabled);
  const setWifiDiscovery = useSettingsStore((s) => s.setWifiDiscovery);

  const popRef = useRef<HTMLDivElement>(null);
  // Anchored to the Connect pill's left edge (see usePopoverAnchor).
  const left = usePopoverAnchor("connect", POPOVER_W);
  usePopoverDismiss(popRef, onClose);

  useEffect(() => {
    // Focus on open (the a11y contract for dialogs) AND focus back on close
    // (CR r3 🟡10) — without the restore an Esc leaves focus on <body> and
    // the keyboard user loses their place. The opener is whatever was
    // focused when the popover mounted (the Connect pill for a click, the
    // active element for Cmd/Ctrl+K); it is only re-focused if focus has
    // nowhere better to go (body = the popover's own removal dropped it).
    const opener =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    popRef.current?.focus();
    return () => {
      const active = document.activeElement;
      if (opener && document.contains(opener) && (!active || active === document.body)) {
        opener.focus();
      }
    };
  }, []);

  const usbDevices = devices.filter(
    (d) => d.transport === "usb" && d.status === "available",
  );
  const wifiDevices = devices.filter(
    (d) => d.transport === "wifi" && d.status === "available",
  );

  // S9 error row: Retry re-runs the failed transport's connect (§1.3
  // "row error → stay S2 + Retry"). The surface's connect machine clears
  // connectError when the retry starts.
  const retry = () => {
    if (!connectError) return;
    if (connectError.transport === "wifi") onWifiConnect(connectError.serial);
    else onConnect(connectError.serial);
  };

  // Empty-state action: flips the persisted setting AND starts mdns now —
  // the discovery hook only reads the setting on mount, so a flag flip
  // alone would not scan until restart (dishonest button otherwise).
  const enableWifiDiscovery = useCallback(() => {
    setWifiDiscovery(true);
    invoke("start_wifi_discovery").catch((e) =>
      console.error("[wifi] start discovery:", e),
    );
  }, [setWifiDiscovery]);

  return (
    <div
      ref={popRef}
      id={CONNECT_POPOVER_ID}
      role="dialog"
      aria-label="Connect a device"
      tabIndex={-1}
      style={{ left }}
      className="pointer-events-auto absolute top-[calc(100%_+_10px)] z-[50] w-[360px] max-h-[min(440px,calc(100vh_-_120px))] origin-top animate-scale-in overflow-y-auto rounded-2xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg-secondary))]/95 p-2 shadow-[0_24px_60px_rgba(0,0,0,0.45)] outline-none backdrop-blur-2xl"
    >
      {connectError && (
        <div
          role="alert"
          className="mb-1 flex items-center justify-between gap-2 rounded-xl border border-red-500/30 bg-red-500/10 px-3 py-2"
        >
          <span className="min-w-0 truncate text-xs text-red-700 dark:text-red-300">
            {connectError.message}
          </span>
          <button
            type="button"
            onClick={retry}
            className="btn-secondary shrink-0 px-2.5 py-1 text-xs"
          >
            Retry
          </button>
        </div>
      )}

      {devices.length === 0 ? (
        <div className="px-3 py-6 text-center">
          <p className="text-sm font-medium">Plug in a device</p>
          {adbError && (
            <p className="mt-1 text-xs text-[rgb(var(--color-text-secondary))]">
              ADB error: {adbError}
            </p>
          )}
          <div className="mt-3 flex flex-col items-center gap-2">
            {!wifiDiscoveryEnabled && (
              <button
                type="button"
                onClick={enableWifiDiscovery}
                className="btn-secondary px-3 py-1.5 text-xs"
              >
                Enable WiFi discovery
              </button>
            )}
            <button
              type="button"
              onClick={onIosGuide}
              className="btn-secondary px-3 py-1.5 text-xs"
            >
              Set up iPhone
            </button>
          </div>
        </div>
      ) : (
        <>
          {usbDevices.length > 0 && (
            <section>
              <SectionLabel>USB</SectionLabel>
              <div className="space-y-1.5">
                {usbDevices.map((d) => (
                  <DeviceCard
                    key={d.serial}
                    device={d}
                    connecting={connectingSerial === d.serial}
                    onConnect={(serial) => onConnect(serial, d.platform)}
                    onForget={onForget}
                  />
                ))}
              </div>
            </section>
          )}

          {wifiDiscoveryEnabled && wifiDevices.length > 0 && (
            <section>
              <SectionLabel>On this network</SectionLabel>
              <div className="space-y-1.5">
                {wifiDevices.map((d) => (
                  <DeviceCard
                    key={d.serial}
                    device={d}
                    connecting={connectingSerial === d.serial}
                    onConnect={onWifiConnect}
                    onForget={onForget}
                  />
                ))}
              </div>
            </section>
          )}
        </>
      )}

      {recent.length > 0 && (
        <section>
          <SectionLabel>Recent</SectionLabel>
          <div className="space-y-1">
            {recent.slice(0, 5).map((s) => (
              <div
                key={s.id}
                className="flex items-center justify-between rounded-lg px-1.5 py-1.5"
              >
                <span className="truncate text-xs">{s.deviceName}</span>
                <span className="ml-2 shrink-0 text-[11px] text-[rgb(var(--color-text-secondary))]">
                  {new Date(s.startedAt).toLocaleString()}
                </span>
              </div>
            ))}
          </div>
        </section>
      )}
    </div>
  );
}
