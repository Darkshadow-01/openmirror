import { create } from "zustand";

export type TransferStatus =
  | "hashing"
  | "queued"
  | "awaiting_device"
  | "cancelled"
  | "error";

export interface FileTransferItem {
  id: string;
  name: string;
  size: number;
  sha256: string | null;
  status: TransferStatus;
  note: string | null;
  createdAt: number;
}

interface TransferStore {
  items: FileTransferItem[];
  enqueueFiles: (files: File[], hasLiveSession: boolean) => Promise<void>;
  cancelTransfer: (id: string) => void;
  dismissTransfer: (id: string) => void;
  clearCompleted: () => void;
}

async function computeSha256Hex(file: File): Promise<string> {
  const buf = await file.arrayBuffer();
  const digest = await crypto.subtle.digest("SHA-256", buf);
  return Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

export const useTransferStore = create<TransferStore>((set) => ({
  items: [],

  enqueueFiles: async (files, hasLiveSession) => {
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
          sha256: null,
          status: "hashing" as const,
          note: "Computing SHA-256 digest…",
          createdAt: Date.now(),
        })),
        ...state.items,
      ].slice(0, 8),
    }));

    await Promise.all(
      entries.map(async ({ id, file }) => {
        try {
          const sha256 =
            typeof crypto !== "undefined" && crypto.subtle
              ? await computeSha256Hex(file)
              : null;
          set((state) => ({
            items: state.items.map((item) =>
              item.id === id && item.status !== "cancelled"
                ? {
                    ...item,
                    sha256,
                    status: "awaiting_device",
                    note: hasLiveSession
                      ? "SHA-256 computed locally — file sending is not implemented yet (Phase 2)"
                      : "SHA-256 computed locally — file sending is not implemented yet (Phase 2)",
                  }
                : item,
            ),
          }));
        } catch {
          set((state) => ({
            items: state.items.map((item) =>
              item.id === id
                ? {
                    ...item,
                    status: "error",
                    note: "Could not read file locally",
                  }
                : item,
            ),
          }));
        }
      }),
    );
  },

  cancelTransfer: (id) =>
    set((state) => ({
      items: state.items.map((item) =>
        item.id === id
          ? { ...item, status: "cancelled", note: "Cancelled" }
          : item,
      ),
    })),

  dismissTransfer: (id) =>
    set((state) => ({
      items: state.items.filter((item) => item.id !== id),
    })),

  clearCompleted: () =>
    set((state) => ({
      items: state.items.filter(
        (item) => item.status === "hashing" || item.status === "queued",
      ),
    })),
}));
