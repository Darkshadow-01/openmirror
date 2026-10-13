import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";

/** C3 — client-side mirror of Rust `protocol::control::CLIPBOARD_TEXT_MAX_BYTES`
 *  (both APKs pin the same 262144): checked HERE only to fail with a clear
 *  toast before the invoke; `send_clipboard` re-validates and stays the
 *  authority. Length-only diagnostics — never the content. */
export const CLIPBOARD_TEXT_MAX_BYTES = 262_144;

const byteLength = (text: string): number =>
  // UTF-8 bytes are ≥ UTF-16 code units, so the cheap length check rejects
  // oversized pastes outright; the encoder (exact byte count, which is what
  // the backend counts) runs only inside the cap.
  text.length > CLIPBOARD_TEXT_MAX_BYTES
    ? text.length
    : new TextEncoder().encode(text).length;

/** §6.1 — read the OS clipboard INSIDE the click gesture (WebKitGTK gates
 *  clipboard reads on user activation) through the zero-dependency
 *  navigator.clipboard.readText — no plugin, no new IPC capability.
 *  NEVER log or echo the content (password/2FA-class data): failures carry
 *  only fixed strings, and null = "no popover" (each failure already toasted
 *  its own reason).
 *
 *  SUCCESS does not toast (x): the popover's "Sent" block is the single
 *  confirmation. The header toast contract below covers failures only. */
export async function readClipboardText(): Promise<string | null> {
  if (typeof navigator.clipboard?.readText !== "function") {
    toast.error("Clipboard reading isn't available in this app");
    return null;
  }
  let text: string;
  try {
    text = await navigator.clipboard.readText();
  } catch (e) {
    // Only the failure CATEGORY is logged (NotAllowedError / …) — a read
    // rejection carries no content, and the toast is a fixed string.
    console.error("clipboard read:", e instanceof Error ? e.name : "unavailable");
    toast.error("Couldn't read the clipboard");
    return null;
  }
  if (!text) {
    toast("Clipboard is empty — nothing to send");
    return null;
  }
  if (byteLength(text) > CLIPBOARD_TEXT_MAX_BYTES) {
    toast.error(
      `Clipboard text is too large — max ${CLIPBOARD_TEXT_MAX_BYTES / 1024} KiB`,
    );
    return null;
  }
  return text;
}

/** §6.1 — preview Send: re-validate (the field is editable) then
 *  `send_clipboard` → encrypted ControlEvent → device `setPrimaryClip`.
 *  Success says THAT it was sent, never WHAT; the audit row is kind
 *  `"clipboard"` + timestamp only (backend contract, unchanged). Returns
 *  whether the send SUCCEEDED — the popover's confirmation block must
 *  never claim a send that didn't happen (failures already toasted). */
export async function sendClipboardText(
  serial: string,
  text: string,
): Promise<boolean> {
  if (!text) {
    toast("Clipboard is empty — nothing to send");
    return false;
  }
  if (byteLength(text) > CLIPBOARD_TEXT_MAX_BYTES) {
    toast.error(
      `Clipboard text is too large — max ${CLIPBOARD_TEXT_MAX_BYTES / 1024} KiB`,
    );
    return false;
  }
  try {
    await invoke("send_clipboard", { serial, text });
    // (x) no success toast: the popover's "Sent" block IS the confirmation
    // now (it sits right where the user clicked). The old toolbar needed a
    // toast because it had no confirmation surface of its own — with the
    // popover, a success toast was the SECOND voice saying the same thing
    // (brand 💭: "sent to phone" + inline "Sent"). Failures keep their
    // toasts: the popover deliberately never claims a send that didn't
    // happen, so the error has nowhere else to land.
    return true;
  } catch (err) {
    // Backend error strings are length-only by contract (input.rs pins it) —
    // safe to log; the toast stays fixed and never echoes them (nor the
    // text) into the UI.
    console.error("clipboard send:", err);
    toast.error("Couldn't send clipboard text");
    return false;
  }
}
