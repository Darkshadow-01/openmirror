import { useCallback, useEffect, useRef } from "react";

/** §3.2 / Concept A motion #22: a disabled control's click ALWAYS surfaces
 *  the reason — a transient `.tip-show` on its `[data-tip]`, never a silent
 *  no-op. Shared by the dock pills and the session-menu rows (one contract).
 *
 *  The timer is tracked per component so an unmount can't leave a stale
 *  callback toggling a class on a detached node (CR r3 💭17); a second click
 *  re-arms the SAME timer, so at most one tooltip is ever in flight. */
export function useShowTip(): (el: HTMLElement) => void {
  const timerRef = useRef<number | null>(null);
  useEffect(
    () => () => {
      if (timerRef.current != null) window.clearTimeout(timerRef.current);
    },
    [],
  );
  return useCallback((el: HTMLElement) => {
    if (timerRef.current != null) window.clearTimeout(timerRef.current);
    el.classList.add("tip-show");
    timerRef.current = window.setTimeout(() => {
      el.classList.remove("tip-show");
      timerRef.current = null;
    }, 2200);
  }, []);
}
