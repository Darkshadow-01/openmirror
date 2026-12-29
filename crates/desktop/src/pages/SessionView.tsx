import { useEffect, useRef, useCallback, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { emit, listen } from "@tauri-apps/api/event";
import { convertFileSrc } from "@tauri-apps/api/core";
import { invoke } from "../lib/ipc";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { LogicalSize } from "@tauri-apps/api/dpi";
import { toast } from "sonner";
import { useSessionStore, type RenderMetrics } from "@/stores/sessionStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { useContinuityStore } from "@/stores/continuityStore";
import { SecurityPanel } from "@/components/SecurityPanel";
import { isUiShortcut, uiChord } from "@/lib/shortcuts";
import { SURFACE_ROOT_ID, openDialogSafely } from "@/lib/dialog";
import {
  publishChip,
  resetControls,
  useControlsStore,
  type DeviceControlAction,
  type InputMode,
} from "@/surface/controlsStore";
import type { MultiTouchInput, TouchInput } from "@/types/device";

interface RenderFramePayload {
  width: number;
  height: number;
  /** Native GPU surface already presented the frame (skip frame:// pull). */
  native_surface?: boolean;
}

let touchPointerId = 0;
const controlFailureToasts = new Map<string, number>();

/** Log every control failure and surface a throttled visible error toast. */
function reportControlFailure(
  message: string,
  err: unknown,
  logLabel: string = message,
): void {
  console.error(`${logLabel}:`, err);
  const now = Date.now();
  const last = controlFailureToasts.get(message) ?? 0;
  if (now - last < 1000) return;
  controlFailureToasts.set(message, now);
  toast.error(message);
}

// U2 (plan row: "fix DOM Home=122 vs Android 3"): a BARE Home key is
// system navigation — Android KEYCODE_HOME (3) over the raw `send_keycode`
// path. Any modifier held keeps the DOM table's text semantics
// (`map_keycode("Home") → 122`, KEYCODE_MOVE_HOME — cursor to line start,
// Shift+Home selection), so editing text never ejects the user to the
// launcher. Back/Recents have no DOM equivalent at all (toolbar only).
const ANDROID_KEYCODE_HOME = 3;
const ANDROID_KEYCODE_BACK = 4;
const ANDROID_KEYCODE_APP_SWITCH = 187;

type KeyKind = "key" | "nav" | "none";

interface ForwardedKey {
  kind: KeyKind;
  character: string | null;
  modifiers: number;
}

const isPlainHome = (e: {
  code: string;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
}): boolean => e.code === "Home" && !(e.ctrlKey || e.shiftKey || e.altKey || e.metaKey);

/** Android `KeyEvent` meta-state bits for modifier and lock flags. */
const forwardModifiers = (e: {
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  getModifierState?: (key: string) => boolean;
}): number =>
  (e.shiftKey ? 0x1 : 0) |
  (e.altKey ? 0x2 : 0) |
  (e.ctrlKey ? 0x1000 : 0) |
  (e.metaKey ? 0x10000 : 0) |
  (e.getModifierState?.("CapsLock") ? 0x100000 : 0) |
  (e.getModifierState?.("NumLock") ? 0x200000 : 0) |
  (e.getModifierState?.("ScrollLock") ? 0x400000 : 0);

/** Printable character(s) carried by a key event: exactly one Unicode scalar,
 *  or null for named/navigation/composition keys and command chords. */
const keyCharacter = (e: KeyboardEvent): string | null => {
  if (e.key === "Dead" || e.key === "Process" || e.key === "Unidentified") return null;
  const chars = Array.from(e.key);
  if (chars.length !== 1) return null;
  const char = chars[0];
  if (char.length === 1 && (char.charCodeAt(0) < 0x20 || char.charCodeAt(0) === 0x7f))
    return null;
  const altGraph =
    typeof e.getModifierState === "function" && e.getModifierState("AltGraph");
  if (e.metaKey || (e.ctrlKey && !altGraph) || (e.altKey && !altGraph)) return null;
  return char;
};

const keyEntry = (e: KeyboardEvent): ForwardedKey =>
  isPlainHome(e)
    ? { kind: "nav", character: null, modifiers: 0 }
    : {
        kind: "key",
        character: keyCharacter(e),
        modifiers: forwardModifiers(e),
      };

/** One send path per kind — a `down` and its `up` must use the same
 *  command and carried metadata (a nav down paired with a mapped up would
 *  leave Android holding an unmatched event; a character Down followed by a
 *  raw Up would inject an unmatched key). `nav` is the bare-Home path only:
 *  the one keyboard route into `send_keycode`. */
const forwardKey = (
  serial: string,
  code: string,
  action: "down" | "up",
  entry: ForwardedKey,
): void => {
  if (entry.kind === "none") return;
  const sent =
    entry.kind === "nav"
      ? invoke("send_keycode", { serial, keycode: ANDROID_KEYCODE_HOME, action })
      : invoke("send_key", {
          serial,
          code,
          action,
          modifiers: entry.modifiers,
          character: entry.character,
        });
  sent.catch((err) => reportControlFailure("Couldn't send key", err, "key"));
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
  const inputMode = useControlsStore((s) => s.inputMode);
  // D3: one scale-mode shape — the persisted settings-store value wins; the old
  // local fit/1x/2x state (dead, wrong names) is gone.
  const scaleMode = settings.defaultScaleMode;
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const frameRef = useRef<HTMLDivElement>(null);
  const [frameSize, setFrameSize] = useState({ w: 0, h: 0 });
  const [rotation, setRotation] = useState(0);
  const rotatingRef = useRef(false);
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

  // appsec U1 🟡1: codes whose `down` was actually forwarded — the matching
  // `up` must survive a focus change (the Ctrl+W dialog steals focus
  // mid-chord, the canvas keyup never runs, and the phone would hold a
  // phantom modifier until the next press). U2: remembers WHICH path
  // carried the `down` (DOM-mapped vs raw keycode) so a pair never
  // straddles the two — a bare-Home nav down flushed as a mapped up would
  // leave Android holding an unmatched event.
  const forwardedDownRef = useRef<Map<string, ForwardedKey>>(new Map());
  const composingRef = useRef(false);
  // appsec U1 🟡4: at most one disconnect in flight per dialog open — a
  // double-click lands a second stop_session + duplicate recent-session row.
  const disconnectingRef = useRef(false);
  // Metrics update activeSession several times per second; the session
  // effect keys off primitives, never the session object.
  const [sessionEpoch, setSessionEpoch] = useState(0);

  const session = activeSession;
  const viewOnly = session?.platform === "ios";
  const controlEnabled = settings.capabilities.control && !viewOnly;
  const multiTouchEnabled =
    !!session && controlEnabled && session.sasVerified && !stalled;

  const serial = session?.deviceSerial;
  const cancelledRef = useRef(false);

  // Release every key the device currently holds: called before a consumed
  // UI chord acts and on window blur/tab hide (no keyup follows focus loss).
  const flushHeldKeys = useCallback(() => {
    const held = [...forwardedDownRef.current];
    forwardedDownRef.current.clear();
    if (!serial || !controlEnabled) return;
    for (const [code, entry] of held) {
      if (entry.kind !== "none") {
        forwardKey(serial, code, "up", entry);
      }
    }
  }, [serial, controlEnabled]);

  // CR r4 🟡1: "has a frame EVER been seen this session" — the S3 cancel
  // signal. It survives the [serial, sessionEpoch] effect below resetting
  // `hasReceivedFrame` on the stall watchdog's epoch bump (a retry window is
  // S7, not S3), so it flips ONLY on a serial change: a new session starts
  // "never seen", a reconnect of the SAME session stays "seen".
  const frameSeenRef = useRef(false);
  useEffect(() => {
    frameSeenRef.current = false;
    useControlsStore.setState({ stayAwake: false });
    setRotation(0);
    rotatingRef.current = false;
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
    useSessionStore.getState().setDeviceAudioAvailable(null);
    let cancelled = false;
    if (useSessionStore.getState().activeSession?.transport === "lan") {
      // pair_lan_device already completed the encrypted QUIC handshake and
      // installed the LAN leg; there is no ADB stream to start here.
      setConnStatus("connected");
      return () => {
        cancelled = true;
        cancelledRef.current = true;
      };
    }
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
    // sessionEpoch: stall recovery bumps it to re-run this effect.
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
      useControlsStore.setState({ stayAwake: false });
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
      const { width, height, native_surface: nativeSurface } = e.payload;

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

      // Native GPU surface owns presentation; canvas stays the input/a11y layer.
      if (nativeSurface) {
        if (!hasReceivedFrame) setHasReceivedFrame(true);
        frameSeenRef.current = true;
        return;
      }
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

  // Listen for SAS fingerprint after handshake. Only an active USB session
  // (or a USB leg currently being promoted from LAN fallback) may bind it: a
  // stale event must not overwrite a plain LAN session's SAS.
  useEffect(() => {
    if (!serial) return;
    let active = true;
    const unlisten = listen<string>("session:fingerprint", (e) => {
      if (!active) return;
      const store = useSessionStore.getState();
      const current = store.activeSession;
      const promotingUsb =
        useContinuityStore.getState().handoffState === "promoting_usb";
      if (
        !current ||
        current.deviceSerial !== serial ||
        (current.transport !== "usb" && !promotingUsb) ||
        current.state === "disconnected"
      ) {
        return;
      }
      if (typeof e.payload !== "string" || e.payload.length === 0) return;
      store.setFingerprint(e.payload);
    });
    return () => {
      active = false;
      unlisten.then((f) => f());
    };
  }, [serial]);

  // Ticket #87: the device reports whether USB audio capture is supported
  // (Android 11+/RECORD_AUDIO). False disables the audio row honestly.
  useEffect(() => {
    if (!serial) return;
    const unlisten = listen<{ serial: string; audio: boolean }>(
      "session:capabilities",
      (e) => {
        if (e.payload.serial !== serial) return;
        useSessionStore.getState().setDeviceAudioAvailable(e.payload.audio);
      },
    );
    return () => {
      unlisten.then((f) => f());
    };
  }, [serial]);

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
    // Report the frame rect for native surface / Wayland subsurface alignment
    // (CSS px; Rust converts with scale_factor). Failures are non-fatal.
    void emit("surface:rect", {
      x: rect.left,
      y: rect.top,
      width: rect.width,
      height: rect.height,
    }).catch(() => {});
  }, []);

  useEffect(() => {
    syncCanvasSize();
    window.addEventListener("resize", syncCanvasSize);
    // Capture phase: scrolls inside the device container also move the rect.
    window.addEventListener("scroll", syncCanvasSize, true);
    return () => {
      window.removeEventListener("resize", syncCanvasSize);
      window.removeEventListener("scroll", syncCanvasSize, true);
    };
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
    if (disconnectingRef.current) return;
    disconnectingRef.current = true;
    if (session) {
      try {
        await invoke("stop_session", {
          serial: session.deviceSerial,
        });
      } catch (e) {
        console.error("stop_session (disconnect):", e);
      }
      updateSession({ state: "disconnected" });
      addRecentSession({ ...session, state: "disconnected" });
      useControlsStore.setState({ stayAwake: false });
    }
  };

  // HF finding 7 (success-gated actions): capture runs only against a live
  // connected frame — the controls mirror this as aria-disabled, and the
  // guard here is the actual enforcement (a dead control that still fires is
  // worse than no control).
  const captureEnabled = hasReceivedFrame && connStatus === "connected";
  const controlReason = viewOnly
    ? "iPhone mirroring is view-only"
    : !settings.capabilities.control
      ? "Input control is not available in this build"
      : undefined;
  const rotateReason = controlReason
    ? controlReason
    : !settings.capabilities.rotate
      ? "Rotation control is not available in this build"
      : !captureEnabled
        ? "Waiting for a live frame"
        : undefined;

  // Desktop Rotate cycles absolute quarter-turns (0..=3); the backend routes
  // the encrypted ControlEvent over the active LAN leg or the USB stream.
  const handleRotate = useCallback(() => {
    if (!session || rotateReason || rotatingRef.current) return;
    rotatingRef.current = true;
    const next = (rotation + 1) % 4;
    invoke("send_rotate", { serial: session.deviceSerial, rotation: next })
      .then(() => setRotation(next))
      .catch((e) => reportControlFailure("Couldn't rotate device", e, "rotate"))
      .finally(() => {
        rotatingRef.current = false;
      });
  }, [session, rotateReason, rotation]);

  // U2: Android nav cluster — a tap is a down+up pair on the raw keycode
  // channel (no DOM code maps to BACK/APP_SWITCH): navDisabledReason carries
  // the why, the handler re-checks for defense in depth (aria-disabled does
  // not block clicks).
  const handleNav = useCallback(
    (keycode: number) => {
      if (!session || !controlEnabled) return;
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
          reportControlFailure(
            "Couldn't send navigation key",
            err,
            `nav keycode ${keycode} ${action}`,
          );
        }
      })();
    },
    [session, controlEnabled],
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
      document.body.appendChild(a);
      a.click();
      a.remove();
      // WebKit/Chromium read the blob URL after click() returns; revoking it
      // in the same tick cancels the download.
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      toast.success("Screenshot saved"); // HF 7: success is confirmed, not silent
    } catch (e) {
      console.error("Failed to take screenshot:", e);
      toast.error("Screenshot failed");
    }
  }, [session, captureEnabled]);

  // Cycles fit → native → integer → fit; setDefaultScaleMode persists to SQLite
  // app_settings via set_app_setting IPC.
  const handleScale = useCallback(() => {
    const modes = ["fit", "native", "integer"] as const;
    const next = (modes.indexOf(settings.defaultScaleMode) + 1) % modes.length;
    settings.setDefaultScaleMode(modes[next]);
  }, [settings.defaultScaleMode, settings.setDefaultScaleMode]);

  // U2 preset sizes: clean capture dims (720p/1080p — feeds the OBS story)
  // and fit-to-device (frame at 1:1). Presentation only. Fit adds the VIEWPORT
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

  const shotReason = captureEnabled
    ? undefined
    : "Waiting for a live frame";
  const fitReason =
    frameSize.w > 0 && frameSize.h > 0 ? undefined : "Waiting for a live frame";

  // Optional physical HID mode (UHID) uses the same SAS/live-session gate as
  // injected input; the helper falls back honestly when /dev/uhid is absent.
  const handleInputMode = useCallback(
    (mode: InputMode) => {
      if (!session || !controlEnabled) return;
      void (async () => {
        try {
          await invoke("send_input_mode", {
            serial: session.deviceSerial,
            mode,
          });
          useControlsStore.setState({ inputMode: mode });
        } catch (err) {
          reportControlFailure("Couldn't switch input mode", err, "input mode");
        }
      })();
    },
    [session, controlEnabled],
  );

  const sendRelativeMouse = useCallback(
    (dx: number, dy: number, buttons: number) => {
      if (!session || !controlEnabled) return;
      const clamp = (v: number) =>
        Number.isFinite(v)
          ? Math.max(-32768, Math.min(32767, Math.round(v)))
          : 0;
      invoke("send_relative_mouse", {
        serial: session.deviceSerial,
        dx: clamp(dx),
        dy: clamp(dy),
        buttons: buttons & 0xff,
      }).catch((e) =>
        reportControlFailure("Couldn't move pointer", e, "relative mouse"),
      );
    },
    [session, controlEnabled],
  );

  // Trusted device controls are kind-only wire events behind the same SAS /
  // live-session gates as other input. Unsupported device APIs are reported
  // by the Android helper's logs; the desktop disables the whole group when
  // the platform is view-only or the control capability is off.
  const handleDeviceControl = useCallback(
    (action: DeviceControlAction) => {
      if (!session || !controlEnabled) return;
      void (async () => {
        try {
          await invoke("send_device_control", {
            serial: session.deviceSerial,
            action,
          });
          if (action === "stay_awake_on") {
            useControlsStore.setState({ stayAwake: true });
          } else if (action === "stay_awake_off") {
            useControlsStore.setState({ stayAwake: false });
          }
        } catch (err) {
          reportControlFailure(
            "Couldn't send device control",
            err,
            `device control ${action}`,
          );
        }
      })();
    },
    [session, controlEnabled],
  );

  useEffect(() => {
    useControlsStore.setState({
      screenshot: handleScreenshot,
      navBack,
      navHome,
      navRecents,
      deviceControl: handleDeviceControl,
      setInputMode: handleInputMode,
      rotate: handleRotate,
      scale: handleScale,
      windowPreset: handleWindowPreset,
      disconnect: openDisconnect,
      screenshotDisabledReason: shotReason,
      navDisabledReason: controlReason,
      deviceControlDisabledReason: controlReason,
      inputMode,
      inputModeDisabledReason: controlReason,
      rotateDisabledReason: rotateReason,
      windowFitDisabledReason: fitReason,
    });
  }, [
    handleScreenshot,
    navBack,
    navHome,
    navRecents,
    handleDeviceControl,
    handleInputMode,
    inputMode,
    handleRotate,
    handleScale,
    handleWindowPreset,
    openDisconnect,
    shotReason,
    controlReason,
    rotateReason,
    fitReason,
  ]);

  // Leaving physical HID mode releases any canvas pointer lock.
  useEffect(() => {
    if (
      inputMode !== "uhid" &&
      document.pointerLockElement === canvasRef.current
    ) {
      document.exitPointerLock?.();
    }
  }, [inputMode]);

  useEffect(() => resetControls, []);

  // Chip payload — guarded (P5): the metrics stream publishes several times
  // a second; identical values never create a store write.
  useEffect(() => {
    publishChip({
      frameLive: hasReceivedFrame,
      frameSeen: frameSeenRef.current,
      connStatus,
      stalled,
      latencyMs: session?.latencyMs ?? null,
      startedAt: session?.startedAt ?? null,
    });
  }, [
    hasReceivedFrame,
    frameSeenRef,
    connStatus,
    stalled,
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
      flushHeldKeys();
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
          // rendering); any Surface-owned overlay (settings sheet, dock
          // popovers) portals the same way — the publish attribute on the
          // surface root is the single source for "an overlay is up".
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
      // Ctrl/Meta+W. The other chords (settings/connect/screenshot) act in
      // Surface's listener — consumed here (flush above), not acted.
      if (chord !== "disconnect") return;
      e.preventDefault();
      // HF finding 12: a real dialog — window.confirm() blocked the
      // WebView synchronously and was neither focus-trapped nor announced.
      // a11y F3 (reverse): fullscreen exits first, so the portal lands in
      // normal rendering.
      void openDialogSafely(() => setShowDisconnectConfirm(true));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [showDisconnectConfirm, showSecurityPanel, flushHeldKeys]);

  // appsec U1 🟡1 (pairing): the window listener above is keydown-only — when
  // the Ctrl+W dialog opens mid-chord, focus moves to Cancel, the canvas keyup
  // never fires, and the phone would hold a phantom Ctrl until the next press
  // (the U1 dialog swap regressed this; window.confirm() never moved focus).
  // Flush the `up` at window level for any tracked code. Bubble order runs the
  // canvas keyup first (target handlers before window) and IT deletes the
  // entry, so the normal path never double-sends; guards mirror the canvas
  // keyup exactly, and delete-first is safe because the keyup event itself
  // ends the pairing.
  useEffect(() => {
    const onKeyUp = (e: KeyboardEvent) => {
      // U2: flush on the same path and metadata the `down` used.
      const entry = forwardedDownRef.current.get(e.code);
      if (!entry) return; // not ours, or already sent
      forwardedDownRef.current.delete(e.code);
      if (!serial || !controlEnabled) return;
      forwardKey(serial, e.code, "up", entry);
    };
    window.addEventListener("keyup", onKeyUp);
    return () => window.removeEventListener("keyup", onKeyUp);
  }, [serial, controlEnabled]);

  // Focus loss (window blur / tab hide) never delivers keyup — flush held keys.
  useEffect(() => {
    const onBlur = () => flushHeldKeys();
    const onVisibility = () => {
      if (document.visibilityState === "hidden") flushHeldKeys();
    };
    window.addEventListener("blur", onBlur);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.removeEventListener("blur", onBlur);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [flushHeldKeys]);

  // IME composition commits bounded Unicode text; individual composition
  // keydowns are suppressed so preedit fragments never leak as raw keys.
  useEffect(() => {
    const onStart = () => {
      composingRef.current = true;
    };
    const onEnd = (e: CompositionEvent) => {
      composingRef.current = false;
      if (!serial || !controlEnabled) return;
      const text = e.data;
      if (!text) return;
      invoke("send_text", { serial, text }).catch((err) =>
        reportControlFailure("Couldn't send text", err, "text"),
      );
    };
    document.addEventListener("compositionstart", onStart);
    document.addEventListener("compositionend", onEnd);
    return () => {
      document.removeEventListener("compositionstart", onStart);
      document.removeEventListener("compositionend", onEnd);
    };
  }, [serial, controlEnabled]);

  // ── Input Handlers ──────────────────────────────────────────────────────

  const sendTouch = useCallback(
    (action: string, x: number, y: number, pointerId: number) => {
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
      if (!session || !controlEnabled || !canvas || !frameSize.w || !frameSize.h) return;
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
        (e) => reportControlFailure("Couldn't send touch input", e, "touch"),
      );
    },
    [session, frameSize, controlEnabled],
  );

  const sendMultiTouch = useCallback(
    (pointers: MultiTouchInput["pointers"]) => {
      if (!multiTouchEnabled) return;
      const canvas = canvasRef.current;
      if (!session || !canvas || !frameSize.w || !frameSize.h || pointers.length === 0)
        return;
      const rect = canvas.getBoundingClientRect();
      const width = Math.round(rect.width);
      const height = Math.round(rect.height);
      if (!width || !height) return;
      const input: MultiTouchInput = {
        pointers,
        width,
        height,
        frame_w: frameSize.w,
        frame_h: frameSize.h,
      };
      invoke("send_multi_touch", { serial: session.deviceSerial, input }).catch(
        (e) => reportControlFailure("Couldn't send multi-touch input", e, "multi-touch"),
      );
    },
    [session, frameSize, multiTouchEnabled],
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
      if (e.pointerType === "touch") return; // Touch Events own touch input
      if (inputMode === "uhid") {
        if (document.pointerLockElement !== canvasRef.current) {
          try {
            const request = canvasRef.current?.requestPointerLock?.() as unknown;
            if (request instanceof Promise) request.catch(() => {});
          } catch {
            // Pointer lock is optional; relative moves still work unlocked.
          }
        }
        sendRelativeMouse(0, 0, e.buttons);
        return;
      }
      if (e.button !== 0) return; // only primary button
      scrolledSinceDown.current = false;
      touchPointerId++;
      activePointerIdRef.current = touchPointerId;
      lastPointerPos.current = { x: e.nativeEvent.offsetX, y: e.nativeEvent.offsetY };
      e.currentTarget.setPointerCapture?.(e.pointerId);
      sendTouch("down", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
    },
    [session, sendTouch, inputMode, sendRelativeMouse],
  );

  const handlePointerMove = useCallback(
    (e: React.PointerEvent) => {
      if (e.pointerType === "touch") return;
      if (inputMode === "uhid") {
        sendRelativeMouse(e.movementX, e.movementY, e.buttons);
        return;
      }
      if (!e.buttons) return;
      if (activePointerIdRef.current == null) return; // no stray moves without a down
      lastPointerPos.current = { x: e.nativeEvent.offsetX, y: e.nativeEvent.offsetY };
      sendTouch("move", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
    },
    [session, sendTouch, inputMode, sendRelativeMouse],
  );

  const handlePointerUp = useCallback(
    (e: React.PointerEvent) => {
      if (e.pointerType === "touch") return;
      if (inputMode === "uhid") {
        sendRelativeMouse(0, 0, e.buttons);
        return;
      }
      if (activePointerIdRef.current == null) return;
      activePointerIdRef.current = null;
      if (scrolledSinceDown.current) {
        // Scroll happened — cancel the pending touch, don't tap
        sendTouch("cancel", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
      } else {
        sendTouch("up", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
      }
    },
    [session, sendTouch, inputMode, sendRelativeMouse],
  );

  // HF finding 3: the cancel path — capture lost (element unmounted, pointer
  // stolen by the OS), pointer canceled (stylus button, palm rejection), or
  // the window/tab went away mid-press. Always cancels at the LAST known
  // position (post-retarget events carry no trustworthy offset).
  const cancelActivePointer = useCallback(() => {
    if (inputMode === "uhid") {
      sendRelativeMouse(0, 0, 0);
      return;
    }
    const id = activePointerIdRef.current;
    if (id == null) return;
    activePointerIdRef.current = null;
    const { x, y } = lastPointerPos.current;
    sendTouch("cancel", x, y, id);
  }, [sendTouch, inputMode, sendRelativeMouse]);

  // ── Touchscreen multi-touch and trackpad pinch ──────────────────────────
  // Touchscreen touches always ride ControlEvent::MultiTouch so a gesture has
  // one pointer state machine on Android (mixing variant 0 and 7 mid-gesture
  // leaves a phantom finger). Browser touch identifiers are arbitrary; map them
  // into the protocol's 0..=31 pointer-id slots and release on end/cancel.
  const activeTouches = useRef<
    Map<number, { x: number; y: number; slot: number }>
  >(new Map());
  const pinchRef = useRef<{
    centerX: number;
    centerY: number;
    halfSeparation: number;
    ids: [number, number];
    timer: number | null;
  } | null>(null);

  const allocateTouchSlot = useCallback((reserve: number[] = []): number | null => {
    const used = new Set<number>(reserve);
    for (const touch of activeTouches.current.values()) used.add(touch.slot);
    const pinch = pinchRef.current;
    if (pinch) {
      used.add(pinch.ids[0]);
      used.add(pinch.ids[1]);
    }
    for (let slot = 0; slot <= 31; slot++) {
      if (!used.has(slot)) return slot;
    }
    return null;
  }, []);

  const handleTouchStart = useCallback(
    (e: React.TouchEvent) => {
      e.preventDefault();
      if (!multiTouchEnabled) {
        activeTouches.current.clear();
        return;
      }
      const canvas = canvasRef.current;
      if (!canvas) return;
      const rect = canvas.getBoundingClientRect();
      const downs: MultiTouchInput["pointers"] = [];
      for (const touch of Array.from(e.changedTouches)) {
        if (activeTouches.current.has(touch.identifier)) continue;
        if (activeTouches.current.size >= 10) break;
        const slot = allocateTouchSlot();
        if (slot == null) break;
        const x = touch.clientX - rect.left;
        const y = touch.clientY - rect.top;
        activeTouches.current.set(touch.identifier, { x, y, slot });
        downs.push({ action: "down", x, y, pointer_id: slot });
      }
      if (downs.length > 0) sendMultiTouch(downs);
    },
    [multiTouchEnabled, allocateTouchSlot, sendMultiTouch],
  );

  const handleTouchMove = useCallback(
    (e: React.TouchEvent) => {
      e.preventDefault();
      if (!multiTouchEnabled) {
        activeTouches.current.clear();
        return;
      }
      const canvas = canvasRef.current;
      if (!canvas) return;
      const rect = canvas.getBoundingClientRect();
      const moves: MultiTouchInput["pointers"] = [];
      for (const touch of Array.from(e.changedTouches)) {
        const prev = activeTouches.current.get(touch.identifier);
        if (!prev) continue;
        const x = touch.clientX - rect.left;
        const y = touch.clientY - rect.top;
        activeTouches.current.set(touch.identifier, { ...prev, x, y });
        moves.push({ action: "move", x, y, pointer_id: prev.slot });
      }
      if (moves.length > 0) sendMultiTouch(moves);
    },
    [multiTouchEnabled, sendMultiTouch],
  );

  const handleTouchEnd = useCallback(
    (e: React.TouchEvent) => {
      e.preventDefault();
      if (!multiTouchEnabled) {
        activeTouches.current.clear();
        return;
      }
      const canvas = canvasRef.current;
      const rect = canvas?.getBoundingClientRect();
      const ups: MultiTouchInput["pointers"] = [];
      for (const touch of Array.from(e.changedTouches)) {
        const prev = activeTouches.current.get(touch.identifier);
        if (!prev) continue;
        const x = rect ? touch.clientX - rect.left : prev.x;
        const y = rect ? touch.clientY - rect.top : prev.y;
        activeTouches.current.delete(touch.identifier);
        ups.push({ action: "up", x, y, pointer_id: prev.slot });
      }
      if (ups.length > 0) sendMultiTouch(ups);
    },
    [multiTouchEnabled, sendMultiTouch],
  );

  const cancelActiveTouches = useCallback(() => {
    if (activeTouches.current.size === 0) return;
    const pointers = [...activeTouches.current.values()].map((touch) => ({
      action: "cancel",
      x: touch.x,
      y: touch.y,
      pointer_id: touch.slot,
    }));
    activeTouches.current.clear();
    sendMultiTouch(pointers);
  }, [sendMultiTouch]);

  const handleTouchCancel = useCallback(
    (e: React.TouchEvent) => {
      e.preventDefault();
      cancelActiveTouches();
    },
    [cancelActiveTouches],
  );

  const endTrackpadPinch = useCallback(
    (cancel: boolean) => {
      const pinch = pinchRef.current;
      if (!pinch) return;
      if (pinch.timer != null) window.clearTimeout(pinch.timer);
      pinchRef.current = null;
      const action = cancel ? "cancel" : "up";
      sendMultiTouch([
        {
          action,
          x: pinch.centerX - pinch.halfSeparation,
          y: pinch.centerY,
          pointer_id: pinch.ids[0],
        },
        {
          action,
          x: pinch.centerX + pinch.halfSeparation,
          y: pinch.centerY,
          pointer_id: pinch.ids[1],
        },
      ]);
    },
    [sendMultiTouch],
  );

  // Trackpad pinch arrives as wheel with ctrlKey. Synthesize two pointers
  // around the cursor, emit down on the first event, move as the scale changes,
  // and lift after a short idle gap so Android sees one gesture.
  const handleTrackpadPinch = useCallback(
    (centerX: number, centerY: number, deltaY: number) => {
      const existing = pinchRef.current;
      const clampedDelta = Math.max(
        -200,
        Math.min(200, Number.isFinite(deltaY) ? deltaY : 0),
      );
      const factor = Math.exp(-clampedDelta * 0.002);
      if (!existing) {
        const id0 = allocateTouchSlot();
        if (id0 == null) return;
        const id1 = allocateTouchSlot([id0]);
        if (id1 == null) return;
        const half = 40;
        pinchRef.current = {
          centerX,
          centerY,
          halfSeparation: half,
          ids: [id0, id1],
          timer: null,
        };
        sendMultiTouch([
          { action: "down", x: centerX - half, y: centerY, pointer_id: id0 },
          { action: "down", x: centerX + half, y: centerY, pointer_id: id1 },
        ]);
      } else {
        existing.centerX = centerX;
        existing.centerY = centerY;
        const nextHalf = Math.max(
          1,
          Math.min(4000, existing.halfSeparation * factor),
        );
        existing.halfSeparation = nextHalf;
        sendMultiTouch([
          {
            action: "move",
            x: centerX - nextHalf,
            y: centerY,
            pointer_id: existing.ids[0],
          },
          {
            action: "move",
            x: centerX + nextHalf,
            y: centerY,
            pointer_id: existing.ids[1],
          },
        ]);
      }
      const pinch = pinchRef.current;
      if (pinch) {
        if (pinch.timer != null) window.clearTimeout(pinch.timer);
        const timer = window.setTimeout(() => {
          const current = pinchRef.current;
          if (!current || current.timer !== timer) return;
          endTrackpadPinch(false);
        }, 120);
        pinch.timer = timer;
      }
    },
    [allocateTouchSlot, sendMultiTouch, endTrackpadPinch],
  );

  useEffect(() => {
    const cancel = () => {
      cancelActivePointer();
      cancelActiveTouches();
      endTrackpadPinch(true);
    };
    const onVisibility = () => {
      if (document.visibilityState === "hidden") cancel();
    };
    window.addEventListener("blur", cancel);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.removeEventListener("blur", cancel);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [cancelActivePointer, cancelActiveTouches, endTrackpadPinch]);

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (!session || !controlEnabled) return;
      // P4 blocker 1 (WCAG 2.1.1/2.1.2): Tab and Escape are reserved for the
      // UI — never swallowed, never forwarded — so keyboard focus can always
      // leave the canvas. Tab moves focus out; the device never sees these keys.
      if (e.key === "Tab" || e.key === "Escape") return;
      // HF finding 6 (modifier guard): chords the desktop consumes itself
      // (Ctrl+W, F11 — window listener below) are never forwarded piecemeal
      // as raw key events, which left Ctrl/F11 stuck on the phone.
      if (isUiShortcut(e.nativeEvent)) return;
      if (
        e.nativeEvent.isComposing ||
        composingRef.current ||
        e.nativeEvent.key === "Dead" ||
        e.nativeEvent.key === "Process" ||
        e.nativeEvent.keyCode === 229
      ) {
        // Suppress preedit/dead keys; compositionend commits the text once.
        forwardedDownRef.current.set(e.code, {
          kind: "none",
          character: null,
          modifiers: 0,
        });
        return;
      }
      e.preventDefault();
      // U2 modifier guard: bare Home = system navigation (raw keycode 3);
      // any modifier held falls through to the DOM table (122 MOVE_HOME).
      // Repeated keydowns forward again (Android derives the repeat count).
      const entry = keyEntry(e.nativeEvent);
      forwardedDownRef.current.set(e.code, entry); // paired below or flushed at window level
      forwardKey(session.deviceSerial, e.code, "down", entry);
    },
    [session, controlEnabled],
  );

  const handleKeyUp = useCallback(
    (e: React.KeyboardEvent) => {
      // Only releases for downs we actually forwarded (or consumed as
      // composition/dead-key placeholders) are forwarded, using the metadata
      // captured at keydown. An orphan keyup after blur/chord flush is ignored.
      const tracked = forwardedDownRef.current.get(e.code);
      if (!tracked) return;
      forwardedDownRef.current.delete(e.code);
      if (!session || !controlEnabled) return;
      e.preventDefault();
      forwardKey(session.deviceSerial, e.code, "up", tracked);
    },
    [session, controlEnabled],
  );

  const handleWheel = useCallback(
    (e: React.WheelEvent) => {
      if (!session || !controlEnabled) return;
      if (e.ctrlKey) {
        // Trackpad pinch = ctrl+wheel. Prevent WebView page zoom while on the
        // canvas and only synthesize pointers when multi-touch is allowed.
        e.preventDefault();
        if (!multiTouchEnabled) return;
        const canvas = canvasRef.current;
        if (!canvas) return;
        const rect = canvas.getBoundingClientRect();
        handleTrackpadPinch(
          e.clientX - rect.left,
          e.clientY - rect.top,
          e.deltaY,
        );
        return;
      }
      if (pinchRef.current) endTrackpadPinch(false);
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
      // Android AXIS_VSCROLL>0 scrolls the viewport up (content down) — the
      // opposite of Web WheelEvent deltaY>0; AXIS_HSCROLL matches deltaX.
      invoke("send_scroll", {
        serial: session!.deviceSerial,
        hscroll: e.deltaX,
        vscroll: -e.deltaY,
      }).catch((err) => reportControlFailure("Couldn't send scroll input", err, "scroll"));
    },
    [
      session,
      controlEnabled,
      multiTouchEnabled,
      handleTrackpadPinch,
      endTrackpadPinch,
    ],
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
        className={`relative flex min-h-0 flex-1 px-4 pb-6 pt-[92px] [container-type:size] ${
          isFit ? "items-center justify-center overflow-hidden" : "overflow-auto"
        }`}
      >
        {/* G4 + U1 a11y arbitration: THE single screen-reader announcer for
            connection/stall state — stall and recovery announce by TEXT flip
            here, not mount/unmount (mount-time content never announces). The dock's status chip and the stall overlay are
            aria-hidden visual layers, so each transition is spoken exactly
            once instead of 2–3× (a11y F1/F2). The stalled branch is
            deliberately connStatus-blind: the retry loop oscillates
            connected→connecting→error, and branching on it would re-announce
            every ~2s for the whole stall. (The visual chip itself moved to
            the dock — redesign-spec §1.1.) */}
        <div role="status" aria-live="polite" className="sr-only">
          {stalled ? "Connection lost" : "Mirroring live"}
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
            onContextMenu={(e) => {
              if (inputMode === "uhid") e.preventDefault();
            }}
            onLostPointerCapture={cancelActivePointer}
            onKeyDown={handleKeyDown}
            onKeyUp={handleKeyUp}
            onWheel={handleWheel}
            onTouchStart={handleTouchStart}
            onTouchMove={handleTouchMove}
            onTouchEnd={handleTouchEnd}
            onTouchCancel={handleTouchCancel}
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
              tryConnect loop (state words mirror connStatus).
              NOT a live region (a11y F1): role=status here made the 1 Hz
              seconds tick re-announce for the whole stall — the sr-only
              region above is the single announcer; this overlay is visual. */}
          {stalled && (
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
                  className="rounded-full bg-[rgb(var(--color-brand))] px-5 py-2 text-sm font-semibold text-white dark:text-[#141210] hover:bg-[rgb(var(--color-brand-hover))]"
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
