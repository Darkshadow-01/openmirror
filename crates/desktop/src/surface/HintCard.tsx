import { Smartphone, Lock } from "lucide-react";
import { useDeviceStore } from "@/stores/deviceStore";

/** Pre-connect idle state (S1) and connecting flip (S3) rendered directly on
 *  the floating phone's dark glass silhouette. No fake home-screen icons, mock
 *  clocks, or simulated device content. */
interface HintCardProps {
  /** S3: forward_port in flight (or first connect, pre-frame). */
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
      className="phone-idle-glass absolute inset-0 z-10 flex flex-col items-center justify-between overflow-hidden px-6 pb-8 pt-4 text-center text-[#f7f4ef]"
    >
      {/* Subtle sculptural ribbon sheen echoing the outer stage wallpaper */}
      <svg
        aria-hidden="true"
        viewBox="0 0 360 780"
        preserveAspectRatio="xMidYMid slice"
        className="pointer-events-none absolute inset-0 h-full w-full opacity-55"
      >
        <defs>
          <linearGradient id="om-phone-wave" x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor="#f3dec2" stopOpacity="0.34" />
            <stop offset="55%" stopColor="#9e8264" stopOpacity="0.14" />
            <stop offset="100%" stopColor="#1e222b" stopOpacity="0.06" />
          </linearGradient>
          <linearGradient id="om-phone-rim" x1="0%" y1="100%" x2="100%" y2="0%">
            <stop offset="0%" stopColor="#fff4e3" stopOpacity="0" />
            <stop offset="50%" stopColor="#f0dcc0" stopOpacity="0.38" />
            <stop offset="100%" stopColor="#ffffff" stopOpacity="0" />
          </linearGradient>
        </defs>
        <path
          d="M -40 430 C 90 290, 230 245, 420 315 L 420 -20 L -40 -20 Z"
          fill="url(#om-phone-wave)"
        />
        <path
          d="M -20 430 C 105 295, 235 252, 410 318"
          fill="none"
          stroke="url(#om-phone-rim)"
          strokeWidth="1.5"
        />
        <path
          d="M -40 690 C 90 560, 225 495, 420 515"
          fill="none"
          stroke="url(#om-phone-rim)"
          strokeWidth="1.2"
          opacity="0.7"
        />
      </svg>

      {/* Subtle speaker/camera cutout silhouette — only shown while disconnected */}
      <div
        aria-hidden="true"
        className="relative z-10 h-[20px] w-[72px] rounded-full bg-black/85 shadow-[inset_0_0_0_1px_rgba(255,255,255,0.08)]"
      />

      {/* Centered calm pairing prompt */}
      <div className="relative z-10 flex w-full max-w-[228px] flex-col items-center">
        {connecting ? (
          <div
            className="spinner mb-5 h-7 w-7 text-[#e6c49a]"
            aria-hidden="true"
          />
        ) : (
          <div
            className="mb-5 grid h-14 w-14 place-items-center rounded-2xl border border-[#f5e7d3]/20 bg-white/[0.06] text-[#ebd1b0] shadow-[inset_0_1px_0_rgba(255,255,255,0.16)] backdrop-blur-md"
            aria-hidden="true"
          >
            <Smartphone className="h-6 w-6" strokeWidth={1.6} />
          </div>
        )}

        <h2 className="text-[19px] font-semibold leading-tight tracking-[-0.02em] text-[#faf7f2]">
          {connecting ? "Connecting…" : "Plug in a device"}
        </h2>

        {connecting && (
          <p role="status" className="sr-only">
            Connecting… Approve the pairing on your device.
          </p>
        )}

        <p className="mt-2.5 text-[12.5px] leading-relaxed text-[#e5ddd2]/85">
          {connecting
            ? "Approve the pairing on your device."
            : error
              ? `ADB error: ${error}`
              : "Connect an Android device via USB with debugging enabled."}
        </p>

        {!connecting && (
          <button
            type="button"
            onClick={onConnectClick}
            className="mt-6 w-full rounded-full bg-[#e3bf94] px-5 py-2.5 text-[13px] font-semibold text-[#18130e] shadow-[0_10px_28px_rgba(0,0,0,0.34),inset_0_1px_0_rgba(255,255,255,0.45)] transition-colors hover:bg-[#edd0ab] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#f2d9b8] focus-visible:ring-offset-2 focus-visible:ring-offset-[#1a1613] active:scale-[0.98]"
          >
            Connect
          </button>
        )}
      </div>

      {/* Quiet bottom encryption note directly on glass */}
      <div className="relative z-10 flex flex-col items-center gap-3">
        <p className="inline-flex items-center gap-1.5 text-[11px] font-medium tracking-[0.02em] text-[#ddd3c6]/75">
          <Lock className="h-3 w-3" aria-hidden="true" />
          <span>End-to-end encrypted · USB</span>
        </p>
        <div
          aria-hidden="true"
          className="h-[4px] w-[92px] rounded-full bg-white/30"
        />
      </div>
    </div>
  );
}
