import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import path from "path";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig(async () => ({
  plugins: [react()],
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
    },
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    // TEMP — Track C walking skeleton: enforce tauri.conf's connect-src on the
    // dev server (vite) so the frame: probe proves the CSP entry under a REAL
    // enforced policy. script-src gains 'unsafe-inline' (vite's injected
    // react-refresh preamble — prod codegen NONCES inline scripts instead) and
    // connect-src gains ws://localhost:1420 (HMR). REMOVE after the run.
    headers: {
      "Content-Security-Policy":
        "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost frame: http://frame.localhost ws://localhost:1420; font-src 'self' data:",
    },
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
}));
