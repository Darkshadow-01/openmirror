import { useEffect, useRef } from "react";
import {
  ArrowLeft,
  Home,
  Copy,
  RotateCw,
  Scan,
  Maximize2,
  ShieldCheck,
  LogOut,
  Volume2,
  Volume1,
  VolumeX,
  Clipboard,
  Moon,
  Sun,
  Power,
  Keyboard,
} from "lucide-react";
import { useSessionStore } from "@/stores/sessionStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { useControlsStore } from "./controlsStore";
import { usePopoverAnchor, usePopoverDismiss } from "./usePopover";
import { useShowTip } from "./useShowTip";
import { SESSION_MENU_ID } from "./overlayIds";

/** §2 — the session menu: the old toolbar's replacement, a popover anchored
 *  to the Connect pill while connected (Concept A `is-linked`). Header =
 *  device name + transport badge; rows = Disconnect · Android nav cluster ·
 *  presentation (Rotate / Scale cycle / Window size) · security line. Row
 *  keys (nav-back/nav-home/nav-recents/scale/wsize) are the old Toolbar's
 *  test contract, verbatim. Menu rows render OUTSIDE [role=toolbar], so
 *  their data-keys never join the dock's roving set (structural). */
interface SessionMenuProps {
  /** Sheet → Security (the menu line is an ENTRY, not a destination). */
  onSecurity: () => void;
  /** Close the popover (destination changes: Disconnect / Security). */
  onClose: () => void;
}

const SCALE_LABEL = { fit: "Fit", native: "Native", integer: "2×" } as const;
const SCALE_NEXT = { fit: "native", native: "integer", integer: "fit" } as const;
/** Inline window-size chips (HF: no sub-menu). Chip = short badge; label =
 *  the full accessible name carrying the exact capture dims. */
const PRESET_CHIP = { "720p": "720p", "1080p": "1080p", fit: "Fit" } as const;
const PRESET_LABEL = {
  "720p": "720p — 1280×720",
  "1080p": "1080p — 1920×1080",
  fit: "Fit to device — 1:1",
} as const;

interface MenuRowProps {
  icon: React.ReactNode;
  label: string;
  reason?: string;
  /** Visible pre-click marker (chip position) — used when a row is dead in
   *  EVERY state so the dead-end is known before the click, not after. */
  badge?: string;
  onClick: () => void;
  "data-key"?: string;
  danger?: boolean;
}

/** §3.2 honest-disable: aria-disabled + reason in the accessible name
 *  (never the `disabled` attribute — the row stays visible and the click
 *  is dropped by the handler's guard, same contract as the dock pills).
 *  A disabled click also SHOWS the reason (motion #22) — never a silent
 *  no-op (CR r3 💭11). */
function MenuRow({
  icon,
  label,
  reason,
  badge,
  onClick,
  "data-key": dataKey,
  danger,
}: MenuRowProps) {
  const showTip = useShowTip();
  const ref = useRef<HTMLButtonElement>(null);
  return (
    <button
      type="button"
      ref={ref}
      data-key={dataKey}
      onClick={() => {
        if (reason) {
          if (ref.current) showTip(ref.current);
          return;
        }
        onClick();
      }}
      data-tip={reason}
      aria-disabled={reason ? true : undefined}
      aria-label={
        reason ? `${label}${badge ? ` ${badge}` : ""} — ${reason}` : label
      }
      className={`flex w-full items-center gap-2.5 rounded-xl px-2.5 py-2 text-left text-[13px] transition-colors ${
        reason
          ? "cursor-not-allowed text-[rgb(var(--color-text-secondary))] opacity-60"
          : danger
            ? "text-red-600 hover:bg-red-500/10 dark:text-red-400"
            : "text-[rgb(var(--color-text))] hover:bg-[rgb(var(--color-bg-tertiary))]"
      }`}
    >
      <span className="grid h-4 w-4 shrink-0 place-items-center" aria-hidden="true">
        {icon}
      </span>
      <span className="truncate">{label}</span>{" "}
      {/* (e) the old sr-only reason span is gone: aria-label already carries
          it, so a second copy was name-overridden and read never. */}
      {badge && (
        <span className="ml-auto shrink-0 rounded-full bg-[rgb(var(--color-bg-tertiary))] px-2 py-0.5 text-[11px] font-medium text-[rgb(var(--color-text-secondary))]">
          {badge}
        </span>
      )}
    </button>
  );
}

