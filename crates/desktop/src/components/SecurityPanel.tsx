import { Shield, ShieldCheck, X } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { useNavigate } from "react-router-dom";
import { useSessionStore } from "@/stores/sessionStore";

export function SecurityPanel() {
  const { activeSession, toggleSecurityPanel, setSasVerified } = useSessionStore();
  const navigate = useNavigate();
  const session = activeSession;

  if (!session) return null;

  const isVerified = session.sasVerified;
  const fp = session.fingerprint;

  const handleVerify = async () => {
    try {
      await invoke("verify_fingerprint");
      setSasVerified(true);
    } catch (e) {
      console.error("verify_fingerprint:", e);
    }
  };

  const handleReject = async () => {
    try {
      await invoke("reject_fingerprint", { serial: session.deviceSerial });
      navigate("/dashboard");
    } catch (e) {
      console.error("reject_fingerprint:", e);
    }
  };

  return (
    <div className="absolute inset-0 z-20 flex items-center justify-center bg-black/40">
      <div className="card mx-4 w-full max-w-sm">
        <div className="mb-4 flex items-center justify-between">
          <h3 className="text-sm font-semibold">Security</h3>
          <button
            onClick={toggleSecurityPanel}
            className="btn-ghost p-1 text-[rgb(var(--color-text-secondary))]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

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
              {fp.match(/.{1,3}/g)?.join(" ") ?? fp}
            </div>
            <p className="mb-4 text-xs text-[rgb(var(--color-text-secondary))]">
              Verify this code matches what is displayed on your device.
            </p>
            {!isVerified ? (
              <div className="mb-4 flex gap-2">
                <button
                  onClick={handleVerify}
                  className="flex-1 rounded-lg bg-[rgb(var(--color-brand))] px-3 py-2 text-sm font-medium text-white hover:opacity-90"
                >
                  I've verified this code
                </button>
                <button
                  onClick={handleReject}
                  className="flex-1 rounded-lg border border-[rgb(var(--color-error))] px-3 py-2 text-sm font-medium text-[rgb(var(--color-error))] hover:bg-[rgb(var(--color-error))]/10"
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
      </div>
    </div>
  );
}