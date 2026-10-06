import { useEffect, useRef, useCallback, useState } from "react";
import { useNavigate } from "react-router-dom";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { useSessionStore, type RenderMetrics } from "@/stores/sessionStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { Toolbar } from "@/components/Toolbar";
import { SecurityPanel } from "@/components/SecurityPanel";
import type { TouchInput } from "@/types/device";

interface RenderFramePayload {
  width: number;
  height: number;
  rgba: string;
}

let touchPointerId = 0;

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
  const navigate = useNavigate();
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
  const [connStatus, setConnStatus] = useState<string>("connecting");
  const [hasReceivedFrame, setHasReceivedFrame] = useState(false);
  const [isRecording, setIsRecording] = useState(false);

  const session = activeSession;
  const [toolbarVisible, setToolbarVisible] = useState(true);
  const toolbarTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const showToolbar = useCallback(() => {
    setToolbarVisible(true);
    if (toolbarTimer.current) clearTimeout(toolbarTimer.current);
    toolbarTimer.current = setTimeout(() => setToolbarVisible(false), 3000);
  }, []);

  const serial = session?.deviceSerial;
  const cancelledRef = useRef(false);
  useEffect(() => {
    if (!serial) return;
    cancelledRef.current = false;
    setHasReceivedFrame(false);
    let cancelled = false;
    async function tryConnect() {
      while (!cancelled) {
        try {
          setConnStatus("connecting");
          await invoke("start_raw_session", { serial, port: 7100 });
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
  }, [serial]);

  // Listen for decoded RGBA frames and render to canvas
  useEffect(() => {
    const unlisten = listen<RenderFramePayload>("render:frame", (e) => {
      const { width, height, rgba } = e.payload;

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

      // Track frame size for input coordinate mapping
      setFrameSize({ w: width, h: height });

      // Decode base64 RGBA to Uint8Array
      const rgbaBytes = atob(rgba);
      const rgbaArray = new Uint8Array(rgbaBytes.length);
      for (let i = 0; i < rgbaBytes.length; i++) {
        rgbaArray[i] = rgbaBytes.charCodeAt(i);
      }

      // Create ImageData from RGBA bytes
      const imageData = new ImageData(new Uint8ClampedArray(rgbaArray), width, height);

      if (!hasReceivedFrame) setHasReceivedFrame(true);

      // Canvas ≡ device rect (the CSS layout does the fit — no letterbox math
      // here), so the frame covers the entire backing store. drawImage still
      // scales because the backing store is CSS×DPR, not the frame's native size.
      const tempCanvas = document.createElement("canvas");
      tempCanvas.width = width;
      tempCanvas.height = height;
      const tempCtx = tempCanvas.getContext("2d");
      if (tempCtx) {
        tempCtx.putImageData(imageData, 0, 0);
        ctx.drawImage(tempCanvas, 0, 0, canvas.width, canvas.height);
      }
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  // Listen for render metrics
  useEffect(() => {
    const unlisten = listen("render:metrics", (e) => {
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
    const unlisten = listen<string>("session:auto-trusted", (e) => {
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

  useEffect(() => {
    if (canvasRef.current) {
      canvasRef.current.focus();
      canvasRef.current.tabIndex = 0;
    }
  }, []);

  const handleDisconnect = () => {
    if (session) {
      invoke("stop_session", { serial: session.deviceSerial });
      updateSession({ state: "disconnected" });
      addRecentSession({ ...session, state: "disconnected" });
    }
    navigate("/dashboard");
  };

  const handleRecordToggle = useCallback(async () => {
    if (isRecording) {
      try {
        const outputPath = await invoke<string>("stop_recording");
        console.log("Recording saved to:", outputPath);
      } catch (e) {
        console.error("Failed to stop recording:", e);
      }
    } else {
      const timestamp = new Date().toISOString().replace(/[:.]/g, "-");
      const outputPath = `openmirror-${session?.deviceSerial || "unknown"}-${timestamp}.mp4`;
      try {
        await invoke("start_recording", { outputPath });
      } catch (e) {
        console.error("Failed to start recording:", e);
      }
    }
    setIsRecording(!isRecording);
  }, [isRecording, session]);

  const [currentRotation, setCurrentRotation] = useState(0);

  const handleRotate = useCallback(async () => {
    if (!session) return;
    const newRotation = (currentRotation + 1) % 4;
    try {
      await invoke("send_rotate", { serial: session.deviceSerial, rotation: newRotation });
      setCurrentRotation(newRotation);
    } catch (e) {
      console.error("Failed to rotate:", e);
    }
  }, [session, currentRotation]);

  const handleScreenshot = useCallback(async () => {
    if (!session) return;
    try {
      const pngData = await invoke<number[]>("take_screenshot", { serial: session.deviceSerial });
      const blob = new Blob([new Uint8Array(pngData)], { type: "image/png" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `screenshot-${session.deviceSerial}-${Date.now()}.png`;
      a.click();
      URL.revokeObjectURL(url);
    } catch (e) {
      console.error("Failed to take screenshot:", e);
    }
  }, [session]);

  // Cycles fit → native → integer → fit; setDefaultScaleMode persists via
  // zustand persist (localStorage["openmirror-settings"]).
  const handleScale = useCallback(() => {
    const modes = ["fit", "native", "integer"] as const;
    const next = (modes.indexOf(settings.defaultScaleMode) + 1) % modes.length;
    settings.setDefaultScaleMode(modes[next]);
  }, [settings.defaultScaleMode, settings.setDefaultScaleMode]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "F11") {
        e.preventDefault();
        if (document.fullscreenElement) {
          document.exitFullscreen();
        } else {
          document.documentElement.requestFullscreen();
        }
      }
      if ((e.ctrlKey || e.metaKey) && e.key === "w") {
        e.preventDefault();
        if (confirm("Disconnect?")) handleDisconnect();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [session]);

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

  // Track whether a scroll (wheel) happened since last mousedown.
  // On laptop touchpads: mousedown → wheel → mouseup. Without this,
  // the mousedown+mouseup at the same position triggers input_tap on Android.
  const scrolledSinceDown = useRef(false);

  const handleMouseDown = useCallback(
    (e: React.MouseEvent) => {
      if (session?.platform === "ios") return;
      if (e.button !== 0) return; // only primary button
      scrolledSinceDown.current = false;
      touchPointerId++;
      sendTouch("down", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
    },
    [session, sendTouch],
  );

  const handleMouseMove = useCallback(
    (e: React.MouseEvent) => {
      if (session?.platform === "ios" || !e.buttons) return;
      sendTouch("move", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
    },
    [session, sendTouch],
  );

  const handleMouseUp = useCallback(
    (e: React.MouseEvent) => {
      if (session?.platform === "ios") return;
      if (scrolledSinceDown.current) {
        // Scroll happened — cancel the pending touch, don't tap
        sendTouch("cancel", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
      } else {
        sendTouch("up", e.nativeEvent.offsetX, e.nativeEvent.offsetY, touchPointerId);
      }
    },
    [session, sendTouch],
  );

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
      if (session?.platform === "ios") return;
      e.preventDefault();
      invoke("send_key", {
        serial: session!.deviceSerial,
        code: e.code,
        action: "down",
      }).catch((err) => console.error("key:", err));
    },
    [session],
  );

  const handleKeyUp = useCallback(
    (e: React.KeyboardEvent) => {
      if (session?.platform === "ios") return;
      e.preventDefault();
      invoke("send_key", {
        serial: session!.deviceSerial,
        code: e.code,
        action: "up",
      }).catch((err) => console.error("key:", err));
    },
    [session],
  );

  const handleWheel = useCallback(
    (e: React.WheelEvent) => {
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
    <div
      className="relative flex h-full flex-col"
      onMouseMove={showToolbar}
    >
      <Toolbar
        session={session}
        visible={toolbarVisible}
        onDisconnect={handleDisconnect}
        onSecurity={toggleSecurityPanel}
        isRecording={isRecording}
        onRecordToggle={handleRecordToggle}
        onRotate={handleRotate}
        onScreenshot={handleScreenshot}
        onScale={handleScale}
      />

      {/* Viewport container (D3 scale modes):
          fit: exactly D2 — items/justify-center + overflow-hidden; the frame
          never overflows, so plain centering is safe (no scrollbars in fit).
          native/integer: overflow-auto so off-screen regions are reachable, and
          centering moves to the frame's margin:auto (globals.css) — justify-center
          would park the top-left corner at negative offsets you cannot scroll to,
          auto margins collapse to 0 under overflow (start-aligned = reachable)
          and split free space when it fits (centered). */}
      <div
        className={`relative flex min-h-0 flex-1 bg-[rgb(var(--mirror-backdrop))] p-4 [container-type:size] ${
          isFit ? "items-center justify-center overflow-hidden" : "overflow-auto"
        }`}
      >
        {/* Recording indicator — stays viewport-level: App_Flow §3.5 puts the REC
            indicator in the toolbar corner (the Toolbar renders its own REC), so
            this badge is not one of the frame-anchored overlays (D6 decision).
            Intentionally not deduped against the toolbar's REC: this one persists
            when the toolbar auto-hides — recording state must stay visible. */}
        {isRecording && (
          <div className="absolute top-2 right-2 z-20 flex items-center gap-2 bg-red-500/80 px-2 py-1 rounded">
            <span className="h-2 w-2 rounded-full bg-white animate-pulse" />
            <span className="text-xs text-white font-medium">REC</span>
          </div>
        )}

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
            className="block h-full w-full outline-none touch-none"
            tabIndex={0}
            role="img"
            aria-label={`Screen mirror from ${session.deviceName}`}
            onMouseDown={handleMouseDown}
            onMouseMove={handleMouseMove}
            onMouseUp={handleMouseUp}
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
                  Grant the screen recording permission on your phone if prompted
                </p>
              </div>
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
              iPhone screen — view only | Control requires companion setup →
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
                <p className="mb-4 text-lg font-semibold">Verification Required</p>
                <p className="mb-4 text-sm text-white/80">
                  Please verify the SAS fingerprint matches your device.
                </p>
                <button
                  onClick={toggleSecurityPanel}
                  className="rounded-lg bg-[rgb(var(--color-brand))] px-4 py-2 text-sm font-medium text-white hover:opacity-90"
                >
                  Open Security Panel
                </button>
              </div>
            </div>
          )}
        </div>
      </div>

      {showSecurityPanel && <SecurityPanel />}
    </div>
  );
}
