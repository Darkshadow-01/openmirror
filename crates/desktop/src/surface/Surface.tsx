import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "../lib/ipc";
import { toast } from "sonner";
import SessionView from "@/pages/SessionView";
import { useSessionStore } from "@/stores/sessionStore";
import {
  useDeviceDiscovery,
  type AutoConnectCandidate,
} from "@/hooks/useDeviceDiscovery";
import { useControlsStore } from "./controlsStore";
import { HintCard } from "./HintCard";
import { Dock } from "./Dock";
import { SettingsSheet, type SettingsSection } from "@/pages/Settings";
import { uiChord } from "@/lib/shortcuts";
import type { ConnectError } from "./ConnectPopover";
import { SURFACE_ROOT_ID } from "@/lib/dialog";

/** Surface-level overlay states (§1.2). One at a time: the settings sheet is
 *  a modal destination; the connect/session-menu popovers are anchored to
 *  dock pills. */
export type Overlay = "none" | "connect" | "session-menu" | "settings";

export function Surface() {
  const { activeSession, setActiveSession, updateSession } = useSessionStore();
  const chip = useControlsStore((s) => s.chip);

  const [overlay, setOverlay] = useState<Overlay>("none");
  const [settingsSection, setSettingsSection] = useState<SettingsSection>("general");
  const openSettings = useCallback((section: SettingsSection) => {
    setSettingsSection(section);
    setOverlay("settings");
  }, []);
  const [connecting, setConnecting] = useState(false);
  const [connectingSerial, setConnectingSerial] = useState<string | null>(null);
  const [connectError, setConnectError] = useState<ConnectError | null>(null);

  const genRef = useRef(0);
  const connectingRef = useRef(false);
  const activeSessionRef = useRef(activeSession);
  activeSessionRef.current = activeSession;
  const setOverlayRef = useRef(setOverlay);
  setOverlayRef.current = setOverlay;

  const handleConnect = useCallback(
    async (serial: string) => {
      if (connectingRef.current) return;
      connectingRef.current = true;
      const gen = ++genRef.current;
      setConnecting(true);
      setConnectingSerial(serial);
      setConnectError(null);
      try {
        await invoke("forward_port", { serial, port: 7100 });
        if (gen !== genRef.current) return;
        setActiveSession({
          id: crypto.randomUUID(),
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
        setOverlayRef.current("none");
      } catch (e) {
        console.error("forward_port:", e);
        if (gen === genRef.current) {
          setConnectError({ serial, message: `Couldn't connect to ${serial}` });
          toast.error(`Couldn't connect to ${serial}`);
        }
      } finally {
        if (gen === genRef.current) {
          connectingRef.current = false;
          setConnecting(false);
          setConnectingSerial(null);
        }
      }
    },
    [setActiveSession],
  );

  const cancelConnect = useCallback(() => {
    genRef.current++;
    connectingRef.current = false;
    setConnecting(false);
    setConnectingSerial(null);
    setConnectError(null);
  }, []);

  const handleAutoConnect = useCallback(
    (device: AutoConnectCandidate) => {
      const live = activeSessionRef.current;
      if (live && live.state !== "disconnected") return;
      void handleConnect(device.serial);
    },
    [handleConnect],
  );

  useDeviceDiscovery(handleAutoConnect);

  const session = activeSession;
  const sessionLive = !!session && session.state !== "disconnected";

  const toggleConnectPill = useCallback(() => {
    const current = activeSessionRef.current;
    const chipNow = useControlsStore.getState().chip;
    if (
      current != null &&
      current.state !== "disconnected" &&
      chipNow.connStatus === "connecting" &&
      !chipNow.frameSeen
    ) {
      cancelConnect();
      void invoke("stop_session", {
        serial: current.deviceSerial,
      }).catch((e) => console.error("stop_session (cancel handshake):", e));
      updateSession({ state: "disconnected" });
      setOverlay("none");
    } else if (current != null && current.state !== "disconnected") {
      setOverlay((o) => (o === "session-menu" ? "none" : "session-menu"));
    } else if (connectingRef.current) {
      cancelConnect();
      setOverlay("none");
    } else {
      setOverlay((o) => (o === "connect" ? "none" : "connect"));
    }
  }, [cancelConnect, updateSession]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const chord = uiChord(e);
      if (chord !== "settings" && chord !== "connect" && chord !== "screenshot")
        return;
      e.preventDefault();
      if (chord === "settings") {
        if (overlay === "settings") setOverlay("none");
        else openSettings("general");
      } else if (chord === "connect") {
        toggleConnectPill();
      } else {
        const c = useControlsStore.getState();
        if (c.screenshotDisabledReason) toast.info(c.screenshotDisabledReason);
        else c.screenshot?.();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [overlay, openSettings, toggleConnectPill]);

  const [sawFrame, setSawFrame] = useState(false);
  const sessionId = session && session.state !== "disconnected" ? session.id : null;
  useEffect(() => {
    setSawFrame(false);
  }, [sessionId]);
  useEffect(() => {
    if (chip.frameLive) setSawFrame(true);
  }, [chip.frameLive]);
  const hintConnecting =
    connecting || (sessionLive && !sawFrame && chip.connStatus !== "error");
  const showHint = !sessionLive;

  return (
    <div
      id={SURFACE_ROOT_ID}
      data-surface-overlay={overlay}
      className="relative h-screen w-screen overflow-hidden bg-[rgb(var(--color-bg))]"
    >
      <main className="relative flex h-full flex-col">
        {sessionLive ? (
          <SessionView />
        ) : (
          <div className="relative flex min-h-0 flex-1 items-center justify-center overflow-hidden bg-[rgb(var(--mirror-backdrop))] px-4 pb-4 pt-[92px] [container-type:size]">
            <div
              className="device-frame"
              style={{ "--frame-ratio": String(9 / 19.5) } as React.CSSProperties}
            >
              {showHint && (
                <HintCard
                  connecting={hintConnecting}
                  onConnectClick={() => setOverlay("connect")}
                />
              )}
            </div>
          </div>
        )}
      </main>

      <Dock
        overlay={overlay}
        setOverlay={setOverlay}
        connecting={connecting}
        onConnectPill={toggleConnectPill}
        onSecurity={() => openSettings("security")}
        onSettings={() => openSettings("general")}
        connectingSerial={connectingSerial}
        connectError={connectError}
        onConnect={handleConnect}
      />

      <SettingsSheet
        open={overlay === "settings"}
        onOpenChange={(open) => {
          if (!open) setOverlay("none");
        }}
        initialSection={settingsSection}
      />
    </div>
  );
}
