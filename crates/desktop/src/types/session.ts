export type SessionState = "disconnected" | "connecting" | "connected" | "error";
export type EncryptionState = "none" | "established";

export interface Session {
  id: string;
  deviceSerial: string;
  deviceName: string;
  platform: "android" | "ios";
  transport: "usb" | "wifi";
  startedAt: number;
  state: SessionState;
  bytesReceived: number;
  framesReceived: number;
  latencyMs: number | null;
  fingerprint: string | null;
  encryption: EncryptionState;
  sasVerified: boolean;
}
