// G4 — inactivity auto-pause (opt-in, default off):
//  - idle window elapses → desktop session really stops (stop_session), the
//    unmistakable paused overlay covers the last frame (HF live-window
//    promise), and no input reaches the device while paused;
//  - resume is SINGLE-FLIGHT: a synchronous return-to-desk burst (mousemove
//    + pointerdown + keydown + mousedown in ONE task) emits exactly ONE
//    establish_forward — never a redeploy (`forward_port` count unchanged
//    from the dashboard auto-connect baseline), never send_key/send_touch;
//  - the idle clock re-arms after resume (hasReceivedFrame is a timer dep):
//    a second idle window pauses again;
//  - default off: a long idle with no seed pauses nothing.
// Frozen page clock (install + pauseAt) makes the idle timer deterministic —
// NOTE: no axe runs under this spec; a frozen clock hangs axe's in-page
// timers (the a11y spec installs WITHOUT pauseAt for that reason).

import { test, expect, type Page } from "@playwright/test";
import {
  FRAME_W,
  FRAME_H,
  openMirrorSession,
  feedFrame,
  idleStreaming,
} from "../support/tauri-mock";

const cmds = (page: Page) =>
  page.evaluate(() => window.__TAURI_MOCK__.calls.map((c) => c.cmd));

const count = (list: string[], cmd: string) =>
  list.filter((c) => c === cmd).length;

test("idle pause → blocked input → single-flight resume → clock re-arms", async ({
  page,
}) => {
  // code-reviewer 🟡: ~15s of frozen-clock frame churn inside Playwright's
  // 30s default — at default workers under desktop load this timed out
  // mid-fastForward (passed 10/10 at --workers=2 with retries=0).
  test.setTimeout(45_000);
  const frozen = new Date("2026-01-01T10:00:00Z");
  await page.clock.install({ time: frozen });
  // +5s over install time: the install→pause gap can tick past `frozen`,
  // making pauseAt target "the past" (~10% flake under retries=0).
  await page.clock.pauseAt(new Date(frozen.getTime() + 5_000));

  const pageErrors = await openMirrorSession(page, "fit", {
    theme: "light",
    autoPauseMinutes: 1,
  });
  await feedFrame(page, FRAME_W, FRAME_H);

  // Baseline: the dashboard auto-connect deploys once (forward_port). A later
  // resume must NOT redeploy — it re-forwards only (establish_forward).
  const deployBaseline = count(await cmds(page), "forward_port");

  // 61 s of frozen-clock idle → the armed timer fires. Fed in sub-stall
  // slices (U1 HF 1): one big fastForward trips the frame watchdog at +3s —
  // its epoch bump tears down hasReceivedFrame and the idle timer never
  // re-arms, so the pause would never fire.
  await idleStreaming(page, 61_000);

  const overlay = page.locator('[data-overlay="paused"]');
  await expect(overlay).toBeVisible();
  await expect(overlay).toContainText("Paused — no activity for 1 minute");
  expect(count(await cmds(page), "stop_session")).toBe(1);

  await expect(page.locator("[data-status-chip]")).toContainText("Paused");

  // Input while paused — dispatch a synchronous return-to-desk burst straight
  // at the canvas (bypassing the overlay; models focus staying on the canvas).
  // Every event is ACTIVITY (it resumes) but none may reach the device, and
  // all of them landing in one task must produce exactly ONE resume: the
  // first call sets resumingRef synchronously, the rest hit the guard.
  await page.evaluate(() => {
    const canvas = document.querySelector("#mirror-canvas");
    if (!canvas) return;
    for (let i = 0; i < 10; i++) {
      canvas.dispatchEvent(new MouseEvent("mousemove", { bubbles: true }));
    }
    for (let i = 0; i < 5; i++) {
      canvas.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
      canvas.dispatchEvent(
        new KeyboardEvent("keydown", { key: "a", code: "KeyA", bubbles: true }),
      );
      canvas.dispatchEvent(
        new MouseEvent("mousedown", { button: 0, bubbles: true }),
      );
    }
  });

  await expect(overlay).toBeHidden({ timeout: 10_000 });
  const after = await cmds(page);
  expect(count(after, "establish_forward")).toBe(1); // single-flight
  expect(count(after, "forward_port")).toBe(deployBaseline); // no redeploy
  expect(after).not.toContain("send_key");
  expect(after).not.toContain("send_touch");

  // Clock re-arm: the reconnect resets hasReceivedFrame → the timer effect
  // re-runs → frame 1 re-arms. A second idle window pauses AGAIN (this is
  // the disarm regression: reviewers found activity-resume left no timer).
  await feedFrame(page, FRAME_W, FRAME_H);
  await idleStreaming(page, 61_000);
  await expect(overlay).toBeVisible();
  await expect(overlay).toContainText("Paused — no activity for 1 minute");
  expect(count(await cmds(page), "stop_session")).toBe(2);

  expect(pageErrors).toEqual([]);
});

