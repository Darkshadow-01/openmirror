import * as Dialog from "@radix-ui/react-dialog";
import { Cable, MonitorSmartphone, QrCode, ScreenShare } from "lucide-react";

/** §5 — iOS setup guide overlay (Screen 5 content, App_Flow:234-243),
 *  replacing the retired route. Two sanctioned entries (connect popover
 *  empty state · Sheet → Devices) plus the S0 welcome path — all mount
 *  THIS one instance. Steps keep the App_Flow wording (ReplayKit
 *  instruction stays device-side). No invented App Store URL/QR: the
 *  guide ships the step text; the QR/link needs the real listing and is
 *  flagged as an implementation gap (spec §5 marks it "link out"). */
const steps = [
  {
    title: "Install iTunes (Windows only)",
    body: "Windows needs iTunes (or Apple Mobile Device Support) for USB device access. macOS needs nothing extra.",
    Icon: MonitorSmartphone,
  },
  {
    title: "Install OpenMirror on iPhone",
    body: "Get the companion app from the App Store — it pairs with this desktop over your local network.",
    Icon: QrCode,
  },
  {
    title: "Connect via USB",
    body: "Plug in your iPhone and tap Trust on the phone when prompted.",
    Icon: Cable,
  },
  {
    // (r) App_Flow:30's companion step was dropped, which left step 2's app
    // installed-but-unused. Restored as the flow's own wording.
    title: "Start mirroring",
    body: "Open the companion app and tap Enable Mirroring. Then on your iPhone: Control Center → Screen Recording → OpenMirror. The recording indicator stays on while mirroring.",
    // (s) lucide Airplay is Apple trade-dress adjacent — ScreenShare reads
    // the same idea without borrowing the AirPlay glyph.
    Icon: ScreenShare,
  },
] as const;

interface IosGuideOverlayProps {
  open: boolean;
  onClose: () => void;
}

export function IosGuideOverlay({ open, onClose }: IosGuideOverlayProps) {
  return (
    <Dialog.Root open={open} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-[60] bg-black/50 backdrop-blur-[6px] animate-fade-in" />
        <Dialog.Content
          className="fixed left-1/2 top-1/2 z-[60] w-[min(480px,calc(100vw_-_32px))] -translate-x-1/2 -translate-y-1/2 animate-dialog-in rounded-2xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg-secondary))] p-6 shadow-[0_24px_60px_rgba(0,0,0,0.45)] focus:outline-none"
          aria-describedby="ios-guide-desc"
        >
          <Dialog.Title className="text-lg font-semibold tracking-tight">
            Set up iPhone mirroring
          </Dialog.Title>
          <Dialog.Description id="ios-guide-desc" className="sr-only">
            Four steps to mirror an iPhone: install iTunes on Windows, install the
            companion app, connect via USB, and start mirroring from Control Center.
          </Dialog.Description>

          <ol className="my-4 space-y-3">
            {steps.map((s, n) => (
              <li key={s.title} className="flex gap-3">
                <span
                  aria-hidden="true"
                  className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-[rgb(var(--color-bg-tertiary))] text-[rgb(var(--color-brand))]"
                >
                  <s.Icon className="h-4 w-4" />
                </span>
                <span className="min-w-0">
                  <span className="block text-sm font-medium">
                    <span className="mr-1.5 text-[rgb(var(--color-text-secondary))]">
                      {n + 1}.
                    </span>
                    {s.title}
                  </span>
                  <span className="block text-xs text-[rgb(var(--color-text-secondary))]">
                    {s.body}
                  </span>
                </span>
              </li>
            ))}
          </ol>

          {/* iOS mirroring is view-only in Year 1 (PRD) — the honest note. */}
          <p className="mb-4 rounded-lg border border-[rgb(var(--color-border))] px-3 py-2 text-xs text-[rgb(var(--color-text-secondary))]">
            iPhone mirroring is view-only — you can watch the screen; control
            isn't supported yet.
          </p>

          <div className="flex justify-end">
            <button type="button" onClick={onClose} className="btn-primary text-sm">
              Done
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
