// #94: Settings diagnostics panel renders the same redacted report shape as
// `openmirror diagnose --json`, with honest unavailable fields and hints.
import { test, expect } from "@playwright/test";
import { openMirrorSession, openSettingsSheet } from "../support/tauri-mock";

async function openDiagnosticsTab(page: import("@playwright/test").Page) {
  await openSettingsSheet(page);
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("tab", { name: "Diagnostics" }).click();
  return sheet;
}

test.describe("Connection diagnostics panel (#94)", () => {
  test("shows live LAN session fields and check hints", async ({ page }) => {
    await openMirrorSession(page, "fit", {
      diagnostics: {
        version: 1,
        session: {
          connected: true,
          transport: "lan",
          port: 7200,
          route: "lan_fallback",
          key_epoch: 2,
          sas_verified: true,
          rtt_ms: 18,
          abr_bitrate_kbps: 8000,
          last_error: "mdns_timeout",
        },
        checks: [
          {
            id: "lan_reachability",
            status: "ok",
            summary: "LAN peer is reachable on port 7200.",
            hint: null,
          },
          {
            id: "trust_pin",
            status: "warn",
            summary: "Peer key is not pinned yet.",
            hint: "Compare the six-word SAS and verify the code.",
          },
          {
            id: "keychain",
            status: "error",
            summary: "OS keychain is unavailable.",
            hint: "Unlock the keychain and retry.",
          },
        ],
      },
    });
    const sheet = await openDiagnosticsTab(page);

    const panel = sheet.getByTestId("diagnostics-panel");
    await expect(panel).toBeVisible();
    await expect(panel.getByTestId("diagnostics-transport")).toHaveText("lan");
    await expect(panel.getByTestId("diagnostics-route")).toHaveText("lan_fallback");
    await expect(panel.getByTestId("diagnostics-key-epoch")).toHaveText("2");
    await expect(panel.getByTestId("diagnostics-latency")).toHaveText("18 ms");
    await expect(panel.getByTestId("diagnostics-abr")).toHaveText("8000 kbps");
    await expect(panel.getByTestId("diagnostics-sas")).toHaveText("Verified");
    await expect(panel.getByTestId("diagnostics-last-error")).toHaveText("mdns_timeout");

    const pin = panel.getByTestId("diagnostic-check-trust_pin");
    await expect(pin).toContainText("Peer key is not pinned yet.");
    await expect(pin).toContainText("Compare the six-word SAS");
    await expect(pin).toContainText("warn");
    await expect(panel.getByTestId("diagnostic-check-keychain")).toContainText("error");

    expect(
      await page.evaluate(() =>
        window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "diagnose_connection"),
      ),
    ).toEqual([
      {
        cmd: "diagnose_connection",
        args: { transport: null, host: null, port: null, fingerprint: null },
      },
    ]);
  });

  test("reports unavailable live fields without inventing values", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit");
    const sheet = await openDiagnosticsTab(page);
    const panel = sheet.getByTestId("diagnostics-panel");

    await expect(panel.getByText(/No active session/)).toBeVisible();
    await expect(panel.getByTestId("diagnostics-transport")).toHaveText("Unavailable");
    await expect(panel.getByTestId("diagnostics-route")).toHaveText("Unavailable");
    await expect(panel.getByTestId("diagnostics-latency")).toHaveText("Unavailable");
    await expect(panel.getByTestId("diagnostics-abr")).toHaveText("Unavailable");
    await expect(panel.getByTestId("diagnostics-key-epoch")).toHaveText("Unavailable");
    await expect(panel.getByTestId("diagnostic-check-adb")).toContainText("unavailable");
  });
});
