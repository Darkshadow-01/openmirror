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
import { X, ShieldCheck, Shield } from "lucide-react";
import { useSettingsStore } from "@/stores/settingsStore";
import { useSessionStore } from "@/stores/sessionStore";
import { verifyFingerprint, rejectFingerprint } from "@/lib/fingerprint";
import { SETTINGS_SHEET_ID } from "@/surface/overlayIds";
import { DESKTOP_PROFILES, detectHostOsGroup } from "@/lib/platform";
import { IosSetupModal } from "@/components/IosSetupModal";
import { PairedDevicesPanel } from "@/components/PairedDevicesPanel";
import { DiagnosticsPanel } from "@/components/DiagnosticsPanel";
import clsx from "clsx";

/** §4 — Settings is a modal sheet (S10). */
const sections = [
  { id: "general", label: "General" },
  { id: "continuity", label: "Continuity" },
  { id: "devices", label: "Devices" },
  { id: "platforms", label: "Platforms" },
  { id: "security", label: "Security" },
  { id: "diagnostics", label: "Diagnostics" },
] as const;

export type SettingsSection = (typeof sections)[number]["id"];

interface SettingsSheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Section the opener targeted: Settings pill → "general"; Authenticate
   *  icon / session-menu security line → "security". */
  initialSection?: SettingsSection;
}

