/**
 * Sculptural flowing silk-ribbon wallpaper behind the floating device frame.
 * Pure inline SVG so it stays razor-sharp at any display scale with zero
 * network/bundle image failures, and adapts cleanly to light and dark themes.
 */
export function StageBackdrop() {
  return (
    <div
      aria-hidden="true"
      className="mirror-stage pointer-events-none absolute inset-0 overflow-hidden select-none"
    >
      <svg
        viewBox="0 0 1440 900"
        preserveAspectRatio="xMidYMid slice"
        className="h-full w-full opacity-95"
      >
        <defs>
          <linearGradient id="om-ribbon-warm" x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor="#fdf8ef" stopOpacity="0.62" />
            <stop offset="46%" stopColor="#d4be9f" stopOpacity="0.44" />
            <stop offset="100%" stopColor="#6f6052" stopOpacity="0.16" />
          </linearGradient>
          <linearGradient id="om-ribbon-champagne" x1="15%" y1="100%" x2="85%" y2="0%">
            <stop offset="0%" stopColor="#b89872" stopOpacity="0.34" />
            <stop offset="52%" stopColor="#f3e6d3" stopOpacity="0.52" />
            <stop offset="100%" stopColor="#7a6d62" stopOpacity="0.08" />
          </linearGradient>
          <linearGradient id="om-ribbon-slate" x1="100%" y1="10%" x2="0%" y2="95%">
            <stop offset="0%" stopColor="#4c5261" stopOpacity="0.34" />
            <stop offset="55%" stopColor="#8c8a91" stopOpacity="0.22" />
            <stop offset="100%" stopColor="#26211d" stopOpacity="0.44" />
          </linearGradient>
          <linearGradient id="om-rim-highlight" x1="0%" y1="0%" x2="100%" y2="20%">
            <stop offset="0%" stopColor="#fffaf0" stopOpacity="0.55" />
            <stop offset="50%" stopColor="#e8d8c0" stopOpacity="0.24" />
            <stop offset="100%" stopColor="#ffffff" stopOpacity="0" />
          </linearGradient>
          <filter id="om-soft" x="-12%" y="-12%" width="124%" height="124%">
            <feGaussianBlur stdDeviation="20" />
          </filter>
        </defs>

        {/* Deep sweeping shadow ribbon anchoring the bottom-right corner */}
        <path
          d="M 520 960 C 660 660, 1020 510, 1520 420 L 1520 960 Z"
          fill="url(#om-ribbon-slate)"
        />

        {/* Broad warm champagne fold sweeping diagonally from top-left to mid-right */}
        <path
          d="M -120 740 C 160 440, 560 320, 1040 430 C 1220 472, 1380 410, 1520 260 L 1520 -80 L -120 -80 Z"
          fill="url(#om-ribbon-warm)"
        />

        {/* Secondary sculptural wave cutting gracefully across the lower half */}
        <path
          d="M -100 940 C 180 680, 520 620, 860 760 C 1100 860, 1320 760, 1520 560 L 1520 940 Z"
          fill="url(#om-ribbon-champagne)"
          filter="url(#om-soft)"
        />

        {/* Crisp specular fold ridge (left sweep) */}
        <path
          d="M -60 610 C 210 385, 515 268, 865 278 C 1030 282, 1180 220, 1300 95"
          fill="none"
          stroke="url(#om-rim-highlight)"
          strokeWidth="3.5"
        />

        {/* Delicate secondary specular arc (right sweep) */}
        <path
          d="M 190 940 C 440 700, 745 555, 1105 510 C 1255 492, 1375 445, 1480 375"
          fill="none"
          stroke="url(#om-rim-highlight)"
          strokeWidth="2.5"
          opacity="0.72"
        />

        {/* Subtle arched horizon curve evoking brushed metallic contours */}
        <path
          d="M 380 -60 C 660 220, 960 250, 1360 120"
          fill="none"
          stroke="url(#om-rim-highlight)"
          strokeWidth="1.5"
          opacity="0.48"
        />
      </svg>

      {/* Soft dark-mode veil so dark theme retains deep obsidian calm without harsh glare */}
      <div className="absolute inset-0 bg-black/0 transition-colors duration-300 dark:bg-[#0d0b0a]/60" />
    </div>
  );
}
