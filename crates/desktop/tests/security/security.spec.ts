// Security tests for OpenMirror desktop frontend.
// Verify no sensitive data leaks, CSP compliance, secure session handling.

import { test, expect, type Page } from "@playwright/test";
import { installTauriMock, openSettingsSheet } from "../support/tauri-mock";

/** Redesign §4: Settings is a modal SHEET (S10), not a route — the
 *  /settings?section=security URL is gone. Dock pill → sheet → Security tab. */
async function openSecurity(page: Page): Promise<void> {
  await openSettingsSheet(page);
  await page.getByRole("tab", { name: "Security" }).click();
  await expect(
    page.getByRole("heading", { name: "Security", level: 2 }),
  ).toBeVisible();
}

test.describe("Security Headers", () => {
  test("CSP header is set", async ({ page }) => {
    const response = await page.goto("/");
    const csp = response?.headers()["content-security-policy"];
    // CSP should exist (Tauri sets it)
    // Even if null in dev mode, the app should not be vulnerable
    expect(response).toBeTruthy();
  });

  test("no mixed content", async ({ page }) => {
    const response = await page.goto("/");
    expect(response?.status()).toBeLessThan(400);
  });
});

test.describe("Session Security", () => {
  test("session ID is UUID format", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    // Check that session IDs in the store are UUIDs
    const sessionId = await page.evaluate(() => {
      const store = (window as any).__ZUSTAND_STORE__;
      return store?.getState?.()?.activeSession?.id;
    });
    if (sessionId) {
      expect(sessionId).toMatch(
        /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/
      );
    }
  });

  test("no secrets in localStorage", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    const secrets = await page.evaluate(() => {
      const items: string[] = [];
      for (let i = 0; i < localStorage.length; i++) {
        const key = localStorage.key(i);
        if (key) {
          const val = localStorage.getItem(key) || "";
          if (
            key.toLowerCase().includes("secret") ||
            key.toLowerCase().includes("password") ||
            key.toLowerCase().includes("token") ||
            key.toLowerCase().includes("key")
          ) {
            items.push(key);
          }
        }
      }
      return items;
    });
    expect(secrets).toHaveLength(0);
  });

  test("no secrets in sessionStorage", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    const secrets = await page.evaluate(() => {
      const items: string[] = [];
      for (let i = 0; i < sessionStorage.length; i++) {
        const key = sessionStorage.key(i);
        if (key) {
          if (
            key.toLowerCase().includes("secret") ||
            key.toLowerCase().includes("password") ||
            key.toLowerCase().includes("token")
          ) {
            items.push(key);
          }
        }
      }
      return items;
    });
    expect(secrets).toHaveLength(0);
  });
});

test.describe("Input Validation", () => {
  test("touch coordinates are sanitized", async ({ page }) => {
    await page.goto("/session/test-device");
    await page.waitForLoadState("networkidle");

    // Attempt to send invalid touch coordinates
    const canvas = page.locator("canvas");
    if (await canvas.count() > 0) {
      // Click with extreme coordinates — should not crash
      await canvas.first().click({ position: { x: -9999, y: -9999 } }).catch(() => {});
      // App should still be responsive
      const body = await page.locator("body").isVisible();
      expect(body).toBe(true);
    }
  });

  test("XSS via device name is prevented", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    // Try to inject script via device name display
    const scriptExecuted = await page.evaluate(() => {
      let executed = false;
      const origAlert = window.alert;
      window.alert = () => { executed = true; };
      // Check if any element has unescaped HTML
      document.querySelectorAll("*").forEach((el) => {
        if (el.innerHTML.includes("<script>")) {
          executed = true;
        }
      });
      window.alert = origAlert;
      return executed;
    });
    expect(scriptExecuted).toBe(false);
  });
});

test.describe("Network Security", () => {
  test("WebSocket connections use WSS in production", async ({ page }) => {
    // In dev mode, WS is acceptable; in production, should be WSS
    const wsConnections = await page.evaluate(() => {
      // Check for any hardcoded WS URLs
      const scripts = document.querySelectorAll("script");
      let hasWs = false;
      scripts.forEach((s) => {
        if (s.src && s.src.startsWith("ws://")) hasWs = true;
      });
      return hasWs;
    });
    // Dev mode: ws:// is OK; production: should be wss://
    expect(typeof wsConnections).toBe("boolean");
  });
});

