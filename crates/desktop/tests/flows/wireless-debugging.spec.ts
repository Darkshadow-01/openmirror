// Wireless ADB bootstrap (Android 11+) UI flow tests: pairing-code entry,
// success into the normal session path, actionable failure, and input bounds.

import { test, expect } from "@playwright/test";
import type { Page, Locator } from "@playwright/test";
import {
  installTauriMock,
  waitForSessionPage,
  feedFrame,
  FRAME_W,
  FRAME_H,
} from "../support/tauri-mock";

async function openWirelessForm(
  page: Page,
  seed: { failWirelessPair?: boolean } = {},
): Promise<Locator> {
  await installTauriMock(page, "fit", {
    noDevices: true,
    autoConnectUsb: false,
    ...seed,
  });
  await page.goto("/");
  await page.locator('[data-key="connect"]').click();
  const pop = page.locator('[role="dialog"][aria-label="Connect a device"]');
  await pop.locator("summary", { hasText: "Wireless debugging (Android 11+)" }).click();
  return pop;
}

async function fillWireless(
  pop: Locator,
  values: { host?: string; pairPort?: string; code?: string; connectPort?: string } = {},
) {
  await pop.getByLabel("Phone IP address").fill(values.host ?? "192.168.1.50");
  await pop.getByLabel("Pairing port").fill(values.pairPort ?? "37123");
  await pop.getByLabel("Pairing code").fill(values.code ?? "123456");
  await pop.getByLabel("Connect port").fill(values.connectPort ?? "5555");
}

test.describe("Wireless ADB bootstrap (Android 11+)", () => {
  test("pairs, connects, and enters a working encrypted session without USB", async ({
    page,
  }) => {
    const pop = await openWirelessForm(page);
    await fillWireless(pop);
    await pop.getByRole("button", { name: "Pair & connect" }).click();

    await waitForSessionPage(page);
    const calls = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls
        .filter((c) => ["pair_wireless_device", "forward_port", "start_raw_session"].includes(c.cmd))
        .map((c) => ({ cmd: c.cmd, args: c.args })),
    );
    expect(calls[0]).toEqual({
      cmd: "pair_wireless_device",
      args: {
        host: "192.168.1.50",
        pairingPort: 37123,
        pairingCode: "123456",
        connectPort: 5555,
      },
    });
    expect(calls[1]).toEqual({
      cmd: "forward_port",
      args: { serial: "192.168.1.50:5555", port: 7100 },
    });
    expect(calls[2]).toEqual({
      cmd: "start_raw_session",
      args: { serial: "192.168.1.50:5555", port: 7100 },
    });

    await feedFrame(page, FRAME_W, FRAME_H);
    await expect(page.locator("[data-status-chip]")).toContainText("Live");
  });

  test("pairing failure shows the actionable error and starts no session", async ({
    page,
  }) => {
    const pop = await openWirelessForm(page, { failWirelessPair: true });
    await fillWireless(pop);
    await pop.getByRole("button", { name: "Pair & connect" }).click();

    await expect(pop.getByRole("alert")).toContainText("pairing code was rejected");
    await expect(page.locator("#mirror-canvas")).toHaveCount(0);
    await expect(page.locator("[data-hint]")).toBeVisible();
    const commands = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.map((c) => c.cmd),
    );
    expect(commands).toContain("pair_wireless_device");
    expect(commands).not.toContain("forward_port");
    expect(commands).not.toContain("start_raw_session");
  });

  test("rejects out-of-range or empty ports before calling the backend", async ({
    page,
  }) => {
    const pop = await openWirelessForm(page);
    for (const pairPort of ["70000", ""]) {
      await fillWireless(pop, { pairPort });
      await pop.getByRole("button", { name: "Pair & connect" }).click();
      await expect(pop.getByRole("alert")).toContainText("1 and 65535");
    }
    const commands = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.map((c) => c.cmd),
    );
    expect(commands).not.toContain("pair_wireless_device");
    await expect(page.locator("#mirror-canvas")).toHaveCount(0);
  });
});
