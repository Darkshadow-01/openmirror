/** HF findings 6 + 12 (U1 — shipped together per the HF spec): desktop-
 *  consumed shortcuts. Single source of truth for the canvas/window guards
 *  (SessionView), the Surface chord handler (§6.2), and the dock's visible
 *  accelerator labels — two copies of an accelerator is how docs-vs-UI
 *  drift starts. */

export const isMac =
  typeof navigator !== "undefined" && /mac/i.test(navigator.userAgent);

/** Accelerator shown on its control — a shortcut the user can SEE is a
 *  shortcut they can learn (HF 12: shortcut parity). Rendered from THIS
 *  file only (§6.2 implementation rule). */
export const DISCONNECT_SHORTCUT = isMac ? "⌘W" : "Ctrl+W";
export const SETTINGS_SHORTCUT = isMac ? "⌘," : "Ctrl+,";
export const CONNECT_SHORTCUT = isMac ? "⌘K" : "Ctrl+K";
export const SCREENSHOT_SHORTCUT = isMac ? "⌘⇧S" : "Ctrl+Shift+S";

/** Which desktop-consumed chord fired (§6.2 map). "settings"/"connect"/
 *  "screenshot" are Surface-level (they act on overlays + the published
 *  screenshot handler, which exist in every state); "disconnect" and
 *  "fullscreen" are session-scoped (SessionView's window listener). */
export type UiChord =
  | "settings"
  | "connect"
  | "screenshot"
  | "disconnect"
  | "fullscreen";

/** Chords the desktop consumes itself (window-level listener): never
 *  forwarded to the device as raw key events. A chord forwarded piecemeal
 *  leaves Ctrl/F11 stuck as a bare keypress on the phone (HF 6: modifier
 *  guard) — e.g. Ctrl+W used to leak a plain `w` down/up mid-confirm. */
export function uiChord(e: {
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  key: string;
}): UiChord | null {
  if (e.key === "F11") return "fullscreen";
  if (!(e.ctrlKey || e.metaKey)) return null;
  const k = e.key.toLowerCase();
  if (k === "w") return "disconnect";
  if (k === ",") return "settings";
  if (k === "k") return "connect";
  if (e.shiftKey && k === "s") return "screenshot";
  return null;
}

/** Every uiChord is a UI shortcut (single predicate — the canvas guards
 *  swallow all of them so none leak to the phone as raw keys). */
export function isUiShortcut(e: {
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  key: string;
}): boolean {
  return uiChord(e) !== null;
}
