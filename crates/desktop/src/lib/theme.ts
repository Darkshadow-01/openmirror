import { useSettingsStore } from "@/stores/settingsStore";
import type { ThemeMode } from "@/types/settings";

function getSystemTheme(): "light" | "dark" {
  if (typeof window === "undefined") return "light";
  return window.matchMedia("(prefers-color-scheme: dark)").matches
    ? "dark"
    : "light";
}

function resolveTheme(mode: ThemeMode): "light" | "dark" {
  if (mode === "system") return getSystemTheme();
  return mode;
}

export function applyTheme() {
  const mode = useSettingsStore.getState().theme;
  const resolved = resolveTheme(mode);

  const root = document.documentElement;
  root.classList.toggle("dark", resolved === "dark");

  const meta = document.querySelector('meta[name="theme-color"]');
  if (meta) {
    meta.setAttribute(
      "content",
      resolved === "dark" ? "#0f172a" : "#ffffff",
    );
  }
}

export function initTheme() {
  applyTheme();
  useSettingsStore.subscribe(() => applyTheme());
  window
    .matchMedia("(prefers-color-scheme: dark)")
    .addEventListener("change", applyTheme);
}