test("default off: a long idle pauses nothing", async ({ page }) => {
  const frozen = new Date("2026-01-01T10:00:00Z");
  await page.clock.install({ time: frozen });
  // +5s over install time: the install→pause gap can tick past `frozen`,
  // making pauseAt target "the past" (~10% flake under retries=0).
  await page.clock.pauseAt(new Date(frozen.getTime() + 5_000));

  const pageErrors = await openMirrorSession(page, "fit", { theme: "light" });
  await feedFrame(page, FRAME_W, FRAME_H);

  await page.clock.fastForward(30 * 60_000); // 30 min idle

  await expect(page.locator('[data-overlay="paused"]')).toBeHidden();
  expect(count(await cmds(page), "stop_session")).toBe(0);
  expect(pageErrors).toEqual([]);
});

test("stopping gate: activity during the stop can't resume against it (F1)", async ({
  page,
}) => {
  const frozen = new Date("2026-01-01T10:00:00Z");
  await page.clock.install({ time: frozen });
  // +5s over install time: the install→pause gap can tick past `frozen`,
  // making pauseAt target "the past" (~10% flake under retries=0).
  await page.clock.pauseAt(new Date(frozen.getTime() + 5_000));
  const pageErrors = await openMirrorSession(page, "fit", {
    theme: "light",
    autoPauseMinutes: 1,
    stopSessionDelayMs: 500,
  });
  await feedFrame(page, FRAME_W, FRAME_H);

  // Pause begins and stop_session is deliberately still in flight (the mock
  // delay runs on the page clock, which is frozen until we fast-forward).
  // Stop 100ms PAST the pause point — not 1s: the slice feed keeps the U1
  // HF 1 watchdog fed, and stopping short of the 500ms stop delay keeps
  // stoppingRef armed for the burst below.
  await idleStreaming(page, 60_100);
  const overlay = page.locator('[data-overlay="paused"]');
  await expect(overlay).toBeVisible();

  // Return-to-desk burst lands WHILE the stop is in flight: the stoppingRef
  // gate must swallow it — resuming now would let stop_session tear down the
  // just-established forward (the half-dead USB wedge).
  await page.evaluate(() => {
    const canvas = document.querySelector("#mirror-canvas");
    if (!canvas) return;
    for (let i = 0; i < 10; i++) {
      canvas.dispatchEvent(new MouseEvent("mousemove", { bubbles: true }));
      canvas.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    }
  });
  expect(count(await cmds(page), "establish_forward")).toBe(0);

  // Let the delayed stop settle; the NEXT activity resumes exactly once.
  await page.clock.fastForward(600);
  await page.waitForTimeout(50); // flush the stop's promise chain
  await page.evaluate(() => {
    document
      .querySelector("#mirror-canvas")
      ?.dispatchEvent(new MouseEvent("mousemove", { bubbles: true }));
  });
  await expect(overlay).toBeHidden({ timeout: 10_000 });
  expect(count(await cmds(page), "establish_forward")).toBe(1);
  expect(pageErrors).toEqual([]);
});

test("failed resume keeps the overlay with an actionable retry", async ({
  page,
}) => {
  const frozen = new Date("2026-01-01T10:00:00Z");
  await page.clock.install({ time: frozen });
  // +5s over install time: the install→pause gap can tick past `frozen`,
  // making pauseAt target "the past" (~10% flake under retries=0).
  await page.clock.pauseAt(new Date(frozen.getTime() + 5_000));
  const pageErrors = await openMirrorSession(page, "fit", {
    theme: "light",
    autoPauseMinutes: 1,
    failForward: true,
  });
  await feedFrame(page, FRAME_W, FRAME_H);

  await idleStreaming(page, 61_000);
  const overlay = page.locator('[data-overlay="paused"]');
  await expect(overlay).toBeVisible();

  // One keypress = activity = a resume attempt, which fails (mock rejects).
  await page.evaluate(() => {
    document
      .querySelector("#mirror-canvas")
      ?.dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "a",
          code: "KeyA",
          bubbles: true,
        }),
      );
  });

  await expect(overlay).toContainText("Couldn't reconnect", {
    timeout: 10_000,
  });
  await expect(overlay).toContainText(
    "Check that your device is awake and nearby",
  );
  await expect(
    overlay.getByRole("button", { name: "Try again" }),
  ).toBeVisible();
  expect(await cmds(page)).not.toContain("send_key");
  expect(pageErrors).toEqual([]);
});
