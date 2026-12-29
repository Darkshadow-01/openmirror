// Phase 4 (#71) — native wgpu surface receive path.
// The render:frame ping may report `native_surface: true` (frame already
// composited on the GPU surface). The WebView must skip the frame:// pull,
// still clear the pre-frame placeholder, keep the #mirror-canvas input/a11y
// layer, and accept the frame:// fallback path when native is absent/false.

import { test, expect } from "@playwright/test";
import {
  FRAME_W,
  FRAME_H,
  openMirrorSession,
  openSessionMenu,
  waitForSessionPage,
  feedFrame,
  feedNativeFrame,
  clickCanvasAt,
  readTouches,
  waitForFrameSettle,
} from "../support/tauri-mock";

test.describe("Native video surface path (#71)", () => {
  test("native frame skips frame:// pull but still maps input and keeps fallback", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await waitForSessionPage(page);

    await feedNativeFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);

    // Placeholder clears and aspect updates without any frame:// fetch.
    await page.waitForFunction(() => !document.querySelector("[data-frame-placeholder]"));
    const status = await page.evaluate(() => ({
      fetches: window.__TAURI_MOCK__.frameFetches,
      ratio: (document.querySelector(".device-frame") as HTMLElement).style.getPropertyValue(
        "--frame-ratio",
      ),
      canvas: (() => {
        const c = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
        return { role: c.getAttribute("role"), label: c.getAttribute("aria-label"), tab: c.tabIndex };
      })(),
    }));
    expect(status.fetches).toBe(0);
    expect(status.ratio).toBe(String(FRAME_W / FRAME_H));
    expect(status.canvas.role).toBe("img");
    expect(status.canvas.label).toMatch(/Screen mirror from /);
    expect(status.canvas.tab).toBeGreaterThanOrEqual(0);

    // Input mapping remains canvas-relative: tap the visual center.
    const rect = await page.evaluate(() => {
      const r = (document.querySelector("#mirror-canvas") as HTMLCanvasElement).getBoundingClientRect();
      return { w: r.width, h: r.height };
    });
    await clickCanvasAt(page, rect.w / 2, rect.h / 2);
    await expect
      .poll(async () => (await readTouches(page)).length)
      .toBeGreaterThanOrEqual(2);
    const touches = await readTouches(page);
    const down = touches.find((t) => t.action === "down")!;
    expect(down.frame_w).toBe(FRAME_W);
    expect(down.frame_h).toBe(FRAME_H);
    expect(down.width).toBe(Math.round(rect.w));
    expect(down.height).toBe(Math.round(rect.h));
    // Canvas-element-relative payload maps proportionally to device frame px.
    expect(Math.abs(down.x - rect.w / 2)).toBeLessThanOrEqual(1);
    expect(Math.abs(down.y - rect.h / 2)).toBeLessThanOrEqual(1);
    expect(Math.abs((down.x / down.width) * FRAME_W - FRAME_W / 2)).toBeLessThanOrEqual(2);
    expect(Math.abs((down.y / down.height) * FRAME_H - FRAME_H / 2)).toBeLessThanOrEqual(2);

    // Fallback still works: a non-native frame pulls frame:// and paints.
    // Same dims → no D4 resize transition, so the backing store is not cleared.
    await feedFrame(page, FRAME_W, FRAME_H);
    await expect.poll(() => page.evaluate(() => window.__TAURI_MOCK__.frameFetches)).toBe(1);
    await expect
      .poll(() =>
        page.evaluate(() => {
          const c = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
          const d = c.getContext("2d")!.getImageData(c.width / 2, c.height / 2, 1, 1).data;
          return d[2] > d[0] && d[3] === 255;
        }),
      )
      .toBe(true);

    expect(pageErrors).toEqual([]);
  });

  test("headless fallback pulls frame:// and paints deterministically", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", {
      capabilities: { native_surface: false },
    });
    await waitForSessionPage(page);
    expect(
      await page.evaluate(() =>
        window.__TAURI_MOCK__.calls.some((c) => c.cmd === "get_capabilities"),
      ),
    ).toBe(true);
    expect(await page.evaluate(() => window.__TAURI_MOCK__.frameFetches)).toBe(0);

    // No native presentation: the renderer must take the frame:// pull path.
    await feedFrame(page, FRAME_W, FRAME_H);
    await expect
      .poll(() => page.evaluate(() => window.__TAURI_MOCK__.frameFetches))
      .toBe(1);
    await expect
      .poll(() =>
        page.evaluate(() => {
          const c = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
          const d = c.getContext("2d")!.getImageData(c.width / 2, c.height / 2, 1, 1).data;
          return d[2] > d[0] && d[3] === 255;
        }),
      )
      .toBe(true);
    expect(pageErrors).toEqual([]);
  });

  test("emits the DOM frame rect for native surface alignment", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await waitForSessionPage(page);
    await feedNativeFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await page.waitForFunction(() => !document.querySelector("[data-frame-placeholder]"));

    const expected = await page.evaluate(() => {
      const r = (document.querySelector(".device-frame") as HTMLElement).getBoundingClientRect();
      return { x: r.left, y: r.top, width: r.width, height: r.height };
    });
    const emitted = await expect
      .poll(() =>
        page.evaluate(() => {
          const calls = window.__TAURI_MOCK__.calls.filter(
            (c) => c.cmd === "plugin:event|emit" && c.args?.event === "surface:rect",
          );
          return calls.length ? calls[calls.length - 1].args.payload : null;
        }),
      )
      .not.toBeNull()
      .then(() =>
        page.evaluate(() => {
          const calls = window.__TAURI_MOCK__.calls.filter(
            (c) => c.cmd === "plugin:event|emit" && c.args?.event === "surface:rect",
          );
          return calls[calls.length - 1].args.payload as {
            x: number;
            y: number;
            width: number;
            height: number;
          };
        }),
      );

    expect(emitted.width).toBeGreaterThan(0);
    expect(emitted.height).toBeGreaterThan(0);
    expect(Math.abs(emitted.x - expected.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(emitted.y - expected.y)).toBeLessThanOrEqual(1);
    expect(Math.abs(emitted.width - expected.width)).toBeLessThanOrEqual(1);
    expect(Math.abs(emitted.height - expected.height)).toBeLessThanOrEqual(1);

    // Session menu still opens (accessibility layer intact over native frames).
    await openSessionMenu(page);
    await expect(page.getByRole("dialog", { name: "Session menu" })).toBeVisible();
    expect(pageErrors).toEqual([]);
  });
});
