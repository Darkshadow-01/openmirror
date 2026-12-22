// #91: persistent paired-device registry UI — list, rename, forget/revoke
// confirmation, and local session history staying after forgetting.
import { test, expect, type Page } from "@playwright/test";
import {
  openMirrorSession,
  openSettingsSheet,
} from "../support/tauri-mock";

const FP = "0011223344556677";

const seed = {
  pairedDevices: [
    {
      fingerprint: FP,
      nickname: "Pixel 8",
      platform: "android" as const,
      lastSeenAt: Date.UTC(2026, 0, 2, 3, 4),
    },
  ],
  sessionHistory: [
    {
      deviceId: FP,
      transport: "lan" as const,
      startedAt: Date.UTC(2026, 0, 2, 3, 0),
      endedAt: Date.UTC(2026, 0, 2, 3, 1),
      disconnectReason: "user_stop",
    },
  ],
};

async function openDevicesTab(page: Page) {
  await openSettingsSheet(page);
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("tab", { name: "Devices" }).click();
  return sheet;
}

test.describe("Paired-device registry (#91)", () => {
  test("lists paired devices with platform, last-seen and session history", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit", seed);
    const sheet = await openDevicesTab(page);

    const row = sheet.locator(`[data-testid="paired-device-${FP}"]`);
    await expect(row).toBeVisible();
    await expect(row.getByText("Pixel 8")).toBeVisible();
    await expect(row.getByText("Android")).toBeVisible();
    await expect(row.getByText(/Last seen/)).toBeVisible();
    await expect(sheet.getByText(/LAN ·/)).toBeVisible();
    await expect(sheet.getByText(new RegExp(FP))).toBeVisible();
    expect(pageErrors).toEqual([]);
  });

  test("rename updates the registry row and calls rename_paired_device", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit", seed);
    const sheet = await openDevicesTab(page);

    await sheet.getByRole("button", { name: "Rename Pixel 8" }).click();
    const dialog = page.getByRole("dialog", { name: "Rename device" });
    await dialog.waitFor();
    const input = dialog.getByLabel("Nickname");
    await expect(input).toHaveValue("Pixel 8");
    await input.fill("Studio Phone");
    await dialog.getByRole("button", { name: "Save nickname" }).click();
    await expect(dialog).toBeHidden();

    const row = sheet.locator(`[data-testid="paired-device-${FP}"]`);
    await expect(row.getByText("Studio Phone")).toBeVisible();
    await expect(sheet.getByRole("button", { name: "Rename Studio Phone" })).toBeVisible();

    const calls = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "rename_paired_device"),
    );
    expect(calls).toHaveLength(1);
    expect(calls[0].args).toEqual({
      fingerprint: FP,
      nickname: "Studio Phone",
    });
  });

  test("forget requires confirmation, revokes trust and keeps history local", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit", seed);
    const sheet = await openDevicesTab(page);
    const row = sheet.locator(`[data-testid="paired-device-${FP}"]`);
    await expect(row).toBeVisible();

    // Cancel keeps the device and sends no forget command.
    await sheet.getByRole("button", { name: "Forget Pixel 8" }).click();
    const dialog = page.getByRole("dialog", { name: "Forget Pixel 8?" });
    await dialog.waitFor();
    await expect(dialog.getByText(/removes the trust pin/i)).toBeVisible();
    await expect(dialog.getByText(/verify the security code again/i)).toBeVisible();
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(dialog).toBeHidden();
    await expect(row).toBeVisible();
    expect(
      await page.evaluate(() =>
        window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "forget_paired_device"),
      ),
    ).toHaveLength(0);

    // Confirm forgets the device and calls forget_paired_device.
    await sheet.getByRole("button", { name: "Forget Pixel 8" }).click();
    const confirm = page.getByRole("dialog", { name: "Forget Pixel 8?" });
    await confirm.getByRole("button", { name: "Forget device" }).click();
    await expect(confirm).toBeHidden();
    await expect(row).toHaveCount(0);
    await expect(sheet.getByText("No paired devices yet")).toBeVisible();

    const calls = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "forget_paired_device"),
    );
    expect(calls).toHaveLength(1);
    expect(calls[0].args).toEqual({ fingerprint: FP });

    // Session history stays local after forgetting.
    await expect(sheet.getByText(/LAN ·/)).toBeVisible();
    await expect(sheet.getByText(new RegExp(FP))).toBeVisible();
  });
});
