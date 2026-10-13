import { useEffect, useRef, useState } from "react";
import { useSessionStore } from "@/stores/sessionStore";
import { sendClipboardText } from "@/lib/clipboard";
import { usePopoverAnchor, usePopoverDismiss } from "./usePopover";
import { CLIPBOARD_POPOVER_ID } from "./overlayIds";

/** §6.1 — the one-shot "Send clipboard" preview popover (Concept A `#pop`).
 *  The Dock pill reads the OS clipboard INSIDE the click gesture (WebKitGTK
 *  activation gate) and hands the text here; the field is editable, Send →
 *  `send_clipboard` (re-validated), and a success swaps the form for the
 *  "Sent" confirmation — never the content. No history, nothing persisted:
 *  closing drops the text (component unmount = the only copy). */
interface ClipboardPopoverProps {
  /** Text read in the pill's gesture — the field's initial (editable) value. */
  initialText: string;
  /** Esc / click-out / sent → close (the text dies with the unmount). */
  onClose: () => void;
}

const POPOVER_W = 320;

export function ClipboardPopover({ initialText, onClose }: ClipboardPopoverProps) {
  const serial = useSessionStore((s) => s.activeSession?.deviceSerial);
  const popRef = useRef<HTMLDivElement>(null);
  // Anchored under the Clipboard pill (same coordinate space as the other
  // dock popovers — see usePopoverAnchor).
  const left = usePopoverAnchor("clipboard", POPOVER_W);
  const [text, setText] = useState(initialText);
  const [sent, setSent] = useState(false);
  usePopoverDismiss(popRef, onClose);

  // Focus the field so the user can edit before sending (the mockup's
  // popover lands ready — and focus is the a11y contract for dialogs), and
  // hand focus back on close (CR r3 🟡10) — the opener is whatever was
  // focused at open (normally the Clipboard pill); it is only re-focused if
  // focus has nowhere better to go (body = the removal dropped it).
  const inputRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const opener =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    inputRef.current?.focus();
    inputRef.current?.select();
    return () => {
      const active = document.activeElement;
      if (opener && document.contains(opener) && (!active || active === document.body)) {
        opener.focus();
      }
    };
  }, []);

  // Mockup: the "Sent" confirmation auto-dismisses (1700ms) — no loop, a
  // one-shot timer cleared on unmount.
  useEffect(() => {
    if (!sent) return;
    const id = window.setTimeout(onClose, 1700);
    return () => window.clearTimeout(id);
  }, [sent, onClose]);

  const send = () => {
    if (!serial) return;
    void sendClipboardText(serial, text).then((ok) => {
      // sendClipboardText toasts its own failures; the confirmation block
      // is success-only (never claim a send that didn't happen). "Sent"
      // says THAT, never WHAT — the text stays in the (now hidden) field.
      if (ok) setSent(true);
    });
  };

  return (
    <div
      ref={popRef}
      id={CLIPBOARD_POPOVER_ID}
      role="dialog"
      aria-label="Send clipboard"
      tabIndex={-1}
      style={{ left }}
      className="pointer-events-auto absolute top-[calc(100%_+_10px)] z-[50] w-[320px] origin-top animate-scale-in rounded-2xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg-secondary))]/95 p-3 shadow-[0_24px_60px_rgba(0,0,0,0.45)] outline-none backdrop-blur-2xl"
    >
      <div className="mb-1">
        <span className="block text-sm font-semibold">Send clipboard</span>
        <span className="block text-xs text-[rgb(var(--color-text-secondary))]">
          One shot, desktop to phone.
        </span>
      </div>

      {sent ? (
        // §6.1 / Concept A #popSent — success-only, content-free. The
        // opacity-only swap runs under any RM setting (house rule allows
        // cross-fades ≤150ms; this one is a mount, not an animation).
        <div
          role="status"
          className="flex items-center gap-2 rounded-lg border border-[rgb(var(--color-success))]/30 bg-[rgb(var(--color-success))]/5 px-3 py-2"
        >
          <span className="text-sm font-medium text-[rgb(var(--color-success))]">
            Sent
          </span>
          <span className="text-xs text-[rgb(var(--color-text-secondary))]">
            Clipboard is on your phone.
          </span>
        </div>
      ) : (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            send();
          }}
          className="space-y-2"
        >
          <input
            ref={inputRef}
            type="text"
            value={text}
            onChange={(e) => setText(e.target.value)}
            aria-label="Text to send to the phone"
            className="w-full rounded-lg border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-2.5 py-1.5 text-sm outline-none focus:border-[rgb(var(--color-brand))]"
          />
          <button type="submit" className="btn-primary w-full">
            Send to phone
          </button>
        </form>
      )}
    </div>
  );
}
