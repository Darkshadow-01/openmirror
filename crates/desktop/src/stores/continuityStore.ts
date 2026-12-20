import { create } from "zustand";
import type {
  ClipboardEntry,
  HandoffState,
  LanEndpoint,
  MirroredNotification,
  TransportHandoffEvent,
} from "@/types/continuity";

const DEFAULT_LAN_PORT = 7200;

export async function sha256TextHex(text: string): Promise<string> {
  const bytes = new TextEncoder().encode(text);
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

export function parseLanAddress(raw: string): { host: string; port: number } | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;

  // Support IPv6 bracket notation [::1]:7200 and standard host[:port]
  if (trimmed.startsWith("[")) {
    const closeIdx = trimmed.indexOf("]");
    if (closeIdx === -1) return null;
    const host = trimmed.slice(1, closeIdx);
    const rest = trimmed.slice(closeIdx + 1);
    if (!host) return null;
    if (!rest) return { host, port: DEFAULT_LAN_PORT };
    if (!rest.startsWith(":")) return null;
    const port = Number(rest.slice(1));
    if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
    return { host, port };
  }

  const parts = trimmed.split(":");
  if (parts.length > 2) return null;
  const host = parts[0].trim();
  if (!host || /\s/.test(host)) return null;
  if (parts.length === 1) return { host, port: DEFAULT_LAN_PORT };

  const port = Number(parts[1]);
  if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
  return { host, port };
}

interface ContinuityStore {
  // Volatile in-memory state only (SQLite/keychain backend arrives in Phase 2)
  savedEndpoints: LanEndpoint[];
  audioVolume: number;
  maxBitrateMbps: number;

  handoffState: HandoffState;
  lastRttMs: number | null;
  notifications: MirroredNotification[];
  clipboardEntries: ClipboardEntry[];
  lastClipboardHash: string | null;

  // Actions — LAN endpoints
  addEndpoint: (rawAddress: string, label?: string) => { ok: true; endpoint: LanEndpoint } | { ok: false; error: string };
  removeEndpoint: (id: string) => void;
  setHandoff: (event: TransportHandoffEvent) => void;

  // Actions — Audio / Bitrate
  setAudioVolume: (volume: number) => void;
  setMaxBitrateMbps: (mbps: number) => void;

  // Actions — Notifications
  addNotification: (n: Omit<MirroredNotification, "read">) => void;
  markNotificationRead: (id: string) => void;
  dismissNotification: (id: string) => void;
  clearNotifications: () => void;

  // Actions — Clipboard (with SHA-256 echo-loop guard)
  recordClipboard: (text: string, source: "local" | "remote") => Promise<"added" | "duplicate">;
  clearClipboard: () => void;
}

export const useContinuityStore = create<ContinuityStore>()((set, get) => ({
  savedEndpoints: [],
  audioVolume: 80,
  maxBitrateMbps: 16,

  handoffState: "idle",
  lastRttMs: null,
  notifications: [],
  clipboardEntries: [],
  lastClipboardHash: null,

  addEndpoint: (rawAddress, label) => {
    const parsed = parseLanAddress(rawAddress);
    if (!parsed) {
      return { ok: false, error: "Enter a valid host or IP (optional :port)." };
    }
    const existing = get().savedEndpoints.find(
      (e) => e.host.toLowerCase() === parsed.host.toLowerCase() && e.port === parsed.port,
    );
    if (existing) {
      return { ok: false, error: "This LAN endpoint is already listed." };
    }
    const endpoint: LanEndpoint = {
      id: crypto.randomUUID(),
      label: label?.trim() || `${parsed.host}:${parsed.port}`,
      host: parsed.host,
      port: parsed.port,
      fingerprint: null,
      addedAt: Date.now(),
    };
    set((state) => ({ savedEndpoints: [endpoint, ...state.savedEndpoints] }));
    return { ok: true, endpoint };
  },

  removeEndpoint: (id) =>
    set((state) => ({
      savedEndpoints: state.savedEndpoints.filter((e) => e.id !== id),
    })),

  setHandoff: (event) =>
    set({
      handoffState: event.handoff,
      lastRttMs: event.rttMs ?? null,
    }),

  setAudioVolume: (volume) =>
    set({ audioVolume: Math.max(0, Math.min(100, Math.round(volume))) }),

  setMaxBitrateMbps: (mbps) =>
    set({ maxBitrateMbps: Math.max(1, Math.min(25, Math.round(mbps))) }),

  addNotification: (n) =>
    set((state) => ({
      notifications: [{ ...n, read: false }, ...state.notifications].slice(0, 50),
    })),

  markNotificationRead: (id) =>
    set((state) => ({
      notifications: state.notifications.map((item) =>
        item.id === id ? { ...item, read: true } : item,
      ),
    })),

  dismissNotification: (id) =>
    set((state) => ({
      notifications: state.notifications.filter((item) => item.id !== id),
    })),

  clearNotifications: () => set({ notifications: [] }),

  recordClipboard: async (text, source) => {
    const sha256 =
      typeof crypto !== "undefined" && crypto.subtle
        ? await sha256TextHex(text)
        : `${text.length}:${text.slice(0, 16)}`;
    if (get().lastClipboardHash === sha256) {
      return "duplicate";
    }
    const entry: ClipboardEntry = {
      id: crypto.randomUUID(),
      text,
      sha256,
      source,
      timestamp: Date.now(),
    };
    set((state) => ({
      lastClipboardHash: sha256,
      clipboardEntries: [entry, ...state.clipboardEntries].slice(0, 12),
    }));
    return "added";
  },

  clearClipboard: () => set({ clipboardEntries: [], lastClipboardHash: null }),
}));
