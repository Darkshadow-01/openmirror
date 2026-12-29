// Mirror View D3 — scale modes: cycling, persistence, touch accuracy under scroll.
// Mirror View D4 — rotation/size transition: duration present, reduced-motion
// honored, canvas backing re-synced to the FINAL frame size after the morph.
// Runs against the vite dev server (npx playwright test) with the zero-app-seam
// Tauri mock — no app code touched for testability.

import { test, expect, type Page } from "@playwright/test";
import {
  FRAME_W,
  FRAME_H,
  PORTRAIT_RATIO,
  LANDSCAPE_RATIO,
  openMirrorSession,
  openSessionMenu,
  waitForSessionPage,
  feedFrame,
  clickScaleButton,
  getFrameMetrics,
  setScrollTop,
  getScrollTop,
  clickCanvasAt,
  readTouches,
  readScrolls,
  readPersistedSettings,
  waitForFrameSettle,
  openSettingsSheet,
} from "../support/tauri-mock";

function expectFitFrame(m: Awaited<ReturnType<typeof getFrameMetrics>>) {
  expect(m.scale).toBe("fit");
  expect(m.overflow).toBe("hidden"); // requirement: no scrollbars in fit
  // Fits the viewport (content box) exactly at the binding constraint…
  expect(m.frameW).toBeLessThanOrEqual(m.contentW + 1);
  expect(m.frameH).toBeLessThanOrEqual(m.contentH + 1);
  // …with the exact aspect the frame's --frame-ratio declares (layout honors
  // the ratio var exactly; the caller asserts the var's value separately).
  expect(Math.abs(m.frameW / m.frameH - parseFloat(m.ratio))).toBeLessThanOrEqual(0.01);
  // Centered (fit keeps D2's items/justify-center).
  expect(Math.abs(m.frameLeft + m.frameW / 2 - (m.contentLeft + m.contentW / 2))).toBeLessThanOrEqual(1.5);
  expect(Math.abs(m.frameTop + m.frameH / 2 - (m.contentTop + m.contentH / 2))).toBeLessThanOrEqual(1.5);
}