export function SettingsSheet({
  open,
  onOpenChange,
  initialSection = "general",
}: SettingsSheetProps) {
  const [section, setSection] = useState<SettingsSection>(initialSection);
  const [showIosGuide, setShowIosGuide] = useState(false);
  useEffect(() => {
    if (open) setSection(initialSection);
  }, [open, initialSection]);

  const settings = useSettingsStore();

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-[46] bg-[#14100d]/45 backdrop-blur-[8px] animate-fade-in" />
        <Dialog.Content
          id={SETTINGS_SHEET_ID}
          className="glass-popover sheet-in fixed bottom-0 left-1/2 z-[46] flex max-h-[85vh] w-[min(680px,calc(100vw_-_28px))] -translate-x-1/2 flex-col rounded-t-3xl border-b-0 focus:outline-none"
          aria-describedby="sheet-hint"
          onEscapeKeyDown={(event) => {
            if (document.querySelectorAll('[role="dialog"]').length > 1) {
              event.preventDefault();
            }
          }}
        >
          <div
            className="mx-auto mt-2.5 h-[5px] w-[38px] rounded-full bg-[rgb(var(--color-border))]"
            aria-hidden="true"
          />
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
            <Tabs.List className="flex max-h-full min-h-0 w-44 shrink-0 flex-col gap-1 overflow-y-auto border-r border-[rgb(var(--color-border))] p-2">
              {sections.map((s) => (
                <Tabs.Trigger
                  key={s.id}
                  value={s.id}
                  className={clsx(
                    "rounded-md px-3 py-2 text-left text-sm transition-colors",
                    section === s.id
                      ? "bg-[rgb(var(--color-brand)/0.14)] font-medium text-[rgb(var(--color-brand))]"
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
                <SettingRow
                  label="Default codec"
                  hint="H.264 only in this build — H.265 negotiation is not implemented yet."
                >
                  <Segmented
                    value={settings.defaultCodec}
                    onChange={(v) => settings.setDefaultCodec(v)}
                    options={[
                      { value: "h264", label: "H.264" },
                      { value: "h265", label: "H.265 (Soon)", disabled: true },
                    ]}
                    ariaLabel="Default codec"
                  />
                </SettingRow>
              </Tabs.Content>

              <Tabs.Content value="continuity" className="space-y-4">
                <h2 className="text-sm font-semibold">Continuity</h2>
                <p className="rounded-lg border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-3 py-2 text-xs text-[rgb(var(--color-text-secondary))]">
                  {settings.capabilities.lan
                    ? "LAN continuity (mDNS discovery, encrypted QUIC pairing, transport handoff) is available. Clipboard sync, notification mirroring and file transfer run over dedicated encrypted QUIC streams, and Opus audio plays on desktop output."
                    : "Unavailable in the current USB-only build. These controls unlock automatically once each backend transport lands (Phases 2–3)."}
                </p>
                <SettingRow
                  label="Auto-connect over Wi-Fi LAN"
                  hint={
                    settings.capabilities.lan
                      ? "Discover paired devices via mDNS and connect over encrypted QUIC."
                      : "Unavailable — LAN/QUIC backend not implemented yet (Phase 2)."
                  }
                >
                  <Switch.Root
                    checked={settings.capabilities.lan && settings.autoConnectLan}
                    onCheckedChange={settings.setAutoConnectLan}
                    disabled={!settings.capabilities.lan}
                    className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-[rgb(var(--color-brand))]"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </SettingRow>
                <SettingRow
                  label="Seamless USB ↔ LAN fallback"
                  hint={
                    settings.capabilities.lan
                      ? "Fall back to Wi-Fi LAN when unplugged, and promote back on USB."
                      : "Unavailable — LAN/QUIC handoff not implemented yet (Phase 2)."
                  }
                >
                  <Switch.Root
                    checked={settings.capabilities.lan && settings.usbFallbackToLan}
                    onCheckedChange={settings.setUsbFallbackToLan}
                    disabled={!settings.capabilities.lan}
                    className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-[rgb(var(--color-brand))]"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </SettingRow>
                <SettingRow
                  label="Audio forwarding"
                  hint={
                    settings.capabilities.audio
                      ? "Stream encrypted Opus device audio to desktop output."
                      : "Unavailable — Opus/cpal audio pipeline not implemented yet (Phase 3)."
                  }
                >
                  <Switch.Root
                    checked={settings.capabilities.audio && settings.audioForwarding}
                    onCheckedChange={settings.setAudioForwarding}
                    disabled={!settings.capabilities.audio}
                    className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-[rgb(var(--color-brand))]"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </SettingRow>
                <SettingRow
                  label="Clipboard sync"
                  hint={
                    settings.capabilities.clipboardSync
                      ? "Sync clipboard changes inside the encrypted channel."
                      : "Unavailable — clipboard transport not implemented yet (Phase 2)."
                  }
                >
                  <Switch.Root
                    checked={settings.capabilities.clipboardSync && settings.clipboardSync}
                    onCheckedChange={settings.setClipboardSync}
                    disabled={!settings.capabilities.clipboardSync}
                    className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-[rgb(var(--color-brand))]"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </SettingRow>
                <SettingRow
                  label="Mirror phone notifications"
                  hint={
                    settings.capabilities.notifications
                      ? "Forward device notifications to native desktop toasts."
                      : "Unavailable — notification listener not implemented yet (Phase 2)."
                  }
                >
                  <Switch.Root
                    checked={
                      settings.capabilities.notifications &&
                      settings.notificationMirroring
                    }
                    onCheckedChange={settings.setNotificationMirroring}
                    disabled={!settings.capabilities.notifications}
                    className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-[rgb(var(--color-brand))]"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </SettingRow>
                <SettingRow
                  label="Drag-and-drop file transfer"
                  hint={
                    settings.capabilities.fileTransfer
                      ? "Verify files with SHA-256 and stream them over a background channel."
                      : "Unavailable — encrypted file sender not implemented yet (Phase 2)."
                  }
                >
                  <Switch.Root
                    checked={
                      settings.capabilities.fileTransfer && settings.dragDropTransfer
                    }
                    onCheckedChange={settings.setDragDropTransfer}
                    disabled={!settings.capabilities.fileTransfer}
                    className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-[rgb(var(--color-brand))]"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </SettingRow>
              </Tabs.Content>

              <Tabs.Content value="devices" className="space-y-4">
                <PairedDevicesPanel />
              </Tabs.Content>

              <Tabs.Content value="platforms" className="space-y-4">
                <h2 className="text-sm font-semibold">Platforms</h2>
                <div className="space-y-2.5">
                  {DESKTOP_PROFILES.map((profile) => {
                    const host = detectHostOsGroup();
                    const isCurrentHost =
                      (host === "windows" && profile.id === "windows") ||
                      (host === "macos" && profile.id === "macos") ||
                      (host === "linux" &&
                        (profile.id === "fedora-kinoite" ||
                          profile.id === "ubuntu" ||
                          profile.id === "arch"));
                    return (
                      <div
                        key={profile.id}
                        className={clsx(
                          "rounded-lg border px-3.5 py-2.5 text-xs",
                          isCurrentHost
                            ? "border-[rgb(var(--color-brand))]/40 bg-[rgb(var(--color-brand))]/5"
                            : "border-[rgb(var(--color-border))]",
                        )}
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="text-sm font-medium text-[rgb(var(--color-text))]">
                            {profile.name}
                          </span>
                          <span className="text-[11px] font-medium text-[rgb(var(--color-text-secondary))]">
                            {profile.phase}
                          </span>
                        </div>
                        <dl className="mt-1.5 grid grid-cols-2 gap-x-3 gap-y-1 text-[11px] text-[rgb(var(--color-text-secondary))]">
                          <div>
                            <dt className="sr-only">Package</dt>
                            <dd>{profile.packaging}</dd>
                          </div>
                          <div>
                            <dt className="sr-only">GPU</dt>
                            <dd>{profile.gpuBackend}</dd>
                          </div>
                          <div>
                            <dt className="sr-only">Keychain</dt>
                            <dd>{profile.keychain}</dd>
                          </div>
                          <div>
                            <dt className="sr-only">Notifications</dt>
                            <dd>{profile.notifications}</dd>
                          </div>
                        </dl>
                      </div>
                    );
                  })}
                </div>
                <SettingRow
                  label="iOS Developer Mode control"
                  hint={
                    settings.capabilities.iosControl
                      ? "Enable XCTest/WebDriverAgent control bridge on iOS devices with Developer Mode enabled."
                      : "Unavailable — ios-app is currently a skeleton without an Xcode project or transport (Phase 6)."
                  }
                >
                  <Switch.Root
                    checked={
                      settings.capabilities.iosControl &&
                      settings.iosDeveloperModeControl
                    }
                    onCheckedChange={settings.setIosDeveloperModeControl}
                    disabled={!settings.capabilities.iosControl}
                    className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-[rgb(var(--color-brand))]"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </SettingRow>
                <div className="flex items-center justify-between gap-3">
                  <p className="text-xs leading-relaxed text-[rgb(var(--color-text-secondary))]">
                    iOS status: Swift skeleton only (not buildable or verified yet).
                  </p>
                  <button
                    type="button"
                    onClick={() => setShowIosGuide(true)}
                    className="btn-secondary shrink-0 px-3 py-1.5 text-xs"
                  >
                    Status &amp; checklist
                  </button>
                </div>
                <IosSetupModal open={showIosGuide} onOpenChange={setShowIosGuide} />
              </Tabs.Content>

              <Tabs.Content value="diagnostics" className="space-y-4">
                <DiagnosticsPanel />
              </Tabs.Content>

              <Tabs.Content value="security" className="space-y-4">
                <h2 className="text-sm font-semibold">Security</h2>
                <FingerprintBlock />
                <SettingRow
                  label="Code verification"
                  hint="Always enforced by the desktop backend before any input is forwarded."
                >
                  <Switch.Root
                    checked={true}
                    disabled
                    onCheckedChange={settings.setRequireSas}
                    className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] disabled:cursor-not-allowed disabled:opacity-70 data-[state=checked]:bg-[rgb(var(--color-brand))]"
                  >
                    <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                  </Switch.Root>
                </SettingRow>
              </Tabs.Content>
            </div>
          </Tabs.Root>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** §4.1 — the fingerprint block: encryption status + grouped fingerprint and
 *  the verify actions. */
function FingerprintBlock() {
  const session = useSessionStore((s) => s.activeSession);
  const s4Open = useSessionStore((s) => s.showSecurityPanel);
  const setSasVerified = useSessionStore((s) => s.setSasVerified);
  const updateSession = useSessionStore((s) => s.updateSession);
  const [verifyError, setVerifyError] = useState<string | null>(null);
  const [rejectError, setRejectError] = useState<string | null>(null);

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
  disabled?: boolean;
}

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
  const enabledOptions = options.filter((o) => !o.disabled);
  const move = (dir: 1 | -1) => {
    if (enabledOptions.length === 0) return;
    const i = enabledOptions.findIndex((o) => o.value === value);
    const next =
      enabledOptions[(Math.max(i, 0) + dir + enabledOptions.length) % enabledOptions.length]
        .value;
    onChange(next);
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
          aria-disabled={o.disabled || undefined}
          disabled={o.disabled}
          data-value={o.value}
          tabIndex={o.disabled ? -1 : o.value === value ? 0 : -1}
          onClick={() => {
            if (!o.disabled) onChange(o.value);
          }}
          className={clsx(
            "rounded-md px-2.5 py-1 text-xs transition-colors",
            o.disabled
              ? "cursor-not-allowed text-[rgb(var(--color-text-secondary))] opacity-50"
              : o.value === value
                ? "bg-[rgb(var(--color-brand))] font-medium text-white dark:text-[#141210]"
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
