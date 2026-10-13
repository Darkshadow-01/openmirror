// P5 — per-frame React render storm + metrics throttle (Mirror_View_Plan §11,
// scorecard #3: "compare-before-set + 4 Hz metrics").
//
// render_frame() in render/mod.rs emits `render:frame` (the draw path) AND
// `render:metrics` on EVERY frame. Before P5, each same-dimension frame called
// setFrameSize with a fresh {w,h} object — React could never bail out, so
// SessionView re-rendered at frame rate; and every render:metrics event wrote
// a new activeSession object into the store, re-rendering all whole-store
// subscribers (Toolbar latency included) per frame.
//
// These tests prove the fix directly:
//   1. same-dimension frames commit ZERO React renders (storm gone)
//   2. dimension changes still commit (the guard doesn't over-suppress)
//   3. metrics land at ≤4 Hz (leading-edge 250 ms throttle)

import { test, expect, type Page } from "@playwright/test";
import {
  installTauriMock,
  openMirrorSession,
  feedFrame,
  FRAME_W,
  FRAME_H,
} from "../support/tauri-mock";

/** Register BEFORE the app boots: a minimal React DevTools hook. React 18
 *  calls `inject()` at startup and `onCommitFiberRoot()` on every commit, so
 *  window.__commits counts real React renders without touching app code. */
async function installCommitCounter(page: Page): Promise<void> {
  await page.addInitScript(() => {
    let nextRendererId = 1;
    const w = window as unknown as {
      __commits: number;
      __REACT_DEVTOOLS_GLOBAL_HOOK__: Record<string, unknown>;
    };
    w.__commits = 0;
    w.__REACT_DEVTOOLS_GLOBAL_HOOK__ = {
      renderers: new Map(),
      supportsFiber: true,
      inject: () => nextRendererId++,
      onCommitFiberRoot: () => {
        w.__commits++;
      },
      onCommitFiberUnmount: () => {},
      onScheduleFiberRoot: () => {},
      checkDCE: () => {},
    };
  });
}

const readCommits = (page: Page) =>
  page.evaluate(() => (window as unknown as { __commits: number }).__commits);

test("same-dimension frames commit no React renders (storm fix)", async ({ page }) => {
  await installCommitCounter(page);
  // Freeze page time so the Toolbar elapsed clock (1 Hz setState → 1 commit
  // per second) can't contribute — with time paused, frames are the only
  // possible commit source and the assertion can be tight.
  const frozen = new Date("2026-01-01T10:00:00Z");
  await page.clock.install({ time: frozen });
  // +5s over install time: the install→pause gap can tick past `frozen`,
  // making pauseAt target "the past" (timing flake under retries=0).
  await page.clock.pauseAt(new Date(frozen.getTime() + 5_000));

  const pageErrors = await openMirrorSession(page, "fit", { theme: "light" });

  await feedFrame(page, FRAME_W, FRAME_H); // first frame: placeholder → drawn
  await page.waitForTimeout(250); // flush first-frame commits (hasReceivedFrame etc.)

  const before = await readCommits(page);
  for (let i = 0; i < 10; i++) {
    await feedFrame(page, FRAME_W, FRAME_H);
  }
  await page.waitForTimeout(300);

  const delta = (await readCommits(page)) - before;
  // ≤2 covers at most a stray delayed flush of first-frame work. WITHOUT
  // compare-before-set every feed allocated a new {w,h}, so React re-rendered
  // SessionView per frame: delta ≥10.
  expect(delta).toBeLessThanOrEqual(2);
  expect(pageErrors).toEqual([]);
});

test("dimension changes still re-render (guard does not over-suppress)", async ({
  page,
}) => {
  await installCommitCounter(page);
  await openMirrorSession(page, "fit", { theme: "light" });

  await feedFrame(page, FRAME_W, FRAME_H);
  await page.waitForTimeout(250);

  const before = await readCommits(page);
  // Alternate dimensions — frameSize must change state on every feed. The
  // 60 ms gap lets each React flush land separately (back-to-back evaluates
  // can coalesce into one commit, which would undercount).
  for (let i = 0; i < 6; i++) {
    const w = i % 2 === 0 ? FRAME_W + 2 : FRAME_W;
    const h = i % 2 === 0 ? FRAME_H + 2 : FRAME_H;
    await feedFrame(page, w, h);
    await page.waitForTimeout(60);
  }
  await page.waitForTimeout(300);

  const delta = (await readCommits(page)) - before;
  expect(delta).toBeGreaterThanOrEqual(6);
});

test("metrics updates are throttled to 4 Hz (leading edge)", async ({ page }) => {
  await openMirrorSession(page, "fit", { theme: "light" });
  await feedFrame(page, FRAME_W, FRAME_H);
  await page.waitForTimeout(250);

  // Leading edge: the first event applies immediately; the same-tick second
  // event falls inside the 250 ms window and must be dropped (deterministic —
  // both emits happen in one synchronous task).
  await page.evaluate(() => {
    window.__TAURI_MOCK__.emit("render:metrics", { latency_ms: 111 });
    window.__TAURI_MOCK__.emit("render:metrics", { latency_ms: 222 });
  });
  await expect(page.locator('[data-status-chip]')).toContainText("111 ms");

  // After the window, the next event applies.
  await page.waitForTimeout(300);
  await page.evaluate(() => {
    window.__TAURI_MOCK__.emit("render:metrics", { latency_ms: 333 });
  });
  await expect(page.locator('[data-status-chip]')).toContainText("333 ms");
});
