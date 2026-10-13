/** Shared surface-level window/dialog helpers.
 *
 *  SURFACE_ROOT_ID — the F11 fullscreen target is the SURFACE root (not the
 *  SessionView root): the dock lives outside SessionView, so fullscreening
 *  only the session would hide the controls (and strand the disconnect entry
 *  point) while fullscreen. One shared constant keeps SessionView's F11
 *  handler and the surface in agreement.
 */

export const SURFACE_ROOT_ID = "surface-root";

/** a11y F3 (reverse path): Radix portals every dialog to <body>, OUTSIDE the
 *  fullscreen element — a dialog opened while fullscreen renders nowhere and
 *  strands its focus trap on invisible content (the mirror image of the F11
 *  entry guard in the window handler). Exit FIRST, then open, so the dialog
 *  lands in normal rendering — strictly better than refusing to open.
 *  Best-effort: if the exit fails or races, still open (a dead opener is
 *  worse than a momentarily-portaled dialog). */
export const openDialogSafely = async (open: () => void): Promise<void> => {
  if (document.fullscreenElement) {
    try {
      await document.exitFullscreen();
    } catch {
      // already exiting / refused — open anyway
    }
  }
  open();
};
