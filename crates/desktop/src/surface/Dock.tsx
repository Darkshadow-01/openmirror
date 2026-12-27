import { useEffect, useRef, useState } from "react";
import {
  Plug,
  Camera,
  SlidersHorizontal,
  LogOut,
  RotateCw,
  Fingerprint,
  Bell,
} from "lucide-react";
import { useSessionStore } from "@/stores/sessionStore";
import { useContinuityStore } from "@/stores/continuityStore";
import { useControlsStore } from "./controlsStore";
import {
  DISCONNECT_SHORTCUT,
  CONNECT_SHORTCUT,
  SETTINGS_SHORTCUT,
  SCREENSHOT_SHORTCUT,
} from "@/lib/shortcuts";
import {
  ConnectPopover,
  type ConnectError,
  type LanConnectTarget,
} from "./ConnectPopover";
import { SessionMenu } from "./SessionMenu";
import { ContinuityDrawer } from "./ContinuityDrawer";
import { useShowTip } from "./useShowTip";
import {
  CONNECT_POPOVER_ID,
  SESSION_MENU_ID,
  SETTINGS_SHEET_ID,
  CONTINUITY_DRAWER_ID,
} from "./overlayIds";
import type { Overlay } from "./Surface";

interface DockProps {
  overlay: Overlay;
  setOverlay: (o: Overlay) => void;
  /** S3: a connect attempt is in flight — Connect pill = cancel. */
  connecting: boolean;
  /** §2 shared connect-pill implementation (click + Cmd/Ctrl+K entry). */
  onConnectPill: () => void;
  /** Authenticate (secondary tier) → Sheet → Security. */
  onSecurity: () => void;
  /** Settings pill → Sheet → General (§4: the section tracks the opener). */
  onSettings: () => void;
  connectingSerial: string | null;
  connectError: ConnectError | null;
  onConnect: (serial: string) => void;
  onConnectLan: (target: LanConnectTarget) => void;
}

