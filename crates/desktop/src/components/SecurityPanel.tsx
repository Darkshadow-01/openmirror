import { Shield, ShieldCheck, X } from "lucide-react";
import * as Dialog from "@radix-ui/react-dialog";
import { verifyFingerprint, rejectFingerprint } from "@/lib/fingerprint";
import { useSessionStore } from "@/stores/sessionStore";

export function SecurityPanel() {
  const { activeSession, toggleSecurityPanel, setSasVerified, updateSession } =
    useSessionStore();
  const session = activeSession;

  if (!session) return null;

  const isVerified = session.sasVerified;
  const fp = session.fingerprint;

  const handleVerify = async () => {
    const verifying = {
      id: session.id,
      serial: session.deviceSerial,
      fingerprint: session.fingerprint,
      transport: session.transport,
    };
    try {
      await verifyFingerprint();
      const current = useSessionStore.getState().activeSession;
      if (
        !current ||
        current.id !== verifying.id ||
        current.deviceSerial !== verifying.serial ||
        current.fingerprint !== verifying.fingerprint ||
        current.transport !== verifying.transport
      ) {
        return;
      }
      setSasVerified(true);
    } catch (e) {
      console.error("verify_fingerprint:", e);
    }
  };

  const handleReject = async () => {
    try {
      await rejectFingerprint(session.deviceSerial);
      // S4 Reject → S1 (redesign-spec §1.3): the session ends on this
      // computer (audit `sas_rejected` is written by the backend). The state
      // flip swaps the surface back to the empty shell — this panel lives in
      // SessionView, which unmounts with it. Close explicitly so the store
      // flag can't pop the panel open over the NEXT session.
      updateSession({ state: "disconnected" });
      toggleSecurityPanel();
    } catch (e) {
      console.error("reject_fingerprint:", e);
    }
  };

  // P4 blocker 4: the hand-rolled overlay (no dialog role, no focus trap, no
  // Escape, unnamed icon close) is promoted to Radix Dialog — which provides
  // all four. Body/content below is unchanged from the original panel.
  return (
    <Dialog.Root open onOpenChange={(open) => !open && toggleSecurityPanel()}>
      <Dialog.Portal>
        {/* z-50: S4 wins z-order over the settings sheet (§1.2 S10: "Sheet may
            not cover S4") and over the dock band — the blocking verify flow is
            the topmost surface state. */}
        <Dialog.Overlay className="fixed inset-0 z-50 bg-black/40 animate-fade-in" />
        <Dialog.Content className="card animate-dialog-in fixed left-1/2 top-1/2 z-50 mx-4 w-full max-w-sm -translate-x-1/2 -translate-y-1/2 focus:outline-none">
          <div className="mb-4 flex items-center justify-between">
            <Dialog.Title asChild>
              <h3 className="text-sm font-semibold">Security</h3>
            </Dialog.Title>
            <Dialog.Close asChild>
              <button
                aria-label="Close security panel"
                className="btn-ghost p-1 text-[rgb(var(--color-text-secondary))]"
              >
                <X className="h-4 w-4" />
              </button>
            </Dialog.Close>
          </div>
          <Dialog.Description className="sr-only">
            Session encryption status and SAS fingerprint verification.
          </Dialog.Description>

          <div className="mb-4 flex items-center gap-3 rounded-lg border border-[rgb(var(--color-border))] p-3">
            {session.encryption === "established" ? (
              <ShieldCheck className="h-8 w-8 text-[rgb(var(--color-success))]" />
            ) : (
              <Shield className="h-8 w-8 text-[rgb(var(--color-text-secondary))]" />
            )}
            <div>
              <p className="text-sm font-medium">
                {session.encryption === "established"
                  ? "Encrypted Session"
                  : "Not Encrypted"}
              </p>
              <p className="text-xs text-[rgb(var(--color-text-secondary))]">
                ChaCha20-Poly1305 • X25519 • HKDF-SHA256
              </p>
            </div>
          </div>

          {session.encryption === "established" && fp && (
            <>
              <div className="mb-2 text-xs font-medium text-[rgb(var(--color-text-secondary))]">
                SAS Fingerprint
              </div>
              <div className="mb-4 select-all rounded-lg bg-[rgb(var(--color-bg-tertiary))] px-3 py-2 text-center font-mono text-lg tracking-widest">
                {fp}
              </div>
              <p className="mb-4 text-xs text-[rgb(var(--color-text-secondary))]">
                Verify this code matches what is displayed on your device.
              </p>
              {!isVerified ? (
                <div className="mb-4 flex gap-2">
                  <button
                    onClick={handleVerify}
                    className="flex-1 rounded-full bg-[rgb(var(--color-brand))] px-3 py-2 text-sm font-medium text-white dark:text-[#141210] hover:bg-[rgb(var(--color-brand-hover))] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[rgb(var(--color-brand))]"
                  >
                    I've verified this code
                  </button>
                  <button
                    onClick={handleReject}
                    className="flex-1 rounded-lg border border-[rgb(var(--color-error))] px-3 py-2 text-sm font-medium text-[rgb(var(--color-error))] hover:bg-[rgb(var(--color-error))]/10 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[rgb(var(--color-brand))]"
                  >
                    Reject
                  </button>
                </div>
              ) : (
                <div className="mb-4 rounded-lg border border-[rgb(var(--color-success))]/30 bg-[rgb(var(--color-success))]/5 px-3 py-2 text-center text-sm font-medium text-[rgb(var(--color-success))]">
                  Verified
                </div>
              )}
            </>
          )}

          <div className="flex items-center gap-2 rounded-lg border border-[rgb(var(--color-warning))]/30 bg-[rgb(var(--color-warning))]/5 p-2">
            <div className="text-xs text-[rgb(var(--color-text-secondary))]">
              {isVerified
                ? "Fingerprint verified. Session is end-to-end encrypted."
                : "Verify the fingerprint on your device to ensure E2E encryption."}
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
