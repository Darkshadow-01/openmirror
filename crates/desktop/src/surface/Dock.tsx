import { useEffect, useRef, useState } from "react";
import {
  Plug,
  Camera,
  Clipboard,
  SlidersHorizontal,
  LogOut,
  RotateCw,
  Fingerprint,
} from "lucide-react";
import { useSessionStore } from "@/stores/sessionStore";
import { useControlsStore } from "./controlsStore";
import {
  DISCONNECT_SHORTCUT,
  CONNECT_SHORTCUT,
  SETTINGS_SHORTCUT,
  SCREENSHOT_SHORTCUT,
} from "@/lib/shortcuts";
import { ConnectPopover, type ConnectError } from "./ConnectPopover";
import { SessionMenu } from "./SessionMenu";
import { ClipboardPopover } from "./ClipboardPopover";
import { useShowTip } from "./useShowTip";
import {
  CONNECT_POPOVER_ID,
  SESSION_MENU_ID,
  CLIPBOARD_POPOVER_ID,
  SETTINGS_SHEET_ID,
} from "./overlayIds";
import { readClipboardText } from "@/lib/clipboard";
import type { Overlay } from "./Surface";

/** §1.1/§8 top icon dock (Concept A `.rail`): status chip + 4 icon-only
 *  primary pills + quiet secondary tier (mounted only while connected).
 *  Persistent — the old 3s auto-hide toolbar rule is dropped (spec §1.1).
 *
 *  DOM structure matters: the popover destinations (step 4/5/7) render as
 *  SIBLINGS of `[role=toolbar]` inside the wrap, never inside it — the
 *  roving tab stop queries `[data-key]` within the toolbar, and session-menu
 *  rows carry `data-key` for the tests (the old Toolbar's portal invariant,
 *  now structural). */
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
  /** S2 picker (Surface's connect machine, ported from Dashboard). */
  connectingSerial: string | null;
  connectError: ConnectError | null;
  onConnect: (serial: string, platform?: "android" | "ios") => void;
  onWifiConnect: (serial: string) => void;
  onForget: (serial: string) => void;
  /** S2 empty state → §5 iOS setup guide overlay. */
  onIosGuide: () => void;
}

