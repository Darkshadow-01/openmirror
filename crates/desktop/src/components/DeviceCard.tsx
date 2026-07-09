import { Smartphone, Tablet, Usb, Wifi, MoreHorizontal } from "lucide-react";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import clsx from "clsx";
import type { Device } from "@/types/device";

interface DeviceCardProps {
  device: Device;
  onConnect: (serial: string) => void;
  onRename?: (serial: string) => void;
  onForget?: (serial: string) => void;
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
  onRename,
  onForget,
}: DeviceCardProps) {
  const Icon = device.platform === "ios" ? Tablet : Smartphone;
  const isIOS = device.platform === "ios";

  return (
    <div className={clsx(
      "card flex items-center gap-4",
      isIOS && device.status === "connected" && "border-blue-500/30"
    )}>
      <div className={clsx(
        "flex h-10 w-10 items-center justify-center rounded-lg",
        isIOS ? "bg-blue-500/10" : "bg-[rgb(var(--color-bg-tertiary))]"
      )}>
        <Icon className={clsx(
          "h-5 w-5",
          isIOS ? "text-blue-500" : "text-[rgb(var(--color-brand))]"
        )} />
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
          <span className="text-xs text-[rgb(var(--color-text-secondary))]">
            {device.transport === "usb" ? (
              <Usb className="inline h-3 w-3" />
            ) : (
              <Wifi className="inline h-3 w-3" />
            )}
            {device.transport.toUpperCase()}
          </span>
          <span className={clsx(
            "badge text-[10px]",
            isIOS ? "bg-blue-500/20 text-blue-400" : "bg-green-500/20 text-green-400"
          )}>
            {isIOS ? "iOS" : "Android"}
          </span>
          {isIOS && (
            <span className="badge bg-yellow-500/20 text-yellow-400 text-[10px]">
              Read-only
            </span>
          )}
          {isIOS && device.status === "connected" && (
            <span className="badge bg-purple-500/20 text-purple-400 text-[10px]">
              Mirror only
            </span>
          )}
        </div>
      </div>

      <div className="flex items-center gap-2">
        {device.status === "available" && (
          <button
            onClick={() => onConnect(device.serial)}
            className={clsx(
              "text-xs px-3 py-1.5",
              isIOS ? "btn-secondary" : "btn-primary"
            )}
          >
            {isIOS ? "Mirror" : "Connect"}
          </button>
        )}
        {device.status === "connected" && (
          <button className="btn-secondary text-xs px-3 py-1.5">
            View
          </button>
        )}

        <DropdownMenu.Root>
          <DropdownMenu.Trigger asChild>
            <button className="btn-ghost p-1.5">
              <MoreHorizontal className="h-4 w-4" />
            </button>
          </DropdownMenu.Trigger>

          <DropdownMenu.Portal>
            <DropdownMenu.Content
              className="min-w-[140px] rounded-md border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg-secondary))] p-1 shadow-lg"
              sideOffset={4}
            >
              {onRename && (
                <DropdownMenu.Item
                  onClick={() => onRename(device.serial)}
                  className="cursor-pointer rounded px-2 py-1.5 text-xs text-[rgb(var(--color-text))] hover:bg-[rgb(var(--color-bg-tertiary))] outline-none"
                >
                  Rename
                </DropdownMenu.Item>
              )}
              {onForget && (
                <DropdownMenu.Item
                  onClick={() => onForget(device.serial)}
                  className="cursor-pointer rounded px-2 py-1.5 text-xs text-red-500 hover:bg-red-50 dark:hover:bg-red-950 outline-none"
                >
                  Forget
                </DropdownMenu.Item>
              )}
            </DropdownMenu.Content>
          </DropdownMenu.Portal>
        </DropdownMenu.Root>
      </div>
    </div>
  );
}
