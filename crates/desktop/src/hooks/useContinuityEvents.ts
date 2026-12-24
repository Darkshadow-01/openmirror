import { useEffect } from "react";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import { useContinuityStore } from "@/stores/continuityStore";
import { useSessionStore } from "@/stores/sessionStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { useTransferStore, type TransferUpdatePayload } from "@/stores/transferStore";
import type {
  NotificationReceivedPayload,
  RemoteClipboardPayload,
  TransportHandoffEvent,
} from "@/types/continuity";

/** Subscribes to Phase 2 Tauri backend events only when the corresponding
 *  backend capability flag is enabled. No listeners are registered on the
 *  current USB-only build. */
export function useContinuityEvents(): void {
  const lan = useSettingsStore((s) => s.capabilities.lan);
  const clipboardSync = useSettingsStore((s) => s.capabilities.clipboardSync);
  const notifications = useSettingsStore((s) => s.capabilities.notifications);
  const fileTransfer = useSettingsStore((s) => s.capabilities.fileTransfer);

  useEffect(() => {
    const cleanups: Array<Promise<() => void>> = [];

    if (lan) {
      cleanups.push(
        listen<TransportHandoffEvent>("transport:handoff", (event) => {
          const payload = event.payload;
          if (!payload) return;
          useContinuityStore.getState().setHandoff(payload);
          const sessions = useSessionStore.getState();
          if (!sessions.activeSession) return;
          if (payload.handoff === "idle") {
            // No transport carries the mirror any more: surface it promptly
            // instead of leaving a live badge on a dead session.
            if (sessions.activeSession.state !== "disconnected") {
              sessions.updateSession({ state: "disconnected" });
            }
          } else if (payload.transport === "usb" || payload.transport === "lan") {
            sessions.updateSession({ transport: payload.transport });
          }
        }),
      );
    }

    if (clipboardSync) {
      cleanups.push(
        listen<RemoteClipboardPayload>("clipboard:remote", async (event) => {
          const settings = useSettingsStore.getState();
          if (!settings.clipboardSync || settings.clipboardPaused) return;
          const text = event.payload?.text;
          if (!text) return;
          const result = await useContinuityStore
            .getState()
            .recordClipboard(text, "remote");
          if (result === "added" && typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
            try {
              await navigator.clipboard.writeText(text);
            } catch {
              // Clipboard write requires focused document / permission.
            }
          }
        }),
      );
    }

    if (notifications) {
      cleanups.push(
        listen<NotificationReceivedPayload>("notification:received", (event) => {
          const settings = useSettingsStore.getState();
          if (!settings.notificationMirroring) return;
          const payload = event.payload;
          useContinuityStore.getState().addNotification({
            id: String(payload.id),
            appName: payload.appName,
            title: payload.title,
            body: payload.body,
            timestamp: payload.timestamp,
            supportsQuickReply: payload.supportsQuickReply,
          });
          if (
            typeof Notification !== "undefined" &&
            Notification.permission === "granted"
          ) {
            new Notification(`${payload.appName}: ${payload.title}`, {
              body: payload.body,
            });
          }
        }),
      );
    }

    if (fileTransfer) {
      cleanups.push(
        listen<TransferUpdatePayload>("transfer:update", (event) => {
          const payload = event.payload;
          if (!payload?.id) return;
          useTransferStore.getState().applyTransferUpdate(payload);
          if (payload.status === "error" && payload.error) {
            toast.error(`File transfer failed: ${payload.error}`);
          }
        }),
      );
    }

    return () => {
      for (const p of cleanups) {
        void p.then((unlisten) => unlisten());
      }
    };
  }, [lan, clipboardSync, notifications, fileTransfer]);
}
