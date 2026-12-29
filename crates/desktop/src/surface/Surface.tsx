import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "../lib/ipc";
import { toast } from "sonner";
import SessionView from "@/pages/SessionView";
import { useSessionStore } from "@/stores/sessionStore";
import {
  useDeviceDiscovery,
  type AutoConnectCandidate,
} from "@/hooks/useDeviceDiscovery";
import { FileUp } from "lucide-react";
import { useControlsStore } from "./controlsStore";
import { HintCard } from "./HintCard";
import { Dock } from "./Dock";
import { TransferTray } from "./TransferTray";
import { StageBackdrop } from "./StageBackdrop";
import { SettingsSheet, type SettingsSection } from "@/pages/Settings";
import { useSettingsStore } from "@/stores/settingsStore";
import { useTransferStore } from "@/stores/transferStore";
import { useDeviceStore } from "@/stores/deviceStore";
import { useContinuityEvents } from "@/hooks/useContinuityEvents";
import { uiChord } from "@/lib/shortcuts";
import type { ConnectError, LanConnectTarget } from "./ConnectPopover";
import { SURFACE_ROOT_ID } from "@/lib/dialog";

/** Surface-level overlay states (§1.2). One at a time: the settings sheet is
 *  a modal destination; the connect/session-menu/continuity popovers are anchored to
 *  dock pills. */
export type Overlay = "none" | "connect" | "session-menu" | "continuity" | "settings";

