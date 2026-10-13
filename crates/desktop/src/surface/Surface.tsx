import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import SessionView from "@/pages/SessionView";
import { useSessionStore } from "@/stores/sessionStore";
import { useDeviceStore } from "@/stores/deviceStore";
import {
  useDeviceDiscovery,
  type AutoConnectCandidate,
} from "@/hooks/useDeviceDiscovery";
import { useControlsStore } from "./controlsStore";
import { HintCard } from "./HintCard";
import { Dock } from "./Dock";
import { SettingsSheet, type SettingsSection } from "@/pages/Settings";
import { WelcomeOverlay, hasCompletedOnboarding, completeOnboarding } from "./WelcomeOverlay";
import { IosGuideOverlay } from "./IosGuideOverlay";
import { uiChord } from "@/lib/shortcuts";
import type { ConnectError } from "./ConnectPopover";
import { SURFACE_ROOT_ID } from "@/lib/dialog";

/** Surface-level overlay states (§1.2). One at a time: the settings sheet,
 *  S0 welcome and iOS guide are modal destinations; the connect/session-menu/
 *  clipboard popovers are anchored to dock pills. Plain React state owned
 *  here and passed down — Dock and HintCard are both Surface children. */
export type Overlay =
  | "none"
  | "connect"
  | "session-menu"
  | "clipboard"
  | "settings"
  | "s0"
  | "ios-guide";

/** S1→S2/S3 connect state machine — ported from `pages/Dashboard.tsx`
 *  (handleConnect / handleWifiConnect / handleForget / handleAutoConnect),
 *  minus navigation: the surface swaps to SessionView by session state.
 *  connectingSerial + generation counter implement §1.2 S3 "Connect pill =
 *  cancel": a cancelled attempt ignores its own late success instead of
 *  flipping the surface into a session the user abandoned. */
