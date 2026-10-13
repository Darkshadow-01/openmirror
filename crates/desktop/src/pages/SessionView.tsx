import { useEffect, useRef, useCallback, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { listen } from "@tauri-apps/api/event";
import { convertFileSrc } from "@tauri-apps/api/core";
import { invoke } from "../lib/ipc";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { LogicalSize } from "@tauri-apps/api/dpi";
import { toast } from "sonner";
import { useSessionStore, type RenderMetrics } from "@/stores/sessionStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { SecurityPanel } from "@/components/SecurityPanel";
import { isUiShortcut, uiChord } from "@/lib/shortcuts";
import { SURFACE_ROOT_ID, openDialogSafely } from "@/lib/dialog";
import {
  publishChip,
  resetControls,
  useControlsStore,
} from "@/surface/controlsStore";
import type { TouchInput } from "@/types/device";

interface RenderFramePayload {
  width: number;
  height: number;
}

let touchPointerId = 0;

// U2 (plan row: "fix DOM Home=122 vs Android 3"): a BARE Home key is
// system navigation — Android KEYCODE_HOME (3) over the raw `send_keycode`
// path. Any modifier held keeps the DOM table's text semantics
// (`map_keycode("Home") → 122`, KEYCODE_MOVE_HOME — cursor to line start,
// Shift+Home selection), so editing text never ejects the user to the
// launcher. Back/Recents have no DOM equivalent at all (toolbar only).
const ANDROID_KEYCODE_HOME = 3;
const ANDROID_KEYCODE_BACK = 4;
const ANDROID_KEYCODE_APP_SWITCH = 187;

type KeyKind = "key" | "nav";

const isPlainHome = (e: {
  code: string;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
}): boolean => e.code === "Home" && !(e.ctrlKey || e.shiftKey || e.altKey || e.metaKey);

/** One send path per kind — a `down` and its `up` must use the same
 *  command (a nav down paired with a mapped up would leave Android
 *  holding an unmatched event). `nav` is the bare-Home path only: the one
 *  keyboard route into `send_keycode`. */
const forwardKey = (
  serial: string,
  code: string,
  kind: KeyKind,
  action: "down" | "up",
): void => {
  const sent =
    kind === "nav"
      ? invoke("send_keycode", { serial, keycode: ANDROID_KEYCODE_HOME, action })
      : invoke("send_key", { serial, code, action });
  sent.catch((err) => console.error("key:", err));
};

/** U2 preset sizes: keep the logical window inside sane bounds — the
 *  fixed presets are already in range; the fit path computes from measured
 *  DOM values, which are finite but could be degenerate in a collapsed
 *  layout. */
const clampWindowSize = (v: number): number =>
  Math.min(8192, Math.max(400, Math.round(v)));

/** Plan §10 Q4 — this device's last-known frame aspect ("WxH" in
 *  sessionStorage per serial), read for the pre-frame placeholder so a
 *  reconnect doesn't jump when frame 1 lands. Null on a first-ever session →
 *  caller falls back to 9/19.5. ponytail: tab-scoped storage (a new tab
 *  re-guesses once); frame dims only, no secrets. */
function lastKnownAspect(serial: string | undefined): number | null {
  if (!serial) return null;
  let raw: string | null;
  try {
    raw = sessionStorage.getItem(`om-aspect:${serial}`);
  } catch {
    return null; // storage blocked (hardened WebView) → first-ever 9/19.5 guess
  }
  if (!raw) return null;
  const [w, h] = raw.split("x").map(Number);
  return w > 0 && h > 0 && Number.isFinite(w / h) ? w / h : null;
}

export default function SessionView() {
  const {
    activeSession,
    updateSession,
    addRecentSession,
    updateMetrics,
    showSecurityPanel,
    toggleSecurityPanel,
  } = useSessionStore();
  const settings = useSettingsStore();
  // D3: one scale-mode shape — the persisted settings-store value wins; the old
  // local fit/1x/2x state (dead, wrong names) is gone.
  const scaleMode = settings.defaultScaleMode;
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const frameRef = useRef<HTMLDivElement>(null);
  const [frameSize, setFrameSize] = useState({ w: 0, h: 0 });
  const [connStatus, setConnStatus] = useState<
    "connecting" | "connected" | "error"
  >("connecting");
  const [hasReceivedFrame, setHasReceivedFrame] = useState(false);

  // HF finding 1 (frozen-frame feedback): a frame that stops arriving while
  // the last picture stays on screen is the mirror's worst live hazard — the
  // operator keeps clicking a photograph. lastFrameAt is ref-only (a per-frame
  // write that must never render — P5); `stalled` flips only on transitions
  // from the 1 Hz watchdog below, so a stalled session re-renders at 1 Hz,
  // not at frame rate.
  const lastFrameAtRef = useRef(0);
  const [stalled, setStalled] = useState(false);
  const stalledRef = useRef(false);
  const [stallSeconds, setStallSeconds] = useState(0);
  // HF finding 12: a real confirmation dialog instead of window.confirm().
  const [showDisconnectConfirm, setShowDisconnectConfirm] = useState(false);

  // ── G4: inactivity auto-pause (opt-in — default off, council decision) ───
  // Pause = stop_session for real: the desktop transport is torn down (frames
  // + input stop HERE; the phone keeps its own capture + screen-recording
  // indicator — disclosed in Settings), G1 audit row closes — no new protocol
  // frame; resume mirrors the Dashboard connect flow (forward-only on USB).
  const [paused, setPaused] = useState(false);
  const pausedRef = useRef(false);
  const [resuming, setResuming] = useState(false);
  const resumingRef = useRef(false);
  // security-reviewer F1: held across pauseSession's whole async span
  // (stop_session) — resume must not race a stop in flight, or a
  // return-to-desk burst can wedge against a half-dead session.
  const stoppingRef = useRef(false);
  // appsec U1 🟡1: codes whose `down` was actually forwarded — the matching
  // `up` must survive a focus change (the Ctrl+W dialog steals focus
  // mid-chord, the canvas keyup never runs, and the phone would hold a
  // phantom modifier until the next press). U2: remembers WHICH path
  // carried the `down` (DOM-mapped vs raw keycode) so a pair never
  // straddles the two — a bare-Home nav down flushed as a mapped up would
  // leave Android holding an unmatched event.
  const forwardedDownRef = useRef<Map<string, KeyKind>>(new Map());
  // appsec U1 🟡4: at most one disconnect in flight per dialog open — a
  // double-click lands a second stop_session + duplicate recent-session row.
  const disconnectingRef = useRef(false);
  const [autoPauseMin, setAutoPauseMin] = useState(0);
  // Metrics update activeSession several times per second — the idle-timer
  // effect below must depend on SERIAL (a primitive), never the session
  // object, or the clock would re-arm every frame and never fire.
  const [sessionEpoch, setSessionEpoch] = useState(0);

  useEffect(() => {
    invoke("get_auto_pause_minutes")
      .then(setAutoPauseMin)
      .catch((e) => console.error("auto_pause:", e));
  }, []);

  const session = activeSession;

  const serial = session?.deviceSerial;
  const cancelledRef = useRef(false);

  // CR r4 🟡1: "has a frame EVER been seen this session" — the S3 cancel
  // signal. It survives the [serial, sessionEpoch] effect below resetting
  // `hasReceivedFrame` on the stall watchdog's epoch bump (a retry window is
  // S7, not S3), so it flips ONLY on a serial change: a new session starts
  // "never seen", a reconnect of the SAME session stays "seen".
  const frameSeenRef = useRef(false);
  useEffect(() => {
    frameSeenRef.current = false;
  }, [serial]);

  useEffect(() => {
    if (!serial) return;
    // Narrowed copy: `serial` is `string | undefined`, and the hoisted
    // `tryConnect` closure below can't see the guard's narrowing. Capturing a
    // `const` here satisfies start_raw_session's `serial: string` arg (the
    // typed `invoke` wrapper surfaced this) without changing runtime behaviour.
    const devSerial = serial;
    cancelledRef.current = false;
    setHasReceivedFrame(false);
    let cancelled = false;
    async function tryConnect() {
      while (!cancelled) {
        try {
          setConnStatus("connecting");
          await invoke("start_raw_session", { serial: devSerial, port: 7100 });
          if (!cancelled) setConnStatus("connected");
          return;
        } catch (e) {
          if (cancelled) return;
          console.error("start_raw_session:", e);
          setConnStatus("error");
          await new Promise((r) => setTimeout(r, 2000));
        }
      }
    }
    tryConnect();
    // ponytail: no stop_session in cleanup — backend detects TCP disconnect
    // naturally. Calling stop_session here caused session churn: cleanup fires,
    // kills the reader, effect re-runs, starts new session, repeat.
    return () => {
      cancelled = true;
      cancelledRef.current = true;
    };
    // sessionEpoch: G4 resume bumps it to re-run this effect (fresh connect /
    // handshake) after an auto-paused stop_session.
  }, [serial, sessionEpoch]);

  // Device test 2026-10-11 (U1 HF 1 re-fit): disconnect is EVENT-DRIVEN.
  // Rust emits `session:ended` when the reader dies on real transport death
  // (EOF/IO error). Frame SILENCE is not death — MediaProjection legitimately
  // goes quiet on a static screen, and the old 2s frame-gap watchdog fired a
  // false "Connection lost" (plus reconnect churn) on every idle phone. The
  // frame ping below still CLEARS a stall the instant frames resume, so a
  // recovered stream heals without the overlay ever being wrong.
  useEffect(() => {
    if (!serial) return;
    const unlisten = listen<string>("session:ended", (e) => {
      if (e.payload !== serial) return; // another device's death is not ours
      stalledRef.current = true;
      setStalled(true);
      setStallSeconds(0);
      setSessionEpoch((n) => n + 1); // kick the reconnect loop (tryConnect)
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, [serial]);

  // Stall seconds ticker for the overlay counter — armed only while stalled.
  useEffect(() => {
    if (!stalled) return;
    const startedAt = Date.now();
    setStallSeconds(0);
    const id = setInterval(() => {
      setStallSeconds(Math.min(999, Math.floor((Date.now() - startedAt) / 1000)));
    }, 1000);
    return () => clearInterval(id);
  }, [stalled]);

  // Track C (binary frame pipeline): `render:frame` is now only a
  // {width,height} PING — the RGBA bytes are pulled over the `frame:` URI
  // scheme. Single-flight: one fetch at a time, a ping landing mid-flight is
  // coalesced into ONE trailing pull (newest-wins — the Rust slot serves
  // whatever is newest, 204 when nothing is).
  const framePullBusyRef = useRef(false);
  const framePullPendingRef = useRef(false);

  // Listen for frame pings; paint is a binary fetch + putImageData (no base64)
  useEffect(() => {
    const pullFrame = async (): Promise<void> => {
      if (framePullBusyRef.current) {
        framePullPendingRef.current = true; // trailing pull after this flight
        return;
      }
      framePullBusyRef.current = true;
      try {
        const res = await fetch(convertFileSrc("frame", "frame"));
        if (res.status !== 200) return; // 204: no new frame — keep last bitmap
        const w = Number(res.headers.get("x-frame-w"));
        const h = Number(res.headers.get("x-frame-h"));
        const buf = await res.arrayBuffer();
        const canvas = canvasRef.current;
        const ctx = canvas?.getContext("2d");
        if (!canvas || !ctx) return;

        const imageData = new ImageData(new Uint8ClampedArray(buf), w, h);
        if (!hasReceivedFrame) setHasReceivedFrame(true);
        frameSeenRef.current = true; // CR r4 🟡1 — survives epoch re-runs

        // Canvas ≡ device rect (the CSS layout does the fit — no letterbox math
        // here), so the frame covers the entire backing store. drawImage still
        // scales because the backing store is CSS×DPR, not the frame's native size.
        const tempCanvas = document.createElement("canvas");
        tempCanvas.width = w;
        tempCanvas.height = h;
        const tempCtx = tempCanvas.getContext("2d");
        if (tempCtx) {
          tempCtx.putImageData(imageData, 0, 0);
          ctx.drawImage(tempCanvas, 0, 0, canvas.width, canvas.height);
        }
      } catch (err) {
        // Fetch/paint failure: log the error NAME only — never a throw loop.
        console.error("frame pull:", err instanceof Error ? err.name : "UnknownError");
      } finally {
        framePullBusyRef.current = false;
        if (framePullPendingRef.current) {
          framePullPendingRef.current = false;
          void pullFrame();
        }
      }
    };

    const unlisten = listen<RenderFramePayload>("render:frame", (e) => {
      const { width, height } = e.payload;

      // HF finding 1: the watchdog heartbeat — written before any guard so a
      // frame counts even while the canvas isn't attached yet, and a live
      // frame clears a stalled state the moment the stream recovers.
      lastFrameAtRef.current = Date.now();
      if (stalledRef.current) {
        stalledRef.current = false;
        setStalled(false);
        setStallSeconds(0);
      }

      // Plan §10 Q4: persist this device's aspect so the pre-frame placeholder
      // can hold frame 1's box across remounts (guarded write — once per
      // aspect, not once per frame). Deliberately ABOVE the canvas guards:
      // frame metadata must survive even when the canvas isn't attached yet.
      // try/catch: a hardened WebView may block storage — persistence is
      // optional and must never break frame rendering.
      try {
        const devSerial = useSessionStore.getState().activeSession?.deviceSerial;
        if (devSerial) {
          const key = `om-aspect:${devSerial}`;
          const dims = `${width}x${height}`;
          if (sessionStorage.getItem(key) !== dims) sessionStorage.setItem(key, dims);
        }
      } catch {
        /* storage blocked → first-ever 9/19.5 guess */
      }

      const canvas = canvasRef.current;
      if (!canvas) return;
      const ctx = canvas.getContext("2d");
      if (!ctx) return;

      // Track frame size for input coordinate mapping. P5 compare-before-set:
      // this handler runs per frame — a fresh {w,h} object every time made
      // React re-render the whole view at frame rate with identical dims.
      // Returning the previous state makes React bail out (Object.is).
      setFrameSize((prev) =>
        prev.w === width && prev.h === height ? prev : { w: width, h: height },
      );

      void pullFrame();
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  // Listen for render metrics
  const lastMetricsAt = useRef(0);
  useEffect(() => {
    const unlisten = listen("render:metrics", (e) => {
      // P5: render_frame() in render/mod.rs emits this per frame. Leading-edge
      // throttle to 4 Hz — store writes create a new activeSession object, so
      // every event re-rendered all whole-store subscribers (SessionView,
      // Toolbar latency) at frame rate.
      const now = Date.now();
      if (now - lastMetricsAt.current < 250) return;
      lastMetricsAt.current = now;
      updateMetrics(e.payload as RenderMetrics);
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  // Listen for SAS fingerprint after handshake
  useEffect(() => {
    const unlisten = listen<string>("session:fingerprint", (e) => {
      const { setFingerprint } = useSessionStore.getState();
      setFingerprint(e.payload);
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  // Listen for auto-trusted peers (TOFU: peer already trusted)
  useEffect(() => {
    const unlisten = listen<string>("session:auto-trusted", () => {
      const { setSasVerified } = useSessionStore.getState();
      setSasVerified(true);
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  // Sync canvas backing with the device-frame element's CSS size (the canvas
  // fills the frame 100%, so frame CSS size ≡ the touch-mapping canvas size)
  const syncCanvasSize = useCallback(() => {
    const canvas = canvasRef.current;
    const frame = frameRef.current;
    if (!canvas || !frame) return;
    const rect = frame.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    const w = Math.floor(rect.width * dpr);
    const h = Math.floor(rect.height * dpr);
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    // Touch-payload width/height are deliberately NOT stored in state here:
    // they are measured live in sendTouch, so a tap during the D4 150ms size
    // morph carries the canvas's ACTUAL current CSS size (a state snapshot
    // taken at transition start would be stale by up to 1.5×).
  }, []);

  useEffect(() => {
    syncCanvasSize();
    window.addEventListener("resize", syncCanvasSize);
    return () => window.removeEventListener("resize", syncCanvasSize);
  }, [syncCanvasSize]);

  // D4 finding 5: a canceled morph (e.g. reduced-motion toggled mid-transition)
  // fires `transitioncancel` instead of `transitionend`, leaving the backing
  // stale until the next resize. React 18 types expose no onTransitionCancel,
  // so attach it natively (React's onTransitionEnd in JSX handles the end).
  useEffect(() => {
    const el = frameRef.current;
    if (!el) return;
    const sync = () => syncCanvasSize();
    el.addEventListener("transitioncancel", sync);
    return () => el.removeEventListener("transitioncancel", sync);
  }, [syncCanvasSize]);

  // Rotation swaps frame dimensions WITHOUT a window resize — re-sync the canvas
  // backing after the aspect-ratio change has been laid out (deps are the numeric
  // dims so per-frame state updates don't re-run it). Scale mode changes the
  // frame's CSS size the same way (no window resize either) — the backing must
  // re-sync on mode switches too, which is what makes `scaleMode` load-bearing
  // under reduced-motion, where no transitionend ever fires.
  // D4: with the size transition on .device-frame this effect now runs at
  // transition START, measuring the from-value — i.e. a no-op for rotation/mode
  // changes (the backing already equals the pre-transition size) — while the
  // morph runs and the backing goes stale (canvas stretches with the frame).
  // The frame's onTransitionEnd does the real sync at the FINAL size. Keep
  // both: reduced-motion / zero-duration layouts never fire transitionend, and
  // this effect covers mounts and window resizes. One mechanism — both paths
  // funnel into syncCanvasSize, whose `canvas.width !== w` guard makes the
  // redundant call a no-op, so the clearing canvas resize happens only when the
  // size actually changed (no flicker on repeat syncs).
  useEffect(() => {
    syncCanvasSize();
  }, [frameSize.w, frameSize.h, scaleMode, syncCanvasSize]);

  // (l) the canvas is deliberately NOT auto-focused on mount: a programmatic
  // .focus() counts as keyboard focus, so :focus-visible matched and the 2px
  // brand inset ring was painted on every fresh session with no keyboard in
  // sight (ui #4, pixel-verified). Typing still reaches the device because the
  // canvas keeps tabIndex=0 as the first tab stop — Tab enters it with a real
  // key press, which is exactly when the ring belongs. The other .focus()
  // sites below are intentional returns AFTER a dismissal (HF-5). Nothing
  // reads this on mount: both u2 keyboard tests focus the canvas explicitly.
  useEffect(() => {
    if (canvasRef.current) canvasRef.current.tabIndex = 0;
  }, []);

  const handleDisconnect = async () => {
    // appsec U1 🟡3/🟡4: no disconnect while a pause/resume is in flight (a
    // click can land in the window before the pause's stop settles — the old
    // path raced resume's establish_forward against stop's
    // forward_remove_all, leaving a dangling adb forward), and exactly one
    // in-flight disconnect per dialog open.
    if (stoppingRef.current || resumingRef.current || disconnectingRef.current)
      return;
    disconnectingRef.current = true;
    if (session) {
      // Close the audit row with an honest user-initiated reason (G4-a).
      try {
        await invoke("stop_session", {
          serial: session.deviceSerial,
          reason: "user_stop",
        });
      } catch (e) {
        console.error("stop_session (disconnect):", e);
      }
      updateSession({ state: "disconnected" });
      addRecentSession({ ...session, state: "disconnected" });
    }
    // No navigation — the surface swaps to the S1 empty shell on the
    // `disconnected` state itself (redesign-spec §1.3: S5/S6 → confirm → S1).
  };

  // ── G4 pause/resume ──────────────────────────────────────────────────────
  const pauseSession = useCallback(async () => {
    if (!session || pausedRef.current) return;
    pausedRef.current = true;
    stoppingRef.current = true; // blocks resume until the stop completes (F1)
    setPaused(true);
    // appsec U1 🟡3: a stale disconnect dialog surviving into the pause would
    // let a late "Disconnect" race the resume — dismiss it.
    setShowDisconnectConfirm(false);
    // End the desktop session for real — transport torn down (frames and
    // input stop reaching THIS computer) and the G1 audit row closes at this
    // boundary (no protocol pause frame; wire untouched). The phone keeps its
    // own capture + screen-recording indicator running until reconnected —
    // disclosed in the Settings copy.
    try {
      await invoke("stop_session", {
        serial: session.deviceSerial,
        reason: "auto_pause",
      });
    } catch (e) {
      console.error("stop_session (auto-pause):", e);
    } finally {
      stoppingRef.current = false; // stop settled — a pending resume may proceed
    }
  }, [session]);

  const resumeSession = useCallback(async () => {
    // Single-flight (code-reviewer 🔴1 / human-factors HF-1): a return-to-desk
    // burst and the Resume button's own pointerdown+click both land here —
    // stacked resumes would re-run the connect path per event. stoppingRef
    // (security-reviewer F1): the stop must settle first — resuming against a
    // stop in flight lets stop_session tear down the fresh forward (wedge).
    if (
      !session ||
      !pausedRef.current ||
      resumingRef.current ||
      stoppingRef.current
    )
      return;
    resumingRef.current = true;
    setResuming(true);
    setConnStatus("connecting");
    // Backend sas_verified was reset by stop_session — demote the frontend
    // flag NOW so the verified badge can't lie across the resume. Nothing
    // auto-re-verifies on USB (the session:fingerprint listener only stores
    // the string): the user confirms once in the SecurityPanel; trusted WiFi
    // peers come back via session:auto-trusted.
    updateSession({ sasVerified: false });
    const serial = session.deviceSerial;
    try {
      // Mirror the Dashboard connect flow, but forward-only on USB: the
      // device service survived the pause — only the adb forward was removed,
      // so re-deploying would force-stop it and re-prompt for screen-
      // recording consent on the phone for nothing.
      if (session.transport === "wifi") {
        await invoke("connect_wifi", { serial });
      } else {
        await invoke("establish_forward", { serial, port: 7100 });
      }
      pausedRef.current = false;
      setPaused(false);
      // Drop the stale frame BEFORE the paint that reveals the view — no
      // frozen pre-pause frame between the scrim and "Connecting…"
      // (human-factors HF-4).
      setHasReceivedFrame(false);
      // HF finding 1: resume starts a fresh frame clock — the pause gap must
      // not read as a stall, and a stale stalled overlay must not survive
      // across the pause (the connection overlay owns the resume story).
      lastFrameAtRef.current = 0;
      if (stalledRef.current) {
        stalledRef.current = false;
        setStalled(false);
        setStallSeconds(0);
      }
      setSessionEpoch((n) => n + 1);
      // Button-resume leaves focus on the unmounted overlay (→ body): put it
      // back on the canvas so typing reaches the device again (HF-5).
      canvasRef.current?.focus();
    } catch (e) {
      // Stay paused — the overlay's Try-again button is the retry path.
      console.error("resume (auto-pause):", e);
      setConnStatus("error");
    } finally {
      resumingRef.current = false;
      setResuming(false);
    }
  }, [session, updateSession]);

  // Latest-closure refs so the idle-timer effect below depends only on
  // primitives (metrics churn must never re-arm the clock).
  const pauseRef = useRef(pauseSession);
  const resumeRef = useRef(resumeSession);
  pauseRef.current = pauseSession;
  resumeRef.current = resumeSession;

  useEffect(() => {
    // Opt-in only (off by default); gated on a LIVE view so the clock can
    // never fire mid-connect and tear down a forward the retry loop needs
    // (code-reviewer 🟡5). hasReceivedFrame in the deps makes resume re-arm
    // structurally: it flips false during reconnect (cleanup), true on frame
    // 1 (fresh arm).
    if (!serial || !autoPauseMin || !hasReceivedFrame) return;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const arm = () => {
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => {
        if (!cancelled) void pauseRef.current();
      }, autoPauseMin * 60_000);
    };
    // Activity ALWAYS re-arms (unconditional — code-reviewer 🟡3 / HF-2: the
    // resume branch must not skip arm(), or a keyboard/Resume-button resume
    // with no further events leaves the feature silently disarmed). A timer
    // firing while still paused hits pauseSession's pausedRef guard (no-op).
    const onActivity = () => {
      arm();
      if (pausedRef.current) void resumeRef.current();
    };
    arm();
    window.addEventListener("mousemove", onActivity, { passive: true });
    window.addEventListener("pointerdown", onActivity, { passive: true });
    window.addEventListener("keydown", onActivity);
    window.addEventListener("wheel", onActivity, { passive: true });
    return () => {
      cancelled = true;
      if (timer) clearTimeout(timer);
      window.removeEventListener("mousemove", onActivity);
      window.removeEventListener("pointerdown", onActivity);
      window.removeEventListener("keydown", onActivity);
      window.removeEventListener("wheel", onActivity);
    };
  }, [serial, autoPauseMin, hasReceivedFrame]);

  // HF finding 7 (success-gated actions): capture runs only against a live
  // connected frame — the Toolbar mirrors this as aria-disabled, and the
  // guard here is the actual enforcement (a dead control that still fires is
  // worse than no control).
  const captureEnabled = hasReceivedFrame && connStatus === "connected" && !paused;

  // HF finding 10: BOTH APKs dispatch Rotate as an explicit no-op (G0 arm) —
  // the old button lied (optimistic local rotation + a "successful"
  // send_rotate + an honest-looking audit row for an action the phone
  // ignores). Honest no-op until the deferred A/B rotation decision;
  // presentation rotation still works when the DEVICE rotates itself (frame
  // morph). The Toolbar carries the user-facing why (rotateDisabledReason).
  const handleRotate = useCallback(() => {
    // intentionally a no-op — see comment above
  }, []);

  // U2: Android nav cluster — a tap is a down+up pair on the raw keycode
  // channel (no DOM code maps to BACK/APP_SWITCH). iOS and paused are dead
  // controls: navDisabledReason carries the why, the handler re-checks for
  // defense in depth (aria-disabled does not block clicks).
  const handleNav = useCallback(
    (keycode: number) => {
      if (!session || session.platform === "ios" || pausedRef.current) return;
      void (async () => {
        // A rejected `down` skips the `up` on purpose: the device never saw
        // the press, so there is nothing to release (no unmatched event —
        // the same principle as forwardedDownRef's kind memory).
        let action: "down" | "up" = "down";
        try {
          await invoke("send_keycode", {
            serial: session.deviceSerial,
            keycode,
            action,
          });
          action = "up";
          await invoke("send_keycode", {
            serial: session.deviceSerial,
            keycode,
            action,
          });
        } catch (err) {
          // CR 💭6: keycode + action are the whole point when an `up` fails
          // after a delivered `down` — log both.
          console.error(`nav keycode ${keycode} ${action}:`, err);
          toast.error("Couldn't send navigation key");
        }
      })();
    },
    [session],
  );

  const handleScreenshot = useCallback(async () => {
    if (!session || !captureEnabled) return;
    try {
      const pngData = await invoke("take_screenshot", { serial: session.deviceSerial });
      const blob = new Blob([new Uint8Array(pngData)], { type: "image/png" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `screenshot-${session.deviceSerial}-${Date.now()}.png`;
      a.click();
      URL.revokeObjectURL(url);
      toast.success("Screenshot saved"); // HF 7: success is confirmed, not silent
    } catch (e) {
      console.error("Failed to take screenshot:", e);
      toast.error("Screenshot failed");
    }
  }, [session, captureEnabled]);

  // Cycles fit → native → integer → fit; setDefaultScaleMode persists via
  // zustand persist (localStorage["openmirror-settings"]).
  const handleScale = useCallback(() => {
    const modes = ["fit", "native", "integer"] as const;
    const next = (modes.indexOf(settings.defaultScaleMode) + 1) % modes.length;
    settings.setDefaultScaleMode(modes[next]);
  }, [settings.defaultScaleMode, settings.setDefaultScaleMode]);

  // U2 preset sizes: clean capture dims (720p/1080p — feeds the OBS story)
  // and fit-to-device (frame at 1:1). Presentation only — live while paused
  // and on iOS (window size is not device control). Fit adds the VIEWPORT
  // content box's chrome (fixed sidebar + viewport padding) to the native
  // dims — measured off the container, never the canvas: the canvas rect
  // carries centering slack on the un-clamped axis (chrome + slack) and
  // still interpolates through the 150ms frame morph; the content box is
  // invariant under both, so the result is exact with no settle wait.
  const handleWindowPreset = useCallback(
    async (preset: "720p" | "1080p" | "fit") => {
      try {
        if (preset === "720p" || preset === "1080p") {
          const [w, h] = preset === "720p" ? [1280, 720] : [1920, 1080];
          await getCurrentWindow().setSize(new LogicalSize(w, h));
          return;
        }
        if (!frameSize.w || !frameSize.h) return;
        if (settings.defaultScaleMode !== "fit") settings.setDefaultScaleMode("fit");
        const vp = frameRef.current?.parentElement;
        if (!vp) return;
        const cs = getComputedStyle(vp);
        const availW =
          vp.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
        const availH =
          vp.clientHeight - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom);
        await getCurrentWindow().setSize(
          new LogicalSize(
            clampWindowSize(frameSize.w + (window.innerWidth - availW)),
            clampWindowSize(frameSize.h + (window.innerHeight - availH)),
          ),
        );
      } catch (err) {
        console.error("window size:", err);
        toast.error("Couldn't resize window");
      }
    },
    [
      frameSize.w,
      frameSize.h,
      settings.defaultScaleMode,
      settings.setDefaultScaleMode,
    ],
  );

  // ── Dock/session-menu publish (redesign-spec §1.1/§2) ───────────────────
  // SessionView is the single writer of session controls: the dock's
  // primary/secondary tiers and the session-menu rows read them from the
  // store (the old <Toolbar> props, verbatim handlers + honest-disable
  // reasons). Publish has NO per-dep cleanup — a reset/republish pair would
  // flash every control to its default for a frame; the mount-scoped effect
  // below owns teardown (unmount ⇒ no orphan handlers against a dead
  // session, chip back to `off`).
  const navBack = useCallback(() => handleNav(ANDROID_KEYCODE_BACK), [handleNav]);
  const navHome = useCallback(() => handleNav(ANDROID_KEYCODE_HOME), [handleNav]);
  const navRecents = useCallback(
    () => handleNav(ANDROID_KEYCODE_APP_SWITCH),
    [handleNav],
  );
  const openDisconnect = useCallback(
    () => void openDialogSafely(() => setShowDisconnectConfirm(true)),
    [],
  );

  // §3.2 reasons (session-scoped). Nav keeps the shipped iOS/paused matrix;
  // clipboard adds the new SAS gate reason (§3.2 — "Verify the device
  // first"); rotate keeps both shipped reasons; screenshot/fit key off the
  // live-frame contract (HF 7).
  const navReason =
    session?.platform === "ios"
      ? "iPhone mirroring is view-only"
      : paused
        ? "Session paused"
        : undefined;
  const clipReason =
    navReason ??
    // §3.2 / C3: `send_clipboard` opens with an UNCONDITIONAL
    // `require_sas_verified` gate (commands/input.rs) — the pill must not
    // key off the Require-SAS *setting*, or the pill enables while every
    // send fails closed.
    (session && !session.sasVerified ? "Verify the device first" : undefined);
  const rotateReason =
    session?.platform === "ios"
      ? "iPhone mirroring is view-only"
      : "device-side rotation is not implemented yet";
  const shotReason = paused
    ? "Session paused"
    : captureEnabled
      ? undefined
      : "Waiting for a live frame";
  const fitReason =
    frameSize.w > 0 && frameSize.h > 0 ? undefined : "Waiting for a live frame";

  useEffect(() => {
    useControlsStore.setState({
      screenshot: handleScreenshot,
      navBack,
      navHome,
      navRecents,
      rotate: handleRotate,
      scale: handleScale,
      windowPreset: handleWindowPreset,
      disconnect: openDisconnect,
      screenshotDisabledReason: shotReason,
      clipboardDisabledReason: clipReason,
      navDisabledReason: navReason,
      rotateDisabledReason: rotateReason,
      windowFitDisabledReason: fitReason,
    });
  }, [
    handleScreenshot,
    navBack,
    navHome,
    navRecents,
    handleRotate,
    handleScale,
    handleWindowPreset,
    openDisconnect,
    shotReason,
    clipReason,
    navReason,
    rotateReason,
    fitReason,
  ]);

  useEffect(() => resetControls, []);

  // Chip payload — guarded (P5): the metrics stream publishes several times
  // a second; identical values never create a store write.
  useEffect(() => {
    publishChip({
      frameLive: hasReceivedFrame,
      frameSeen: frameSeenRef.current,
      connStatus,
      stalled,
      paused,
      latencyMs: session?.latencyMs ?? null,
      startedAt: session?.startedAt ?? null,
    });
  }, [
    hasReceivedFrame,
    frameSeenRef,
    connStatus,
    stalled,
    paused,
    session?.latencyMs,
    session?.startedAt,
  ]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // One predicate for "the desktop consumes this chord" (code-review 🟡3):
      // hand-written copies here drift from the canvas guard the moment U2
      // adds a chord — uiChord is the single source of truth. §6.2: only
      // fullscreen (F11) and disconnect (Ctrl/Meta+W) ACT here — they are
      // session-scoped. Settings/connect/screenshot are consumed (flushed,
      // never forwarded) and handled by Surface's window listener.
      const chord = uiChord(e);
      if (!chord) return;
      // code-review merge gate (phantom key): both keyup guards swallow the
      // `up` once the chord is consumed — release every key the phone already
      // holds HERE, before the chord acts; delete-first mirrors the flusher.
      const held = [...forwardedDownRef.current];
      forwardedDownRef.current.clear();
      if (session && !pausedRef.current) {
        for (const [code, kind] of held) forwardKey(session.deviceSerial, code, kind, "up");
      }
      if (chord === "fullscreen") {
        e.preventDefault();
        // HF finding 12: element-fullscreen (documentElement fullscreened the
        // whole window chrome too) — now on the SURFACE root: the dock lives
        // OUTSIDE SessionView, so fullscreening only this view would hide the
        // controls (and the disconnect entry) while fullscreen.
        if (document.fullscreenElement) {
          document.exitFullscreen();
        } else {
          // a11y F3: Radix portals dialogs to <body>, OUTSIDE the fullscreen
          // element — ENTRY here would strand the dialog's focus trap on
          // invisible content. EXIT stays ungated (it only restores normal
          // rendering); same early-out pattern as the Ctrl+W paused guard.
          // Any Surface-owned overlay (settings sheet, S0 welcome, iOS guide,
          // dock popovers) portals the same way — the publish attribute on
          // the surface root is the single source for "an overlay is up".
          const overlay = document
            .getElementById(SURFACE_ROOT_ID)
            ?.getAttribute("data-surface-overlay");
          if (
            showDisconnectConfirm ||
            showSecurityPanel ||
            (overlay != null && overlay !== "none")
          )
            return;
          document
            .getElementById(SURFACE_ROOT_ID)
            ?.requestFullscreen()
            .catch(() => {});
        }
        return;
      }
      // Ctrl/Meta+W. preventDefault BEFORE the paused check (code-review
      // 🟡5): otherwise a paused session leaks the chord to the WebView's
      // default action. The other three chords (settings/connect/screenshot)
      // act in Surface's listener — consumed here (flush above), not acted.
      if (chord !== "disconnect") return;
      e.preventDefault();
      // G4: while paused a disconnect would race an in-flight resume
      // (orphan forward); the window activity listener resumes instead.
      if (pausedRef.current) return;
      // HF finding 12: a real dialog — window.confirm() blocked the
      // WebView synchronously and was neither focus-trapped nor announced.
      // a11y F3 (reverse): fullscreen exits first, so the portal lands in
      // normal rendering.
      void openDialogSafely(() => setShowDisconnectConfirm(true));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [showDisconnectConfirm, showSecurityPanel, session]);

  // appsec U1 🟡1 (pairing): the window listener above is keydown-only — when
  // the Ctrl+W dialog opens mid-chord, focus moves to Cancel, the canvas keyup
  // never fires, and the phone would hold a phantom Ctrl until the next press
  // (the U1 dialog swap regressed this; window.confirm() never moved focus).
  // Flush the `up` at window level for any tracked code. Bubble order runs the
  // canvas keyup first (target handlers before window) and IT deletes the
  // entry, so the normal path never double-sends; guards mirror the canvas
  // keyup exactly, and delete-first is safe because the keyup event itself
  // ends the pairing (a paused/ios skip leaves nothing to flush — the session
  // is gone).
  useEffect(() => {
    const onKeyUp = (e: KeyboardEvent) => {
      // U2: flush on the same path the `down` used (nav vs mapped).
      const kind = forwardedDownRef.current.get(e.code) ?? "key";
      if (!forwardedDownRef.current.delete(e.code)) return; // not ours, or already sent
      if (!session) return;
      if (pausedRef.current) return;
      if (session.platform === "ios") return;
      if (e.key === "Tab" || e.key === "Escape") return;
      if (isUiShortcut(e)) return;
      forwardKey(session.deviceSerial, e.code, kind, "up");
    };
    window.addEventListener("keyup", onKeyUp);
    return () => window.removeEventListener("keyup", onKeyUp);
  }, [session]);

  // ── Input Handlers ──────────────────────────────────────────────────────

  const sendTouch = useCallback(
    (action: string, x: number, y: number, pointerId: number) => {
      // G4: no touch leaves the desktop while paused (defense in depth — the
      // overlay already swallows pointer targets).
      if (pausedRef.current) return;
      // D1 contract: x/y are CANVAS-ELEMENT-relative (handlers below use
      // nativeEvent.offsetX/offsetY and clientX - canvas.getBoundingClientRect().left),
      // both scroll-immune by construction — offset* is target-relative, and
      // getBoundingClientRect() already accounts for the container's
      // scrollLeft/scrollTop (D3: subtracting scroll offsets would be a DOUBLE
      // correction and wrong). width/height are sizes, not positions, so they
      // are scroll-independent too.
      //
      // width/height are measured LIVE (not from state): during the D4 150ms
      // size morph the canvas's actual CSS size differs from any snapshot
      // taken at transition start — the payload must equal the canvas the
      // click landed on (review D3/D4 finding 1). Round: TouchInput.width/height
      // are u32 — fractional CSS px would be rejected by serde.
      const canvas = canvasRef.current;
      if (!session || !canvas || !frameSize.w || !frameSize.h) return;
      const rect = canvas.getBoundingClientRect();
      const width = Math.round(rect.width);
      const height = Math.round(rect.height);
      // Zero dims map to device (0,0) in Rust — reject rather than inject a
      // phantom top-left tap
      if (!width || !height) return;
      const input: TouchInput = {
        action,
        x,
        y,
        pointer_id: pointerId,
        width,
        height,
        frame_w: frameSize.w,
        frame_h: frameSize.h,
      };
      invoke("send_touch", { serial: session.deviceSerial, input }).catch(
        (e) => console.error("touch:", e),
      );
    },
    [session, frameSize],
  );

  // HF finding 3 (lost-pointer cancel): press-drag-release must never leave a
  // phantom pointer held on the device. Pointer Events + setPointerCapture
  // keep move/up flowing while the cursor is OFF the canvas (a drag that
  // overshoots the frame or slides onto the toolbar band used to send `down`
  // and never `up` — Android held the pointer forever). Capture releases
  // implicitly on pointerup; `cancel` fires on lost capture, pointer
  // cancellation (stylus/touch takeover), window blur, or tab hide. Coords
  // stay offsetX/offsetY (target-relative under capture — out-of-canvas
  // offsets are clamped in controls/input.rs). pointerType "touch" is
  // excluded: the Touch Event handlers below own touch input, and pointerdown
  // would otherwise double-fire with touchstart.
  // Track whether a scroll (wheel) happened since last pointerdown.
  // On laptop touchpads: down → wheel → up. Without this,
  // the down+up at the same position triggers input_tap on Android.
  const scrolledSinceDown = useRef(false);
  const activePointerIdRef = useRef<number | null>(null);
  const lastPointerPos = useRef({ x: 0, y: 0 });

  const handlePointerDown = useCallback(
    (e: React.PointerEvent) => {
      if (session?.platform === "ios") return;
      if (e.button !== 0) return; // only primary button
      if (e.pointerType === "touch") return; // Touch Events own touch input
      if (pausedRef.current) return; // never arm an id the send path would drop
      scrolledSinceDown.current = false;
      touchPointerId++;
      activePointerIdRef.current = touchPointerId;
      lastPointerPos.current = { x: e.nativeEvent.offsetX, y: e.nativeEvent.offsetY };
      e.currentTarget.setPointerCapture?.(e.pointerId);
      sendTouch("down", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
    },
    [session, sendTouch],
  );

  const handlePointerMove = useCallback(
    (e: React.PointerEvent) => {
      if (session?.platform === "ios" || !e.buttons) return;
      if (e.pointerType === "touch") return;
      if (activePointerIdRef.current == null) return; // no stray moves without a down
      lastPointerPos.current = { x: e.nativeEvent.offsetX, y: e.nativeEvent.offsetY };
      sendTouch("move", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
    },
    [session, sendTouch],
  );

  const handlePointerUp = useCallback(
    (e: React.PointerEvent) => {
      if (session?.platform === "ios") return;
      if (e.pointerType === "touch") return;
      if (activePointerIdRef.current == null) return;
      activePointerIdRef.current = null;
      if (scrolledSinceDown.current) {
        // Scroll happened — cancel the pending touch, don't tap
        sendTouch("cancel", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
      } else {
        sendTouch("up", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
      }
    },
    [session, sendTouch],
  );

  // HF finding 3: the cancel path — capture lost (element unmounted, pointer
  // stolen by the OS), pointer canceled (stylus button, palm rejection), or
  // the window/tab went away mid-press. Always cancels at the LAST known
  // position (post-retarget events carry no trustworthy offset).
  const cancelActivePointer = useCallback(() => {
    const id = activePointerIdRef.current;
    if (id == null) return;
    activePointerIdRef.current = null;
    const { x, y } = lastPointerPos.current;
    sendTouch("cancel", x, y, id);
  }, [sendTouch]);

  useEffect(() => {
    const cancel = () => cancelActivePointer();
    const onVisibility = () => {
      if (document.visibilityState === "hidden") cancelActivePointer();
    };
    window.addEventListener("blur", cancel);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.removeEventListener("blur", cancel);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [cancelActivePointer]);

  // ── Touch handlers (for touchscreen laptops) ────────────────────────────
  const activeTouches = useRef<Map<number, { x: number; y: number }>>(new Map());

  const handleTouchStart = useCallback(
    (e: React.TouchEvent) => {
      if (session?.platform === "ios") return;
      e.preventDefault();
      const canvas = canvasRef.current;
      if (!canvas) return;
      const rect = canvas.getBoundingClientRect();
      for (const touch of Array.from(e.changedTouches)) {
        const x = touch.clientX - rect.left;
        const y = touch.clientY - rect.top;
        activeTouches.current.set(touch.identifier, { x, y });
        sendTouch("down", x, y, touch.identifier);
      }
    },
    [session, sendTouch],
  );

  const handleTouchMove = useCallback(
    (e: React.TouchEvent) => {
      if (session?.platform === "ios") return;
      e.preventDefault();
      const canvas = canvasRef.current;
      if (!canvas) return;
      const rect = canvas.getBoundingClientRect();
      for (const touch of Array.from(e.changedTouches)) {
        const x = touch.clientX - rect.left;
        const y = touch.clientY - rect.top;
        activeTouches.current.set(touch.identifier, { x, y });
        sendTouch("move", x, y, touch.identifier);
      }
    },
    [session, sendTouch],
  );

  const handleTouchEnd = useCallback(
    (e: React.TouchEvent) => {
      if (session?.platform === "ios") return;
      e.preventDefault();
      const canvas = canvasRef.current;
      if (!canvas) return;
      const rect = canvas.getBoundingClientRect();
      for (const touch of Array.from(e.changedTouches)) {
        const prev = activeTouches.current.get(touch.identifier);
        const x = prev?.x ?? (touch.clientX - rect.left);
        const y = prev?.y ?? (touch.clientY - rect.top);
        activeTouches.current.delete(touch.identifier);
        sendTouch("up", x, y, touch.identifier);
      }
    },
    [session, sendTouch],
  );

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      // G4: keys are activity (they resume) but never reach the device
      // while paused — the session is gone and must not receive input.
      if (pausedRef.current) return;
      if (session?.platform === "ios") return;
      // P4 blocker 1 (WCAG 2.1.1/2.1.2): Tab and Escape are reserved for the
      // UI — never swallowed, never forwarded — so keyboard focus can always
      // leave the canvas. Tab moves focus out; the device never sees these keys.
      if (e.key === "Tab" || e.key === "Escape") return;
      // HF finding 6 (modifier guard): chords the desktop consumes itself
      // (Ctrl+W, F11 — window listener below) are never forwarded piecemeal
      // as raw key events, which left Ctrl/F11 stuck on the phone.
      if (isUiShortcut(e.nativeEvent)) return;
      e.preventDefault();
      // U2 modifier guard: bare Home = system navigation (raw keycode 3);
      // any modifier held falls through to the DOM table (122 MOVE_HOME).
      const kind: KeyKind = isPlainHome(e.nativeEvent) ? "nav" : "key";
      forwardedDownRef.current.set(e.code, kind); // paired below or flushed at window level
      forwardKey(session!.deviceSerial, e.code, kind, "down");
    },
    [session],
  );

  const handleKeyUp = useCallback(
    (e: React.KeyboardEvent) => {
      if (pausedRef.current) return;
      if (session?.platform === "ios") return;
      if (e.key === "Tab" || e.key === "Escape") return;
      if (isUiShortcut(e.nativeEvent)) return; // HF 6: mirror of the keydown guard
      e.preventDefault();
      // Pair with whatever carried the `down` (untracked → legacy mapped path).
      const kind = forwardedDownRef.current.get(e.code) ?? "key";
      forwardedDownRef.current.delete(e.code);
      forwardKey(session!.deviceSerial, e.code, kind, "up");
    },
    [session],
  );

  const handleWheel = useCallback(
    (e: React.WheelEvent) => {
      if (pausedRef.current) return;
      if (session?.platform === "ios") return;
      // Mark that a scroll happened — prevents tap on mouseup
      scrolledSinceDown.current = true;
      // D3 scroll decision (plan §10 open question 2): no custom pan/drag logic.
      // In native/integer the viewport container is overflow:auto, so wheel over
      // the BACKDROP pans the container natively — handlers live on the canvas
      // only. Wheel over the canvas sends send_scroll to the device AND still
      // bubbles to the scroll container (no preventDefault here).
      // ponytail: wheel over the canvas in native/integer double-fires (device
      // scroll + viewport pan). suppressDefault would trap panning to the
      // backdrop-only; custom wheel arbitration is out of scope for D3 — revisit
      // with a dedicated pan mode if the quirk bites.
      invoke("send_scroll", {
        serial: session!.deviceSerial,
        hscroll: e.deltaX,
        vscroll: e.deltaY,
      }).catch((err) => console.error("scroll:", err));
    },
    [session],
  );

  // Fit engine: .device-frame sizes itself from this ratio (globals.css).
  // Pre-frame: ratio = this device's LAST-KNOWN aspect (written on frame 1,
  // read across remounts via sessionStorage — plan §10 Q4), or 9/19.5 on a
  // first-ever session. The D6 outline placeholder below renders inside that
  // same box, so frame 1 lands without a layout jump when its dims match the
  // placeholder aspect. D3 native/integer: inline width/height override the fit
  // formula — frame is device px (DPR-independent), 2× for integer. The
  // [data-scale] overrides in globals.css drop the fit caps and make the
  // container scroll instead. The frameSize > 0 guard covers the
  // pre-first-frame case (placeholder aspect, never a 0×0 frame).
  const isFit = scaleMode === "fit";
  const frameStyle = {
    "--frame-ratio": String(
      frameSize.w > 0 && frameSize.h > 0
        ? frameSize.w / frameSize.h
        : lastKnownAspect(serial) ?? 9 / 19.5,
    ),
    ...(!isFit && frameSize.w > 0 && frameSize.h > 0
      ? {
          width: frameSize.w * (scaleMode === "integer" ? 2 : 1),
          height: frameSize.h * (scaleMode === "integer" ? 2 : 1),
        }
      : {}),
  } as React.CSSProperties;

  if (!session) {
    return (
      <div className="flex h-full items-center justify-center">
        <p className="text-sm text-[rgb(var(--color-text-secondary))]">
          No active session
        </p>
      </div>
    );
  }

  return (
    <div className="relative flex h-full flex-col">
      {/* Viewport container (D3 scale modes):
          fit: exactly D2 — items/justify-center + overflow-hidden; the frame
          never overflows, so plain centering is safe (no scrollbars in fit).
          native/integer: overflow-auto so off-screen regions are reachable, and
          centering moves to the frame's margin:auto (globals.css) — justify-center
          would park the top-left corner at negative offsets you cannot scroll to,
          auto margins collapse to 0 under overflow (start-aligned = reachable)
          and split free space when it fits (centered).
          pt-[92px]: the persistent top dock owns the band ~18–70px; the frame's
          top edge stays ≥92px so the bezel's 5px spread shadow (frame-shadow)
          never lands on the dock's own shadow (spec §1.1). */}
      <div
        className={`relative flex min-h-0 flex-1 bg-[rgb(var(--mirror-backdrop))] px-4 pb-4 pt-[92px] [container-type:size] ${
          isFit ? "items-center justify-center overflow-hidden" : "overflow-auto"
        }`}
      >
        {/* G4 + U1 a11y arbitration: THE single screen-reader announcer for
            connection/pause state — pause, resume, stall and recovery all
            announce by TEXT flip here, not mount/unmount (mount-time content
            never announces). The dock's status chip and the stall overlay are
            aria-hidden visual layers, so each transition is spoken exactly
            once instead of 2–3× (a11y F1/F2). The stalled branch is
            deliberately connStatus-blind: the retry loop oscillates
            connected→connecting→error, and branching on it would re-announce
            every ~2s for the whole stall. (The visual chip itself moved to
            the dock — redesign-spec §1.1.) */}
        <div role="status" aria-live="polite" className="sr-only">
          {paused
            ? `Mirroring paused — no activity for ${autoPauseMin} min`
            : stalled
              ? "Connection lost"
              : "Mirroring live"}
        </div>

        {/* Device frame: CSS does the fit (see .device-frame); overlays (D6) anchor here.
            D4: transitionend fires per transitioned property when the size morph
            settles — sync the canvas backing to the FINAL frame size there (the
            frameSize effect above measured the transition's from-value at start;
            without this the backing stays stale/stretched until the next window
            resize). Reduced-motion runs no transition → no event → the frameSize
            effect is the sync path. Redundant syncs are no-ops (canvas.width
            guard), and bubbles only from this div — the canvas has no transitions. */}
        <div
          ref={frameRef}
          className="device-frame"
          data-scale={scaleMode}
          style={frameStyle}
          onTransitionEnd={syncCanvasSize}
        >
          <canvas
            ref={canvasRef}
            id="mirror-canvas"
            className="block h-full w-full outline-none touch-none focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[rgb(var(--color-brand))]"
            tabIndex={0}
            role="img"
            aria-label={`Screen mirror from ${session.deviceName}`}
            onPointerDown={handlePointerDown}
            onPointerMove={handlePointerMove}
            onPointerUp={handlePointerUp}
            onPointerCancel={cancelActivePointer}
            onLostPointerCapture={cancelActivePointer}
            onKeyDown={handleKeyDown}
            onKeyUp={handleKeyUp}
            onWheel={handleWheel}
            onTouchStart={handleTouchStart}
            onTouchMove={handleTouchMove}
            onTouchEnd={handleTouchEnd}
          />

          {/* D6 empty state (plan §10 Q4): outline placeholder at the last-known
              aspect (frameStyle reads it per-device from sessionStorage, or
              9/19.5 on first-ever sessions), so
              frame 1 lands in an already-final box — no layout jump. The frame
              box itself is sized by .device-frame's fit formula, which the
              placeholder shares → geometry is identical before/after frame 1 when
              dims match. pointer-events: NONE — pre-frame there is nothing to
              block, and an invisible layer swallowing clicks during normal
              streaming would be a silent input bug (blocked states get their own
              intercepting overlays below). */}
          {!hasReceivedFrame && (
            <div
              data-frame-placeholder
              aria-hidden="true"
              className="pointer-events-none absolute inset-2 border border-dashed border-[rgb(var(--color-text-secondary))] opacity-40"
              style={{ borderRadius: "calc(var(--frame-radius) - 8px)" }}
            />
          )}

          {/* (t) ui Q3 — the dead zone: once the transport reports "connected"
              the connection overlay above unmounts, but frame 1 can still be
              a beat away. With no frame the placeholder is all that rendered,
              so the surface looked frozen with zero status text. One honest
              line; aria-hidden because the sr-only announcer already voices
              connection state (WCAG 4.1.3 single-voice rule). */}
          {!hasReceivedFrame && connStatus === "connected" && (
            <p
              aria-hidden="true"
              className="pointer-events-none absolute inset-x-0 top-1/2 z-10 -translate-y-1/2 px-4 text-center text-xs text-white/70"
            >
              Waiting for the device screen…
            </p>
          )}

          {/* Connection-loss / connecting / error overlay — anchored INSIDE the
              frame (App_Flow §3.3: overlays live on the device, not the
              viewport); frame overflow:hidden + radius clip it to the bezel.
              Scrim is black in both themes (it dims the device screen, which is
              "content", not chrome), hence white text. pointer events DEFAULT
              (auto): this is a blocked state — nothing should reach the canvas
              underneath while disconnected. */}
          {!hasReceivedFrame && connStatus !== "connected" && (
            <div
              data-overlay="connection"
              className="absolute inset-0 z-10 flex items-center justify-center bg-black/70 px-4"
            >
              <div className="text-center text-sm text-white/90">
                <p className="mb-2">
                  {connStatus === "connecting"
                    ? "Connecting to device…"
                    : "Connection failed, retrying…"}
                </p>
                <p className="text-xs text-white/80">
                  Grant the screen-recording permission on your device if
                  prompted — if no prompt appears, disconnect and connect
                  again to relaunch the companion app.
                </p>
              </div>
            </div>
          )}

          {/* HF finding 1 (frozen-frame feedback): frames stopped while the
              last picture still LOOKS live — the mirror's core hazard. Same
              in-frame black-scrim pattern as the other blocked states; the
              seconds tick from the last frame; reconnect is the epoch-bumped
              tryConnect loop (state words mirror connStatus — the paused
              overlay below uses the same error/attempt alternation).
              NOT a live region (a11y F1): role=status here made the 1 Hz
              seconds tick re-announce for the whole stall — the sr-only
              region above is the single announcer; this overlay is visual. */}
          {stalled && !paused && (
            <div
              data-overlay="stalled"
              className="absolute inset-0 z-40 flex flex-col items-center justify-center gap-3 bg-black/85 px-4 text-center"
            >
              <p className="text-sm font-semibold text-white">
                {connStatus === "error"
                  ? "Couldn't reconnect"
                  : connStatus === "connected"
                    ? "Connection lost"
                    : "Connection lost — Reconnecting…"}
              </p>
              <p className="text-xs text-white/80">
                {connStatus === "error"
                  ? "Check that your device is awake and nearby, then try again."
                  : `No frames from ${session.deviceName} for ${stallSeconds}s. Check that your device is awake and the mirror service is running.`}
              </p>
              {/* Retry affordance in EVERY stall state (code-review 🟡4): the
                  watchdog bumps the epoch exactly once, so a backend session
                  that reconnects but never streams ("connected" + no frames)
                  dead-ended here with seconds ticking and no way out. Epoch
                  bump is idempotent — harmless while a retry loop is already
                  in flight. */}
              <button
                type="button"
                onClick={() => setSessionEpoch((n) => n + 1)}
                className="rounded-md bg-[rgb(var(--color-brand))] px-4 py-1.5 text-sm font-medium text-white"
              >
                Try again
              </button>
            </div>
          )}

          {/* G4 auto-pause overlay — same in-frame black-scrim pattern as the
              connection overlay. It must cover the LAST FRAME ENTIRELY: a
              frozen frame that looks live is the HF live-window hazard this
              feature exists to avoid. Three honest states: Paused (waiting for
              activity), Reconnecting… (single-flight resume in flight — no
              button, so no repeat clicks), Couldn't reconnect (retry path).
              NOT a live region (a11y 4.1.3, same fix as the stall overlay):
              the sr-only region above is THE single voice — role=status here
              double-announced every pause transition. */}
          {paused && (
            <div
              data-overlay="paused"
              className="absolute inset-0 z-40 flex flex-col items-center justify-center gap-3 bg-black/85 px-4 text-center"
            >
              <p className="text-sm font-semibold text-white">
                {resuming
                  ? "Reconnecting…"
                  : connStatus === "error"
                    ? "Couldn't reconnect"
                    : `Paused — no activity for ${autoPauseMin} ${
                        autoPauseMin === 1 ? "minute" : "minutes"
                      }`}
              </p>
              <p className="text-xs text-white/80">
                {resuming
                  ? "This can take a moment."
                  : connStatus === "error"
                    ? "Check that your device is awake and nearby, then try again."
                    : "Move the mouse, press any key, or resume below to continue mirroring."}
              </p>
              {!resuming && (
                <button
                  type="button"
                  onClick={() => void resumeRef.current()}
                  className="rounded-md bg-[rgb(var(--color-brand))] px-4 py-1.5 text-sm font-medium text-white"
                >
                  {connStatus === "error" ? "Try again" : "Resume now"}
                </button>
              )}
            </div>
          )}

          {/* iOS read-only banner (plan D6 change 2 / App_Flow §3.3): semi-
              transparent bottom banner ON the device frame. Presentation only —
              pointer-events stays NONE (read-only is enforced by the platform
              guards on every input handler, not by a wall), so taps pass through
              and get dropped upstream. */}
          {session?.platform === "ios" && (
            <div
              data-overlay="readonly"
              className="pointer-events-none absolute inset-x-0 bottom-0 z-20 bg-black/70 px-3 py-1.5 text-center text-xs text-white/90"
            >
              iPhone screen — view only. Control isn't available yet.
            </div>
          )}

          {/* SAS verification overlay — frame-anchored like the connection overlay
              (App_Flow §3.3); the button token is --color-brand (the pre-move
              markup referenced a nonexistent --color-primary). Input is blocked
              server-side until verified (commands/input.rs), so intercepting
              pointer events here only mirrors that state. */}
          {settings.requireSasVerification && session?.fingerprint && !session?.sasVerified && (
            <div
              data-overlay="sas"
              className="absolute inset-0 z-30 flex items-center justify-center bg-black/80 px-4"
            >
              <div className="text-center text-white">
                <p className="mb-4 text-lg font-semibold">Verification required</p>
                <p className="mb-4 text-sm text-white/80">
                  Please verify this code matches your device.
                </p>
                <button
                  onClick={() => void openDialogSafely(toggleSecurityPanel)}
                  className="rounded-lg bg-[rgb(var(--color-brand))] px-4 py-2 text-sm font-medium text-white dark:text-slate-900 hover:bg-[rgb(var(--color-brand-hover))]"
                >
                  Verify now
                </button>
              </div>
            </div>
          )}
        </div>
      </div>

      {/* HF finding 12: real disconnect confirmation (Radix — focus trap,
          Esc cancels, labelled title) — reachable from BOTH the toolbar
          control and Ctrl+W/⌘W. Cancel takes initial focus (first
          tabbable); dismissal returns focus to the canvas so typing keeps
          reaching the device (HF-5 precedent). */}
      <Dialog.Root open={showDisconnectConfirm} onOpenChange={setShowDisconnectConfirm}>
        <Dialog.Portal>
          <Dialog.Overlay className="fixed inset-0 z-50 bg-black/40 animate-fade-in" />
          <Dialog.Content
            className="card animate-dialog-in fixed left-1/2 top-1/2 z-50 mx-4 w-full max-w-sm -translate-x-1/2 -translate-y-1/2 focus:outline-none"
            onCloseAutoFocus={(e) => {
              e.preventDefault();
              canvasRef.current?.focus();
            }}
          >
            <Dialog.Title className="text-sm font-semibold">
              Disconnect from {session.deviceName}?
            </Dialog.Title>
            <Dialog.Description className="mt-2 text-xs text-[rgb(var(--color-text-secondary))]">
              The mirror session ends on this computer. You can reconnect any
              time from the Connect button (Cmd/Ctrl+K).
            </Dialog.Description>
            <div className="mt-4 flex gap-2">
              <Dialog.Close asChild>
                <button className="btn btn-secondary flex-1">Cancel</button>
              </Dialog.Close>
              <button className="btn-primary flex-1" onClick={() => void handleDisconnect()}>
                Disconnect
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      {showSecurityPanel && <SecurityPanel />}
    </div>
  );
}
