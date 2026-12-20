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
  rttMs?: number;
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
