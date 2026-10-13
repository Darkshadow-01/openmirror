import { create } from "zustand";

/** Chip payload published by SessionView (the only component that knows the
 *  live connection state) and rendered by the dock's status chip. Compare-
 *  before-set (P5): the metrics stream churns activeSession several times a
 *  second — a fresh object per publish would re-render every subscriber at
 *  frame rate for identical values. */
export interface ChipPayload {
  /** True once a frame has painted — the S3→S5 exit signal (hint hides). */
  frameLive: boolean;
  /** True once a frame has EVER painted this session (CR r4 🟡1). Unlike
   *  `frameLive` it does NOT reset when the stall watchdog bumps
   *  `sessionEpoch` — it keys the S3 handshake-cancel, which must not
   *  re-arm (and offer a §3 cancel) during a mid-session retry window. */
  frameSeen: boolean;
  connStatus: "connecting" | "connected" | "error";
  stalled: boolean;
  paused: boolean;
  latencyMs: number | null;
  startedAt: number | null;
}

export type WindowPreset = "720p" | "1080p" | "fit";

/** Session controls published by SessionView for the dock + session menu.
 *  All optional: absent = no live session (Surface mounts the dock in every
 *  state, honest-disabled controls read the reasons instead of vanishing). */
interface ControlsStore {
  chip: ChipPayload;
  /** §3.2 why Screenshot is disabled — undefined = enabled. */
  screenshotDisabledReason?: string;
  /** §3.2 why Clipboard is disabled (iOS / paused / SAS-unverified). */
  clipboardDisabledReason?: string;
  /** §3.2 why the nav cluster is disabled (iOS / paused). */
  navDisabledReason?: string;
  /** §3.2 why Rotate is disabled (iOS / device-side no-op). */
  rotateDisabledReason?: string;
  /** §3.2 why window "Fit to device" is disabled (no live frame). */
  windowFitDisabledReason?: string;
  screenshot?: () => void;
  navBack?: () => void;
  navHome?: () => void;
  navRecents?: () => void;
  rotate?: () => void;
  scale?: () => void;
  windowPreset?: (preset: WindowPreset) => void;
  /** Opens the shared disconnect confirm dialog (menu row / tier icon / Ctrl+W). */
  disconnect?: () => void;
}

const initialChip: ChipPayload = {
  frameLive: false,
  frameSeen: false,
  connStatus: "connecting",
  stalled: false,
  paused: false,
  latencyMs: null,
  startedAt: null,
};

/** Full reset shape: optional fields must be written EXPLICITLY (zustand
 *  setState merges — omitting a stale handler would leave it live). */
const initialState: ControlsStore = {
  chip: initialChip,
  screenshotDisabledReason: undefined,
  clipboardDisabledReason: undefined,
  navDisabledReason: undefined,
  rotateDisabledReason: undefined,
  windowFitDisabledReason: undefined,
  screenshot: undefined,
  navBack: undefined,
  navHome: undefined,
  navRecents: undefined,
  rotate: undefined,
  scale: undefined,
  windowPreset: undefined,
  disconnect: undefined,
};

export const useControlsStore = create<ControlsStore>(() => ({ ...initialState }));

/** Compare-before-set for the per-frame chip publish (P5 render budget). */
export function publishChip(next: ChipPayload): void {
  const cur = useControlsStore.getState().chip;
  if (
    cur.frameLive === next.frameLive &&
    cur.frameSeen === next.frameSeen &&
    cur.connStatus === next.connStatus &&
    cur.stalled === next.stalled &&
    cur.paused === next.paused &&
    cur.latencyMs === next.latencyMs &&
    cur.startedAt === next.startedAt
  )
    return;
  useControlsStore.setState({ chip: next });
}

/** SessionView unmount teardown — no orphan handlers (a stale closure would
 *  fire invokes against a dead session) and the chip returns to `off`. */
export function resetControls(): void {
  useControlsStore.setState({ ...initialState });
}
