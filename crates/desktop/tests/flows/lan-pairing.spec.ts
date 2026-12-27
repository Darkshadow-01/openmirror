// Desktop LAN pairing + encrypted LAN video UI path: discovery/saved endpoint
// metadata is untrusted, first pairing stays locked behind the SAS gate until
// verify_fingerprint, reject disconnects by identity, and LAN sessions never
// touch the USB/ADB start_raw_session path.

import { test, expect } from "@playwright/test";
import type { Page, Locator } from "@playwright/test";
import {
  installTauriMock,
  openSessionMenu,
  waitForSessionPage,
  feedFrame,
  FRAME_W,
  FRAME_H,
  type MockSeed,
} from "../support/tauri-mock";

const LAN_ENDPOINT = {
  fingerprint: "0123456789abcdef",
  label: "Pixel 8",
  platform: "android",
  capabilities: 5,
  host: "192.168.1.50",
  port: 7200,
};

async function openLanPopover(page: Page, seed: MockSeed = {}): Promise<Locator> {
  await installTauriMock(page, "fit", {
    noDevices: true,
    autoConnectUsb: false,
    ...seed,
  });
  await page.goto("/");
  await page.locator('[data-key="connect"]').click();
  const pop = page.locator('[role="dialog"][aria-label="Connect a device"]');
  await pop.waitFor();
  return pop;
}

async function pairManual(page: Page, pop: Locator, address = "192.168.1.50:7200") {
  await pop.getByLabel("LAN address").fill(address);
  await pop.getByRole("button", { name: "Pair LAN device" }).click();
}

