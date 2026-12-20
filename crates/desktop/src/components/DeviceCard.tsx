import { Smartphone, Usb, Wifi } from "lucide-react";
import clsx from "clsx";
import type { Device } from "@/types/device";

interface DeviceCardProps {
  device: Device;
  onConnect: (serial: string) => void;
  /** S3 (redesign-spec §1.2): a connect attempt for THIS device is in
   *  flight — the row swaps its Connect button for a spinner. */
  connecting?: boolean;
}

const statusColors: Record<string, string> = {
  available: "bg-green-500",
  connecting: "bg-yellow-500",
  connected: "bg-blue-500",
  error: "bg-red-500",
};

const statusLabels: Record<string, string> = {
  available: "Available",
  connecting: "Connecting...",
  connected: "Connected",
  error: "Error",
};

export function DeviceCard({
  device,
  onConnect,
  connecting,
}: DeviceCardProps) {
  return (
    <div className="card flex items-center gap-4">
      <div className="flex h-10 w-10 items-center justify-center rounded-lg bg-[rgb(var(--color-bg-tertiary))]">
        <Smartphone className="h-5 w-5 text-[rgb(var(--color-brand))]" />
      </div>

      <div className="flex-1 min-w-0">
        <div className="flex items-center gap-2">
          <span className="text-sm font-medium truncate">
            {device.displayName || device.serial}
          </span>
          {device.model && (
            <span className="text-xs text-[rgb(var(--color-text-secondary))] truncate">
              {device.model}
            </span>
          )}
        </div>
        <div className="mt-0.5 flex items-center gap-2">
          <span className={clsx("inline-block h-1.5 w-1.5 rounded-full", statusColors[device.status])} />
          <span className="text-xs text-[rgb(var(--color-text-secondary))]">
            {statusLabels[device.status]}
          </span>
          <span className="inline-flex items-center gap-1 text-xs text-[rgb(var(--color-text-secondary))]">
            {device.transport === "lan" ? (
              <Wifi className="inline h-3 w-3" />
            ) : (
              <Usb className="inline h-3 w-3" />
            )}
            {device.transport.toUpperCase()}
          </span>
          <span className="badge bg-green-500/20 text-green-800 dark:text-green-400 text-[10px]">
            {device.platform === "ios" ? "iOS" : "Android"}
          </span>
        </div>
      </div>

      <div className="flex items-center gap-2">
        {connecting && (
          <span
            className="spinner h-4 w-4"
            role="status"
            aria-label="Connecting"
          />
        )}
        {!connecting && device.status === "available" && (
          <button
            onClick={() => onConnect(device.serial)}
            className="text-xs px-3 py-1.5 btn-primary"
          >
            Connect
          </button>
        )}
        {device.status === "connected" && (
          <button className="btn-secondary text-xs px-3 py-1.5">
            View
          </button>
        )}
      </div>
    </div>
  );
}
