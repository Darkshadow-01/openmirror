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


  test("permission switches default sensitive features off and save toggles", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit", seed);
    const sheet = await openDevicesTab(page);
    const switchFor = (name: string) =>
      sheet.getByRole("switch", { name: `${name} for Pixel 8` });

    for (const [name, checked] of [
      ["Screen", true],
      ["Control", true],
      ["Clipboard", false],
      ["Notifications", false],
      ["File transfer", false],
      ["Audio", false],
    ] as const) {
      await expect(switchFor(name)).toHaveAttribute(
        "data-state",
        checked ? "checked" : "unchecked",
      );
    }

    await switchFor("Clipboard").click();
    await expect(switchFor("Clipboard")).toHaveAttribute("data-state", "checked");
    await switchFor("Audio").click();
    await expect(switchFor("Audio")).toHaveAttribute("data-state", "checked");
    await switchFor("Screen").click();
    await expect(switchFor("Screen")).toHaveAttribute("data-state", "unchecked");

    const calls = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.filter(
        (c) => c.cmd === "set_paired_device_permissions",
      ),
    );
    expect(calls).toHaveLength(3);
    expect(calls[2].args).toEqual({
      fingerprint: FP,
      permissions: {
        clipboard: true,
        notifications: false,
        file_transfer: false,
        control: true,
        audio: true,
        screen: false,
      },
    });
    expect(pageErrors).toEqual([]);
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

  test("per-device video settings honor capability disabled states and persist", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit", {
      pairedDevices: [
        {
          fingerprint: FP,
          nickname: "Pixel 8",
          platform: "android",
          videoCapabilities: [
            {
              codec: "h264",
              maxWidth: 1920,
              maxHeight: 1080,
              maxFps: 30,
              minBitrateKbps: 1000,
              maxBitrateKbps: 8000,
            },
          ],
        },
      ],
    });
    const sheet = await openDevicesTab(page);
    await sheet
      .getByRole("button", { name: "Edit video settings for Pixel 8" })
      .click();
    const dialog = page.getByRole("dialog", {
      name: "Video quality for Pixel 8",
    });
    await dialog.waitFor();

    await expect(
      dialog.getByText(/H\.264 up to 1920×1080, 30 fps/),
    ).toBeVisible();
    const h265 = dialog.getByRole("button", { name: /H\.265/ });
    await expect(h265).toBeDisabled();
    await expect(
      dialog.getByText(/H\.265 is disabled because this device did not advertise/),
    ).toBeVisible();

    // Unsupported FPS fails closed before any IPC write.
    await dialog.getByLabel("Max FPS").fill("60");
    await dialog.getByRole("button", { name: "Save video settings" }).click();
    await expect(dialog.getByRole("alert")).toHaveText(
      "This device supports up to 30 FPS.",
    );
    expect(
      await page.evaluate(() =>
        window.__TAURI_MOCK__.calls.filter(
          (c) => c.cmd === "set_paired_device_prefs",
        ),
      ),
    ).toHaveLength(0);

    await dialog.getByLabel("Max size (px)").fill("1280");
    await dialog.getByLabel("Max FPS").fill("30");
    await dialog.getByLabel("Bitrate (kbps)").fill("6000");
    await dialog.getByRole("button", { name: "Save video settings" }).click();
    await expect(dialog).toBeHidden();

    const row = sheet.locator(`[data-testid="paired-device-${FP}"]`);
    await expect(row.getByText("H264 · max 1280px · 30 fps · 6 Mbps")).toBeVisible();
    const calls = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "set_paired_device_prefs"),
    );
    expect(calls).toHaveLength(1);
    expect(calls[0].args).toEqual({
      fingerprint: FP,
      codec: "h264",
      maxSize: 1280,
      maxFps: 30,
      bitrateKbps: 6000,
    });
  });
});