test.describe("Mirror View — scale modes (D3)", () => {
  test("cycles fit → native → integer → fit with visibly distinct frame sizes", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    // The single-surface redesign dropped the sidebar/topbar, so at the
    // default 1280px the 1080px integer frame fits the content box and never
    // overflows X. Narrow the viewport (AFTER openMirrorSession — the helper
    // pins 1280×720) to keep this test exercising F4.4's BOTH-axes overflow
    // path (scrollable + start-aligned in X and Y).
    await page.setViewportSize({ width: 900, height: 720 });
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page); // D4: sizes animate — assert settled geometry

    // fit: container-query fit inside the viewport, exact aspect, centered.
    let m = await getFrameMetrics(page);
    expect(m.ratio).toBe(PORTRAIT_RATIO);
    expectFitFrame(m);
    expect(m.frameW).toBeLessThan(FRAME_W); // fit must be smaller than native here

    // Cycle to native: frame ≡ device px, container scrollable, not shrunk.
    await clickScaleButton(page);
    await page.waitForFunction(() => document.querySelector(".device-frame")?.dataset.scale === "native");
    await waitForFrameSettle(page);
    m = await getFrameMetrics(page);
    expect(m.overflow).toBe("auto");
    expect(Math.abs(m.frameW - FRAME_W)).toBeLessThanOrEqual(1);
    expect(Math.abs(m.frameH - FRAME_H)).toBeLessThanOrEqual(1);
    expect(m.scrollableY).toBe(true); // 960 > content height at 720p → overflow
    // Scroll-safe centering: vertically start-aligned (top = content top, i.e.
    // NOT pushed into negative offsets), horizontally centered while it fits.
    expect(Math.abs(m.frameTop - m.contentTop)).toBeLessThanOrEqual(1);
    expect(Math.abs(m.frameLeft + m.frameW / 2 - (m.contentLeft + m.contentW / 2))).toBeLessThanOrEqual(1.5);

    // Cycle to integer: exactly 2× native.
    await clickScaleButton(page);
    await page.waitForFunction(() => document.querySelector(".device-frame")?.dataset.scale === "integer");
    await waitForFrameSettle(page);
    m = await getFrameMetrics(page);
    expect(m.overflow).toBe("auto");
    expect(Math.abs(m.frameW - 2 * FRAME_W)).toBeLessThanOrEqual(1);
    expect(Math.abs(m.frameH - 2 * FRAME_H)).toBeLessThanOrEqual(1);
    expect(m.scrollableY).toBe(true);
    expect(m.scrollableX).toBe(true); // 1080 > content width → overflows both axes
    // Start-aligned (reachable) in both axes when overflowing both.
    expect(Math.abs(m.frameLeft - m.contentLeft)).toBeLessThanOrEqual(1);
    expect(Math.abs(m.frameTop - m.contentTop)).toBeLessThanOrEqual(1);

    // Cycle back to fit: D2 layout restored, scrollbars gone.
    await clickScaleButton(page);
    await page.waitForFunction(() => document.querySelector(".device-frame")?.dataset.scale === "fit");
    await waitForFrameSettle(page);
    m = await getFrameMetrics(page);
    expectFitFrame(m);

    expect(pageErrors).toEqual([]);
  });

  test("persists defaultScaleMode via set_app_setting and restores it on next load", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);

    await clickScaleButton(page); // fit → native
    await page.waitForFunction(() => document.querySelector(".device-frame")?.dataset.scale === "native");

    const writes = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls
        .filter((c) => c.cmd === "set_app_setting")
        .map((c) => c.args),
    );
    expect(writes).toContainEqual({
      key: "default_scale_mode",
      value: JSON.stringify("native"),
    });
    const stored = await readPersistedSettings(page);
    expect(stored.defaultScaleMode).toBe("native");

    // SAS verification is locked always-on in the UI (never persisted off).
    await openSettingsSheet(page);
    const sheet = page.getByRole("dialog", { name: "Settings" });
    await sheet.getByRole("tab", { name: "Security" }).click();
    const sasSwitch = sheet.getByRole("switch", { name: "Code verification" });
    await expect(sasSwitch).toHaveAttribute("aria-checked", "true");
    await expect(sasSwitch).toBeDisabled();
    await page.keyboard.press("Escape");

    // Fresh load: get_app_settings returns the persisted mode, and the
    // session is re-established through the real connect path again.
    await page.goto("/");
    await waitForSessionPage(page);
    const readsAfter = await page.evaluate(
      () => window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "get_app_settings").length,
    );
    expect(readsAfter).toBeGreaterThan(0);
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page); // D4: placeholder → native sizes morph first

    const m = await getFrameMetrics(page);
    expect(m.scale).toBe("native"); // starts in the persisted mode, no click
    expect(Math.abs(m.frameW - FRAME_W)).toBeLessThanOrEqual(1);
    expect(Math.abs(m.frameH - FRAME_H)).toBeLessThanOrEqual(1);

    expect(pageErrors).toEqual([]);
  });

  test("maps touch from canvas-relative coords under container scroll in native mode", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "native");
    await feedFrame(page, FRAME_W, FRAME_H);
    // canvasSize (the D1 `width` field) re-synced to the native frame CSS size.
    await page.waitForFunction(
      (w: number) => (document.querySelector("#mirror-canvas") as HTMLCanvasElement).width === w,
      FRAME_W,
    );

    let m = await getFrameMetrics(page);
    expect(m.overflow).toBe("auto");
    expect(m.scrollableY).toBe(true);
    expect(Math.abs(m.frameW - FRAME_W)).toBeLessThanOrEqual(1);
    expect(Math.abs(m.frameH - FRAME_H)).toBeLessThanOrEqual(1);
    // Top-left reachable: frame starts at the content origin, not at negative offsets.
    expect(Math.abs(m.frameTop - m.contentTop)).toBeLessThanOrEqual(1);

    // Wheel over the BACKDROP pans the container natively (no wheel handler there).
    const backdropX = m.contentLeft + m.contentW - 20;
    const backdropY = m.contentTop + m.contentH - 20;
    await page.mouse.move(backdropX, backdropY);
    await page.mouse.wheel(0, 120);
    await expect.poll(() => getScrollTop(page)).toBeGreaterThan(0);
    const scroll1 = await getScrollTop(page);

    // Click at element-relative (150, 400) — well inside the visible region.
    const EX = 150;
    const EY = 400;
    const rect1 = await page.evaluate(
      () => (document.querySelector("#mirror-canvas") as HTMLCanvasElement).getBoundingClientRect().top,
    );
    expect(rect1 + EY).toBeGreaterThan(100); // below the session toolbar band
    expect(rect1 + EY).toBeLessThan(700); // on screen
    await clickCanvasAt(page, EX, EY);
    const touches1 = await readTouches(page);
    const down1 = touches1.filter((t) => t.action === "down").pop();
    expect(down1).toBeTruthy();

    // D1 contract: width/height are the CANVAS sizes (540×960 in native —
    // re-synced despite the layout change), x/y element-relative.
    expect(down1!.width).toBe(FRAME_W);
    expect(down1!.height).toBe(FRAME_H);
    expect(down1!.frame_w).toBe(FRAME_W);
    expect(down1!.frame_h).toBe(FRAME_H);
    expect(Math.abs(down1!.x - EX)).toBeLessThanOrEqual(1);
    expect(Math.abs(down1!.y - EY)).toBeLessThanOrEqual(1);
    // Proportional device mapping: dev_x = clickOffsetX / canvasCssW * frame_w.
    const deviceX1 = (down1!.x / down1!.width) * down1!.frame_w;
    const deviceY1 = (down1!.y / down1!.height) * down1!.frame_h;
    expect(Math.abs(deviceX1 - (EX / FRAME_W) * FRAME_W)).toBeLessThanOrEqual(2);
    expect(Math.abs(deviceY1 - (EY / FRAME_H) * FRAME_H)).toBeLessThanOrEqual(2);

    // Change the container scroll — the SAME element-relative click must map identically.
    const scroll2 = await setScrollTop(page, scroll1 + 220);
    expect(scroll2).toBeGreaterThan(scroll1);
    const rect2 = await page.evaluate(
      () => (document.querySelector("#mirror-canvas") as HTMLCanvasElement).getBoundingClientRect().top,
    );
    expect(Math.abs(rect2 - rect1)).toBeGreaterThan(100); // the frame really moved
    expect(rect2 + EY).toBeGreaterThan(100); // still on screen, below toolbar
    expect(rect2 + EY).toBeLessThan(700);
    await clickCanvasAt(page, EX, EY);
    const down2 = (await readTouches(page)).filter((t) => t.action === "down").pop();
    expect(down2).toBeTruthy();
    expect(Math.abs(down2!.x - down1!.x)).toBeLessThanOrEqual(1); // scroll-immune
    expect(Math.abs(down2!.y - down1!.y)).toBeLessThanOrEqual(1);
    expect(down2!.width).toBe(FRAME_W);
    const deviceX2 = (down2!.x / down2!.width) * down2!.frame_w;
    expect(Math.abs(deviceX2 - deviceX1)).toBeLessThanOrEqual(2);

    // Documented wheel decision: wheel over the canvas still reaches the device
    // via send_scroll (the container may pan too — see the ponytail comment in
    // handleWheel; no custom pan logic in D3). Move to element (150, 400) of the
    // canvas so the wheel targets the canvas itself.
    const scrollsBefore = (await readScrolls(page)).length;
    const cv = await page.evaluate(() => {
      const r = (document.querySelector("#mirror-canvas") as HTMLCanvasElement).getBoundingClientRect();
      return { x: r.left + 150, y: r.top + 400 };
    });
    await page.mouse.move(cv.x, cv.y);
    await page.mouse.wheel(40, -30);
    await expect.poll(async () => (await readScrolls(page)).length).toBeGreaterThan(scrollsBefore);
    const lastScroll = (await readScrolls(page)).slice(-1)[0];
    expect(lastScroll.hscroll).toBeGreaterThan(0); // deltaX>0 → AXIS_HSCROLL>0
    expect(lastScroll.vscroll).toBeGreaterThan(0); // deltaY<0 → AXIS_VSCROLL>0

    expect(pageErrors).toEqual([]);
  });

  test("Rotate sends quarter-turns and rotated frames update layout and touch mapping", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);

    await openSessionMenu(page);
    const rot = page.locator(
      '[role="dialog"][aria-label="Session menu"] [data-key="rotate"]',
    );
    await expect(rot).not.toHaveAttribute("aria-disabled", "true");
    await rot.click();
    await rot.click();
    await page.keyboard.press("Escape");
    const rotations = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls
        .filter((c) => c.cmd === "send_rotate")
        .map((c) => c.args),
    );
    expect(rotations).toEqual([
      { serial: "MOCKUSB1", rotation: 1 },
      { serial: "MOCKUSB1", rotation: 2 },
    ]);

    // Device applies the quarter-turn → landscape frame dimensions → layout
    // aspect and canvas backing follow, with no distortion in fit mode.
    await feedFrame(page, FRAME_H, FRAME_W);
    await waitForFrameSettle(page);
    const m = await getFrameMetrics(page);
    expect(m.ratio).toBe(LANDSCAPE_RATIO);
    expectFitFrame(m);
    await expect
      .poll(() =>
        page.evaluate(() => {
          const f = document.querySelector(".device-frame")!;
          const c = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
          const r = f.getBoundingClientRect();
          return (
            c.width === Math.floor(r.width * window.devicePixelRatio) &&
            c.height === Math.floor(r.height * window.devicePixelRatio)
          );
        }),
      )
      .toBe(true);

    // Touch payload carries the live canvas CSS size and rotated frame dims;
    // proportional mapping lands at the matching landscape device point.
    const EX = 180;
    const EY = 220;
    const live = await page.evaluate(() => {
      const r = (
        document.querySelector("#mirror-canvas") as HTMLCanvasElement
      ).getBoundingClientRect();
      return { w: r.width, h: r.height };
    });
    await clickCanvasAt(page, EX, EY);
    const touches = await readTouches(page);
    const down = touches.filter((t) => t.action === "down").pop();
    expect(down).toBeTruthy();
    expect(down!.frame_w).toBe(FRAME_H);
    expect(down!.frame_h).toBe(FRAME_W);
    expect(down!.width).toBe(Math.round(live.w));
    expect(down!.height).toBe(Math.round(live.h));
    expect(Math.abs(down!.x - EX)).toBeLessThanOrEqual(1.5);
    expect(Math.abs(down!.y - EY)).toBeLessThanOrEqual(1.5);
    const deviceX = (down!.x / down!.width) * down!.frame_w;
    const deviceY = (down!.y / down!.height) * down!.frame_h;
    expect(Math.abs(deviceX - (EX / live.w) * FRAME_H)).toBeLessThanOrEqual(2);
    expect(Math.abs(deviceY - (EY / live.h) * FRAME_W)).toBeLessThanOrEqual(2);

    expect(pageErrors).toEqual([]);
  });

  test("feeds portrait then landscape frames and the frame aspect follows (rotation path)", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page); // D4: settled geometry only
    let m = await getFrameMetrics(page);
    expect(m.ratio).toBe(PORTRAIT_RATIO);
    expect(Math.abs(m.frameW / m.frameH - FRAME_W / FRAME_H)).toBeLessThanOrEqual(0.01);

    await feedFrame(page, FRAME_H, FRAME_W); // device rotated → landscape frame
    await waitForFrameSettle(page);
    m = await getFrameMetrics(page);
    expect(m.ratio).toBe(LANDSCAPE_RATIO);
    expect(Math.abs(m.frameW / m.frameH - FRAME_H / FRAME_W)).toBeLessThanOrEqual(0.01);
    expect(m.scale).toBe("fit");
    expectFitFrame(m);

    expect(pageErrors).toEqual([]);
  });

  test("runs a size transition on the device frame (D4)", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);

    const t = await page.evaluate(() => {
      const cs = getComputedStyle(document.querySelector(".device-frame")!);
      return { duration: cs.transitionDuration, property: cs.transitionProperty };
    });
    // width/height are the transitioned pair; aspect-ratio intentionally absent
    // (a snapping ratio jump-cuts the morph — see the .device-frame comment in
    // globals.css for the full D4 rationale).
    expect(parseFloat(t.duration.split(",")[0])).toBeGreaterThan(0);
    expect(t.property).toContain("width");
    expect(t.property).toContain("height");
    expect(t.property).not.toContain("aspect-ratio");

    expect(pageErrors).toEqual([]);
  });

  test("disables the size transition under prefers-reduced-motion (D4)", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await page.emulateMedia({ reducedMotion: "reduce" });
    await feedFrame(page, FRAME_W, FRAME_H);

    const duration = await page.evaluate(
      () => getComputedStyle(document.querySelector(".device-frame")!).transitionDuration,
    );
    expect(duration === "none" || parseFloat(duration) === 0).toBe(true);

    // Instant layout path: no transitionend ever fires, so the frameSize effect
    // must leave both the geometry and the canvas backing already correct.
    const m = await getFrameMetrics(page);
    expectFitFrame(m);
    await expect
      .poll(() =>
        page.evaluate(() => {
          const f = document.querySelector(".device-frame")!;
          const c = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
          return c.width === Math.floor(f.getBoundingClientRect().width * devicePixelRatio);
        }),
      )
      .toBe(true);

    expect(pageErrors).toEqual([]);
  });

  test("re-syncs canvas backing to the final frame size after the rotation transition (D4)", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);

    // backing == frame CSS size × DPR once settled (portrait).
    const readState = () =>
      page.evaluate(() => {
        const f = document.querySelector(".device-frame")!;
        const c = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
        const r = f.getBoundingClientRect();
        return {
          backing: c.width,
          rectW: r.width,
          rectH: r.height,
          dpr: window.devicePixelRatio,
          ok:
            c.width === Math.floor(r.width * window.devicePixelRatio) &&
            c.height === Math.floor(r.height * window.devicePixelRatio),
        };
      });
    await expect.poll(async () => (await readState()).ok).toBe(true);
    const before = await readState();

    // Device rotates → new frame dims → --frame-ratio swap → 150ms morph.
    // The frameSize effect syncs at transition START (from-value = portrait), so
    // without the transitionend sync the backing would stay at `before.backing`
    // forever — the poll below is the stuck-backing proof. expect.poll also
    // absorbs the transitionend → React handler timing.
    await feedFrame(page, FRAME_H, FRAME_W);
    await waitForFrameSettle(page);
    await expect.poll(async () => (await readState()).ok).toBe(true);

    const after = await readState();
    expect(after.backing).not.toBe(before.backing); // backing really changed
    expect(after.rectW).toBeGreaterThan(after.rectH); // landscape
    expect(after.backing).toBe(Math.floor(after.rectW * after.dpr));

    expect(pageErrors).toEqual([]);
  });

  test("measures the touch payload live during a mode-switch morph (D3/D4)", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);

    // Settled fit width — the stale value a pre-fix payload would carry.
    const fitW = Math.round(
      await page.evaluate(
        () => (document.querySelector("#mirror-canvas") as HTMLCanvasElement).getBoundingClientRect().width,
      ),
    );

    // fit→native starts the D4 150ms size morph. Freeze it mid-flight via the
    // Web Animations API so layout is static while we tap: a tap during the
    // morph must carry the canvas's ACTUAL current CSS size — a state snapshot
    // taken at transition start would still hold the stale fit width (review
    // D3/D4 finding 1).
    await clickScaleButton(page);
    let frozen = false;
    try {
      await page.waitForFunction(() => document.getAnimations().length > 0, undefined, { timeout: 1000 });
      frozen = await page.evaluate(() => {
        for (const a of document.getAnimations()) {
          a.pause();
          a.currentTime = 75;
        }
        return true;
      });
    } catch {
      // Morph already finished (slow CI): payload below must still match live.
    }

    const live = await page.evaluate(() => {
      const r = (document.querySelector("#mirror-canvas") as HTMLCanvasElement).getBoundingClientRect();
      return { w: r.width, h: r.height };
    });

    await clickCanvasAt(page, 100, 100);
    const touches = await readTouches(page);
    const t = touches[touches.length - 1];
    expect(t).toBeTruthy();
    // Payload width/height == the canvas's LIVE CSS size (rounded for u32)
    expect(t.width).toBe(Math.round(live.w));
    expect(t.height).toBe(Math.round(live.h));
    expect(t.frame_w).toBe(FRAME_W); // frame dims stay fresh from the frame payload
    // x/y stay canvas-element-relative (offsetX) under the morph + scrollbars
    expect(Math.abs(t.x - 100)).toBeLessThanOrEqual(1.5);
    expect(Math.abs(t.y - 100)).toBeLessThanOrEqual(1.5);
    if (frozen) {
      // Prove the window is real: mid-morph width ≠ settled fit width, so a
      // stale payload (fit) would have failed the live-equality assertion above.
      expect(Math.round(live.w)).not.toBe(fitW);
    }

    expect(pageErrors).toEqual([]);
  });
});
