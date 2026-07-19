import { useCallback } from "react";
import { useSessionStore } from "@/stores/sessionStore";
import type { SessionState } from "@/types/session";

export function useSession() {
  const {
    activeSession,
    recentSessions,
    setActiveSession,
    updateSession,
    addRecentSession,
  } = useSessionStore();

  const connect = useCallback(
    (deviceSerial: string, deviceName: string, transport: "usb" | "wifi") => {
      setActiveSession({
        id: crypto.randomUUID(),
        deviceSerial,
        deviceName,
        platform: "android",
        transport,
        startedAt: Date.now(),
        state: "connecting",
        bytesReceived: 0,
        framesReceived: 0,
        latencyMs: null,
        fingerprint: null,
        encryption: "none",
        sasVerified: false,
      });
    },
    [setActiveSession],
  );

  const disconnect = useCallback(() => {
    if (activeSession) {
      const s = { ...activeSession, state: "disconnected" as SessionState };
      updateSession({ state: "disconnected" });
      addRecentSession(s);
    }
    setActiveSession(null);
  }, [activeSession, updateSession, addRecentSession, setActiveSession]);

  return {
    activeSession,
    recentSessions,
    connect,
    disconnect,
    updateSession,
  };
}
