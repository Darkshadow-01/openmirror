import {
  cloneElement,
  isValidElement,
  useEffect,
  useId,
  useRef,
  useState,
  type ReactElement,
  type ReactNode,
} from "react";
import * as Dialog from "@radix-ui/react-dialog";
import * as Tabs from "@radix-ui/react-tabs";
import * as Switch from "@radix-ui/react-switch";
import { invoke } from "@tauri-apps/api/core";
import { X, ShieldCheck, Shield } from "lucide-react";
import { useSettingsStore } from "@/stores/settingsStore";
import { useSessionStore } from "@/stores/sessionStore";
import { useDeviceStore } from "@/stores/deviceStore";
import { verifyFingerprint, rejectFingerprint } from "@/lib/fingerprint";
import { TrustedDevices } from "@/components/TrustedDevices";
import { PrivacySettings } from "@/components/PrivacySettings";
import { SETTINGS_SHEET_ID } from "@/surface/overlayIds";
import clsx from "clsx";

/** §4 — Settings is a MODAL SHEET (S10), not a route. 6 sections (Radix
 *  Tabs, the old page's list preserved); Esc/close → exact prior state; the
 *  session keeps running in the background. z-[46]: above the dock (z-45),
 *  below S4 (z-50) — "Sheet may not cover S4". The mockup's condensed
 *  2-row sheet is superseded here (spec §4 keeps all 6 sections). */
const sections = [
  { id: "general", label: "General" },
  { id: "devices", label: "Devices" },
  { id: "security", label: "Security" },
  { id: "privacy", label: "Privacy" },
  { id: "network", label: "Network" },
  { id: "about", label: "About" },
] as const;

export type SettingsSection = (typeof sections)[number]["id"];

interface SettingsSheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Section the opener targeted: the Settings pill → "general"; the
   *  Authenticate icon / session-menu security line → "security" (§4.1). */
  initialSection?: SettingsSection;
  /** §5 entry from the Devices section (and S0/Connect empty state). */
  onIosGuide: () => void;
}

