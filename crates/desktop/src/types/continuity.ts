import type {
  AudioOutputDevice,
  ClipboardRemotePayload,
  LanEndpointPayload,
  LanPairingPayload,
  NotificationReceivedPayload,
  TransportHandoffPayload,
} from "@/bindings";

export type {
  AudioOutputDevice,
  ClipboardRemotePayload,
  LanEndpointPayload,
  LanPairingPayload,
  NotificationReceivedPayload,
  TransportHandoffPayload,
};

export type TransportKind = "usb" | "lan";

export type HandoffState =
  | "idle"
  | "usb_active"
  | "lan_fallback"
  | "promoting_usb"
  | "reconnecting_lan";

export type NotificationPermissionStatus =
  | "default"
  | "granted"
  | "denied"
  | "unsupported";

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
