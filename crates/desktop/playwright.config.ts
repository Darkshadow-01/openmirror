import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./tests",
  timeout: 30_000,
  retries: 1,
  use: {
    baseURL: "http://localhost:3000",
    screenshot: "only-on-failure",
    trace: "on-first-retry",
  },
  // `list` for readable local/CI output, `html` so the CI failure-upload
  // step always has a real playwright-report/ directory to publish.
  reporter: [["list"], ["html", { open: "never" }]],
  // Self-contained: Playwright boots vite itself, so `npx playwright test`
  // works from a cold checkout with no manual `npm run dev` (locally we keep
  // reusing an already-running dev server; CI has none, so it always starts).
  webServer: {
    command: "npm run dev",
    url: "http://localhost:3000",
    reuseExistingServer: !process.env.CI,
    timeout: 60_000,
  },
  projects: [
    {
      name: "chromium",
      use: { browserName: "chromium" },
    },
  ],
});
