import { useEffect } from "react";
import { Toaster } from "sonner";
import { Surface } from "./surface/Surface";
import { initTheme } from "./lib/theme";

export default function App() {
  useEffect(() => initTheme(), []);

  return (
    <>
      <Surface />
      <Toaster richColors position="bottom-right" closeButton />
    </>
  );
}
