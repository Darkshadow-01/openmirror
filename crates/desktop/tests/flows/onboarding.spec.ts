// Redesign §1 S0 + §5 — coverage that did not exist before the single-surface
// collapse (CR r3 🟡7): the first-launch welcome overlay and the iOS setup
// guide overlay. Both are overlays on the Surface now, not routes, so nothing
// else in the suite exercises them.
//
// §5 pins TWO sanctioned entries into the guide (connect popover empty state ·
// Settings → Devices) plus the S0 welcome path — all three mount the SAME
// overlay instance. The guide also carries the Year-1 read-only disclosure,
// which is asserted here too.

import { test, expect } from "@playwright/test";
import { installTauriMock, openSessionMenu } from "../support/tauri-mock";

async function seedFirstLaunch(page: import("@playwright/test").Page) {
  await installTauriMock(page, "fit", { noDevices: true, onboardingIncomplete: true });
  await page.goto("/");
}

test.describe("S0 first-launch welcome", () => {
  test("renders on first launch; Get Started writes the flag and lands on S1", async ({
    page,
  }) => {
    await seedFirstLaunch(page);
    const welcome = page.getByRole("dialog", { name: "Welcome to OpenMirror" });
    await expect(welcome).toBeVisible({ timeout: 10000 });

    // 5 condensed steps (§1) — riding Next to the end proves the count. The
    // accessible name is the step TITLE (sentence case since (m)), so the
    // pin walks the real titles rather than counting blind clicks.
    for (const title of [
      "Connect your device",
      "Mirror your screen",
      "Full control (Android)",
      "You're ready",
    ]) {
      await page.getByRole("button", { name: "Next" }).click();
      await expect(page.getByRole("dialog", { name: title })).toBeVisible();
    }
    await page.getByRole("button", { name: "Get Started" }).click();

    await expect(welcome).toBeHidden();
    // The flag must stick — an undismissable welcome is a trap, and an
    // un-written flag re-traps the user in S0 on the next launch.
    expect(
      await page.evaluate(
        () => localStorage.getItem("openmirror_onboarding_complete"),
      ),
    ).toBe("true");
    // S1 is the hint card's state (the overlay is gone).
    await expect(page.locator("text=Plug in a device")).toBeVisible();
  });

  test("Esc is the same exit as Skip for now (flag written, no trap)", async ({
    page,
  }) => {
    await seedFirstLaunch(page);
    const welcome = page.getByRole("dialog", { name: "Welcome to OpenMirror" });
    await expect(welcome).toBeVisible({ timeout: 10000 });
    await page.keyboard.press("Escape");
    await expect(welcome).toBeHidden();
    expect(
      await page.evaluate(
        () => localStorage.getItem("openmirror_onboarding_complete"),
      ),
    ).toBe("true");
  });
});

test.describe("§5 iOS setup guide overlay", () => {
  test("entry 1 — connect popover empty state opens the guide", async ({ page }) => {
    await installTauriMock(page, "fit", { noDevices: true });
    await page.goto("/");
    await page.locator('[data-key="connect"]').click();
    const popover = page.locator('[role="dialog"][aria-label="Connect a device"]');
    await expect(popover).toBeVisible();
    await popover.getByRole("button", { name: "Set up iPhone" }).click();

    const guide = page.getByRole("dialog", { name: "Set up iPhone mirroring" });
    await expect(guide).toBeVisible();
    await expect(guide.locator("ol > li")).toHaveCount(4);
    // Year-1 read-only disclosure travels with the guide (PRD, honest text).
    await expect(guide).toContainText("iPhone mirroring is view-only");
    await guide.getByRole("button", { name: "Done" }).click();
    await expect(guide).toBeHidden();
  });

  test("entry 2 — Settings → Devices opens the SAME guide instance", async ({
    page,
  }) => {
    await installTauriMock(page, "fit", { noDevices: true });
    await page.goto("/");
    await page.locator('[data-key="settings"]').click();
    const sheet = page.getByRole("dialog", { name: "Settings" });
    await expect(sheet).toBeVisible();
    await page.getByRole("tab", { name: "Devices" }).click();

    // §4.2 Devices: the paired-device registry placeholder is gone — the
    // empty registry copy and the iOS entry are both in this tab now.
    await expect(sheet.getByText("No devices yet.")).toBeVisible();
    await sheet.getByRole("button", { name: "Set up iPhone" }).click();

    // Same title = same overlay instance (one destination, §5).
    const guide = page.getByRole("dialog", { name: "Set up iPhone mirroring" });
    await expect(guide).toBeVisible();
    await expect(guide.locator("ol > li")).toHaveCount(4);
  });

  test("the S0 welcome's iOS path leads to the same guide", async ({ page }) => {
    await seedFirstLaunch(page);
    await expect(
      page.getByRole("dialog", { name: "Welcome to OpenMirror" }),
    ).toBeVisible({ timeout: 10000 });
    await page.getByRole("button", { name: "Next" }).click();
    await page.getByRole("button", { name: "Set up iPhone instead" }).click();

    await expect(
      page.getByRole("dialog", { name: "Set up iPhone mirroring" }),
    ).toBeVisible();
    // Reaching the guide counts as "seen the welcome" — otherwise closing it
    // re-traps the user in S0 on the next launch.
    expect(
      await page.evaluate(
        () => localStorage.getItem("openmirror_onboarding_complete"),
      ),
    ).toBe("true");
  });
});

test.describe("iOS read-only badge (§5 / PRD Year 1)", () => {
  test("an iOS session carries the read-only badge and the nav rows say why", async ({
    page,
  }) => {
    // iOS never rides openMirrorSession's USB auto-connect (HF verdict U1 #3)
    // — manual Mirror from the S2 picker, same path as u2-controls.
    await installTauriMock(page, "fit", { platform: "ios" });
    await page.goto("/");
    await page.locator('[data-key="connect"]').click();
    await expect(page.locator("text=MOCKIOS1").first()).toBeVisible({ timeout: 10000 });
    await page.getByRole("button", { name: "Mirror", exact: true }).click();
    await page.waitForSelector("#mirror-canvas", { timeout: 15000 });
    await openSessionMenu(page);

    const menu = page.locator('[role="dialog"][aria-label="Session menu"]');
    // The header badge is the ONLY place the view-only state is announced as
    // a state (the rows carry it as a per-control reason) — untested before.
    await expect(menu.getByText("Read-only")).toBeVisible();
    // One representative nav row: present, never `disabled`, reason in the
    // accessible NAME (the honest-disable contract the guide's note refers
    // to). The full down/up + forced-click matrix lives in u2-controls.
    const back = menu.locator('[data-key="nav-back"]');
    await expect(back).toBeVisible();
    await expect(back).toHaveAttribute("aria-disabled", "true");
    await expect(back).toHaveAttribute(
      "aria-label",
      "Go back — iPhone mirroring is view-only",
    );
  });
});
