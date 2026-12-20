export type DesktopProfileId = "fedora-kinoite" | "ubuntu" | "arch" | "windows" | "macos";

export interface DesktopProfile {
  id: DesktopProfileId;
  name: string;
  phase: "Phase A" | "Phase C" | "Phase D";
  packaging: string;
  gpuBackend: string;
  keychain: string;
  notifications: string;
}

export const DESKTOP_PROFILES: DesktopProfile[] = [
  {
    id: "fedora-kinoite",
    name: "Fedora Kinoite",
    phase: "Phase A",
    packaging: "Flatpak + udev",
    gpuBackend: "VAAPI / Vulkan",
    keychain: "KWallet (kwalletd6)",
    notifications: "XDG Portal / KDE",
  },
  {
    id: "ubuntu",
    name: "Ubuntu 22.04 / 24.04+",
    phase: "Phase C",
    packaging: ".deb / Flatpak",
    gpuBackend: "VAAPI / NVDEC",
    keychain: "GNOME Keyring",
    notifications: "XDG Portal / GNOME",
  },
  {
    id: "arch",
    name: "Arch Linux",
    phase: "Phase C",
    packaging: "PKGBUILD / AUR",
    gpuBackend: "VAAPI / Vulkan",
    keychain: "Secret Service / KWallet",
    notifications: "XDG Portal",
  },
  {
    id: "windows",
    name: "Windows 10 / 11",
    phase: "Phase C",
    packaging: "MSI / winget",
    gpuBackend: "D3D11VA / D3D12",
    keychain: "Credential Manager",
    notifications: "WinRT Toasts",
  },
  {
    id: "macos",
    name: "macOS",
    phase: "Phase D",
    packaging: "Signed .dmg",
    gpuBackend: "VideoToolbox / Metal",
    keychain: "macOS Keychain",
    notifications: "UserNotifications",
  },
];

export function detectHostOsGroup(): "windows" | "macos" | "linux" | "unknown" {
  if (typeof navigator === "undefined") return "unknown";
  const ua = navigator.userAgent.toLowerCase();
  if (ua.includes("win")) return "windows";
  if (ua.includes("mac")) return "macos";
  if (ua.includes("linux")) return "linux";
  return "unknown";
}