test.describe("LAN pairing and encrypted LAN video UI", () => {
  test("discovered endpoint pairs, stays SAS-locked, then unlocks and renders LAN frames", async ({
    page,
  }) => {
    const pop = await openLanPopover(page, {
      discoveredLanEndpoints: [LAN_ENDPOINT],
    });
    // Discovery is metadata only: the matching fingerprint does not skip SAS.
    await pop.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();

    await waitForSessionPage(page);
    const calls = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.map((c) => ({ cmd: c.cmd, args: c.args })),
    );
    expect(calls.find((c) => c.cmd === "pair_lan_device")?.args).toEqual({
      host: "192.168.1.50",
      port: 7200,
      label: "Pixel 8",
      attemptToken: expect.any(String),
    });
    // Endpoint metadata is persisted by the backend commit, not the frontend.
    expect(calls.some((c) => c.cmd === "save_lan_endpoint")).toBe(false);
    expect(calls.some((c) => c.cmd === "forward_port")).toBe(false);
    expect(calls.some((c) => c.cmd === "start_raw_session")).toBe(false);

    // Untrusted first pairing stays locked behind the SAS overlay.
    await expect(page.locator('[data-overlay="sas"]')).toBeVisible();
    await page.getByRole("button", { name: "Verify now" }).click();
    await expect(
      page.getByText("amber birch cedar delta ember frost"),
    ).toBeVisible();
    await page.getByRole("button", { name: "I've verified this code" }).click();
    await expect(page.getByText("Verified", { exact: true })).toBeVisible();
    await expect(page.locator('[data-overlay="sas"]')).toHaveCount(0);

    await page.keyboard.press("Escape");
    await feedFrame(page, FRAME_W, FRAME_H);
    await expect(page.locator("[data-status-chip]")).toContainText("Live");
  });

  test("discovery failure keeps saved endpoints usable and visible", async ({
    page,
  }) => {
    const pop = await openLanPopover(page, {
      failLanDiscovery: true,
      savedLanEndpoints: [LAN_ENDPOINT],
    });
    await expect(pop.getByRole("alert")).toContainText("LAN discovery failed");
    await expect(
      pop.getByRole("button", { name: "Pair and connect to Pixel 8" }),
    ).toBeVisible();
  });

  test("invalid LAN address is rejected locally without backend calls", async ({
    page,
  }) => {
    const pop = await openLanPopover(page);
    await pairManual(page, pop, "not a host");
    await expect(pop.getByRole("alert")).toContainText(
      "Enter a host or IP with an optional port",
    );
    const commands = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.map((c) => c.cmd),
    );
    expect(commands).not.toContain("pair_lan_device");
    await expect(page.locator("#mirror-canvas")).toHaveCount(0);
  });

  test("pairing failure shows an actionable error and starts no session", async ({
    page,
  }) => {
    const pop = await openLanPopover(page, {
      failLanPair: "mock: peer key does not match the pinned key",
    });
    await pairManual(page, pop);
    await expect(
      pop.getByRole("alert").filter({ hasText: "Couldn't pair over LAN" }),
    ).toContainText("peer key does not match the pinned key");
    await expect(page.locator("#mirror-canvas")).toHaveCount(0);
    await expect(page.locator("[data-hint]")).toBeVisible();
    const commands = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.map((c) => c.cmd),
    );
    expect(commands).toContain("pair_lan_device");
    expect(commands).not.toContain("save_lan_endpoint");
    expect(commands).not.toContain("forward_port");
    expect(commands).not.toContain("start_raw_session");
  });

  test("verify failure leaves the untrusted LAN session locked", async ({
    page,
  }) => {
    const pop = await openLanPopover(page, {
      failVerifyFingerprint: true,
      discoveredLanEndpoints: [LAN_ENDPOINT],
    });
    await pop.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();
    await waitForSessionPage(page);
    await page.getByRole("button", { name: "Verify now" }).click();
    await page.getByRole("button", { name: "I've verified this code" }).click();
    await expect
      .poll(() =>
        page.evaluate(() =>
          window.__TAURI_MOCK__.calls.some((c) => c.cmd === "verify_fingerprint"),
        ),
      )
      .toBe(true);
    await page.keyboard.press("Escape");
    await expect(page.locator('[data-overlay="sas"]')).toBeVisible();
  });

  test("stale verify_fingerprint completion does not mark a replaced session verified", async ({
    page,
  }) => {
    const pop = await openLanPopover(page, {
      holdVerifyFingerprint: true,
      discoveredLanEndpoints: [LAN_ENDPOINT],
    });
    await pop.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();
    await waitForSessionPage(page);
    await page.getByRole("button", { name: "Verify now" }).click();
    await page.getByRole("button", { name: "I've verified this code" }).click();
    await page.waitForFunction(
      () => window.__TAURI_MOCK__.pendingVerifyFingerprints.length === 1,
    );
    await page.keyboard.press("Escape");

    // Replace the active session before the old verify call resolves.
    await page.evaluate((serial) => {
      window.__TAURI_MOCK__.emit("session:rejected", serial);
    }, LAN_ENDPOINT.fingerprint);
    await expect(page.locator("[data-hint]")).toBeVisible();
    await page.locator('[data-key="connect"]').click();
    const pop2 = page.locator('[role="dialog"][aria-label="Connect a device"]');
    await pop2.waitFor();
    await pop2.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();
    await waitForSessionPage(page);

    await page.evaluate(async () => {
      window.__TAURI_MOCK__.pendingVerifyFingerprints[0].resolve();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    // The replacement session is still untrusted and SAS-locked.
    await expect(page.locator('[data-overlay="sas"]')).toBeVisible();
    await page.getByRole("button", { name: "Verify now" }).click();
    await expect(
      page.getByRole("button", { name: "I've verified this code" }),
    ).toBeVisible();
    await expect(page.getByText("Verified", { exact: true })).toHaveCount(0);
  });

  test("reject sends the paired identity and returns to the empty surface", async ({
    page,
  }) => {
    const pop = await openLanPopover(page, {
      discoveredLanEndpoints: [LAN_ENDPOINT],
    });
    await pop.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();
    await waitForSessionPage(page);
    await page.getByRole("button", { name: "Verify now" }).click();
    await page.getByRole("button", { name: "Reject" }).click();

    await expect(page.locator("#mirror-canvas")).toHaveCount(0);
    await expect(page.locator("[data-hint]")).toBeVisible();
    const reject = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.find((c) => c.cmd === "reject_fingerprint")?.args,
    );
    expect(reject).toEqual({ serial: LAN_ENDPOINT.fingerprint });
  });

  test("session:rejected event disconnects a trusted LAN session", async ({
    page,
  }) => {
    const pop = await openLanPopover(page, {
      lanPairing: { trusted: true },
      discoveredLanEndpoints: [LAN_ENDPOINT],
    });
    await pop.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();
    await waitForSessionPage(page);
    await expect(page.locator('[data-overlay="sas"]')).toHaveCount(0);
    await page.evaluate((serial) => {
      window.__TAURI_MOCK__.emit("session:rejected", serial);
    }, LAN_ENDPOINT.fingerprint);
    await expect(page.locator("#mirror-canvas")).toHaveCount(0);
    await expect(page.locator("[data-hint]")).toBeVisible();
  });

  test("stale session:rejected or session:fingerprint events are ignored by a LAN session", async ({
    page,
  }) => {
    const pop = await openLanPopover(page, {
      discoveredLanEndpoints: [LAN_ENDPOINT],
    });
    await pop.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();
    await waitForSessionPage(page);
    await page.getByRole("button", { name: "Verify now" }).click();
    await expect(
      page.getByText("amber birch cedar delta ember frost"),
    ).toBeVisible();

    // A stale USB-friendly fingerprint event must not overwrite the LAN SAS.
    await page.evaluate(() => {
      window.__TAURI_MOCK__.emit(
        "session:fingerprint",
        "stale words must not replace this code",
      );
    });
    await expect(
      page.getByText("amber birch cedar delta ember frost"),
    ).toBeVisible();
    await expect(
      page.getByText("stale words must not replace this code"),
    ).toHaveCount(0);

    // Rejection events for another identity (or empty) must not kill this leg.
    await page.evaluate(() => {
      window.__TAURI_MOCK__.emit("session:rejected", "deadbeef");
      window.__TAURI_MOCK__.emit("session:rejected", "");
    });
    await expect(page.locator("#mirror-canvas")).toBeVisible();
    await expect(page.locator("[data-hint]")).toHaveCount(0);
  });

  test("cancelled LAN pairing ignores a late result and never starts a session", async ({
    page,
  }) => {
    const pop = await openLanPopover(page, {
      holdLanPair: true,
      discoveredLanEndpoints: [LAN_ENDPOINT],
    });
    await pop.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();
    await page.waitForFunction(
      () => window.__TAURI_MOCK__.pendingLanPairs.length === 1,
    );
    const attemptToken = await page.evaluate(
      () => window.__TAURI_MOCK__.pendingLanPairs[0].args.attemptToken,
    );
    expect(typeof attemptToken).toBe("string");
    expect(attemptToken.length).toBeGreaterThan(0);

    await page.getByRole("button", { name: "Cancel connection" }).click();
    await expect(
      page.locator('[role="dialog"][aria-label="Connect a device"]'),
    ).toHaveCount(0);
    await expect
      .poll(() =>
        page.evaluate(() => window.__TAURI_MOCK__.cancelledLanPairings),
      )
      .toEqual([attemptToken]);

    // Releasing the held pairing after cancel must not install a session or
    // surface a stale error; the late result still cancels its own token.
    await page.evaluate((fingerprint) => {
      window.__TAURI_MOCK__.pendingLanPairs[0].resolve({
        fingerprint,
        label: "Stale Pixel",
        trusted: true,
      });
    }, LAN_ENDPOINT.fingerprint);
    await page.waitForFunction(
      (token) =>
        window.__TAURI_MOCK__.cancelledLanPairings.filter((t) => t === token)
          .length >= 2,
      attemptToken,
    );
    await expect(page.locator("#mirror-canvas")).toHaveCount(0);
    await expect(page.locator("[data-hint]")).toBeVisible();
    await expect(page.getByText(/Couldn't pair over LAN/)).toHaveCount(0);
    const calls = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.map((c) => ({ cmd: c.cmd, args: c.args })),
    );
    expect(calls.some((c) => c.cmd === "save_lan_endpoint")).toBe(false);
    expect(
      calls.some(
        (c) => c.cmd === "forward_port" || c.cmd === "start_raw_session",
      ),
    ).toBe(false);
  });

  test("superseded LAN pairing cannot replace a newer active session", async ({
    page,
  }) => {
    const pop = await openLanPopover(page, {
      holdLanPair: true,
      discoveredLanEndpoints: [LAN_ENDPOINT],
    });
    await pop.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();
    await page.waitForFunction(
      () => window.__TAURI_MOCK__.pendingLanPairs.length === 1,
    );
    const firstToken = await page.evaluate(
      () => window.__TAURI_MOCK__.pendingLanPairs[0].args.attemptToken,
    );
    await page.getByRole("button", { name: "Cancel connection" }).click();

    // Start a second attempt after cancelling the first.
    await page.locator('[data-key="connect"]').click();
    const pop2 = page.locator('[role="dialog"][aria-label="Connect a device"]');
    await pop2.waitFor();
    await pop2.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();
    await page.waitForFunction(
      () => window.__TAURI_MOCK__.pendingLanPairs.length === 2,
    );
    const secondToken = await page.evaluate(
      () => window.__TAURI_MOCK__.pendingLanPairs[1].args.attemptToken,
    );
    expect(secondToken).not.toBe(firstToken);

    await page.evaluate(() => {
      window.__TAURI_MOCK__.pendingLanPairs[1].resolve({
        fingerprint: "fedcba9876543210",
        label: "Pixel 9 Pro",
        sas: "newer session code words here now",
        trusted: true,
      });
    });
    await waitForSessionPage(page);
    await openSessionMenu(page);
    const menu = page.getByRole("dialog", { name: "Session menu" });
    await expect(menu.getByText("Pixel 9 Pro")).toBeVisible();
    await expect(menu.getByText("LAN", { exact: true })).toBeVisible();
    await page.keyboard.press("Escape");

    // The older attempt resolves late with a different identity: it must not
    // overwrite the newer session, persist its metadata, or cancel the newer
    // attempt's token.
    await page.evaluate(() => {
      window.__TAURI_MOCK__.pendingLanPairs[0].resolve({
        fingerprint: "aaaaaaaaaaaaaaaa",
        label: "Stale Pixel",
        sas: "stale code words here now please",
        trusted: false,
      });
    });
    await page.waitForFunction(
      (token) =>
        window.__TAURI_MOCK__.cancelledLanPairings.filter((t) => t === token)
          .length >= 2,
      firstToken,
    );
    await expect(page.locator('[data-overlay="sas"]')).toHaveCount(0);
    await openSessionMenu(page);
    const menuAfter = page.getByRole("dialog", { name: "Session menu" });
    await expect(menuAfter.getByText("Pixel 9 Pro")).toBeVisible();
    await expect(menuAfter.getByText("Stale Pixel")).toHaveCount(0);
    const state = await page.evaluate(() => ({
      cancelled: window.__TAURI_MOCK__.cancelledLanPairings,
      saves: window.__TAURI_MOCK__.calls
        .filter((c) => c.cmd === "save_lan_endpoint")
        .map((c) => c.args.endpoint.fingerprint),
    }));
    expect(state.cancelled).not.toContain(secondToken);
    expect(state.cancelled).toContain(firstToken);
    expect(state.saves).toEqual([]);
    await expect(page.locator("#mirror-canvas")).toBeVisible();
  });

  test("stale LAN pairing rejection does not surface an error or cancel the newer attempt", async ({
    page,
  }) => {
    const pop = await openLanPopover(page, {
      holdLanPair: true,
      discoveredLanEndpoints: [LAN_ENDPOINT],
    });
    await pop.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();
    await page.waitForFunction(
      () => window.__TAURI_MOCK__.pendingLanPairs.length === 1,
    );
    const firstToken = await page.evaluate(
      () => window.__TAURI_MOCK__.pendingLanPairs[0].args.attemptToken,
    );
    await page.getByRole("button", { name: "Cancel connection" }).click();

    await page.locator('[data-key="connect"]').click();
    const pop2 = page.locator('[role="dialog"][aria-label="Connect a device"]');
    await pop2.waitFor();
    await pop2.getByRole("button", { name: "Pair and connect to Pixel 8" }).click();
    await page.waitForFunction(
      () => window.__TAURI_MOCK__.pendingLanPairs.length === 2,
    );
    const secondToken = await page.evaluate(
      () => window.__TAURI_MOCK__.pendingLanPairs[1].args.attemptToken,
    );

    await page.evaluate(async () => {
      window.__TAURI_MOCK__.pendingLanPairs[0].reject(
        "mock: late stale failure",
      );
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    await expect(page.getByText(/Couldn't pair over LAN/)).toHaveCount(0);
    await expect(
      page.locator('[role="dialog"][aria-label="Connect a device"]'),
    ).toBeVisible();
    await expect(
      page.getByRole("button", { name: "Cancel connection" }),
    ).toBeVisible();

    await page.evaluate((fingerprint) => {
      window.__TAURI_MOCK__.pendingLanPairs[1].resolve({
        fingerprint,
        label: "Pixel 8",
        trusted: true,
      });
    }, LAN_ENDPOINT.fingerprint);
    await waitForSessionPage(page);
    const cancelled = await page.evaluate(
      () => window.__TAURI_MOCK__.cancelledLanPairings,
    );
    expect(cancelled).toEqual([firstToken]);
    expect(cancelled).not.toContain(secondToken);
  });
});
