import { Smartphone } from "lucide-react";
import { useDeviceStore } from "@/stores/deviceStore";

/** §3.1 pre-connect hint (S1) + connecting flip (S3), rendered INSIDE the
 *  device frame. Copy is spec-fixed (design/redesign-spec.md §3.1); the
 *  ADB-error variant reuses the old EmptyState error text verbatim. */
interface HintCardProps {
  /** S3: forward_port/connect_wifi in flight (or first connect, pre-frame). */
  connecting: boolean;
  /** Primary button → Connect picker popover (S1 → S2). */
  onConnectClick: () => void;
}

export function HintCard({ connecting, onConnectClick }: HintCardProps) {
  const error = useDeviceStore((s) => s.error);

  return (
    <div
      data-hint
      data-conn={connecting ? "connecting" : "off"}
      className="absolute inset-0 z-10 flex flex-col items-center justify-center bg-[rgb(var(--mirror-backdrop))]/85 px-4 backdrop-blur-[9px]"
    >
      <div className="w-full max-w-[238px] rounded-3xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg-secondary))] px-5 py-6 text-center shadow-lg">
        {connecting ? (
          <div className="spinner mx-auto mb-3.5 h-[22px] w-[22px]" aria-hidden="true" />
        ) : (
          <div
            className="mx-auto mb-3.5 grid h-[46px] w-[46px] place-items-center rounded-full border border-[rgb(var(--color-brand))]/40 bg-[rgb(var(--color-brand))]/10 text-[rgb(var(--color-brand))]"
            aria-hidden="true"
          >
            <Smartphone className="h-[22px] w-[22px]" />
          </div>
        )}
        <h2 className="text-base font-semibold leading-tight">
          {connecting ? "Connecting…" : "Plug in a device"}
        </h2>
        {/* (q) a11y #5 — the S1→S3 flip swapped the heading and body with no
            announcement, so a screen-reader user got silence at the exact
            moment pairing needs a response. Transient live region: it speaks
            once on entry and is removed on the S5/S8 swap, so it can't become
            a second persistent voice alongside the sr-only announcer. */}
        {connecting && (
          <p role="status" className="sr-only">
            Connecting… Approve the pairing on your device.
          </p>
        )}
        <p className="mt-1.5 text-xs leading-relaxed text-[rgb(var(--color-text-secondary))]">
          {connecting
            ? "Approve the pairing on your device."
            : error
              ? `ADB error: ${error}`
              : "USB or the same Wi-Fi network. Pairing stays between the two of them."}
        </p>
        {!connecting && (
          <button type="button" onClick={onConnectClick} className="btn-primary mt-4 w-full">
            Connect
          </button>
        )}
      </div>
    </div>
  );
}
