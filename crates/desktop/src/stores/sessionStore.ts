import { create } from "zustand";
import type { EncryptionState, Session } from "@/types/session";

export interface RenderMetrics {
  render_us?: number;
  latency_ms?: number;
  decode_us?: number;
  queue_depth?: number;
  dropped_frames?: number;
  fps?: number;
  width?: number;
  height?: number;
}

interface SessionStore {
  activeSession: Session | null;
  recentSessions: Session[];
  metrics: RenderMetrics | null;
  /** Device-reported audio capture availability for the active USB session
   *  (ticket #87). `null` = not reported yet; `false` = honestly unavailable. */
  deviceAudioAvailable: boolean | null;
  showSecurityPanel: boolean;
  setActiveSession: (session: Session | null) => void;
  updateSession: (updates: Partial<Session>) => void;
  addRecentSession: (session: Session) => void;
  clearRecentSessions: () => void;
  updateMetrics: (metrics: RenderMetrics) => void;
  setFingerprint: (fp: string) => void;
  setEncryption: (state: EncryptionState) => void;
  setSasVerified: (verified: boolean) => void;
  setDeviceAudioAvailable: (available: boolean | null) => void;
  toggleSecurityPanel: () => void;
}

export const useSessionStore = create<SessionStore>((set) => ({
  activeSession: null,
  recentSessions: [],
  metrics: null,
  deviceAudioAvailable: null,
  showSecurityPanel: false,
  setActiveSession: (session) => set({ activeSession: session }),
  updateSession: (updates) =>
    set((state) => ({
      activeSession: state.activeSession
        ? { ...state.activeSession, ...updates }
        : null,
    })),
  addRecentSession: (session) =>
    set((state) => ({
      recentSessions: [session, ...state.recentSessions].slice(0, 20),
    })),
  clearRecentSessions: () => set({ recentSessions: [] }),
  updateMetrics: (metrics) =>
    set((state) => {
      if (!state.activeSession) return {};
      const latencyMs = metrics.latency_ms ?? (metrics.render_us
        ? Math.round(metrics.render_us / 1000)
        : state.activeSession.latencyMs);
      return {
        metrics,
        activeSession: {
          ...state.activeSession,
          latencyMs,
          framesReceived: metrics.fps ?? state.activeSession.framesReceived,
        },
      };
    }),
  setFingerprint: (fingerprint) =>
    set((state) => ({
      activeSession: state.activeSession
        ? {
            ...state.activeSession,
            fingerprint,
            encryption: "established" as EncryptionState,
            // A fresh handshake SAS needs fresh user confirmation.
            sasVerified: false,
          }
        : null,
    })),
  setEncryption: (encryption) =>
    set((state) => ({
      activeSession: state.activeSession
        ? { ...state.activeSession, encryption }
        : null,
    })),
  setSasVerified: (sasVerified) =>
    set((state) => ({
      activeSession: state.activeSession
        ? { ...state.activeSession, sasVerified }
        : null,
    })),
  setDeviceAudioAvailable: (deviceAudioAvailable) => set({ deviceAudioAvailable }),
  toggleSecurityPanel: () =>
    set((state) => ({ showSecurityPanel: !state.showSecurityPanel })),
}));
