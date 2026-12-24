import { create } from "zustand";

/** Chip payload published by SessionView and rendered by the dock status chip. */
export interface ChipPayload {
  /** True once a frame has painted — the S3→S5 exit signal (hint hides). */
  frameLive: boolean;
  /** True once a frame has EVER painted this session. */
  frameSeen: boolean;
  connStatus: "connecting" | "connected" | "error";
  stalled: boolean;
  latencyMs: number | null;
  startedAt: number | null;
}

export type InputMode = "injected" | "uhid";
export type WindowPreset = "720p" | "1080p" | "fit";
export type DeviceControlAction =
  | "screen_off"
  | "stay_awake_on"
  | "stay_awake_off"
  | "power"
  | "volume_up"
  | "volume_down";

interface ControlsStore {
  chip: ChipPayload;
  /** §3.2 why Screenshot is disabled — undefined = enabled. */
  screenshotDisabledReason?: string;
  /** §3.2 why the nav cluster is disabled. */
  navDisabledReason?: string;
  /** Why trusted device controls are unavailable (capability off / iOS view-only). */
  deviceControlDisabledReason?: string;
  /** Selected input transport for this session. */
  inputMode: InputMode;
  /** Why switching input mode is unavailable (capability off / iOS view-only). */
  inputModeDisabledReason?: string;
  /** Last stay-awake action accepted this session (optimistic local state). */
  stayAwake: boolean;
  /** §3.2 why Rotate is disabled. */
  rotateDisabledReason?: string;
  /** §3.2 why window "Fit to device" is disabled (no live frame). */
  windowFitDisabledReason?: string;
  screenshot?: () => void;
  navBack?: () => void;
  navHome?: () => void;
  navRecents?: () => void;
  deviceControl?: (action: DeviceControlAction) => void;
  setInputMode?: (mode: InputMode) => void;
  rotate?: () => void;
  scale?: () => void;
  windowPreset?: (preset: WindowPreset) => void;
  disconnect?: () => void;
}

const initialChip: ChipPayload = {
  frameLive: false,
  frameSeen: false,
  connStatus: "connecting",
  stalled: false,
  latencyMs: null,
  startedAt: null,
};

const initialState: ControlsStore = {
  chip: initialChip,
  screenshotDisabledReason: undefined,
  navDisabledReason: undefined,
  deviceControlDisabledReason: undefined,
  inputMode: "injected",
  inputModeDisabledReason: undefined,
  stayAwake: false,
  rotateDisabledReason: undefined,
  windowFitDisabledReason: undefined,
  screenshot: undefined,
  navBack: undefined,
  navHome: undefined,
  navRecents: undefined,
  deviceControl: undefined,
  setInputMode: undefined,
  rotate: undefined,
  scale: undefined,
  windowPreset: undefined,
  disconnect: undefined,
};

export const useControlsStore = create<ControlsStore>(() => ({ ...initialState }));

export function publishChip(next: ChipPayload): void {
  const cur = useControlsStore.getState().chip;
  if (
    cur.frameLive === next.frameLive &&
    cur.frameSeen === next.frameSeen &&
    cur.connStatus === next.connStatus &&
    cur.stalled === next.stalled &&
    cur.latencyMs === next.latencyMs &&
    cur.startedAt === next.startedAt
  )
    return;
  useControlsStore.setState({ chip: next });
}

export function resetControls(): void {
  useControlsStore.setState({ ...initialState });
}