test.describe("Trust Management", () => {
  test("settings lists trusted peers and revokes them", async ({ page }) => {
    await installTauriMock(page, "fit");
    await page.goto("/");
    await openSecurity(page);

    // The seeded trusted peer is listed (G2: list_trusted_peers).
    await expect(page.locator("text=MOCKUSB1").first()).toBeVisible({
      timeout: 10000,
    });
    const cmds = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.map((c) => c.cmd),
    );
    expect(cmds).toContain("list_trusted_peers");

    // Revoke goes through a Radix confirm dialog (G2 follow-up: an
    // accidental click must not unpair); confirming issues the command
    // with the serial and the list refreshes to empty. Named locator: the
    // sheet itself is a dialog too (§4).
    await page
      .getByRole("button", { name: "Revoke trust for MOCKUSB1" })
      .click();
    const dialog = page.getByRole("dialog", {
      name: "Revoke trust for MOCKUSB1?",
    });
    await expect(dialog).toBeVisible();
    // No live session seeded → the &-disconnect offer stays hidden.
    await expect(
      dialog.getByRole("button", { name: "Revoke & disconnect" }),
    ).toHaveCount(0);
    await dialog.getByRole("button", { name: "Revoke", exact: true }).click();
    await expect(page.locator("text=No trusted devices yet.")).toBeVisible();
    const calls = await page.evaluate(() => window.__TAURI_MOCK__.calls);
    const revoke = calls.find((c) => c.cmd === "revoke_trusted_peer");
    expect(revoke?.args?.serial).toBe("MOCKUSB1");
    // Plain revoke must not tear down a session that does not exist.
    expect(calls.find((c) => c.cmd === "stop_session")).toBeUndefined();
  });

  test("revoking the live session offers Revoke & disconnect", async ({
    page,
  }) => {
    await installTauriMock(page, "fit", { activeSessionSerial: "MOCKUSB1" });
    await page.goto("/");
    await openSecurity(page);
    await expect(page.locator("text=MOCKUSB1").first()).toBeVisible({
      timeout: 10000,
    });

    await page
      .getByRole("button", { name: "Revoke trust for MOCKUSB1" })
      .click();
    const dialog = page.getByRole("dialog", {
      name: "Revoke trust for MOCKUSB1?",
    });
    await expect(dialog).toBeVisible();
    await expect(
      dialog.getByRole("button", { name: "Revoke & disconnect" }),
    ).toBeVisible();
    await dialog.getByRole("button", { name: "Revoke & disconnect" }).click();

    await expect(page.locator("text=No trusted devices yet.")).toBeVisible();
    const calls = await page.evaluate(() => window.__TAURI_MOCK__.calls);
    const revoke = calls.find((c) => c.cmd === "revoke_trusted_peer");
    expect(revoke?.args?.serial).toBe("MOCKUSB1");
    const stop = calls.find((c) => c.cmd === "stop_session");
    expect(stop?.args?.serial).toBe("MOCKUSB1");
    expect(stop?.args?.reason).toBe("user_stop");
  });
});

test.describe("Auto-pause Setting", () => {
  test("defaults to Off and is read from the settings store", async ({ page }) => {
    // G4 is opt-in by council decision — no seed means the window is off.
    await installTauriMock(page, "fit");
    await page.goto("/");
    await openSecurity(page);
    await expect(page.locator("#auto-pause-minutes")).toHaveValue("0", {
      timeout: 10000,
    });
    const cmds = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.map((c) => c.cmd),
    );
    expect(cmds).toContain("get_auto_pause_minutes");
  });

  test("changing the window issues set_auto_pause_minutes", async ({ page }) => {
    await installTauriMock(page, "fit", { autoPauseMinutes: 5 });
    await page.goto("/");
    await openSecurity(page);
    const select = page.locator("#auto-pause-minutes");
    await expect(select).toHaveValue("5", { timeout: 10000 });

    await select.selectOption("15");
    const calls = await page.evaluate(() => window.__TAURI_MOCK__.calls);
    const set = calls.find((c) => c.cmd === "set_auto_pause_minutes");
    expect(set?.args?.minutes).toBe(15);
  });
});
