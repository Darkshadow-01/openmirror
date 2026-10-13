import { useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { Shield, Smartphone, Monitor, Zap, Check } from "lucide-react";

/** S0 first-launch welcome (§1): 5 condensed steps — content ported from
 *  the retired `pages/Onboarding.tsx` (spec pins it as the source). NOT a
 *  route: a modal overlay on the surface; "Skip for now" and "Get Started"
 *  both write the flag and land on S1 (the hint card owns S1).
 *
 *  TECHNICAL DEBT (Track C §1/§4.2): the spec pins the S0 flag in SQLite
 *  `app_settings` (single source with the other privacy/settings flags);
 *  it still lives in localStorage behind this module's two accessors. The
 *  migration needs an `app_settings` round-trip command (e.g.
 *  `get_onboarding_complete` / `set_onboarding_complete`) — none exists, so
 *  no command was invented. Every read/write goes through
 *  `hasCompletedOnboarding` / `completeOnboarding` below, so the swap is
 *  two functions wide. */
const ONBOARDING_KEY = "openmirror_onboarding_complete";

/** The single flag accessor — the mock seeds it in tests, Surface reads it
 *  on mount (module import shares one definition). */
export function hasCompletedOnboarding(): boolean {
  try {
    return localStorage.getItem(ONBOARDING_KEY) === "true";
  } catch {
    return true; // storage unavailable (private mode) → don't trap the user in S0
  }
}

export function completeOnboarding(): void {
  try {
    localStorage.setItem(ONBOARDING_KEY, "true");
  } catch {
    /* best-effort — see hasCompletedOnboarding */
  }
}

const steps = [
  {
    title: "Welcome to OpenMirror",
    description: "End-to-end encrypted screen mirroring for Android and iOS devices.",
    Icon: Shield,
  },
  {
    title: "Connect your device",
    description:
      "Plug in your Android phone via USB or connect over Wi-Fi. iOS devices use the companion app.",
    Icon: Smartphone,
  },
  {
    title: "Mirror your screen",
    description:
      "Your device screen appears in real-time (sub-20 ms over USB).",
    Icon: Monitor,
  },
  {
    title: "Full control (Android)",
    description:
      "Tap, swipe, and type directly from your desktop. All input is encrypted end-to-end.",
    Icon: Zap,
  },
  {
    title: "You're ready",
    description:
      "Start mirroring by connecting your device. All traffic stays on your local network.",
    Icon: Check,
  },
] as const;

interface WelcomeOverlayProps {
  open: boolean;
  onClose: () => void;
  /** §5: the welcome's iOS path leads to the SAME guide overlay instance. */
  onIosGuide: () => void;
}

export function WelcomeOverlay({ open, onClose, onIosGuide }: WelcomeOverlayProps) {
  const [i, setI] = useState(0);
  const step = steps[i];
  const last = i === steps.length - 1;

  const finish = () => {
    completeOnboarding();
    onClose();
  };

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(o) => {
        // Esc / X = Skip for now (the flag must stick or S0 returns next
        // launch — a welcome you can't dismiss is a trap).
        if (!o) finish();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-[60] bg-black/50 backdrop-blur-[6px] animate-fade-in" />
        <Dialog.Content
          className="fixed left-1/2 top-1/2 z-[60] w-[min(440px,calc(100vw_-_32px))] -translate-x-1/2 -translate-y-1/2 animate-dialog-in rounded-2xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg-secondary))] p-6 shadow-[0_24px_60px_rgba(0,0,0,0.45)] focus:outline-none"
          aria-describedby="welcome-desc"
        >
          {/* Progress — same treatment as the old page (ported content). */}
          <div className="mb-6 flex justify-center gap-2" aria-hidden="true">
            {steps.map((_, n) => (
              <span
                key={n}
                className={`h-1.5 w-8 rounded-full transition-colors ${
                  n <= i ? "bg-[rgb(var(--color-brand))]" : "bg-[rgb(var(--color-bg-tertiary))]"
                }`}
              />
            ))}
          </div>

          {/* (n) a11y #4 — the dots are aria-hidden, so Next/Back swapped the
              Title + Description with NO announcement: a screen-reader user
              heard the buttons then silence. Single polite live region for the
              step position; the Title/Description above remain the visual
              content (announced on their own when focus lands there). */}
          <p role="status" className="sr-only">
            Step {i + 1} of {steps.length}: {step.title}
          </p>

          <div className="mb-4 flex justify-center">
            <span className="flex h-14 w-14 items-center justify-center rounded-full bg-[rgb(var(--color-bg-tertiary))] text-[rgb(var(--color-brand))]">
              <step.Icon className="h-7 w-7" aria-hidden="true" />
            </span>
          </div>

          <Dialog.Title className="text-center text-xl font-bold tracking-tight">
            {step.title}
          </Dialog.Title>
          <Dialog.Description
            id="welcome-desc"
            className="mb-6 mt-2 text-center text-sm text-[rgb(var(--color-text-secondary))]"
          >
            {step.description}
          </Dialog.Description>

          {/* The iOS path (§5 entry 3 — spec: "S0 welcome leads here too"). */}
          {i === 1 && (
            <div className="mb-4 text-center">
              <button type="button" onClick={onIosGuide} className="btn-ghost text-sm underline">
                Set up iPhone instead
              </button>
            </div>
          )}

          <div className="flex items-center justify-between">
            <button
              type="button"
              onClick={i === 0 ? finish : () => setI(i - 1)}
              className="btn-ghost text-sm"
            >
              {i === 0 ? "Skip for now" : "Back"}
            </button>
            <button
              type="button"
              onClick={() => (last ? finish() : setI(i + 1))}
              className="btn-primary text-sm"
            >
              {last ? "Get Started" : "Next"}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
