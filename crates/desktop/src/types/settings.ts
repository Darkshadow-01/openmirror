export type ThemeMode = "system" | "light" | "dark";

export interface AppSettings {
  theme: ThemeMode;
  autoConnectUsb: boolean;
  wifiDiscoveryEnabled: boolean;
  requireSasVerification: boolean;
  defaultScaleMode: "fit" | "native" | "integer";
  defaultCodec: "h264" | "h265";
  maxBitrateKbps: number;
  // NOTE: privacy consent flags (control-events logging, crash reporting)
  // deliberately live in SQLite `app_settings` via the Privacy tab commands —
  // a privacy flag must not sit in the renderer's localStorage, which the
  // renderer can write alone.
}
