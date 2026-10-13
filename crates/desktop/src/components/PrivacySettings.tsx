import { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import * as Switch from "@radix-ui/react-switch";
import { invoke } from "@tauri-apps/api/core";
import { useSessionStore } from "@/stores/sessionStore";

/**
 * Settings → Privacy (G3): retention window, manual history deletion, the
 * consent toggles, and the privacy policy text.
 *
 * The retention value lives in SQLite `app_settings` (single authority —
 * not localStorage), so the startup/hourly sweep sees exactly what this
 * control shows. The consent toggles (control-events logging, crash
 * reporting) are SQLite-backed the same way — scorecard: "consent UI driving
 * opt-in (SQLite vs localStorage single source)". Canonical policy text:
 * docs/Privacy_Policy.md (pinned by a parity test in
 * tests/flows/privacy-settings.spec.ts — keep both in sync).
 */

const RETENTION_OPTIONS = [
  { value: 7, label: "7 days" },
  { value: 30, label: "30 days" },
  { value: 90, label: "90 days" },
  { value: 0, label: "Forever" },
];

export function PrivacySettings() {
  const [retention, setRetention] = useState<number | null>(null); // null = loading
  const [loadFailed, setLoadFailed] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [deletedCount, setDeletedCount] = useState<number | null>(null);
  // Consent toggles: null = loading (render as off until answered).
  const [controlEvents, setControlEvents] = useState<boolean | null>(null);
  const [crashReporting, setCrashReporting] = useState<boolean | null>(null);

  useEffect(() => {
    invoke<number>("get_retention_days")
      .then((days) => {
        setRetention(days);
        setLoadFailed(false);
        setError(null);
      })
      .catch((e) => {
        setLoadFailed(true);
        setError(String(e));
      });
    // Fail soft: a load failure shows the switch off (the safe reading).
    invoke<boolean>("get_control_events_logging")
      .then(setControlEvents)
      .catch(() => setControlEvents(false));
    invoke<boolean>("get_crash_reporting_enabled")
      .then(setCrashReporting)
      .catch(() => setCrashReporting(false));
  }, []);

  const handleRetentionChange = async (days: number) => {
    const prev = retention;
    setRetention(days);
    setSaving(true);
    try {
      await invoke("set_retention_days", { days });
      setError(null);
    } catch (e) {
      setRetention(prev);
      setError(String(e));
    } finally {
      setSaving(false);
    }
  };

  const handleClear = async () => {
    setClearing(true);
    try {
      const removed = await invoke<number>("clear_session_history");
      // The dashboard's recent list is in-memory — clear it too so "every
      // session record" is true for what's on screen right now.
      useSessionStore.getState().clearRecentSessions();
      setDeletedCount(removed);
      setError(null);
      setDialogOpen(false);
    } catch (e) {
      setError(String(e));
    } finally {
      setClearing(false);
    }
  };

  const toggleConsent = async (kind: "control" | "crash", next: boolean) => {
    const setter = kind === "control" ? setControlEvents : setCrashReporting;
    const prev = kind === "control" ? controlEvents : crashReporting;
    setter(next); // optimistic — reverted below if the write fails
    setSaving(true);
    try {
      await invoke(
        kind === "control"
          ? "set_control_events_logging"
          : "set_crash_reporting_enabled",
        { enabled: next },
      );
      setError(null);
    } catch (e) {
      setter(prev);
      setError(String(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="space-y-4">
      <h3 className="text-sm font-semibold">Data retention</h3>
      {error && (
        <p role="alert" className="text-xs text-red-600 dark:text-red-400">
          {error}
        </p>
      )}
      <div className="flex items-center justify-between rounded-lg border border-[rgb(var(--color-border))] px-4 py-3">
        <label htmlFor="retention-days" className="text-sm">
          Keep session history for
        </label>
        <select
          id="retention-days"
          value={retention ?? ""}
          disabled={retention === null || saving}
          onChange={(e) => void handleRetentionChange(Number(e.target.value))}
          className="rounded-md border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg-secondary))] px-2 py-1 text-sm disabled:opacity-50"
        >
          {retention === null && (
            <option value="">{loadFailed ? "Unavailable" : "Loading…"}</option>
          )}
          {RETENTION_OPTIONS.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
      </div>
      <p className="text-xs text-[rgb(var(--color-text-secondary))]">
        Shortening the window deletes older data immediately, at launch, and
        hourly.
      </p>

      <div className="flex items-center justify-between gap-4 rounded-lg border border-[rgb(var(--color-border))] px-4 py-3">
        <span className="text-sm">
          Session history
          <span className="block text-xs text-[rgb(var(--color-text-secondary))]">
            Permanently deletes every session record on this computer.
          </span>
        </span>
        <button
          type="button"
          onClick={() => setDialogOpen(true)}
          className="btn shrink-0 text-red-700 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-950"
        >
          Clear session history
        </button>
      </div>

      <Dialog.Root open={dialogOpen} onOpenChange={setDialogOpen}>
        <Dialog.Portal>
          {/* z-[58]: this confirm is nested INSIDE the settings sheet (§4,
              Settings is a modal sheet at z-46 now, not a route) — at the old
              z-40 it rendered BEHIND the sheet's scrim. Above the sheet and
              the S4 panel (50), below S0/ios-guide (60). */}
          <Dialog.Overlay className="fixed inset-0 z-[58] bg-black/40 animate-fade-in" />
          <Dialog.Content className="card animate-dialog-in fixed left-1/2 top-1/2 z-[58] mx-4 w-full max-w-sm -translate-x-1/2 -translate-y-1/2 focus:outline-none"
            onKeyDown={(event) => {
              // NESTED-CONFIRM ESCAPE (app-level defect class, CR r3): Radix
              // attaches its document Escape listener to the HIGHEST REGISTERED
              // DismissableLayer, but that registration lands in a passive
              // effect AFTER this confirm renders. An Escape arriving in that
              // handoff window still finds the SHEET as highest: the sheet's
              // onEscapeKeyDown guard (Settings.tsx) stops it from dismissing,
              // and the key would then vanish — this confirm never closed.
              // React still reaches this node through the portal, so the swallow
              // gets a second, deterministic path: claim the key here.
              // Idempotent — once Radix hands over, its own listener closes us too.
              if (event.key !== "Escape") return;
              event.stopPropagation();
              setDialogOpen(false);
            }}
          >
            <Dialog.Title className="text-sm font-semibold">
              Clear session history?
            </Dialog.Title>
            <Dialog.Description className="mt-2 text-xs text-[rgb(var(--color-text-secondary))]">
              This permanently deletes every session record from this computer.
              This cannot be undone. Paired devices are not affected.
            </Dialog.Description>
            <div className="mt-4 flex gap-2">
              <Dialog.Close asChild>
                <button className="btn btn-secondary flex-1">Cancel</button>
              </Dialog.Close>
              <button
                className="btn flex-1 text-red-700 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-950"
                onClick={() => void handleClear()}
                disabled={clearing}
              >
                {clearing ? "Deleting…" : "Delete history"}
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      {deletedCount !== null && (
        <p
          role="status"
          className="text-xs text-[rgb(var(--color-text-secondary))]"
        >
          Deleted {deletedCount} sessions
        </p>
      )}

      <h3 className="text-sm font-semibold">Optional diagnostics</h3>
      <div className="flex items-center justify-between gap-4 rounded-lg border border-[rgb(var(--color-border))] px-4 py-3">
        <label htmlFor="control-events-consent" className="text-sm">
          Log control inputs to session history
          <span className="block text-xs text-[rgb(var(--color-text-secondary))]">
            Off by default. When on, touch down/up, key, scroll, rotate, and
            clipboard-send events sent during a session are recorded in this
            computer's local audit trail — kind and time only, never the
            clipboard text — until the retention window deletes them.
            Nothing leaves this computer.
          </span>
        </label>
        <Switch.Root
          id="control-events-consent"
          checked={controlEvents === true}
          disabled={controlEvents === null || saving}
          onCheckedChange={(checked) => void toggleConsent("control", checked)}
          className="h-5 w-9 shrink-0 rounded-full bg-[rgb(var(--color-border))] data-[state=checked]:bg-[rgb(var(--color-brand))] disabled:opacity-50"
        >
          <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
        </Switch.Root>
      </div>
      <div className="flex items-center justify-between gap-4 rounded-lg border border-[rgb(var(--color-border))] px-4 py-3">
        <label htmlFor="crash-reporting-consent" className="text-sm">
          Share crash reports
          <span className="block text-xs text-[rgb(var(--color-text-secondary))]">
            Off by default. Only applies to builds that include the optional
            crash-report feature; turning it on takes effect at next launch,
            turning it off stops reporting immediately. A report can contain
            a crash message, stack trace, app/OS version, and this
            machine&apos;s hostname — never session content, video, or keys.
          </span>
        </label>
        <Switch.Root
          id="crash-reporting-consent"
          checked={crashReporting === true}
          disabled={crashReporting === null || saving}
          onCheckedChange={(checked) => void toggleConsent("crash", checked)}
          className="h-5 w-9 shrink-0 rounded-full bg-[rgb(var(--color-border))] data-[state=checked]:bg-[rgb(var(--color-brand))] disabled:opacity-50"
        >
          <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
        </Switch.Root>
      </div>

      <h3 className="text-sm font-semibold">Privacy policy</h3>
      <div className="space-y-2 text-xs leading-relaxed text-[rgb(var(--color-text-secondary))]">
        <p>
          OpenMirror is local-first. Video and control traffic between your
          devices is end-to-end encrypted; USB and LAN mirroring never routes
          through any server, ours or anyone else's. There is no cloud.
        </p>
        <p>
          What stays on this computer: session history (local SQLite), paired-device
          records, trusted-device public keys, screenshots
          you download, and UI preferences. Diagnostic logs go to the console
          only — no log files are written. OpenMirror collects no telemetry
          outside the optional crash reporter above, checked by tests in the
          build. Control-input audit rows exist only if you opt in above, and
          follow the retention window below.
        </p>
        <p>
          Session history is kept for the retention window
          selected above (default 30 days) and deleted automatically at
          launch, hourly, and immediately when you change the window. Crash
          reporting is compiled out unless the app is built with the optional
          crash-report feature — and even then it sends nothing unless you
          turn on the consent toggle above (on takes effect at next launch;
          off takes effect immediately).
        </p>
      </div>
    </div>
  );
}