function formatElapsed(start: number): string {
  const sec = Math.floor((Date.now() - start) / 1000);
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${m}:${s.toString().padStart(2, "0")}`;
}

export function Dock({
  overlay,
  setOverlay,
  connecting,
  onConnectPill,
  onSecurity,
  onSettings,
  connectingSerial,
  connectError,
  onConnect,
  onConnectLan,
}: DockProps) {
  const activeSession = useSessionStore((s) => s.activeSession);
  const sessionLive = !!activeSession && activeSession.state !== "disconnected";
  const {
    chip,
    screenshotDisabledReason,
    rotateDisabledReason,
    screenshot,
    rotate,
    disconnect,
  } = useControlsStore();

  const pillConnecting =
    connecting || (sessionLive && chip.connStatus === "connecting" && !chip.frameSeen);
  const showTip = useShowTip();

  const unreadCount = useContinuityStore(
    (s) => s.notifications.filter((n) => !n.read).length,
  );
  const [stopKey, setStopKey] = useState("");
  const containerRef = useRef<HTMLDivElement>(null);

  const keys: string[] = ["connect", "screenshot", "continuity", "settings"];
  if (sessionLive) keys.push("disconnect", "rotate", "authenticate");
  const stop = keys.includes(stopKey) ? stopKey : keys[0];

  const roving = (key: string) => ({
    tabIndex: stop === key ? 0 : -1,
    "data-key": key,
  });

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) return;
    if ((e.target as HTMLElement).tagName === "INPUT") return;
    if (!containerRef.current?.contains(e.target as Node)) return;
    const items = Array.from(
      containerRef.current?.querySelectorAll<HTMLElement>("[data-key]") ?? [],
    );
    if (items.length === 0) return;
    e.preventDefault();
    const idx = items.indexOf(document.activeElement as HTMLElement);
    const next =
      e.key === "ArrowRight"
        ? (idx + 1) % items.length
        : e.key === "ArrowLeft"
          ? (idx - 1 + items.length) % items.length
          : e.key === "Home"
            ? 0
            : items.length - 1;
    items[next]?.focus();
  };

  const handleFocus = (e: React.FocusEvent) => {
    const key = (e.target as HTMLElement).dataset?.key;
    if (key) setStopKey(key);
  };

  const conn: "off" | "connecting" | "on" = !sessionLive
    ? "off"
    : chip.frameLive && !chip.stalled
      ? "on"
      : "connecting";
  const chipWord = !sessionLive
    ? "no link"
    : chip.stalled
      ? chip.connStatus === "connecting"
        ? "Reconnecting…"
        : "Stalled"
      : chip.frameLive
        ? "Live"
        : chip.connStatus === "error"
          ? "no link"
          : "linking";

  const [elapsed, setElapsed] = useState("0:00");
  useEffect(() => {
    if (!sessionLive || chip.startedAt == null) return;
    setElapsed(formatElapsed(chip.startedAt));
    const id = setInterval(() => setElapsed(formatElapsed(chip.startedAt!)), 1000);
    return () => clearInterval(id);
  }, [sessionLive, chip.startedAt]);

  const shotReason = sessionLive
    ? screenshotDisabledReason
    : "Connect a device first";

  const pillClass = (reason: string | undefined, extra?: string) =>
    `dock-pill${reason ? " is-off" : ""}${extra ? ` ${extra}` : ""}`;

  return (
    <div className="pointer-events-none absolute left-1/2 top-[18px] z-[45] -translate-x-1/2">
      <div
        ref={containerRef}
        role="toolbar"
        aria-label="Session controls"
        className="dock-shell pointer-events-auto flex items-center gap-1.5 rounded-full p-1.5 opacity-100"
        onKeyDown={handleKeyDown}
        onFocus={handleFocus}
      >
        <div
          data-status-chip
          data-conn={conn}
          aria-hidden="true"
          className="dock-chip flex h-[26px] items-center gap-1.5 whitespace-nowrap rounded-full px-2.5 text-[10px] font-semibold uppercase tracking-wider text-[rgb(var(--color-text-secondary))] tabular-nums"
        >
          <span className="chip-dot h-1.5 w-1.5 rounded-full bg-current" />
          <span>{chipWord}</span>
          {sessionLive && chip.latencyMs != null && (
            <span
              className={
                chip.latencyMs > 100 ? "text-[rgb(var(--color-warning))]" : undefined
              }
              title={
                chip.latencyMs > 100
                  ? "High latency — check your network"
                  : undefined
              }
            >
              {chip.latencyMs} ms
            </span>
          )}
          {conn === "on" && chip.startedAt != null && (
            <span className="font-normal normal-case">{elapsed}</span>
          )}
        </div>

        <div data-tauri-drag-region className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={onConnectPill}
            data-tip={
              overlay === "none"
                ? (pillConnecting
                    ? "Cancel connection"
                    : sessionLive
                      ? "Session menu"
                      : "Connect a device") + ` (${CONNECT_SHORTCUT})`
                : undefined
            }
            aria-label={
              pillConnecting
                ? "Cancel connection"
                : sessionLive
                  ? "Session menu"
                  : "Connect"
            }
            aria-haspopup="dialog"
            aria-expanded={overlay === "connect" || overlay === "session-menu"}
            aria-controls={
              overlay === "session-menu"
                ? SESSION_MENU_ID
                : overlay === "connect"
                  ? CONNECT_POPOVER_ID
                  : undefined
            }
            className={`dock-pill ${sessionLive && !pillConnecting ? "is-linked" : "is-primary"}`}
            {...roving("connect")}
          >
            {pillConnecting ? (
              <span className="spinner h-[19px] w-[19px]" aria-hidden="true" />
            ) : (
              <Plug className="h-[19px] w-[19px]" aria-hidden="true" />
            )}
          </button>

          <button
            type="button"
            onClick={(e) =>
              shotReason ? showTip(e.currentTarget) : screenshot?.()
            }
            data-tip={
              (shotReason ?? "Take a screenshot") + ` (${SCREENSHOT_SHORTCUT})`
            }
            aria-label={
              shotReason ? `Take screenshot — ${shotReason}` : "Take screenshot"
            }
            aria-disabled={shotReason ? true : undefined}
            title={shotReason ?? "Screenshot"}
            className={pillClass(shotReason)}
            {...roving("screenshot")}
          >
            <Camera className="h-[19px] w-[19px]" aria-hidden="true" />
          </button>

          <button
            type="button"
            onClick={() =>
              setOverlay(overlay === "continuity" ? "none" : "continuity")
            }
            data-tip="Continuity"
            aria-label={
              unreadCount > 0
                ? `Continuity (${unreadCount} unread)`
                : "Continuity"
            }
            aria-haspopup="dialog"
            aria-expanded={overlay === "continuity"}
            aria-controls={
              overlay === "continuity" ? CONTINUITY_DRAWER_ID : undefined
            }
            className={`dock-pill${overlay === "continuity" ? " is-linked" : ""}`}
            {...roving("continuity")}
          >
            <Bell className="h-[19px] w-[19px]" aria-hidden="true" />
            {unreadCount > 0 && (
              <span
                aria-hidden="true"
                className="absolute right-2 top-2 h-2 w-2 rounded-full bg-[rgb(var(--color-brand))]"
              />
            )}
          </button>

          <button
            type="button"
            onClick={() =>
              overlay === "settings" ? setOverlay("none") : onSettings()
            }
            data-tip={`Settings (${SETTINGS_SHORTCUT})`}
            aria-label="Settings"
            aria-haspopup="dialog"
            aria-expanded={overlay === "settings"}
            aria-controls={overlay === "settings" ? SETTINGS_SHEET_ID : undefined}
            className="dock-pill"
            {...roving("settings")}
          >
            <SlidersHorizontal className="h-[19px] w-[19px]" aria-hidden="true" />
          </button>
        </div>

        {sessionLive && (
          <>
            <span className="dock-rule" aria-hidden="true" />
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => disconnect?.()}
                data-tip={`Disconnect (${DISCONNECT_SHORTCUT})`}
                aria-label={`Disconnect (${DISCONNECT_SHORTCUT})`}
                className="dock-ibtn"
                {...roving("disconnect")}
              >
                <LogOut className="h-4 w-4" aria-hidden="true" />
              </button>
              <button
                type="button"
                onClick={(e) =>
                  rotateDisabledReason ? showTip(e.currentTarget) : rotate?.()
                }
                data-tip={rotateDisabledReason ?? "Rotate view"}
                aria-label={
                  rotateDisabledReason
                    ? `Rotate screen — ${rotateDisabledReason}`
                    : "Rotate screen"
                }
                aria-disabled={rotateDisabledReason ? true : undefined}
                className={`dock-ibtn${rotateDisabledReason ? " is-off" : ""}`}
                {...roving("rotate")}
              >
                <RotateCw className="h-4 w-4" aria-hidden="true" />
              </button>
              <button
                type="button"
                onClick={onSecurity}
                data-tip="Authenticate"
                aria-label="Authenticate"
                className="dock-ibtn"
                {...roving("authenticate")}
              >
                <Fingerprint className="h-4 w-4" aria-hidden="true" />
              </button>
            </div>
          </>
        )}
      </div>

      {overlay === "connect" && (
        <ConnectPopover
          connectingSerial={connectingSerial}
          connectError={connectError}
          onConnect={onConnect}
          onConnectLan={onConnectLan}
          onClose={() => setOverlay("none")}
        />
      )}
      {overlay === "session-menu" && (
        <SessionMenu
          onSecurity={onSecurity}
          onClose={() => setOverlay("none")}
        />
      )}
      {overlay === "continuity" && (
        <ContinuityDrawer onClose={() => setOverlay("none")} />
      )}
    </div>
  );
}
