import { useEffect, useLayoutEffect, useState } from "react";

/** Anchor offset for the dock popovers: a pill's `offsetLeft` is
 *  wrap-relative (its nearest positioned ancestor IS the dock wrap), which
 *  is the same coordinate space an absolutely-positioned popover sibling
 *  renders in. Measured once on open — the dock never moves while a
 *  popover is up. Clamped so the panel never leaves the viewport. */
export function usePopoverAnchor(key: string, width: number): number {
  const [left, setLeft] = useState(8);
  useLayoutEffect(() => {
    const pill = document.querySelector<HTMLElement>(`[data-key="${key}"]`);
    if (!pill) return;
    setLeft(Math.max(8, Math.min(pill.offsetLeft, window.innerWidth - width - 8)));
  }, [key, width]);
  return left;
}

/** Esc → close and click-out → close for the dock popovers (§1.2: "Esc /
 *  click-out → S1"). Clicks on the dock ITSELF are excluded — the pills
 *  toggle their own popovers, and closing here plus re-opening there would
 *  flicker. A click inside a Radix `[role="menu"]` portal (session menu's
 *  Window size, connect popover's device actions) is EXCLUDED too: those
 *  portaled menus belong to the popover, and closing on their pointerdown
 *  would unmount the parent before the item's click landed (the selection
 *  would silently never fire). The popover element is passed by ref so
 *  every popover shares one dismissal contract. */
export function usePopoverDismiss(
  ref: React.RefObject<HTMLElement | null>,
  onClose: () => void,
): void {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // Spec §1.2: Esc dismisses the TOPMOST layer only. Radix owns Escape
      // for a `[role="menu"]` (the session menu's Window size, the connect
      // popover's device actions) via its own DismissableLayer, but it does
      // NOT stop the event — a bare listener here would close the popover
      // too and the menu selection would be lost (CR r3 💭16). Same for any
      // handler that already claimed the key.
      if (e.defaultPrevented) return;
      if (document.querySelector('[role="menu"]')) return;
      onClose();
    };
    const onPointerDown = (e: PointerEvent) => {
      const t = e.target as HTMLElement | null;
      if (!t) return;
      if (ref.current?.contains(t)) return;
      if (t.closest?.('[role="toolbar"]')) return;
      if (t.closest?.('[role="menu"]')) return;
      onClose();
    };
    document.addEventListener("keydown", onKey);
    document.addEventListener("pointerdown", onPointerDown);
    return () => {
      document.removeEventListener("keydown", onKey);
      document.removeEventListener("pointerdown", onPointerDown);
    };
  }, [ref, onClose]);
}