export function SettingsSheet({
  open,
  onOpenChange,
  initialSection = "general",
  onIosGuide,
}: SettingsSheetProps) {
  const [section, setSection] = useState<SettingsSection>(initialSection);
  // Re-target whenever an opener picks a section (the sheet stays mounted
  // only while open, but a stale section from last time must not stick).
  useEffect(() => {
    if (open) setSection(initialSection);
  }, [open, initialSection]);

  const settings = useSettingsStore();

  // G4: inactivity auto-pause window (minutes, 0 = off). SQLite-authoritative
  // like retention — a privacy-relevant flag must not live in localStorage.
  const [autoPauseMin, setAutoPauseMin] = useState(0);
  useEffect(() => {
    if (!open) return;
    invoke<number>("get_auto_pause_minutes")
      .then(setAutoPauseMin)
      .catch((e) => console.error("auto_pause:", e));
  }, [open]);
  const handleAutoPauseChange = (v: string) => {
    const minutes = Number(v);
    const prev = autoPauseMin;
    setAutoPauseMin(minutes); // optimistic — reverted to the PREVIOUS value on failure
    invoke("set_auto_pause_minutes", { minutes }).catch((e) => {
      console.error("set_auto_pause_minutes:", e);
      setAutoPauseMin(prev);
    });
  };

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-[46] bg-black/40 backdrop-blur-[6px] animate-fade-in" />
        <Dialog.Content
          id={SETTINGS_SHEET_ID}
          className="sheet-in fixed bottom-0 left-1/2 z-[46] flex max-h-[85vh] w-[min(680px,calc(100vw_-_28px))] -translate-x-1/2 flex-col rounded-t-2xl border border-b-0 border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg-secondary))] shadow-[0_-26px_60px_rgba(0,0,0,0.4)] focus:outline-none"
          aria-describedby="sheet-hint"
          // One Escape dismisses exactly ONE layer. Radix hands its Escape
          // listener to the highest registered DismissableLayer, but that
          // handoff lands in a passive effect AFTER a nested confirm (Privacy
          // clear-history, Trusted revoke) is already visible — an Escape in
          // that window still finds the SHEET as highest and dismisses it,
          // unmounting the confirm with it. While another dialog is above us,
          // never self-dismiss (its own layer owns the Escape).
          onEscapeKeyDown={(event) => {
            if (document.querySelectorAll('[role="dialog"]').length > 1) {
              event.preventDefault();
            }
          }}
        >
          {/* Grabber (Concept A) — decorative; Esc/close is the real exit. */}
          <div
            className="mx-auto mt-2.5 h-[5px] w-[38px] rounded-full bg-[rgb(var(--color-border))]"
            aria-hidden="true"
          />
          {/* (w) the row reserves the close-X's column (1.75rem + gap) so
              "Applies to this window" can never sit under the button at
              narrow widths — they shared the same right edge before. */}
          <div className="flex items-baseline justify-between gap-3 pl-6 pr-14 pb-2 pt-4">
            <Dialog.Title className="text-lg font-semibold tracking-tight">
              Settings
            </Dialog.Title>
            <span
              id="sheet-hint"
              className="text-xs text-[rgb(var(--color-text-secondary))]"
            >
              Applies to this window
            </span>
          </div>
          <Dialog.Close asChild>
            <button
              aria-label="Close settings"
              className="absolute right-4 top-4 rounded-md p-1 text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]"
            >
              <X className="h-4 w-4" />
            </button>
          </Dialog.Close>

          <Tabs.Root
            value={section}
            onValueChange={(v) => setSection(v as SettingsSection)}
            orientation="vertical"
            className="flex min-h-0 flex-1"
          >
            {/* (w) min-h-0 lets the list shrink inside the sheet's flex column
                at 720p; overflow-y-auto keeps every section reachable instead
                of clipping the last one behind the sheet's bottom edge. */}
            <Tabs.List className="flex max-h-full min-h-0 w-44 shrink-0 flex-col gap-1 overflow-y-auto border-r border-[rgb(var(--color-border))] p-2">
              {sections.map((s) => (
                <Tabs.Trigger
                  key={s.id}
                  value={s.id}
                  className={clsx(
                    "rounded-md px-3 py-2 text-left text-sm transition-colors",
                    section === s.id
                      ? "bg-[rgb(var(--color-brand))/10] font-medium text-[rgb(var(--color-brand))]"
                      : "text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]",
                  )}
                >
                  {s.label}
                </Tabs.Trigger>
              ))}
            </Tabs.List>

            <div className="min-h-0 flex-1 overflow-y-auto p-6">
              <Tabs.Content value="general" className="space-y-4">
                <h2 className="text-sm font-semibold">General</h2>
                {/* §4.2 General — Theme as a segmented control (Auto/Light/
                    Dark) on the existing theme setter. Launch-at-login and
                    tray have NO store/commands today — flagged as gaps, not
                    invented. */}
                <SettingRow label="Theme" hint="Match the system appearance, or pick one.">
                  <Segmented
                    value={settings.theme}
                    onChange={(v) => settings.setTheme(v)}
                    options={[
                      { value: "system", label: "Auto" },
                      { value: "light", label: "Light" },
                      { value: "dark", label: "Dark" },
                    ]}
                    ariaLabel="Theme"
                  />
                </SettingRow>
                <SettingRow label="Auto-connect USB devices">
                  <Switch.Root
                    checked={settings.autoConnectUsb}
                    onCheckedChange={settings.setAutoConnectUsb}
                    className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] data-[state=checked]:bg-[rgb(var(--color-brand))]"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </SettingRow>
                <SettingRow
                  label="Default scale mode"
                  hint="How a new session fits the mirror frame."
                >
                  <Segmented
                    value={settings.defaultScaleMode}
                    onChange={(v) => settings.setDefaultScaleMode(v)}
                    options={[
                      { value: "fit", label: "Fit" },
                      { value: "native", label: "Native" },
                      { value: "integer", label: "Integer" },
                    ]}
                    ariaLabel="Default scale mode"
                  />
                </SettingRow>
                {/* §4.2 General — default codec (H.264/H.265). */}
                <SettingRow
                  label="Default codec"
                  hint="Stored preference — device codec negotiation isn't wired up yet (H.264 today)."
                >
                  <Segmented
                    value={settings.defaultCodec}
                    onChange={(v) => settings.setDefaultCodec(v)}
                    options={[
                      { value: "h264", label: "H.264" },
                      { value: "h265", label: "H.265" },
                    ]}
                    ariaLabel="Default codec"
                  />
                </SettingRow>
                {/* TECHNICAL DEBT (Track C §4.2): settingsStore.defaultCodec is
                    persisted but nothing consumes it — the phone encodes and the
                    desktop only decodes, so wiring it up needs a codec
                    round-trip command (e.g. `set_default_codec` + device
                    protocol support). No command exists, so none was invented. */}
              </Tabs.Content>

              <Tabs.Content value="devices" className="space-y-4">
                <h2 className="text-sm font-semibold">Devices</h2>
                <PairedDeviceRegistry />
                {/* §4.2 Devices — the sanctioned iOS setup entry (§5). */}
                <button type="button" onClick={onIosGuide} className="btn-secondary">
                  Set up iPhone
                </button>
                {/* TECHNICAL DEBT (Track C §4.2): the spec's paired-device
                    registry rows (nickname, per-device resolution/bitrate,
                    Remove from the registry) need `devices`-table commands
                    (e.g. `list_paired_devices` / `update_device_nickname`) —
                    none exist, so the registry below renders the live
                    discovery view only and no control pretends otherwise. */}
              </Tabs.Content>

              <Tabs.Content value="security" className="space-y-4">
                <h2 className="text-sm font-semibold">Security</h2>
                <FingerprintBlock />
                <SettingRow label="Code verification">
                  <Switch.Root
                    checked={settings.requireSasVerification}
                    onCheckedChange={settings.setRequireSas}
                    className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] data-[state=checked]:bg-[rgb(var(--color-brand))]"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </SettingRow>
                <div className="flex items-center justify-between rounded-lg border border-[rgb(var(--color-border))] px-4 py-3">
                  <label htmlFor="auto-pause-minutes" className="text-sm">
                    Auto-pause on inactivity
                  </label>
                  <select
                    id="auto-pause-minutes"
                    value={autoPauseMin}
                    onChange={(e) => handleAutoPauseChange(e.target.value)}
                    aria-describedby="auto-pause-help"
                    className="rounded-md border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg-secondary))] px-2 py-1 text-sm"
                  >
                    <option value={0}>Off</option>
                    <option value={1}>After 1 minute</option>
                    <option value={5}>After 5 minutes</option>
                    <option value={15}>After 15 minutes</option>
                  </select>
                </div>
                <p
                  id="auto-pause-help"
                  className="text-xs text-[rgb(var(--color-text-secondary))]"
                >
                  When on, the session ends after this long without activity in the
                  mirror window — streaming to this computer stops. Your phone keeps
                  its own screen-recording indicator on until you resume. Any mouse
                  move, click, or key press resumes; reconnecting can take a moment,
                  and resuming starts a fresh session — with code verification on
                  you'll confirm the device fingerprint once more (trusted Wi-Fi
                  devices reconnect automatically).
                </p>
                <TrustedDevices />
              </Tabs.Content>

              <Tabs.Content value="privacy" className="space-y-4">
                <h2 className="text-sm font-semibold">Privacy</h2>
                <PrivacySettings />
              </Tabs.Content>

              <Tabs.Content value="network" className="space-y-4">
                <h2 className="text-sm font-semibold">Network</h2>
                <SettingRow label="WiFi discovery">
                  <Switch.Root
                    checked={settings.wifiDiscoveryEnabled}
                    onCheckedChange={settings.setWifiDiscovery}
                    className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] data-[state=checked]:bg-[rgb(var(--color-brand))]"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </SettingRow>
                {/* §4.2 Network — relay config is a Year-2 feature (spec pins it
                    "shown disabled"). Rendered as an honestly unavailable row,
                    NOT a fake switch: a control that does nothing would break the
                    §3.2 honest-disable contract. */}
                <div className="flex items-center justify-between gap-3 rounded-lg border border-dashed border-[rgb(var(--color-border))] px-4 py-3">
                  <div className="min-w-0">
                    <p className="text-sm text-[rgb(var(--color-text-secondary))]">
                      Relay
                    </p>
                    <p className="text-xs text-[rgb(var(--color-text-secondary))]">
                      Year 2 feature — not available yet.
                    </p>
                  </div>
                  <span className="badge shrink-0 bg-[rgb(var(--color-bg-tertiary))] text-[rgb(var(--color-text-secondary))]">
                    Year 2
                  </span>
                </div>
                {/* TECHNICAL DEBT (Track C §4.2): port config needs a
                    session-port command — the 7100 forward port is hardcoded in
                    SessionView's `start_raw_session` call and no
                    `set_session_port` command exists, so no control is rendered. */}
              </Tabs.Content>

              <Tabs.Content value="about" className="space-y-4">
                <h2 className="text-sm font-semibold">About</h2>
                <div className="space-y-1 text-sm">
                  <p>
                    <span className="text-[rgb(var(--color-text-secondary))]">
                      Version:
                    </span>{" "}
                    0.1.0
                  </p>
                  <p>
                    <span className="text-[rgb(var(--color-text-secondary))]">
                      License:
                    </span>{" "}
                    Apache 2.0
                  </p>
                  {/* §4.2 About — telemetry opt-in is ONE control, not two: the
                      crash-report consent toggle lives in Privacy (SQLite
                      `app_settings`, the single source the policy pins). This
                      line only points at it. */}
                  <p className="pt-2 text-xs text-[rgb(var(--color-text-secondary))]">
                    Crash reports and other telemetry are off by default and
                    controlled in the Privacy section.
                  </p>
                </div>
                {/* TECHNICAL DEBT (Track C §4.2): the changelog needs a bundled
                    changelog asset rendered here, and open-source licenses need
                    a generated licenses manifest — neither exists in the repo,
                    so no list is invented. */}
              </Tabs.Content>
            </div>
          </Tabs.Root>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** §4.2 Devices — the paired-device registry. Built from the device store
 *  (discovery's live view: serial, platform, transport) plus a "Paired"
 *  badge for anything this window has actually connected to — the only
 *  device data the desktop owns today (see the debt note in the tab). */
function PairedDeviceRegistry() {
  const devices = useDeviceStore((s) => s.devices);
  const recent = useSessionStore((s) => s.recentSessions);
  const paired = new Set(recent.map((r) => r.deviceSerial));

  if (devices.length === 0) {
    return (
      <p className="rounded-lg border border-[rgb(var(--color-border))] px-4 py-3 text-sm text-[rgb(var(--color-text-secondary))]">
        No devices yet. Connect a device and it appears here.
      </p>
    );
  }

  return (
    <ul className="space-y-1.5" aria-label="Paired devices">
      {devices.map((d) => (
        <li
          key={`${d.transport}-${d.serial}`}
          className="flex items-center gap-2 rounded-lg border border-[rgb(var(--color-border))] px-3 py-2"
        >
          <span className="min-w-0 flex-1">
            <span className="block truncate text-sm">
              {d.displayName ?? d.model ?? d.serial}
            </span>
            {(d.displayName ?? d.model) && (
              <span className="block truncate text-xs text-[rgb(var(--color-text-secondary))]">
                {d.serial}
              </span>
            )}
          </span>
          {paired.has(d.serial) && (
            <span className="badge bg-[rgb(var(--color-success))]/10 text-[rgb(var(--color-success))]">
              Paired
            </span>
          )}
          <span className="badge bg-[rgb(var(--color-bg-tertiary))] text-[10px] text-[rgb(var(--color-text-secondary))]">
            {d.platform === "ios" ? "iOS" : "Android"}
          </span>
          <span className="badge bg-[rgb(var(--color-bg-tertiary))] text-[10px] text-[rgb(var(--color-text-secondary))]">
            {d.transport.toUpperCase()}
          </span>
        </li>
      ))}
    </ul>
  );
}

/** §4.1 — the fingerprint block (REQUIRED; the old Settings → Security had
 *  no fingerprint view, and without it the retired toolbar Security dialog
 *  dead-ends US-008). Encryption status + grouped fingerprint + the verify
 *  actions; while S4 is open the block mirrors state READ-ONLY (S4 owns the
 *  blocking flow — the sheet cannot cover it). No session → the sanctioned
 *  empty copy. The desktop key-pair identity fingerprint is out of scope. */
function FingerprintBlock() {
  const session = useSessionStore((s) => s.activeSession);
  const s4Open = useSessionStore((s) => s.showSecurityPanel);
  const setSasVerified = useSessionStore((s) => s.setSasVerified);
  const updateSession = useSessionStore((s) => s.updateSession);
  const [verifyError, setVerifyError] = useState<string | null>(null);
  const [rejectError, setRejectError] = useState<string | null>(null);

  // §4.1 Reject — shares S4's handler (src/lib/fingerprint.ts). S4 only
  // opens when the Require-SAS setting is ON, so a Verify-only block with
  // the setting OFF dead-ends US-008 (CR r3 🟡2). Same terminal state as
  // S4's Reject: the session ends here and the surface falls back to S1.
  const handleReject = () => {
    if (!session) return;
    setVerifyError(null);
    setRejectError(null);
    rejectFingerprint(session.deviceSerial)
      .then(() => updateSession({ state: "disconnected" }))
      .catch((e) => {
        console.error("reject_fingerprint:", e);
        setRejectError("Couldn't reject the fingerprint");
      });
  };

  if (!session) {
    return (
      <p className="rounded-lg border border-[rgb(var(--color-border))] px-4 py-3 text-sm text-[rgb(var(--color-text-secondary))]">
        Connect a device to view its session fingerprint.
      </p>
    );
  }

  const established = session.encryption === "established";
  const fp = session.fingerprint;

  return (
    <div className="space-y-3">
      <div className="flex items-center gap-3 rounded-lg border border-[rgb(var(--color-border))] p-3">
        {established ? (
          <ShieldCheck className="h-6 w-6 shrink-0 text-[rgb(var(--color-success))]" />
        ) : (
          <Shield className="h-6 w-6 shrink-0 text-[rgb(var(--color-text-secondary))]" />
        )}
        <p className="text-sm">
          {established
            ? "Encrypted session — ChaCha20-Poly1305 · X25519 · HKDF-SHA256"
            : "Not encrypted"}
        </p>
      </div>

      {established && fp ? (
        <>
          {/* Selectable text (§4.1) — grouped hex, the existing treatment. */}
          <div className="select-all rounded-lg bg-[rgb(var(--color-bg-tertiary))] px-3 py-2 text-center font-mono text-base tracking-widest">
            {fp.match(/.{1,3}/g)?.join(" ") ?? fp}
          </div>
          <p className="text-xs text-[rgb(var(--color-text-secondary))]">
            Verify this code matches what is displayed on your device.
          </p>
          {session.sasVerified ? (
            <div className="rounded-lg border border-[rgb(var(--color-success))]/30 bg-[rgb(var(--color-success))]/5 px-3 py-2 text-center text-sm font-medium text-[rgb(var(--color-success))]">
              Verified
            </div>
          ) : s4Open ? (
            <p className="text-xs text-[rgb(var(--color-text-secondary))]">
              Verification is pending in the on-frame prompt.
            </p>
          ) : (
            <div className="flex gap-2">
              <button
                type="button"
                onClick={() => {
                  setVerifyError(null);
                  setRejectError(null);
                  verifyFingerprint()
                    .then(() => setSasVerified(true))
                    .catch((e) => {
                      console.error("verify_fingerprint:", e);
                      setVerifyError("Couldn't verify the fingerprint");
                    });
                }}
                className="btn-primary flex-1"
              >
                I've verified this code
              </button>
              <button
                type="button"
                onClick={handleReject}
                className="btn-secondary flex-1"
              >
                Reject
              </button>
              {(verifyError || rejectError) && (
                <p className="self-center text-xs text-[rgb(var(--color-error))]">
                  {verifyError ?? rejectError}
                </p>
              )}
            </div>
          )}
        </>
      ) : (
        <p className="text-xs text-[rgb(var(--color-text-secondary))]">
          The fingerprint appears once the handshake completes.
        </p>
      )}
    </div>
  );
}

interface SegmentedOption<T extends string> {
  value: T;
  label: string;
}

/** Segmented control (§4.2 General) — radiogroup semantics, arrow-key
 *  navigation, and a single tab stop (the pattern the a11y suite expects
 *  for grouped toggles). */
function Segmented<T extends string>({
  value,
  onChange,
  options,
  ariaLabel,
}: {
  value: T;
  onChange: (v: T) => void;
  options: SegmentedOption<T>[];
  ariaLabel: string;
}) {
  const groupRef = useRef<HTMLDivElement>(null);
  const move = (dir: 1 | -1) => {
    const i = options.findIndex((o) => o.value === value);
    const next = options[(i + dir + options.length) % options.length].value;
    onChange(next);
    // (p) APG radiogroup: arrow keys must MOVE FOCUS with selection. Without
    // this the selection moved but focus stayed on the old radio, so the next
    // arrow re-read the stale index and the group felt stuck (a11y #9).
    // rAF: focus can only land once the newly-selected button has been
    // re-rendered with tabIndex=0 (an element at -1 will not take focus).
    const group = groupRef.current;
    requestAnimationFrame(() => {
      group?.querySelector<HTMLButtonElement>(`[data-value="${next}"]`)?.focus();
    });
  };
  return (
    <div
      ref={groupRef}
      role="radiogroup"
      aria-label={ariaLabel}
      onKeyDown={(e) => {
        if (e.key === "ArrowRight" || e.key === "ArrowDown") {
          e.preventDefault();
          move(1);
        } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
          e.preventDefault();
          move(-1);
        }
      }}
      className="flex shrink-0 rounded-lg border border-[rgb(var(--color-border))] p-0.5"
    >
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          data-value={o.value}
          tabIndex={o.value === value ? 0 : -1}
          onClick={() => onChange(o.value)}
          className={clsx(
            "rounded-md px-2.5 py-1 text-xs transition-colors",
            o.value === value
              ? "bg-[rgb(var(--color-brand))] font-medium text-white dark:text-slate-900"
              : "text-[rgb(var(--color-text-secondary))] hover:text-[rgb(var(--color-text))]",
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

function SettingRow({
  label,
  hint,
  children,
}: {
  label: string;
  hint?: string;
  children: ReactNode;
}) {
  // P4 (axe button-name): the row's label text was a sibling <span> with no
  // association — the switch had NO accessible name. Generate an id and
  // reference it from the control (Radix Switch forwards aria-*).
  const labelId = useId();
  const child = isValidElement(children)
    ? cloneElement(children as ReactElement<Record<string, unknown>>, {
        "aria-labelledby": labelId,
      })
    : children;
  return (
    <div className="flex items-center justify-between gap-4 rounded-lg border border-[rgb(var(--color-border))] px-4 py-3">
      <span className="min-w-0" id={labelId}>
        <span className="block text-sm">{label}</span>
        {hint && (
          <span className="block text-xs text-[rgb(var(--color-text-secondary))]">
            {hint}
          </span>
        )}
      </span>
      {child}
    </div>
  );
}
