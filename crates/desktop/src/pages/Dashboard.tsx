import { useCallback, useEffect, useRef } from "react";
import { useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import { useDeviceStore } from "@/stores/deviceStore";
import { useSessionStore } from "@/stores/sessionStore";
import { DeviceCard } from "@/components/DeviceCard";
import { EmptyState } from "@/components/EmptyState";
import { useDeviceDiscovery } from "@/hooks/useDeviceDiscovery";

export default function Dashboard() {
  const navigate = useNavigate();
  const { devices, error } = useDeviceStore();
  const { recentSessions, setActiveSession } = useSessionStore();
  const connectingRef = useRef(false);

  const handleConnect = useCallback(async (serial: string) => {
    if (connectingRef.current) return;
    connectingRef.current = true;
    try {
      await invoke("forward_port", { serial, port: 7100 });
      const id = crypto.randomUUID();
      setActiveSession({
        id,
        deviceSerial: serial,
        deviceName: serial,
        platform: "android",
        transport: "usb",
        startedAt: Date.now(),
        state: "connecting",
        bytesReceived: 0,
        framesReceived: 0,
        latencyMs: null,
        fingerprint: null,
        encryption: "none",
        sasVerified: false,
      });
      navigate(`/session/${id}`);
    } catch (e) {
      console.error("forward_port:", e);
      connectingRef.current = false;
    }
  }, [setActiveSession, navigate]);

  const handleWifiConnect = useCallback(async (serial: string) => {
    if (connectingRef.current) return;
    connectingRef.current = true;
    try {
      await invoke("connect_wifi", { serial });
      const id = crypto.randomUUID();
      setActiveSession({
        id,
        deviceSerial: serial,
        deviceName: serial,
        platform: "android",
        transport: "wifi",
        startedAt: Date.now(),
        state: "connecting",
        bytesReceived: 0,
        framesReceived: 0,
        latencyMs: null,
        fingerprint: null,
        encryption: "none",
        sasVerified: false,
      });
      navigate(`/session/${id}`);
    } catch (e) {
      console.error("connect_wifi:", e);
      connectingRef.current = false;
    }
  }, [setActiveSession, navigate]);

  useDeviceDiscovery();

  // Handle auto-connect events from useDeviceDiscovery hook
  useEffect(() => {
    const handleAutoConnect = (e: Event) => {
      const customEvent = e as CustomEvent;
      const device = customEvent.detail;
      if (device?.serial) {
        console.log(`[auto-connect] Connecting to ${device.serial}`);
        handleConnect(device.serial);
      }
    };

    window.addEventListener("auto-connect", handleAutoConnect);
    return () => window.removeEventListener("auto-connect", handleAutoConnect);
  }, [handleConnect]);

  const usbDevices = devices.filter(
    (d) => d.transport === "usb" && d.status === "available",
  );
  const wifiDevices = devices.filter(
    (d) => d.transport === "wifi" && d.status === "available",
  );

  return (
    <div className="flex h-full flex-col">
      <div className="flex-1 overflow-y-auto p-4">
        {devices.length === 0 ? (
          <EmptyState
            description={
              error
                ? `ADB error: ${error}`
                : "Plug in a device via USB with USB debugging enabled, then run `adb start-server` in a terminal."
            }
          />
        ) : (
          <div className="space-y-6">
            {usbDevices.length > 0 && (
              <section>
                <h2 className="mb-3 text-xs font-semibold uppercase tracking-wider text-[rgb(var(--color-text-secondary))]">
                  Connected USB ({usbDevices.length})
                </h2>
                <div className="space-y-2">
                  {usbDevices.map((d) => (
                    <DeviceCard
                      key={d.serial}
                      device={d}
                      onConnect={handleConnect}
                    />
                  ))}
                </div>
              </section>
            )}

            {wifiDevices.length > 0 && (
              <section>
                <h2 className="mb-3 text-xs font-semibold uppercase tracking-wider text-[rgb(var(--color-text-secondary))]">
                  On This Network ({wifiDevices.length})
                </h2>
                <div className="space-y-2">
                  {wifiDevices.map((d) => (
                    <DeviceCard key={d.serial} device={d} onConnect={handleWifiConnect} />
                  ))}
                </div>
              </section>
            )}

            {recentSessions.length > 0 && (
              <section>
                <h2 className="mb-3 text-xs font-semibold uppercase tracking-wider text-[rgb(var(--color-text-secondary))]">
                  Recent Sessions
                </h2>
                <div className="space-y-1">
                  {recentSessions.slice(0, 5).map((s) => (
                    <div
                      key={s.id}
                      className="card flex items-center justify-between py-2"
                    >
                      <span className="text-sm">{s.deviceName}</span>
                      <span className="text-xs text-[rgb(var(--color-text-secondary))]">
                        {new Date(s.startedAt).toLocaleString()}
                      </span>
                    </div>
                  ))}
                </div>
              </section>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
