export type ThemeMode = "system" | "light" | "dark";

export interface AppSettings {
  theme: ThemeMode;
  autoConnectUsb: boolean;
  wifiDiscoveryEnabled: boolean;
  requireSasVerification: boolean;
  defaultScaleMode: "fit" | "native" | "integer";
  defaultCodec: "h264";
  maxBitrateKbps: number;
  controlEventsLogging: boolean;
}