export function Surface() {
  useContinuityEvents();
  const { activeSession, setActiveSession, updateSession } = useSessionStore();
  const chip = useControlsStore((s) => s.chip);

  const [overlay, setOverlay] = useState<Overlay>("none");
  const [settingsSection, setSettingsSection] = useState<SettingsSection>("general");
  const openSettings = useCallback((section: SettingsSection) => {
    setSettingsSection(section);
    setOverlay("settings");
  }, []);
  const dragDropCapability = useSettingsStore((s) => s.capabilities.fileTransfer);
  const dragDropSetting = useSettingsStore((s) => s.dragDropTransfer);
  const dragDropEnabled = dragDropCapability && dragDropSetting;
  const enqueueFiles = useTransferStore((s) => s.enqueueFiles);
  const [draggingFiles, setDraggingFiles] = useState(false);
  const dragDepthRef = useRef(0);
  const [connecting, setConnecting] = useState(false);
  const [connectingSerial, setConnectingSerial] = useState<string | null>(null);
  const [connectError, setConnectError] = useState<ConnectError | null>(null);

  const genRef = useRef(0);
  const lanAttemptTokenRef = useRef<string | null>(null);
  const connectingRef = useRef(false);
  const activeSessionRef = useRef(activeSession);
  activeSessionRef.current = activeSession;
  const setOverlayRef = useRef(setOverlay);
  setOverlayRef.current = setOverlay;

  const handleConnect = useCallback(
    async (serial: string, platform?: "android" | "ios") => {
      if (connectingRef.current) return;
      const resolvedPlatform =
        platform ??
        useDeviceStore.getState().devices.find((d) => d.serial === serial)?.platform ??
        "android";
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
          platform: resolvedPlatform,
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
    const token = lanAttemptTokenRef.current;
    lanAttemptTokenRef.current = null;
    if (token) {
      void invoke("cancel_lan_pairing", { attemptToken: token }).catch((e) =>
        console.error("cancel_lan_pairing:", e),
      );
    }
    connectingRef.current = false;
    setConnecting(false);
    setConnectingSerial(null);
    setConnectError(null);
  }, []);

  const handleConnectLan = useCallback(
    async (target: LanConnectTarget) => {
      if (connectingRef.current) return;
      const targetKey = target.fingerprint ?? `${target.host}:${target.port}`;
      const platform = target.platform === "ios" ? "ios" : "android";
      connectingRef.current = true;
      const gen = ++genRef.current;
      const attemptToken = crypto.randomUUID();
      lanAttemptTokenRef.current = attemptToken;
      setConnecting(true);
      setConnectingSerial(targetKey);
      setConnectError(null);
      const cancelStaleAttempt = () => {
        void invoke("cancel_lan_pairing", { attemptToken }).catch((e) =>
          console.error("cancel_lan_pairing:", e),
        );
      };
      try {
        const result = await invoke("pair_lan_device", {
          host: target.host,
          port: target.port,
          label: target.label ?? null,
          attemptToken,
        });
        if (gen !== genRef.current) {
          cancelStaleAttempt();
          return;
        }
        // The backend persists the endpoint row (with negotiated capabilities)
        // only after the pairing commit succeeds; no frontend metadata write.
        setActiveSession({
          id: crypto.randomUUID(),
          deviceSerial: result.fingerprint,
          deviceName: result.label,
          platform,
          transport: "lan",
          startedAt: Date.now(),
          state: "connecting",
          bytesReceived: 0,
          framesReceived: 0,
          latencyMs: null,
          fingerprint: result.sas,
          encryption: "established",
          sasVerified: result.trusted,
        });
        setOverlayRef.current("none");
      } catch (e) {
        console.error("pair_lan_device:", e);
        if (gen === genRef.current) {
          const detail = e instanceof Error ? e.message : String(e);
          setConnectError({
            serial: targetKey,
            message: `Couldn't pair over LAN with ${target.host}:${target.port}${detail ? ` — ${detail}` : ""}`,
            lan: target,
          });
          toast.error(`Couldn't pair over LAN with ${target.host}:${target.port}`);
        }
      } finally {
        if (lanAttemptTokenRef.current === attemptToken) {
          lanAttemptTokenRef.current = null;
        }
        if (gen === genRef.current) {
          connectingRef.current = false;
          setConnecting(false);
          setConnectingSerial(null);
        }
      }
    },
    [setActiveSession],
  );

  const promotingRef = useRef(false);
  const handlePromoteUsb = useCallback(
    async (serial: string) => {
      if (promotingRef.current) return;
      promotingRef.current = true;
      // The promoted USB leg handshakes fresh keys; old SAS verification is
      // stale until the new fingerprint is confirmed.
      updateSession({ sasVerified: false });
      try {
        await invoke("forward_port", { serial, port: 7100 });
        await invoke("start_raw_session", { serial, port: 7100 });
      } catch (e) {
        // The backend keeps the live LAN leg and emits lan_fallback on failure.
        console.error("USB promotion failed:", e);
      } finally {
        promotingRef.current = false;
      }
    },
    [updateSession],
  );

  const handleAutoConnect = useCallback(
    (device: AutoConnectCandidate) => {
      const live = activeSessionRef.current;
      if (live && live.state !== "disconnected") {
        // A fresh USB sighting while mirroring over LAN attempts promotion.
        if (live.transport === "lan" && live.deviceSerial === device.serial) {
          void handlePromoteUsb(device.serial);
        }
        return;
      }
      void handleConnect(device.serial, device.platform);
    },
    [handleConnect, handlePromoteUsb],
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

  const hasFiles = (e: React.DragEvent) =>
    dragDropEnabled && Array.from(e.dataTransfer.types).includes("Files");

  const handleDragEnter = (e: React.DragEvent) => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    dragDepthRef.current += 1;
    setDraggingFiles(true);
  };

  const handleDragOver = (e: React.DragEvent) => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  };

  const handleDragLeave = (e: React.DragEvent) => {
    if (!hasFiles(e)) return;
    dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
    if (dragDepthRef.current === 0) setDraggingFiles(false);
  };

  const handleDrop = (e: React.DragEvent) => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    dragDepthRef.current = 0;
    setDraggingFiles(false);
    const files = Array.from(e.dataTransfer.files);
    if (files.length === 0) return;
    void enqueueFiles(files);
    toast.info(
      `Preparing ${files.length} file${files.length === 1 ? "" : "s"} for encrypted SHA-256-verified transfer…`,
    );
  };

  return (
    <div
      id={SURFACE_ROOT_ID}
      data-surface-overlay={overlay}
      onDragEnter={handleDragEnter}
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={handleDrop}
      className="relative h-screen w-screen overflow-hidden bg-[rgb(var(--mirror-backdrop))]"
    >
      <StageBackdrop />

      {/* Quiet desktop wordmark — single text element, zero chrome clutter */}
      <span
        aria-hidden="true"
        className="pointer-events-none fixed left-6 top-[26px] z-30 hidden select-none text-[13px] font-semibold tracking-[-0.015em] text-[#1f1914]/85 dark:text-[#f5efe6]/80 sm:inline"
      >
        OpenMirror
      </span>

      <main className="relative z-10 flex h-full flex-col">
        {sessionLive ? (
          <SessionView />
        ) : (
          <div className="relative flex min-h-0 flex-1 items-center justify-center overflow-hidden px-4 pb-6 pt-[92px] [container-type:size]">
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

      {draggingFiles && (
        <div
          aria-live="polite"
          className="pointer-events-none absolute inset-4 z-[48] flex items-center justify-center rounded-3xl border-2 border-dashed border-[rgb(var(--color-brand))] bg-[rgb(var(--mirror-backdrop))]/75 backdrop-blur-sm"
        >
          <div className="rounded-2xl border border-[rgb(var(--color-brand))]/40 bg-[rgb(var(--color-bg-secondary))] px-6 py-4 text-center shadow-xl">
            <FileUp
              className="mx-auto mb-2 h-6 w-6 text-[rgb(var(--color-brand))]"
              aria-hidden="true"
            />
            <p className="text-sm font-semibold text-[rgb(var(--color-text))]">
              Drop files to send securely
            </p>
            <p className="mt-0.5 text-xs text-[rgb(var(--color-text-secondary))]">
              Encrypted chunked transfer with SHA-256 integrity check
            </p>
          </div>
        </div>
      )}

      <TransferTray />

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
        onConnectLan={handleConnectLan}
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
