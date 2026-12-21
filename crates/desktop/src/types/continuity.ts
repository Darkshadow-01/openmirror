export type TransportKind = "usb" | "lan";

export type HandoffState =
  | "idle"
  | "usb_active"
  | "lan_fallback"
  | "promoting_usb"
  | "reconnecting_lan";

export interface LanEndpoint {
  id: string;
  label: string;
  host: string;
  port: number;
  fingerprint: string | null;
  addedAt: number;
}

export interface MirroredNotification {
  id: string;
  appName: string;
  title: string;
  body: string;
  timestamp: number;
  read: boolean;
  supportsQuickReply: boolean;
  replyDraft?: string;
}

export interface ClipboardEntry {
  id: string;
  text: string;
  sha256: string;
  source: "local" | "remote";
  timestamp: number;
}

export interface TransportHandoffEvent {
  serial: string;
  transport: TransportKind;
  handoff: HandoffState;
  rttMs?: number | null;
}

/** `clipboard:remote` event payload (RAM-only, echo-guarded). */
export interface RemoteClipboardPayload {
  text: string;
}

/** `notification:received` event payload (RAM-only, never persisted). */
export interface NotificationReceivedPayload {
  id: number;
  appName: string;
  title: string;
  body: string;
  timestamp: number;
  supportsQuickReply: boolean;
}

/** Result of `pair_lan_device`; a first pairing returns `trusted: false` and
 *  the 6-word SAS to confirm via `verify_fingerprint`. */
export interface LanPairingResult {
  fingerprint: string;
  label: string;
  sas: string;
  trusted: boolean;
}

export interface AudioOutputDevice {
  name: string;
  is_default: boolean;
}

export interface AudioConfig {
  codec: "opus";
  sampleRateHz: 48000;
  frameDurationMs: 20;
  channels: 1 | 2;
}

export interface ChunkedFileHeader {
  transferId: string;
  fileName: string;
  totalBytes: number;
  chunkSize: number;
  totalChunks: number;
  sha256: string;
  resumeOffset: number;
}