export function SessionMenu({ onSecurity, onClose }: SessionMenuProps) {
  const session = useSessionStore((s) => s.activeSession);
  const scaleMode = useSettingsStore((s) => s.defaultScaleMode);
  const capabilities = useSettingsStore((s) => s.capabilities);
  const audioForwarding = useSettingsStore((s) => s.audioForwarding);
  const audioMuted = useSettingsStore((s) => s.audioMuted);
  const deviceAudioAvailable = useSessionStore((s) => s.deviceAudioAvailable);
  const setAudioMuted = useSettingsStore((s) => s.setAudioMuted);
  const clipboardSync = useSettingsStore((s) => s.clipboardSync);
  const clipboardPaused = useSettingsStore((s) => s.clipboardPaused);
  const setClipboardPaused = useSettingsStore((s) => s.setClipboardPaused);
  const {
    navBack,
    navHome,
    navRecents,
    deviceControl,
    inputMode,
    setInputMode,
    rotate,
    scale,
    windowPreset,
    disconnect,
    navDisabledReason,
    deviceControlDisabledReason,
    inputModeDisabledReason,
    rotateDisabledReason,
    windowFitDisabledReason,
  } = useControlsStore();
  const stayAwake = useControlsStore((s) => s.stayAwake);

  const popRef = useRef<HTMLDivElement>(null);
  // Anchored to the Connect pill (which IS the session-menu pill while
  // connected — §2 reuses it as the menu's anchor).
  const left = usePopoverAnchor("connect", 320);
  usePopoverDismiss(popRef, onClose);
  // For the window-size preset chips' honest-disable click (see below).
  const showTip = useShowTip();

  // (c) a11y 4.1.2/2.4.3 — same contract as ConnectPopover: focus the menu on
  // open, and hand focus back on close ONLY if it would otherwise be dropped
  // to <body> (Esc/unmount). Without the restore a keyboard user is stranded.
  useEffect(() => {
    const opener =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    popRef.current?.focus();
    return () => {
      const active = document.activeElement;
      if (opener && document.contains(opener) && (!active || active === document.body)) {
        opener.focus();
      }
    };
  }, []);

  const scaleLabel = SCALE_LABEL[scaleMode];
  const scaleNext = SCALE_LABEL[SCALE_NEXT[scaleMode]];

  return (
    <div
      ref={popRef}
      id={SESSION_MENU_ID}
      role="dialog"
      aria-label="Session menu"
      tabIndex={-1}
      style={{ left }}
      className="glass-popover pointer-events-auto absolute top-[calc(100%_+_10px)] z-[50] w-[320px] origin-top animate-scale-in rounded-2xl p-2 outline-none"
    >
      {/* Header — device name + transport badge (§2). */}
      {session && (
        <div className="mb-1 flex items-center gap-2 px-2.5 pb-1.5 pt-1.5">
          <span className="truncate text-[13px] font-semibold">
            {session.deviceName}
          </span>
          <span className="badge bg-[rgb(var(--color-bg-tertiary))] text-[10px] text-[rgb(var(--color-text-secondary))]">
            {session.transport.toUpperCase()}
          </span>
        </div>
      )}

      {/* Row 1 — Disconnect (confirm dialog, one shared handler). */}
      <MenuRow
        icon={<LogOut className="h-4 w-4" />}
        label="Disconnect"
        danger
        onClick={() => {
          disconnect?.();
          onClose(); // the confirm dialog owns the next step
        }}
      />

      <div className="dock-rule mx-2 my-1 h-px w-auto" aria-hidden="true" />

      {/* Android nav cluster — honest-disabled (§2.2). */}
      <MenuRow
        data-key="nav-back"
        icon={<ArrowLeft className="h-4 w-4" />}
        label="Go back"
        reason={navDisabledReason}
        onClick={() => navBack?.()}
      />
      <MenuRow
        data-key="nav-home"
        icon={<Home className="h-4 w-4" />}
        label="Go home"
        reason={navDisabledReason}
        onClick={() => navHome?.()}
      />
      <MenuRow
        data-key="nav-recents"
        icon={<Copy className="h-4 w-4" />}
        label="Recent apps"
        reason={navDisabledReason}
        onClick={() => navRecents?.()}
      />

      <div className="dock-rule mx-2 my-1 h-px w-auto" aria-hidden="true" />

      {/* Presentation (§2.3). Rotate is a DELIBERATE no-op (HF-10, both APKs
          dispatch it as a G0 no-op) and was dead in every state, so its
          reason is surfaced pre-click as a chip badge — the row stays per §2,
          but the dead-end is known BEFORE the click, not after. */}
      <MenuRow
        icon={<RotateCw className="h-4 w-4" />}
        label="Rotate screen"
        reason={rotateDisabledReason}
        badge="Soon"
        onClick={() => rotate?.()}
      />
      {/* Scale cycle (HF 5 pin): label carries current + next, the chip is
          the visible state readout on the row's right edge. */}
      <button
        type="button"
        data-key="scale"
        title="Scale"
        onClick={() => scale?.()}
        aria-label={`Scale ${scaleLabel} — switch to ${scaleNext}`}
        className="flex w-full items-center gap-2.5 rounded-xl px-2.5 py-2 text-left text-[13px] text-[rgb(var(--color-text))] transition-colors hover:bg-[rgb(var(--color-bg-tertiary))]"
      >
        <span className="grid h-4 w-4 shrink-0 place-items-center" aria-hidden="true">
          <Scan className="h-4 w-4" />
        </span>
        <span className="truncate">Scale</span>{" "}
        <span
          data-scale-chip
          className="ml-auto rounded-full bg-[rgb(var(--color-bg-tertiary))] px-2 py-0.5 text-[11px] font-medium text-[rgb(var(--color-text-secondary))]"
        >
          {scaleLabel}
        </span>
      </button>

      {/* Window size — INLINE preset chips, not a sub-menu (HF: the nested
          menu made the common case 2 taps and hid which preset is live). Same
          chip pattern as Scale's badge: one tap, current preset readable.
          "Fit" stays frame-gated (App_Flow:170) with the reason in the NAME. */}
      <div className="flex w-full items-center gap-2.5 px-2.5 py-2" data-key="wsize">
        <span className="grid h-4 w-4 shrink-0 place-items-center" aria-hidden="true">
          <Maximize2 className="h-4 w-4" />
        </span>
        <span className="truncate text-[13px] text-[rgb(var(--color-text))]">
          Window size
        </span>
        <span className="ml-auto flex gap-1" role="group" aria-label="Window size presets">
          {(["720p", "1080p", "fit"] as const).map((p) => {
            const isFit = p === "fit";
            const disabled = isFit && !!windowFitDisabledReason;
            const label = PRESET_LABEL[p];
            return (
              <button
                key={p}
                type="button"
                // §3.2 honest-disable: aria-disabled + the reason carried in
                // the NAME and in data-tip — never the `disabled` attribute,
                // which would drop the reason and deaden the tooltip. The
                // click is dropped by this guard, and it SHOWS the reason
                // (motion #22) instead of failing silently.
                aria-disabled={disabled || undefined}
                data-preset-chip={p}
                onClick={(e) => {
                  if (disabled) {
                    showTip(e.currentTarget);
                    return;
                  }
                  windowPreset?.(p);
                }}
                aria-label={
                  disabled ? `${label} — ${windowFitDisabledReason}` : label
                }
                data-tip={disabled ? windowFitDisabledReason : undefined}
                className={`rounded-full px-2 py-0.5 text-[11px] font-medium transition-colors ${
                  disabled
                    ? "cursor-not-allowed text-[rgb(var(--color-text-secondary))] opacity-60"
                    : "bg-[rgb(var(--color-bg-tertiary))] text-[rgb(var(--color-text-secondary))] hover:text-[rgb(var(--color-text))]"
                }`}
              >
                {PRESET_CHIP[p]}
              </button>
            );
          })}
        </span>
      </div>

      <div className="dock-rule mx-2 my-1 h-px w-auto" aria-hidden="true" />

      {/* Trusted device controls — Android only; honest-disabled when control
          is unavailable or the session is iOS view-only. */}
      <MenuRow
        data-key="device-screen-off"
        icon={<Moon className="h-4 w-4" />}
        label="Turn screen off"
        reason={deviceControlDisabledReason}
        onClick={() => deviceControl?.("screen_off")}
      />
      <MenuRow
        data-key="device-stay-awake"
        icon={<Sun className="h-4 w-4" />}
        label={stayAwake ? "Allow device to sleep" : "Keep device awake"}
        reason={deviceControlDisabledReason}
        badge={stayAwake ? "On" : undefined}
        onClick={() =>
          deviceControl?.(stayAwake ? "stay_awake_off" : "stay_awake_on")
        }
      />
      <MenuRow
        data-key="device-power"
        icon={<Power className="h-4 w-4" />}
        label="Power button"
        reason={deviceControlDisabledReason}
        onClick={() => deviceControl?.("power")}
      />
      <MenuRow
        data-key="device-volume-up"
        icon={<Volume2 className="h-4 w-4" />}
        label="Volume up"
        reason={deviceControlDisabledReason}
        onClick={() => deviceControl?.("volume_up")}
      />
      <MenuRow
        data-key="device-volume-down"
        icon={<Volume1 className="h-4 w-4" />}
        label="Volume down"
        reason={deviceControlDisabledReason}
        onClick={() => deviceControl?.("volume_down")}
      />

      <div className="dock-rule mx-2 my-1 h-px w-auto" aria-hidden="true" />

      {/* Optional physical HID mode via the shell helper (UHID); falls back
          honestly to injected input when the kernel/helper cannot create it. */}
      <MenuRow
        data-key="input-mode"
        icon={<Keyboard className="h-4 w-4" />}
        label={
          inputMode === "uhid"
            ? "Use injected input"
            : "Use physical HID input"
        }
        reason={inputModeDisabledReason}
        badge={inputMode === "uhid" ? "UHID" : "Injected"}
        onClick={() => setInputMode?.(inputMode === "uhid" ? "injected" : "uhid")}
      />

      {/* Continuity quick toggles (§2.5) — honestly disabled until backend ships */}
      <MenuRow
        data-key="audio-toggle"
        icon={audioMuted || !audioForwarding ? <VolumeX className="h-4 w-4" /> : <Volume2 className="h-4 w-4" />}
        label={audioMuted ? "Unmute device audio" : "Mute device audio"}
        reason={
          !capabilities.audio
            ? "Audio forwarding is not implemented yet (Phase 3)"
            : deviceAudioAvailable === false
              ? "This device cannot capture audio (Android 11+ and RECORD_AUDIO required)"
              : !audioForwarding
                ? "Enable audio forwarding in Settings"
                : undefined
        }
        badge={
          !capabilities.audio
            ? "Soon"
            : deviceAudioAvailable === false
              ? "N/A"
              : audioForwarding
                ? audioMuted
                  ? "Muted"
                  : "On"
                : "Off"
        }
        onClick={() => setAudioMuted(!audioMuted)}
      />
      <MenuRow
        data-key="clipboard-toggle"
        icon={<Clipboard className="h-4 w-4" />}
        label={clipboardPaused ? "Resume clipboard sync" : "Pause clipboard sync"}
        reason={
          !capabilities.clipboardSync
            ? "Clipboard sync is not implemented yet (Phase 2)"
            : !clipboardSync
              ? "Enable clipboard sync in Settings"
              : undefined
        }
        badge={
          !capabilities.clipboardSync
            ? "Soon"
            : clipboardSync
              ? clipboardPaused
                ? "Paused"
                : "On"
              : "Off"
        }
        onClick={() => setClipboardPaused(!clipboardPaused)}
      />

      <div className="dock-rule mx-2 my-1 h-px w-auto" aria-hidden="true" />

      {/* Security line (§2.4) — an ENTRY to Sheet → Security. */}
      <MenuRow
        icon={<ShieldCheck className="h-4 w-4" />}
        label={
          session?.encryption === "established"
            ? "Encrypted session — ChaCha20-Poly1305"
            : "Not encrypted"
        }
        onClick={() => {
          onSecurity();
          onClose();
        }}
      />
    </div>
  );
}