/** §3.2: a disabled control click always surfaces the reason (Concept A
 *  motion #22) — transient `tip-show`, no loop, never a silent no-op. Lives
 *  in `useShowTip` (shared with the session menu, timer cleared on unmount). */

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
  onWifiConnect,
  onForget,
  onIosGuide,
}: DockProps) {
  const activeSession = useSessionStore((s) => s.activeSession);
  const sessionLive = !!activeSession && activeSession.state !== "disconnected";
  const {
    chip,
    screenshotDisabledReason,
    clipboardDisabledReason,
    rotateDisabledReason,
    screenshot,
    rotate,
    disconnect,
  } = useControlsStore();

  // S3 has two phases: the connect command in flight (Surface's `connecting`
  // prop) and the transport handshake SessionView runs afterwards. The pill
  // must read "Cancel connection" for BOTH (CR r3 🟡5) — otherwise it flips
  // to "Session menu" through the handshake and there is no cancel. Signal
  // mirrors Surface's toggleConnectPill: `session.state` stays "connecting"
  // for the whole session, so connStatus + the handshake test is the honest
  // test. CR r4 🟡1: that test is `!frameSeen` (never a frame this session),
  // NOT `!frameLive` — the stall watchdog resets `frameLive` on every epoch
  // bump, so `!frameLive` would re-offer cancel through a retry window that
  // the chip itself labels "Reconnecting…/Stalled" (S7 ≠ S3).
  const pillConnecting =
    connecting || (sessionLive && chip.connStatus === "connecting" && !chip.frameSeen);
  const showTip = useShowTip();

  // ── roving tabindex (ported from Toolbar — P4 blocker 2) ────────────────
  // Exactly one tab stop across the toolbar; Arrow/Home/End move focus
  // (WAI-ARIA toolbar pattern). DOM order: connect, screenshot, clipboard,
  // settings [, disconnect, rotate, authenticate].
  const [stopKey, setStopKey] = useState("");
  const containerRef = useRef<HTMLDivElement>(null);
  // §6.1: the text read inside the pill's gesture — handed to the preview
  // popover, dropped on close (unmount = the only copy goes away).
  const [clipText, setClipText] = useState<string | null>(null);
  // §6.1 one-shot contract: the text exists only while the clipboard popover
  // is up. Another overlay taking over (Cmd/Ctrl+K, the settings chord…)
  // unmounts the popover WITHOUT running its onClose — drop the copy with it
  // instead of holding it in Dock state (CR r3 🟡8).
  useEffect(() => {
    if (overlay !== "clipboard") setClipText(null);
  }, [overlay]);

  const keys: string[] = ["connect", "screenshot", "clipboard", "settings"];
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

  // ── status chip (§1.1 / §8 #latency) ────────────────────────────────────
  // Visual-only (aria-hidden): the persistent sr-only announcer in
  // SessionView stays THE single screen-reader voice (existing a11y
  // contract — one voice per transition). Dot state machine off →
  // connecting → on; latency value only when known (amber >100 ms).
  const conn: "off" | "connecting" | "on" = !sessionLive
    ? "off"
    : chip.frameLive && !chip.stalled && !chip.paused
      ? "on"
      : "connecting";
  const chipWord = !sessionLive
    ? "no link"
    : chip.paused
      ? "Paused"
      : chip.stalled
        ? chip.connStatus === "connecting"
          ? "Reconnecting…"
          : "Stalled"
        : chip.frameLive
          ? "Live"
          : chip.connStatus === "error"
            ? "no link"
            : "linking";

  // Session timer (S5 chip: dot + latency + timer) — 1Hz, dock-local; the
  // store only carries the primitive `startedAt`.
  const [elapsed, setElapsed] = useState("0:00");
  useEffect(() => {
    if (!sessionLive || chip.startedAt == null) return;
    setElapsed(formatElapsed(chip.startedAt));
    const id = setInterval(() => setElapsed(formatElapsed(chip.startedAt!)), 1000);
    return () => clearInterval(id);
  }, [sessionLive, chip.startedAt]);

  // ── honest-disable derivation (§3.2) ────────────────────────────────────
  // No session → "Connect a device first" for every session control (the
  // store reasons come from SessionView, which unmounted). S3 (connecting,
  // no session yet) rides the same not-connected bucket.
  const shotReason = sessionLive
    ? screenshotDisabledReason
    : "Connect a device first";
  const clipReason = sessionLive
    ? clipboardDisabledReason
    : "Connect a device first";

  const pillClass = (reason: string | undefined, extra?: string) =>
    `dock-pill${reason ? " is-off" : ""}${extra ? ` ${extra}` : ""}`;

  return (
    <div className="pointer-events-none absolute left-1/2 top-[18px] z-[45] -translate-x-1/2">
      <div
        ref={containerRef}
        role="toolbar"
        aria-label="Session controls"
        // Persistent dock (§1.1) — the permanent opacity-100 class is the
        // no-auto-hide contract (old revealToolbar waits become no-ops).
        // (v) Concept-A glass: translucent fill + a lit top edge + a soft drop
        // shadow, per-theme via tokens (kept AA — the pill/chip text colours
        // are unchanged, and the a11y contrast sweep still runs on both).
        className="pointer-events-auto flex items-center gap-1.5 rounded-full border border-[rgb(var(--glass-edge))] bg-[var(--glass-fill)] p-1.5 opacity-100 shadow-[var(--glass-highlight),var(--glass-shadow)] backdrop-blur-2xl"
        onKeyDown={handleKeyDown}
        onFocus={handleFocus}
      >
        {/* Status chip — inside the toolbar, aria-hidden (visual layer). */}
        <div
          data-status-chip
          data-conn={conn}
          aria-hidden="true"
          /* (d) dark contrast now comes from the lifted dark
             --color-text-secondary token; the old per-element override class
             was losing to Tailwind's utilities layer and doing nothing. */
          className="flex h-[26px] items-center gap-1.5 whitespace-nowrap rounded-full border border-[rgb(var(--glass-edge))] bg-[var(--glass-chip)] px-2 text-[10px] font-semibold uppercase tracking-wider text-[rgb(var(--color-text-secondary))] tabular-nums"
        >
          <span className="chip-dot h-1.5 w-1.5 rounded-full bg-current" />
          <span>{chipWord}</span>
          {/* (g) no text-color reset: the span must INHERIT the chip's text
              colour (re-setting the secondary token here was what dropped it
              back to the un-lifted value in dark). The >100ms amber is a real
              state change, so it keeps its own colour. */}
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
          {/* (f) HF #3 — the timer tracked `sessionLive`, so a dead link still
              read "NO LINK 0:00". Gate on an actual live frame + a known
              start time; otherwise render nothing (the chip word already says
              "no link", so a 0:00 beside it was pure noise). */}
          {conn === "on" && chip.startedAt != null && (
            <span className="font-normal normal-case">{elapsed}</span>
          )}
        </div>

        {/* Primary tier — the 4 sanctioned options (§0). Drag region: this
            group's padding and gaps drag the window (Tauri's own handler —
            inert in plain browsers); pills keep their own clicks. */}
        <div data-tauri-drag-region className="flex items-center gap-1.5">
          <button
            type="button"
            // One implementation, two entries (§2): pill click + Cmd/Ctrl+K.
            onClick={onConnectPill}
            // The pill's tip is suppressed while ANY overlay is up: the
            // toolbar's backdrop-blur-2xl creates a stacking context, so the
            // tooltip's z-60 can't rise above the z-50 menu — the tail stayed
            // half-painted under it on every open. aria-label is untouched.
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
            // The pill is a disclosure for whatever popover it owns (CR r3
            // 🟡9): the picker while idle, the session menu while connected.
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

          {/* Clipboard pill — label/title pinned to the C3 contract (the
              channel is Android-only; the disabled name carries the why).
              §6.1: the READ happens inside this click gesture (WebKitGTK
              activation gate) — the popover opens only with text in hand;
              a failed/empty read toasts its own reason and never opens. */}
          <button
            type="button"
            onClick={(e) => {
              if (clipReason) {
                showTip(e.currentTarget);
                return;
              }
              void readClipboardText().then((text) => {
                if (text !== null) {
                  setClipText(text);
                  setOverlay("clipboard");
                }
              });
            }}
            data-tip={
              clipReason ??
              "Send clipboard text to phone (Android only)"
            }
            aria-label={
              clipReason
                ? `Send clipboard text to phone — ${clipReason}`
                : "Send clipboard text to phone (Android only)"
            }
            aria-disabled={clipReason ? true : undefined}
            title={
              clipReason
                ? `Send clipboard text to phone — ${clipReason}`
                : "Send clipboard text to phone (Android only)"
            }
            aria-haspopup="dialog"
            aria-expanded={overlay === "clipboard"}
            aria-controls={
              overlay === "clipboard" ? CLIPBOARD_POPOVER_ID : undefined
            }
            className={pillClass(clipReason)}
            {...roving("clipboard")}
          >
            <Clipboard className="h-[19px] w-[19px]" aria-hidden="true" />
          </button>

          <button
            type="button"
            // Section tracks the opener (§4): the pill always targets
            // General; closing keeps the current overlay dance.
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

        {/* Quiet secondary tier — mounted only while connected (§1.1). */}
        {sessionLive && (
          <>
            <span className="dock-rule" aria-hidden="true" />
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => disconnect?.()}
                data-tip={`Disconnect (${DISCONNECT_SHORTCUT})`}
                aria-label={`Disconnect (${DISCONNECT_SHORTCUT})`}
                // (i) concept-a mocks show a power glyph here; shipped code
                // standardizes on LogOut to match Disconnect's semantics and
                // the session-menu row's icon (one meaning, one glyph).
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
                // (j) the name was "Security panel" while the visible label
                // read "Authenticate" — name and visible text now agree.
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

      {/* Popover destinations render as SIBLINGS of [role=toolbar] (never
          inside — their data-keys/data-key rows must stay out of the roving
          set). S2 connect picker, anchored under the Connect pill. */}
      {overlay === "connect" && (
        <ConnectPopover
          connectingSerial={connectingSerial}
          connectError={connectError}
          onConnect={onConnect}
          onWifiConnect={onWifiConnect}
          onForget={onForget}
          onIosGuide={onIosGuide}
          onClose={() => setOverlay("none")}
        />
      )}
      {/* Session menu (§2) — anchored to the same Connect pill while
          connected; rows carry the old Toolbar's data-keys but live outside
          [role=toolbar], so the roving set stays dock-only. */}
      {overlay === "session-menu" && (
        <SessionMenu
          onSecurity={onSecurity}
          onClose={() => setOverlay("none")}
        />
      )}
      {/* §6.1 clipboard preview — one-shot, editable field, "Sent"
          confirmation; closes drop the text (unmount). */}
      {overlay === "clipboard" && clipText !== null && (
        <ClipboardPopover
          initialText={clipText}
          onClose={() => {
            setClipText(null);
            setOverlay("none");
          }}
        />
      )}
    </div>
  );
}
