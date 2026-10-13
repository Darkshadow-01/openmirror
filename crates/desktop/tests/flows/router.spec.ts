// Surface tests (redesign §1): there is NO router anymore — every URL
// renders the same single Surface (dock + device frame + hint/session).
// These replace the retired router.spec.ts route table: the contract is
// "any path boots the surface", not "path X renders page Y".

import { test, expect } from "@playwright/test";
import { installTauriMock } from "../support/tauri-mock";

test.describe("Single surface (no router)", () => {
  test("root renders the surface shell: dock + device frame + hint card", async ({
    page,
  }) => {
    await installTauriMock(page, "fit", { noDevices: true });
    await page.goto("/");
    await expect(page.locator('[role="toolbar"]')).toBeVisible({ timeout: 10000 });
    await expect(page.locator(".device-frame")).toBeVisible();
    await expect(page.locator("text=Plug in a device")).toBeVisible();
  });

  test("any path renders the same surface (deep links degrade to S1)", async ({
    page,
  }) => {
    await installTauriMock(page, "fit", { noDevices: true });
    await page.goto("/nonexistent-page");
    await expect(page.locator('[role="toolbar"]')).toBeVisible({ timeout: 10000 });
    await expect(page.locator(".device-frame")).toBeVisible();
  });

  test("the connect pill is the S1→S2 entry (popover, not a route)", async ({
    page,
  }) => {
    await installTauriMock(page, "fit", { noDevices: true });
    await page.goto("/");
    await page.locator('[data-key="connect"]').click();
    await expect(
      page.locator('[role="dialog"][aria-label="Connect a device"]'),
    ).toBeVisible();
    // Esc → S1 (popover closes, surface unchanged — no navigation).
    await page.keyboard.press("Escape");
    await expect(
      page.locator('[role="dialog"][aria-label="Connect a device"]'),
    ).toBeHidden();
    await expect(page.locator('[role="toolbar"]')).toBeVisible();
  });
});
