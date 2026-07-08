import { Smartphone, Usb, Wifi } from "lucide-react";

interface EmptyStateProps {
  title?: string;
  description?: string;
  action?: { label: string; onClick: () => void };
}

export function EmptyState({
  title = "No devices connected",
  description = "Plug in a device via USB or enable WiFi discovery to find devices on your network.",
  action,
}: EmptyStateProps) {
  return (
    <div className="flex flex-col items-center justify-center py-16 text-center">
      <div className="mb-4 flex gap-3 text-[rgb(var(--color-text-secondary))]">
        <Usb className="h-8 w-8" />
        <Smartphone className="h-8 w-8" />
        <Wifi className="h-8 w-8" />
      </div>
      <h3 className="mb-2 text-sm font-medium">{title}</h3>
      <p className="mb-6 max-w-sm text-xs text-[rgb(var(--color-text-secondary))]">
        {description}
      </p>
      {action && (
        <button onClick={action.onClick} className="btn-primary">
          {action.label}
        </button>
      )}
    </div>
  );
}
