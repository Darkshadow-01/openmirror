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
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [canvasSize, setCanvasSize] = useState({ w: 0, h: 0 });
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
      const canvas = canvasRef.current;
      if (!canvas) return;
      const ctx = canvas.getContext("2d");
      if (!ctx) return;

      const { width, height, rgba } = e.payload;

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

      // Clear canvas and draw frame
      ctx.fillStyle = "black";
      ctx.fillRect(0, 0, canvas.width, canvas.height);

      // Letterbox: fit frame into canvas maintaining aspect ratio
      const scale = Math.min(canvas.width / width, canvas.height / height);
      const dw = Math.floor(width * scale);
      const dh = Math.floor(height * scale);
      const dx = Math.floor((canvas.width - dw) / 2);
      const dy = Math.floor((canvas.height - dh) / 2);

      // Create temp canvas for scaling, then draw scaled to main canvas
      const tempCanvas = document.createElement("canvas");
      tempCanvas.width = width;
      tempCanvas.height = height;
      const tempCtx = tempCanvas.getContext("2d");
      if (tempCtx) {
        tempCtx.putImageData(imageData, 0, 0);
        ctx.drawImage(tempCanvas, dx, dy, dw, dh);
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

  // Sync canvas resolution with CSS size and emit metrics
  const syncCanvasSize = useCallback(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const parent = canvas.parentElement;
    if (!parent) return;
    const rect = parent.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    const w = Math.floor(rect.width * dpr);
    const h = Math.floor(rect.height * dpr);
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    setCanvasSize({ w: rect.width, h: rect.height });
  }, []);

  useEffect(() => {
    syncCanvasSize();
    window.addEventListener("resize", syncCanvasSize);
    return () => window.removeEventListener("resize", syncCanvasSize);
  }, [syncCanvasSize]);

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

  const [scaleMode, setScaleMode] = useState<"fit" | "1x" | "2x">("fit");

  const handleScale = useCallback(() => {
    const modes: ("fit" | "1x" | "2x")[] = ["fit", "1x", "2x"];
    const currentIndex = modes.indexOf(scaleMode);
    const nextIndex = (currentIndex + 1) % modes.length;
    setScaleMode(modes[nextIndex]);
  }, [scaleMode]);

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
      if (!session || !canvasSize.w || !frameSize.w) return;
      const input: TouchInput = {
        action,
        x,
        y,
        pointer_id: pointerId,
        width: canvasSize.w,
        height: canvasSize.h,
        frame_w: frameSize.w,
        frame_h: frameSize.h,
      };
      invoke("send_touch", { serial: session.deviceSerial, input }).catch(
        (e) => console.error("touch:", e),
      );
    },
    [session, canvasSize, frameSize],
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
      invoke("send_scroll", {
        serial: session!.deviceSerial,
        hscroll: e.deltaX,
        vscroll: e.deltaY,
      }).catch((err) => console.error("scroll:", err));
    },
    [session],
  );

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

      <div className="relative flex-1 overflow-hidden bg-black">
        {!hasReceivedFrame && connStatus !== "connected" && (
          <div className="absolute inset-0 z-10 flex items-center justify-center">
            <div className="text-center text-sm text-[rgb(var(--color-text-secondary))]">
              <p className="mb-2">
                {connStatus === "connecting"
                  ? "Connecting to device…"
                  : "Connection failed, retrying…"}
              </p>
              <p className="text-xs opacity-60">
                Grant the screen recording permission on your phone if prompted
              </p>
            </div>
          </div>
        )}
        
        {/* Recording indicator */}
        {isRecording && (
          <div className="absolute top-2 right-2 z-20 flex items-center gap-2 bg-red-500/80 px-2 py-1 rounded">
            <span className="h-2 w-2 rounded-full bg-white animate-pulse" />
            <span className="text-xs text-white font-medium">REC</span>
          </div>
        )}
        
        {/* SAS verification required overlay */}
        {settings.requireSasVerification && session?.fingerprint && !session?.sasVerified && (
          <div className="absolute inset-0 z-30 flex items-center justify-center bg-black/80">
            <div className="text-center text-white">
              <p className="mb-4 text-lg font-semibold">Verification Required</p>
              <p className="mb-4 text-sm text-white/80">
                Please verify the SAS fingerprint matches your device.
              </p>
              <button
                onClick={toggleSecurityPanel}
                className="rounded-lg bg-[rgb(var(--color-primary))] px-4 py-2 text-sm font-medium text-white hover:opacity-90"
              >
                Open Security Panel
              </button>
            </div>
          </div>
        )}
        
        <canvas
          ref={canvasRef}
          id="mirror-canvas"
          className="h-full w-full outline-none touch-none"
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
      </div>

      {showSecurityPanel && <SecurityPanel />}
    </div>
  );
}
