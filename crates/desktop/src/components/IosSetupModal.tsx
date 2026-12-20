import { useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { X, Check } from "lucide-react";

const STEPS = [
  {
    id: "xcode",
    title: "Create Xcode project & signing profile (Phase 6)",
    detail: "ios-app/ currently contains Swift source skeletons only — no .xcodeproj, App Group entitlements, or PrivacyInfo.xcprivacy manifest exist yet.",
  },
  {
    id: "replaykit",
    title: "Wire ReplayKit App Group socket IPC (Phase 6)",
    detail: "BroadcastUploadHandler.swift configures VideoToolbox encoding, but forwardEncodedSample is currently a no-op until the App Group socket IPC lands.",
  },
  {
    id: "transport",
    title: "Implement desktop iOS transport & CryptoKit parity (Phase 6)",
    detail: "Shared Rust/Swift wire vectors, Network.framework QUIC + Bonjour discovery, and desktop usbmuxd/LAN support are not implemented in this build.",
  },
  {
    id: "dev-mode",
    title: "On-device Developer Mode & UI Automation (planned)",
    detail: "iOS control is unverified and unavailable today. When built in Phase 6, it will require Developer Mode, UI Automation, and a signed XCTest/WDA runner.",
  },
  {
    id: "sas",
    title: "Verify encrypted SAS fingerprint",
    detail: "Control will remain blocked behind X25519 + ChaCha20-Poly1305 SAS verification on both devices.",
  },
] as const;

interface IosSetupModalProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

export function IosSetupModal({ open, onOpenChange }: IosSetupModalProps) {
  const [checked, setChecked] = useState<Record<string, boolean>>({});

  const toggle = (id: string) =>
    setChecked((prev) => ({ ...prev, [id]: !prev[id] }));

  const doneCount = STEPS.filter((s) => checked[s.id]).length;

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-[52] bg-black/45 backdrop-blur-sm animate-fade-in" />
        <Dialog.Content className="card animate-dialog-in fixed left-1/2 top-1/2 z-[52] mx-4 w-full max-w-md -translate-x-1/2 -translate-y-1/2 focus:outline-none">
          <div className="mb-3 flex items-center justify-between gap-2">
            <div>
              <Dialog.Title className="text-sm font-semibold text-[rgb(var(--color-text))]">
                iOS Companion Status (Phase 6)
              </Dialog.Title>
              <Dialog.Description className="text-xs text-[rgb(var(--color-text-secondary))]">
                Not yet available in this build · {doneCount} of {STEPS.length} checklist items reviewed
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button
                type="button"
                aria-label="Close iOS status guide"
                className="btn-ghost p-1 text-[rgb(var(--color-text-secondary))]"
              >
                <X className="h-4 w-4" aria-hidden="true" />
              </button>
            </Dialog.Close>
          </div>

          <ul className="space-y-2">
            {STEPS.map((step) => {
              const isDone = !!checked[step.id];
              return (
                <li key={step.id}>
                  <button
                    type="button"
                    onClick={() => toggle(step.id)}
                    aria-pressed={isDone}
                    className="flex w-full items-start gap-3 rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-3 py-2.5 text-left transition-colors hover:bg-[rgb(var(--color-bg-tertiary))]"
                  >
                    <span
                      className={`mt-0.5 grid h-4 w-4 shrink-0 place-items-center rounded border ${
                        isDone
                          ? "border-[rgb(var(--color-brand))] bg-[rgb(var(--color-brand))] text-white dark:text-[#141210]"
                          : "border-[rgb(var(--color-border))]"
                      }`}
                      aria-hidden="true"
                    >
                      {isDone && <Check className="h-3 w-3" />}
                    </span>
                    <span className="min-w-0">
                      <span className="block text-xs font-medium text-[rgb(var(--color-text))]">
                        {step.title}
                      </span>
                      <span className="mt-0.5 block text-[11px] leading-relaxed text-[rgb(var(--color-text-secondary))]">
                        {step.detail}
                      </span>
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>

          <p className="mt-3 text-[11px] leading-relaxed text-[rgb(var(--color-text-secondary))]">
            iOS mirroring and control are not implemented today. Apple limits include no locked-iPhone mirroring, mandatory screen-recording consent, and a persistent system &ldquo;Automation Running&rdquo; banner when XCTest/WDA control runs. Checklist state stays in memory only.
          </p>

          <div className="mt-4 flex justify-end">
            <Dialog.Close asChild>
              <button type="button" className="btn-primary px-4 py-1.5 text-xs">
                Done
              </button>
            </Dialog.Close>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
