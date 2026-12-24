import { useEffect, useRef, useState } from "react";
import { invoke } from "../lib/ipc";
import { DeviceCard } from "@/components/DeviceCard";
import { useDeviceStore } from "@/stores/deviceStore";
import { useSessionStore } from "@/stores/sessionStore";
import { useContinuityStore } from "@/stores/continuityStore";
import { usePopoverAnchor, usePopoverDismiss } from "./usePopover";
import { CONNECT_POPOVER_ID } from "./overlayIds";

/** Why a connect attempt failed. */
export interface ConnectError {
  serial: string;
  message: string;
}

interface ConnectPopoverProps {
  /** S3: this serial's attempt is in flight — its row shows a spinner. */
  connectingSerial: string | null;
  connectError: ConnectError | null;
  onConnect: (serial: string) => void;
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

/** §1.2 S2 — the device-picker popover anchored under the Connect pill. */
export function ConnectPopover({
  connectingSerial,
  connectError,
  onConnect,
  onClose,
}: ConnectPopoverProps) {
  const devices = useDeviceStore((s) => s.devices);
  const adbError = useDeviceStore((s) => s.error);
  const recent = useSessionStore((s) => s.recentSessions);
  const savedEndpoints = useContinuityStore((s) => s.savedEndpoints);

  const popRef = useRef<HTMLDivElement>(null);
  const left = usePopoverAnchor("connect", POPOVER_W);
  usePopoverDismiss(popRef, onClose);

  useEffect(() => {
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
  const lanDevices = devices.filter(
    (d) => d.transport === "lan" && d.status === "available",
  );

  const retry = () => {
    if (connectError) onConnect(connectError.serial);
  };

  const [wHost, setWHost] = useState("");
  const [wPairPort, setWPairPort] = useState("");
  const [wCode, setWCode] = useState("");
  const [wConnectPort, setWConnectPort] = useState("");
  const [wBusy, setWBusy] = useState(false);
  const [wError, setWError] = useState<string | null>(null);

  const pairWireless = async () => {
    const pairingPort = Number(wPairPort);
    const connectPort = Number(wConnectPort);
    const validPort = (port: number) =>
      Number.isInteger(port) && port >= 1 && port <= 65535;
    if (!validPort(pairingPort) || !validPort(connectPort)) {
      setWError(
        "Enter the pairing port and connect port between 1 and 65535 (both are shown on the phone).",
      );
      return;
    }
    setWBusy(true);
    setWError(null);
    try {
      const serial = await invoke("pair_wireless_device", {
        host: wHost.trim(),
        pairingPort,
        pairingCode: wCode.trim(),
        connectPort,
      });
      onConnect(serial);
    } catch (e) {
      setWError(String(e));
    } finally {
      setWBusy(false);
    }
  };

  return (
    <div
      ref={popRef}
      id={CONNECT_POPOVER_ID}
      role="dialog"
      aria-label="Connect a device"
      tabIndex={-1}
      style={{ left }}
      className="glass-popover pointer-events-auto absolute top-[calc(100%_+_10px)] z-[50] w-[360px] max-h-[min(440px,calc(100vh_-_120px))] origin-top animate-scale-in overflow-y-auto rounded-2xl p-2 outline-none"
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
        <div className="px-3 py-5 text-center">
          <p className="text-sm font-medium">Plug in a device</p>
          <p className="mt-1.5 text-xs leading-relaxed text-[rgb(var(--color-text-secondary))]">
            Connect an Android device with USB debugging enabled, or pair over Wi-Fi below (Android 11+). On Fedora Kinoite, run the native desktop build for ADB access.
          </p>
          {adbError && (
            <p className="mt-2 text-xs text-[rgb(var(--color-text-secondary))]">
              ADB error: {adbError}
            </p>
          )}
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
                    onConnect={onConnect}
                  />
                ))}
              </div>
            </section>
          )}
          {lanDevices.length > 0 && (
            <section>
              <SectionLabel>Wi-Fi LAN</SectionLabel>
              <div className="space-y-1.5">
                {lanDevices.map((d) => (
                  <DeviceCard
                    key={d.serial}
                    device={d}
                    connecting={connectingSerial === d.serial}
                    onConnect={onConnect}
                  />
                ))}
              </div>
            </section>
          )}
        </>
      )}

      <section>
        <details className="mt-1">
          <summary className="cursor-pointer list-none px-1.5 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-[rgb(var(--color-text-secondary))]">
            Wireless debugging (Android 11+)
          </summary>
          <form
            className="space-y-2 px-1.5 pb-2"
            onSubmit={(e) => {
              e.preventDefault();
              void pairWireless();
            }}
          >
            <p className="text-[11px] leading-relaxed text-[rgb(var(--color-text-secondary))]">
              On the phone: Settings → Developer options → Wireless debugging.
              Same Wi-Fi as this desktop; keep the pairing dialog open while
              pairing.
            </p>
            <div className="grid grid-cols-2 gap-2">
              <input
                aria-label="Phone IP address"
                placeholder="IP address (192.168.1.50)"
                value={wHost}
                onChange={(e) => setWHost(e.target.value)}
                className="input col-span-2 text-xs"
                autoComplete="off"
              />
              <input
                aria-label="Pairing port"
                placeholder="Pairing port"
                inputMode="numeric"
                value={wPairPort}
                onChange={(e) => setWPairPort(e.target.value)}
                className="input text-xs"
                autoComplete="off"
              />
              <input
                aria-label="Pairing code"
                placeholder="6-digit code"
                inputMode="numeric"
                value={wCode}
                onChange={(e) => setWCode(e.target.value)}
                className="input text-xs"
                autoComplete="off"
              />
              <input
                aria-label="Connect port"
                placeholder="Connect port"
                inputMode="numeric"
                value={wConnectPort}
                onChange={(e) => setWConnectPort(e.target.value)}
                className="input text-xs"
                autoComplete="off"
              />
              <button
                type="submit"
                disabled={wBusy}
                className="btn-primary text-xs px-3 py-1.5 disabled:opacity-60"
              >
                {wBusy ? "Pairing…" : "Pair & connect"}
              </button>
            </div>
            {wError && (
              <p
                role="alert"
                className="rounded-lg border border-red-500/30 bg-red-500/10 px-2 py-1.5 text-[11px] text-red-700 dark:text-red-300"
              >
                {wError}
              </p>
            )}
          </form>
        </details>
      </section>

      {savedEndpoints.length > 0 && (
        <section>
          <SectionLabel>Draft LAN endpoints (in-memory)</SectionLabel>
          <div className="space-y-1">
            {savedEndpoints.map((ep) => (
              <div
                key={ep.id}
                className="flex items-center justify-between rounded-lg px-2 py-1.5"
              >
                <span className="truncate text-xs font-medium">{ep.label}</span>
                <span className="ml-2 shrink-0 font-mono text-[10px] text-[rgb(var(--color-text-secondary))]">
                  {ep.host}:{ep.port}
                </span>
              </div>
            ))}
          </div>
        </section>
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
