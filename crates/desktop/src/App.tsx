import { useEffect } from "react";
import { Toaster } from "sonner";
import { Surface } from "./surface/Surface";
import { initTheme } from "./lib/theme";
import { useSettingsStore } from "./stores/settingsStore";

export default function App() {
  useEffect(() => {
    void useSettingsStore.getState().hydrate();
    return initTheme();
  }, []);

  return (
    <>
      <Surface />
      <Toaster richColors position="bottom-right" closeButton />
    </>
  );
}
