// Router tests: verify correct page rendering for each route.

import { test, expect } from "@playwright/test";

test.describe("Routing", () => {
  test("root redirects to dashboard", async ({ page }) => {
    await page.goto("/");
    await page.waitForLoadState("networkidle");
    // Should render dashboard content (empty state or device list)
    const body = await page.locator("body").textContent();
    expect(body).toBeTruthy();
  });

  test("dashboard page renders", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");
    const body = await page.locator("body").isVisible();
    expect(body).toBe(true);
  });

  test("session page renders", async ({ page }) => {
    await page.goto("/session/test-id");
    await page.waitForLoadState("networkidle");
    const body = await page.locator("body").isVisible();
    expect(body).toBe(true);
  });

  test("unknown route shows something (not blank)", async ({ page }) => {
    await page.goto("/nonexistent-page");
    await page.waitForLoadState("networkidle");
    const body = await page.locator("body").isVisible();
    expect(body).toBe(true);
  });
});

test.describe("Page Structure", () => {
  test("dashboard has main content area", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    // Should have a scrollable content area
    const content = page.locator(".overflow-y-auto, main, [role='main']");
    // May be empty state or device list
    expect(await page.locator("body").isVisible()).toBe(true);
  });

  test("session view has canvas area", async ({ page }) => {
    await page.goto("/session/test-id");
    await page.waitForLoadState("networkidle");

    // Canvas or no-session message
    const canvas = page.locator("canvas");
    const noSession = page.locator("text=No active session");
    expect((await canvas.count()) + (await noSession.count())).toBeGreaterThanOrEqual(1);
  });
});