export function Surface() {
  const { activeSession, setActiveSession, updateSession } = useSessionStore();
  const devices = useDeviceStore((s) => s.devices);
  const chip = useControlsStore((s) => s.chip);

  // S0 first launch (§1): the welcome overlay owns the initial state when
  // the flag is unset — localStorage today (SQLite migration flagged).
  const [overlay, setOverlay] = useState<Overlay>(() =>
    hasCompletedOnboarding() ? "none" : "s0",
  );
  // §4: which sheet section the opener targeted — Settings pill → "general",
  // Authenticate / session-menu security line → "security" (§4.1).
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
  // Discovery's 500 ms poll swaps the devices array every tick — hold it in a
  // ref so the connect handlers keep a stable identity (the hook already
  // guards its own callback ref; this guards ours).
  const devicesRef = useRef(devices);
  devicesRef.current = devices;
  const activeSessionRef = useRef(activeSession);
  activeSessionRef.current = activeSession;
  const setOverlayRef = useRef(setOverlay);
  setOverlayRef.current = setOverlay;

  const handleConnect = useCallback(
    async (serial: string, platform?: "android" | "ios") => {
      if (connectingRef.current) return;
      connectingRef.current = true;
      const gen = ++genRef.current;
      setConnecting(true);
      setConnectingSerial(serial);
      setConnectError(null);
      try {
        await invoke("forward_port", { serial, port: 7100 });
        if (gen !== genRef.current) return; // cancelled while in flight
        setActiveSession({
          id: crypto.randomUUID(),
          deviceSerial: serial,
          deviceName: serial,
          // Session platform follows the discovered device — every iOS
          // read-only guard keys off it (a hardcoded "android" made them
          // unreachable). First-sighting auto-connect passes it directly.
          platform:
            platform ??
            devicesRef.current.find((d) => d.serial === serial)?.platform ??
            "android",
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
        setOverlayRef.current("none"); // S2 → S3: the picker is done
      } catch (e) {
        console.error("forward_port:", e);
        if (gen === genRef.current) {
          setConnectError({ serial, message: `Couldn't connect to ${serial}`, transport: "usb" });
          // HF finding 7: a failed connect surfaces to the user, not just the
          // console — first-sighting auto-connect attempts exactly once, so a
          // toast is the only signal that the attempt happened and failed.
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

  const handleWifiConnect = useCallback(
    async (serial: string) => {
      if (connectingRef.current) return;
      connectingRef.current = true;
      const gen = ++genRef.current;
      setConnecting(true);
      setConnectingSerial(serial);
      setConnectError(null);
      try {
        await invoke("connect_wifi", { serial });
        if (gen !== genRef.current) return; // cancelled while in flight
        setActiveSession({
          id: crypto.randomUUID(),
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
        setOverlayRef.current("none");
      } catch (e) {
        console.error("connect_wifi:", e);
        if (gen === genRef.current) {
          setConnectError({ serial, message: `Couldn't connect to ${serial}`, transport: "wifi" });
          toast.error(`Couldn't connect to ${serial}`); // HF finding 7: same as USB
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

  // S3 cancel (Connect pill while connecting): invalidate the in-flight
  // attempt and return the surface to S1. A new attempt may start at once.
  const cancelConnect = useCallback(() => {
    genRef.current++;
    connectingRef.current = false;
    setConnecting(false);
    setConnectingSerial(null);
    setConnectError(null);
  }, []);

  // G2⑥: Forget revokes the TOFU pin — the next connection of that device
  // requires SAS verification again.
  const handleForget = useCallback(async (serial: string) => {
    try {
      await invoke("revoke_trusted_peer", { serial });
      console.log(`[trust] forgot ${serial} — next connection requires verification`);
    } catch (e) {
      console.error("revoke_trusted_peer (forget):", e);
    }
  }, []);

  // HF finding 2 (device-choice hijack): auto-connect runs only on the hook's
  // first-sighting signal — once per sighting, USB only (autoConnectUsb —
  // WiFi never auto-connects), never mid-session, one attempt (failure →
  // toast, no retry). Ported unchanged from Dashboard.
  const handleAutoConnect = useCallback(
    (device: AutoConnectCandidate) => {
      const live = activeSessionRef.current;
      if (live && live.state !== "disconnected") return; // never hijack a live session
      void handleConnect(device.serial, device.platform);
    },
    [handleConnect],
  );

  useDeviceDiscovery(handleAutoConnect);

  const session = activeSession;
  const sessionLive = !!session && session.state !== "disconnected";

  // §2 sanctioned duplicate entries: ONE connect-pill implementation with
  // two entries — the dock pill (click) and Cmd/Ctrl+K (§6.2). S3 cancel is
  // ONE rule with two phases: the connect command in flight (forward_port /
  // connect_wifi, `connectingRef`) and the transport handshake SessionView
  // runs after. CR r3 🟡5 asked for `activeSession.state === "connecting"`
  // as the second phase's signal — that field is "connecting" for the WHOLE
  // session (nothing ever flips it to "connected"; SessionView tracks the
  // handshake in its own `connStatus`), so the chip is the honest signal.
  // CR r4 🟡1: the handshake test must key off `frameSeen`, NOT `frameLive`
  // — the stall watchdog bumps `sessionEpoch`, which re-runs the connect
  // effect and resets `frameLive`, so `!frameLive` is ALSO true during every
  // mid-session retry window (S7). A click there would run stop_session with
  // no §1.3 confirm and read "Cancel connection" while the chip says
  // "Reconnecting…/Stalled". `frameSeen` flips only on a serial change.
  const toggleConnectPill = useCallback(() => {
    const current = activeSessionRef.current;
    const chipNow = useControlsStore.getState().chip;
    if (
      current != null &&
      current.state !== "disconnected" &&
      chipNow.connStatus === "connecting" &&
      !chipNow.frameSeen
    ) {
      // Handshake-phase cancel: end the in-flight session and land on S1
      // (§1.3 — the same terminal state as the forward_port cancel).
      // Deliberately NOT addRecentSession: no frame was ever seen, so no
      // media session existed to record (matching the forward_port cancel,
      // which also skips it) — a confirmed disconnect is what closes a row.
      cancelConnect();
      void invoke("stop_session", {
        serial: current.deviceSerial,
        reason: "user_stop",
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

  // §6.2 — the three state-level chords. Session-scoped chords (F11,
  // Ctrl/Meta+W) stay in SessionView's window listener; these act on the
  // overlay + the published controls, which exist in every state. All three
  // are consumed by isUiShortcut (never forwarded to the phone as raw keys).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const chord = uiChord(e);
      if (chord !== "settings" && chord !== "connect" && chord !== "screenshot")
        return;
      e.preventDefault(); // consumed — no WebView default (e.g. find bar)
      if (chord === "settings") {
        // Toggle the sheet (S10 ⇄ prior state); opening targets General.
        if (overlay === "settings") setOverlay("none");
        else openSettings("general");
      } else if (chord === "connect") {
        toggleConnectPill();
      } else {
        // Screenshot: no state change; disabled → no-op + reason (§3.2).
        const c = useControlsStore.getState();
        if (c.screenshotDisabledReason) toast.info(c.screenshotDisabledReason);
        else c.screenshot?.();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [overlay, openSettings, toggleConnectPill]);

  // §3.1: the hint owns S1 (idle/ADB-error) and the S3 first-connect flip —
  // it hides the moment frame 1 lands (S5/S6) and on a connect error (S9's
  // in-frame overlay takes over). `sawFrame` pins it to the FIRST connect of
  // the current session: a mid-session stall/reconnect (S7) must not swap the
  // frozen frame for the pre-connect card (that overlay lives in-frame).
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
  // The hint renders only inside the S1 shell (the `!sessionLive` branch
  // below), so it is unconditionally on there — the second clause used to
  // re-test the frame/error state and was unreachable (CR r3 💭14).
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
          /* Empty viewport — the S1 shell. Same geometry contract as
             SessionView's viewport: size container for .device-frame's fit
             engine, pt-[92px] so the frame never enters the dock band
             (frame top ≥ 92px vs dock ~18–70px — the extra 12px clears the
             bezel's 5px spread shadow from landing on the dock's shadow). */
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

      {/* Dock — persistent top dock (§1.1). Popovers (connect / session menu /
          clipboard) render inside it as siblings of the toolbar; the sheet
          comes below. */}
      <Dock
        overlay={overlay}
        setOverlay={setOverlay}
        connecting={connecting}
        // §2: the pill click and Cmd/Ctrl+K share ONE implementation (S3
        // cancel → §1.3 lives inside it).
        onConnectPill={toggleConnectPill}
        // §4.1: Authenticate (and the session-menu security line) target the
        // Security section; the Settings pill targets General.
        onSecurity={() => openSettings("security")}
        onSettings={() => openSettings("general")}
        connectingSerial={connectingSerial}
        connectError={connectError}
        onConnect={handleConnect}
        onWifiConnect={handleWifiConnect}
        onForget={handleForget}
        onIosGuide={() => setOverlay("ios-guide")}
      />

      {/* §4 — Settings sheet (S10). z-[46]: above the dock (z-45), below S4
          (z-50) — the sheet may not cover the SAS prompt. */}
      <SettingsSheet
        open={overlay === "settings"}
        onOpenChange={(open) => {
          if (!open) setOverlay("none");
        }}
        initialSection={settingsSection}
        onIosGuide={() => setOverlay("ios-guide")}
      />

      {/* S0 welcome (§1) — first launch, flag unset; both exits write it.
          z-60: modal over everything (spec z-order). */}
      <WelcomeOverlay
        open={overlay === "s0"}
        onClose={() => setOverlay("none")}
        // The guide path counts as "seen the welcome" — write the flag too
        // (otherwise closing the guide re-traps the user in S0 next launch).
        onIosGuide={() => {
          completeOnboarding();
          setOverlay("ios-guide");
        }}
      />

      {/* §5 iOS guide — one instance, three entries (connect popover /
          Sheet→Devices / S0 welcome). */}
      <IosGuideOverlay
        open={overlay === "ios-guide"}
        onClose={() => setOverlay("none")}
      />
    </div>
  );
}
