import { FileUp, Pause, Play, X, Trash2 } from "lucide-react";
import { useTransferStore } from "@/stores/transferStore";

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function isActive(status: string): boolean {
  return (
    status === "hashing" ||
    status === "queued" ||
    status === "transferring" ||
    status === "paused"
  );
}

export function TransferTray() {
  const items = useTransferStore((s) => s.items);
  const pauseTransfer = useTransferStore((s) => s.pauseTransfer);
  const resumeTransfer = useTransferStore((s) => s.resumeTransfer);
  const cancelTransfer = useTransferStore((s) => s.cancelTransfer);
  const dismissTransfer = useTransferStore((s) => s.dismissTransfer);
  const clearCompleted = useTransferStore((s) => s.clearCompleted);

  if (items.length === 0) return null;

  const hasClearable = items.some((item) => !isActive(item.status));

  return (
    <aside
      aria-label="File transfers"
      className="glass-popover pointer-events-auto absolute bottom-4 left-4 z-[44] w-[300px] max-w-[calc(100vw_-_2rem)] rounded-2xl p-3 animate-slide-up"
    >
      <div className="mb-2 flex items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 text-xs font-semibold text-[rgb(var(--color-text))]">
          <FileUp className="h-3.5 w-3.5 text-[rgb(var(--color-brand))]" aria-hidden="true" />
          <span>File transfers</span>
        </div>
        {hasClearable && (
          <button
            type="button"
            onClick={clearCompleted}
            aria-label="Clear finished transfers"
            className="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]"
          >
            <Trash2 className="h-3 w-3" aria-hidden="true" />
            <span>Clear</span>
          </button>
        )}
      </div>

      <ul className="space-y-2">
        {items.slice(0, 4).map((item) => {
          const active = isActive(item.status);
          const percent =
            item.size > 0
              ? Math.min(100, Math.round((item.transferred / item.size) * 100))
              : item.status === "completed"
                ? 100
                : 0;
          return (
            <li
              key={item.id}
              data-transfer-id={item.id}
              data-transfer-status={item.status}
              className="rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-2.5 py-2"
            >
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <p className="truncate text-xs font-medium text-[rgb(var(--color-text))]">
                    {item.name}
                  </p>
                  <p className="mt-0.5 text-[11px] text-[rgb(var(--color-text-secondary))] tabular-nums">
                    {formatBytes(item.size)}
                    {item.sha256 ? ` · ${item.sha256.slice(0, 8)}…` : ""}
                  </p>
                </div>
                <div className="flex items-center gap-1">
                  {(item.status === "queued" || item.status === "transferring") && (
                    <button
                      type="button"
                      onClick={() => pauseTransfer(item.id)}
                      aria-label={`Pause ${item.name}`}
                      className="rounded-md p-0.5 text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]"
                    >
                      <Pause className="h-3.5 w-3.5" aria-hidden="true" />
                    </button>
                  )}
                  {item.status === "paused" && (
                    <button
                      type="button"
                      onClick={() => resumeTransfer(item.id)}
                      aria-label={`Resume ${item.name}`}
                      className="rounded-md p-0.5 text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]"
                    >
                      <Play className="h-3.5 w-3.5" aria-hidden="true" />
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() =>
                      active ? cancelTransfer(item.id) : dismissTransfer(item.id)
                    }
                    aria-label={
                      active ? `Cancel ${item.name}` : `Dismiss ${item.name}`
                    }
                    className="rounded-md p-0.5 text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]"
                  >
                    <X className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
                </div>
              </div>
              {(active || item.status === "completed") && (
                <div
                  role="progressbar"
                  aria-label={`${item.name} transfer progress`}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={percent}
                  className="mt-1.5 h-1 w-full overflow-hidden rounded-full bg-[rgb(var(--color-border))]"
                >
                  <div
                    className="h-full rounded-full bg-[rgb(var(--color-brand))] transition-[width]"
                    style={{ width: `${percent}%` }}
                  />
                </div>
              )}
              {item.note && (
                <p className="mt-1 break-words text-[11px] text-[rgb(var(--color-text-secondary))]">
                  {item.note}
                </p>
              )}
            </li>
          );
        })}
      </ul>
    </aside>
  );
}
