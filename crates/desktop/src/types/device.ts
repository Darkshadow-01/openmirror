export type DevicePlatform = "android" | "ios";

export type TransportType = "usb" | "lan";

export type DeviceStatus = "available" | "connecting" | "connected" | "error";

export interface AdbDevice {
  serial: string;
  state: string;
  /** Optional platform hint (mock/future iOS); absent means Android. */
  platform?: DevicePlatform;
}

export interface TouchInput {
  action: string;
  x: number;
  y: number;
  pointer_id: number;
  width: number;
  height: number;
  frame_w: number;
  frame_h: number;
}

export interface MultiTouchPointerInput {
  action: string;
  x: number;
  y: number;
  pointer_id: number;
}

export interface MultiTouchInput {
  pointers: MultiTouchPointerInput[];
  width: number;
  height: number;
  frame_w: number;
  frame_h: number;
}

export interface Device {
  id: string;
  serial: string;
  platform: DevicePlatform;
  displayName: string | null;
  model: string | null;
  manufacturer: string | null;
  osVersion: string | null;
  transport: TransportType;
  status: DeviceStatus;
  lastSeenAt: number | null;
  trusted: boolean;
  capabilities?: string;
}
