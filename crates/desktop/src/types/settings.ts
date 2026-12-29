export type ThemeMode = "system" | "light" | "dark";

export interface AppSettings {
  theme: ThemeMode;
  autoConnectUsb: boolean;
  autoConnectLan: boolean;
  usbFallbackToLan: boolean;
  requireSasVerification: boolean;
  defaultScaleMode: "fit" | "native" | "integer";
  defaultCodec: "h264" | "h265";
  maxBitrateKbps: number;
  audioForwarding: boolean;
  audioMuted: boolean;
  audioVolume: number;
  audioOutputDevice: string;
  clipboardSync: boolean;
  clipboardPaused: boolean;
  notificationMirroring: boolean;
  dragDropTransfer: boolean;
  iosDeveloperModeControl: boolean;
}

export interface BackendCapabilities {
  lan: boolean;
  audio: boolean;
  video: boolean;
  clipboardSync: boolean;
  notifications: boolean;
  fileTransfer: boolean;
  control: boolean;
  iosControl: boolean;
  rotate: boolean;
}
