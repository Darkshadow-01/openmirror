import { useLocation } from "react-router-dom";
import { Sun, Moon } from "lucide-react";
import { useSettingsStore } from "@/stores/settingsStore";

const pageTitles: Record<string, string> = {
  "/dashboard": "Dashboard",
  "/devices": "Devices",
  "/sessions": "Sessions",
  "/settings": "Settings",
};

export function Topbar() {
  const location = useLocation();
  const { theme, setTheme } = useSettingsStore();

  const title = pageTitles[location.pathname] ?? "OpenMirror";

  const cycleTheme = () => {
    const modes = ["system", "light", "dark"] as const;
    const idx = modes.indexOf(theme);
    setTheme(modes[(idx + 1) % modes.length]);
  };

  return (
    <header className="flex h-12 items-center justify-between border-b border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg-secondary))] px-4">
      <h1 className="text-sm font-semibold">{title}</h1>

      <div className="flex items-center gap-2">
        <button
          onClick={cycleTheme}
          className="btn-ghost p-1.5"
          title={`Theme: ${theme}`}
        >
          {theme === "dark" ? (
            <Moon className="h-4 w-4" />
          ) : (
            <Sun className="h-4 w-4" />
          )}
        </button>
      </div>
    </header>
  );
}
