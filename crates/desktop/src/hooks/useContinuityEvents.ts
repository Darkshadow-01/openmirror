import { useEffect } from "react";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import { invoke } from "@/lib/ipc";
import { useContinuityStore } from "@/stores/continuityStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { useTransferStore, type TransferUpdatePayload } from "@/stores/transferStore";
import type {
  ClipboardRemotePayload,
  NotificationPermissionStatus,
  NotificationReceivedPayload,
  TransportHandoffPayload,
} from "@/types/continuity";

const NOTIFICATION_PERMISSIONS: NotificationPermissionStatus[] = [
  "default",
  "granted",
  "denied",
  "unsupported",
];

/** Subscribes to Phase 2 Tauri backend events only when the corresponding
 *  backend capability flag is enabled. */
export function useContinuityEvents(): void {
  const lan = useSettingsStore((s) => s.capabilities.lan);
  const clipboardSync = useSettingsStore((s) => s.capabilities.clipboardSync);
  const notifications = useSettingsStore((s) => s.capabilities.notifications);
  const fileTransfer = useSettingsStore((s) => s.capabilities.fileTransfer);

  useEffect(() => {
    const cleanups: Array<Promise<() => void>> = [];

    if (lan) {
      cleanups.push(
        listen<TransportHandoffPayload>("transport:handoff", (event) => {
          useContinuityStore.getState().setHandoff(event.payload);
        }),
      );
    }

    if (clipboardSync) {
      cleanups.push(
        listen<ClipboardRemotePayload>("clipboard:remote", async (event) => {
          const settings = useSettingsStore.getState();
          if (!settings.clipboardSync || settings.clipboardPaused) return;
          const text = event.payload?.text;
          if (!text) return;
          const result = await useContinuityStore
            .getState()
            .recordClipboard(text, "remote");
          if (result === "added") {
            try {
              await invoke("write_clipboard_text", { text });
            } catch (err) {
              const message = err instanceof Error ? err.message : String(err);
              toast.error(message || "Could not write to the OS clipboard");
            }
          }
        }),
      );
    }

    if (notifications) {
      void invoke("notification_permission")
        .then((status) => {
          if (
            NOTIFICATION_PERMISSIONS.includes(
              status as NotificationPermissionStatus,
            )
          ) {
            useContinuityStore
              .getState()
              .setNotificationPermission(status as NotificationPermissionStatus);
          }
        })
        .catch(() => {
          useContinuityStore.getState().setNotificationPermission("unsupported");
        });
      cleanups.push(
        listen<NotificationReceivedPayload>("notification:received", (event) => {
          const settings = useSettingsStore.getState();
          if (!settings.notificationMirroring) return;
          const payload = event.payload;
          const store = useContinuityStore.getState();
          store.addNotification({
            id: String(payload.id),
            appName: payload.appName,
            title: payload.title,
            body: payload.body,
            timestamp: payload.timestamp,
            supportsQuickReply: payload.supportsQuickReply,
          });
          if (store.notificationPermission === "granted") {
            // shortcut: native notifications have no OS quick-reply action;
            // replies stay in the in-app reply field over LAN.
            void invoke("show_native_notification", {
              appName: payload.appName,
              title: payload.title,
              body: payload.body,
            }).catch((err) => {
              const message = err instanceof Error ? err.message : String(err);
              console.warn("show_native_notification failed:", message);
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
