import { Smartphone, Usb, Wifi, MonitorOff, WifiOff, AlertCircle } from "lucide-react";

interface EmptyStateProps {
  variant?: "devices" | "sessions" | "connection-failed" | "no-wifi";
  title?: string;
  description?: string;
  action?: { label: string; onClick: () => void };
}

const variants = {
  devices: {
    icon: Smartphone,
    title: "No devices connected",
    description: "Plug in a device via USB or enable WiFi discovery to find devices on your network.",
    color: "text-blue-500",
  },
  sessions: {
    icon: MonitorOff,
    title: "No sessions yet",
    description: "Connect to a device to start mirroring your screen.",
    color: "text-purple-500",
  },
  "connection-failed": {
    icon: AlertCircle,
    title: "Connection failed",
    description: "Could not connect to the device. Check that USB debugging is enabled and try again.",
    color: "text-red-500",
  },
  "no-wifi": {
    icon: WifiOff,
    title: "No WiFi devices found",
    description: "Make sure your device is on the same network and has the companion app running.",
    color: "text-yellow-500",
  },
};

export function EmptyState({
  variant = "devices",
  title,
  description,
  action,
}: EmptyStateProps) {
  const config = variants[variant];
  const Icon = config.icon;

  return (
    <div className="flex flex-col items-center justify-center py-16 text-center">
      <div className="mb-6 flex h-20 w-20 items-center justify-center rounded-full bg-[rgb(var(--color-bg-tertiary))]">
        <Icon className={`h-10 w-10 ${config.color}`} />
      </div>
      <h3 className="mb-2 text-sm font-medium">{title || config.title}</h3>
      <p className="mb-6 max-w-sm text-xs text-[rgb(var(--color-text-secondary))]">
        {description || config.description}
      </p>
      {action && (
        <button onClick={action.onClick} className="btn-primary">
          {action.label}
        </button>
      )}
    </div>
  );
}
