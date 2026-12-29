import { create } from "zustand";
import { invoke } from "@/lib/ipc";

export type TransferStatus =
  | "hashing"
  | "queued"
  | "transferring"
  | "paused"
  | "completed"
  | "cancelled"
  | "error";

export type TransferDirection = "outgoing" | "incoming";

export interface FileTransferItem {
  id: string;
  name: string;
  size: number;
  transferred: number;
  sha256: string | null;
  status: TransferStatus;
  note: string | null;
  direction: TransferDirection;
  path: string | null;
  createdAt: number;
}

export interface TransferUpdatePayload {
  id: string;
  name: string;
  size: number;
  transferred: number;
  status: string;
  error: string | null;
  path: string | null;
}

interface TransferStore {
  items: FileTransferItem[];
  enqueueFiles: (files: File[]) => Promise<void>;
  applyTransferUpdate: (payload: TransferUpdatePayload) => void;
  pauseTransfer: (id: string) => void;
  resumeTransfer: (id: string) => void;
  cancelTransfer: (id: string) => void;
  dismissTransfer: (id: string) => void;
  clearCompleted: () => void;
}

async function computeSha256Hex(buffer: ArrayBuffer): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", buffer);
  return Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer);
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

function isTransferStatus(value: string): value is TransferStatus {
  return (
    value === "hashing" ||
    value === "queued" ||
    value === "transferring" ||
    value === "paused" ||
    value === "completed" ||
    value === "cancelled" ||
    value === "error"
  );
}

function statusNote(
  item: Pick<FileTransferItem, "direction" | "size" | "transferred">,
  status: TransferStatus,
  payload: TransferUpdatePayload,
): string | null {
  switch (status) {
    case "transferring": {
      const percent =
        item.size > 0
          ? Math.min(100, Math.round((item.transferred / item.size) * 100))
          : 100;
      return `${item.direction === "incoming" ? "Receiving" : "Sending"} ${percent}%`;
    }
    case "completed":
      return item.direction === "incoming"
        ? payload.path
          ? `Saved to ${payload.path}`
          : "Received · SHA-256 verified"
        : "Sent · SHA-256 verified";
    case "error":
      return payload.error ?? "Transfer failed";
    case "cancelled":
      return "Cancelled";
    case "paused":
      return "Paused";
    case "hashing":
    case "queued":
      return "Queued";
  }
}

export const useTransferStore = create<TransferStore>()((set, get) => ({
  items: [],

  enqueueFiles: async (files) => {
    const entries: { id: string; file: File }[] = files.map((file) => ({
      id: crypto.randomUUID(),
      file,
    }));

    set((state) => ({
      items: [
        ...entries.map(({ id, file }) => ({
          id,
          name: file.name,
          size: file.size,
          transferred: 0,
          sha256: null,
          status: "hashing" as const,
          note: "Computing SHA-256 digest…",
          direction: "outgoing" as const,
          path: null,
          createdAt: Date.now(),
        })),
        ...state.items,
      ].slice(0, 8),
    }));

    await Promise.all(
      entries.map(async ({ id, file }) => {
        try {
          const buffer = await file.arrayBuffer();
          const sha256 =
            typeof crypto !== "undefined" && crypto.subtle
              ? await computeSha256Hex(buffer)
              : null;
          const current = get().items.find((item) => item.id === id);
          if (!current || current.status === "cancelled") return;
          if (!sha256) {
            set((state) => ({
              items: state.items.map((item) =>
                item.id === id
                  ? {
                      ...item,
                      status: "error",
                      note: "SHA-256 is unavailable in this context",
                    }
                  : item,
              ),
            }));
            return;
          }
          set((state) => ({
            items: state.items.map((item) =>
              item.id === id
                ? {
                    ...item,
                    sha256,
                    status: "queued",
                    note: "Queued for encrypted transfer…",
                  }
                : item,
            ),
          }));
          await invoke("send_file", {
            transferId: id,
            fileName: file.name,
            dataBase64: arrayBufferToBase64(buffer),
            sha256,
          });
          // The runtime queues offline and streams progress/completion through
          // transfer:update events; the resolved call only confirms enqueueing.
        } catch (err) {
          const msg = err instanceof Error ? err.message : String(err);
          set((state) => ({
            items: state.items.map((item) => {
              if (item.id !== id) return item;
              if (item.status === "cancelled" || /cancel/i.test(msg)) {
                return { ...item, status: "cancelled", note: "Cancelled" };
              }
              return { ...item, status: "error", note: msg || "Could not send file" };
            }),
          }));
        }
      }),
    );
  },

  applyTransferUpdate: (payload) =>
    set((state) => {
      const status: TransferStatus = isTransferStatus(payload.status)
        ? payload.status
        : "error";
      const existing = state.items.find((item) => item.id === payload.id);
      const direction: TransferDirection =
        existing?.direction ?? (payload.id.startsWith("recv-") ? "incoming" : "outgoing");
      const base: FileTransferItem = existing ?? {
        id: payload.id,
        name: payload.name,
        size: payload.size,
        transferred: 0,
        sha256: null,
        status,
        note: null,
        direction,
        path: null,
        createdAt: Date.now(),
      };
      const next: FileTransferItem = {
        ...base,
        name: payload.name || base.name,
        size: payload.size || base.size,
        transferred: payload.transferred,
        status,
        path: payload.path ?? base.path,
        note: statusNote(
          { ...base, transferred: payload.transferred },
          status,
          payload,
        ),
      };
      if (existing) {
        return {
          items: state.items.map((item) => (item.id === payload.id ? next : item)),
        };
      }
      return { items: [next, ...state.items].slice(0, 8) };
    }),

  pauseTransfer: (id) => {
    const item = get().items.find((entry) => entry.id === id);
    if (!item || (item.status !== "queued" && item.status !== "transferring")) return;
    void invoke("pause_file_transfer", { transferId: id }).catch(() => {});
    set((state) => ({
      items: state.items.map((entry) =>
        entry.id === id ? { ...entry, status: "paused", note: "Paused" } : entry,
      ),
    }));
  },

  resumeTransfer: (id) => {
    const item = get().items.find((entry) => entry.id === id);
    if (!item || item.status !== "paused") return;
    void invoke("resume_file_transfer", { transferId: id }).catch(() => {});
    set((state) => ({
      items: state.items.map((entry) =>
        entry.id === id ? { ...entry, status: "queued", note: "Queued" } : entry,
      ),
    }));
  },

  cancelTransfer: (id) => {
    const item = get().items.find((entry) => entry.id === id);
    if (!item) return;
    if (item.status === "hashing" || item.status === "queued" || item.status === "transferring" || item.status === "paused") {
      void invoke("cancel_file_transfer", { transferId: id }).catch(() => {
        // The transfer may already have completed before cancel arrived.
      });
    }
    set((state) => ({
      items: state.items.map((entry) =>
        entry.id === id
          ? { ...entry, status: "cancelled", note: "Cancelled" }
          : entry,
      ),
    }));
  },

  dismissTransfer: (id) =>
    set((state) => ({
      items: state.items.filter((item) => item.id !== id),
    })),

  clearCompleted: () =>
    set((state) => ({
      items: state.items.filter(
        (item) =>
          item.status === "hashing" ||
          item.status === "queued" ||
          item.status === "transferring" ||
          item.status === "paused",
      ),
    })),
}));
