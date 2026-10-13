import { useCallback, useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { invoke } from "@tauri-apps/api/core";
import { useSessionStore } from "@/stores/sessionStore";

/**
 * Settings → Security: trusted devices (G2).
 *
 * Lists TOFU-pinned WiFi peers (~/.openmirror/trusted_peers) and revokes
 * them — behind a Radix confirm dialog (G2 follow-up: an accidental click
 * must not silently unpair a device). Revocation only affects future
 * connections — the next WiFi connect requires SAS verification again
 * (which re-pins on confirmation).
 *
 * When the peer being revoked IS the live session (G2②), the dialog also
 * offers "Revoke & disconnect": revoke plus an immediate `stop_session`
 * with an honest `user_stop` reason, so trust state and the audit row both
 * reflect reality.
 */
export function TrustedDevices() {
  const [serials, setSerials] = useState<string[] | null>(null); // null = loading
  const [error, setError] = useState<string | null>(null);
  const [revoking, setRevoking] = useState<string | null>(null);
  // Peer awaiting confirmation — non-null opens the confirm dialog.
  const [pending, setPending] = useState<string | null>(null);
  // Serial of the live session (null = none) — gates the &-disconnect offer.
  const [activeSerial, setActiveSerial] = useState<string | null>(null);

  const refresh = useCallback(() => {
    invoke<unknown>("list_trusted_peers")
      .then((data) => {
        setSerials(Array.isArray(data) ? (data as string[]) : []);
        setError(null);
      })
      .catch((e) => {
        // Keep the last known list — never claim "empty" while failing.
        setError(String(e));
      });
  }, []);

  useEffect(() => {
    refresh();
    // Fail soft: no answer reads as "no live session" (the plain Revoke
    // dialog shows — the conservative offer).
    invoke<string | null>("active_session_serial")
      .then(setActiveSerial)
      .catch(() => setActiveSerial(null));
  }, [refresh]);

  const handleRevoke = async (serial: string, disconnect: boolean) => {
    setPending(null);
    setRevoking(serial);
    try {
      await invoke("revoke_trusted_peer", { serial });
      if (disconnect && activeSerial === serial) {
        try {
          await invoke("stop_session", { serial, reason: "user_stop" });
        } catch (e) {
          console.error("stop_session (revoke & disconnect):", e);
        }
        // Reflect the end in the frontend session state (no navigation —
        // the user is on Settings; a stale "connected" would lie).
        useSessionStore.getState().updateSession({ state: "disconnected" });
      }
      // Optimistic removal so a failed refresh can't show a revoked peer
      // as still trusted; refresh() then reconciles with the store.
      setSerials((prev) =>
        prev ? prev.filter((s) => s !== serial) : prev,
      );
      setError(null);
      refresh();
    } catch (e) {
      setError(String(e));
    } finally {
      setRevoking(null);
    }
  };

  return (
    <div className="space-y-2">
      <h3 className="text-sm font-semibold">Trusted devices</h3>
      <p className="text-xs text-[rgb(var(--color-text-secondary))]">
        WiFi devices you verified with a security code. Revoking removes
        auto-trust — the next connection requires verification again.
      </p>
      {error && (
        <p role="alert" className="text-xs text-red-600 dark:text-red-400">
          {error}
        </p>
      )}
      {serials === null && !error && (
        <p className="text-xs text-[rgb(var(--color-text-secondary))]">
          Loading…
        </p>
      )}
      {serials !== null && serials.length === 0 && !error && (
        <p className="text-xs text-[rgb(var(--color-text-secondary))]">
          No trusted devices yet.
        </p>
      )}
      {serials !== null && serials.length > 0 && (
        <ul className="space-y-2">
          {serials.map((serial) => (
            <li
              key={serial}
              className="flex items-center justify-between rounded-lg border border-[rgb(var(--color-border))] px-4 py-3"
            >
              <span className="font-mono text-sm">{serial}</span>
              <button
                type="button"
                onClick={() => setPending(serial)}
                disabled={revoking === serial}
                aria-label={`Revoke trust for ${serial}`}
                className="cursor-pointer rounded px-2 py-1.5 text-xs text-red-700 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-950 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[rgb(var(--color-brand))] disabled:cursor-not-allowed disabled:opacity-50"
              >
                Revoke
              </button>
            </li>
          ))}
        </ul>
      )}

      {/* G2 follow-up: Radix confirm before revoking (focus trap, Esc =
          cancel, labelled title) — same pattern as the Privacy tab's
          clear-history dialog. */}
      <Dialog.Root
        open={pending !== null}
        onOpenChange={(open) => {
          if (!open) setPending(null);
        }}
      >
        <Dialog.Portal>
          {/* z-[58]: nested inside the settings sheet (z-46) — same fix as
              the Privacy tab's confirm (old z-40 hid it behind the scrim). */}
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
              setPending(null);
            }}
          >
            <Dialog.Title className="text-sm font-semibold">
              Revoke trust{pending ? ` for ${pending}` : ""}?
            </Dialog.Title>
            <Dialog.Description className="mt-2 text-xs text-[rgb(var(--color-text-secondary))]">
              Revoking removes auto-trust — the next connection requires
              verification with a security code again
              {pending !== null && pending === activeSerial
                ? ". This device is connected right now: revoking does not end the current session unless you choose disconnect below."
                : "."}
            </Dialog.Description>
            <div className="mt-4 flex gap-2">
              <Dialog.Close asChild>
                <button className="btn btn-secondary flex-1">Cancel</button>
              </Dialog.Close>
              <button
                className="btn flex-1 text-red-700 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-950"
                onClick={() => pending && void handleRevoke(pending, false)}
                disabled={revoking !== null}
              >
                {revoking && pending === revoking ? "Revoking…" : "Revoke"}
              </button>
              {pending !== null && pending === activeSerial && (
                <button
                  className="btn flex-1 text-red-700 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-950"
                  onClick={() => pending && void handleRevoke(pending, true)}
                  disabled={revoking !== null}
                >
                  Revoke &amp; disconnect
                </button>
              )}
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </div>
  );
}
