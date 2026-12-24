// U1 — HF findings 1–12 proofs (docs/Mirror_View_Plan.md §11 Wave 2).
// Each test maps to a frozen scorecard finding; the dialog/shortcut findings
// (6, 11, 12) are covered in flows/session-flow.spec.ts "Keyboard Shortcuts".

import { test, expect } from "@playwright/test";
import {
  installTauriMock,
  openMirrorSession,
  openConnectPopover,
  openSessionMenu,
  feedFrame,
  readTouches,
  waitForFrameSettle,
  FRAME_W,
  FRAME_H,
} from "../support/tauri-mock";

/** Feed frames on an interval so the 1 Hz stall watchdog never fires while a
 *  test is asserting something else (the watchdog is under test only in the
 *  dedicated HF 1 case below). */
async function keepAlive(
  page: import("@playwright/test").Page,
  ms: number,
): Promise<void> {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    await feedFrame(page, FRAME_W, FRAME_H);
    await page.waitForTimeout(Math.min(800, until - Date.now()));
  }
}

test.describe("HF 1 — frozen-frame feedback", () => {
  test("session:ended shows the stalled overlay; a fresh frame clears it", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await expect(page.locator('[data-overlay="stalled"]')).toHaveCount(0);

    // Disconnect is EVENT-DRIVEN (device test 2026-10-11): Rust emits
    // session:ended on real transport death. Frame SILENCE is not death —
    // MediaProjection legitimately goes quiet on a static screen, so the
    // old 2s frame-gap watchdog fired false "Connection lost" on idle phones.
    await page.evaluate(() =>
      (window as unknown as { __TAURI_MOCK__: { emit(e: string, p: unknown): void } }).__TAURI_MOCK__.emit(
        "session:ended",
        "MOCKUSB1",
      ),
    );
    const stalled = page.locator('[data-overlay="stalled"]');
    await expect(stalled).toBeVisible();
    await expect(stalled).toContainText("Connection lost");
    await expect(stalled).toContainText(/No frames from MOCKUSB1 for \d+s/);

    // Chip gate includes `stalled` (code-review 🟡1): without it the chip
    // unmounts when the stall resets hasReceivedFrame and "Stalled" is
    // unreachable. It may read "Reconnecting…" while start_raw_session is in
    // flight — the mock resolves, so the state settles to "Stalled".
    // aria-hidden: single-announcer arbitration — the sr-only region above is
    // THE voice; the chip is a visual layer (a11y F2).
    await expect(page.locator("[data-status-chip]")).toContainText("Stalled");
    await expect(page.locator("[data-status-chip]")).toHaveAttribute("aria-hidden", "true");
    // Retry affordance in EVERY stall state (code-review 🟡4) — this is the
    // non-error stall (connected, seconds ticking), formerly error-only.
    await expect(stalled.getByRole("button", { name: "Try again" })).toBeVisible();

    // Recovery: the heartbeat clears the state in the frame handler itself.
    await feedFrame(page, FRAME_W, FRAME_H);
    await expect(stalled).toHaveCount(0);
    await expect(page.locator("[data-status-chip]")).toContainText("Live");
  });
});

test.describe("HF 2 — device-choice hijack", () => {
  test("disconnect returns to the hint card and stays there (no bounce)", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    const disconnect = page.locator('[role="toolbar"] [data-key="disconnect"]');
    await expect(disconnect).toBeVisible();
    await disconnect.click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText("Disconnect from MOCKUSB1?");
    await dialog.getByRole("button", { name: "Disconnect", exact: true }).click();
    // Single surface (redesign §1): the pre-session state is the hint card,
    // reached IN PLACE — there is no Dashboard to navigate to any more.
    await expect(page.locator("[data-hint]")).toBeVisible({ timeout: 5000 });
    await expect(page).toHaveURL("/");

    // First-sighting state is module-scope: the remount must NOT
    // auto-connect again (the old effect did — bounce straight back in).
    await page.waitForTimeout(1500);
    await expect(page).toHaveURL("/");
    await expect(page.locator("#mirror-canvas")).toHaveCount(0);
    await expect(page.locator("[data-hint]")).toBeVisible();
  });

  test("autoConnectUsb off: the picker waits for a manual Connect", async ({
    page,
  }) => {
    await installTauriMock(page, "fit", { autoConnectUsb: false });
    await page.goto("/");
    await page.waitForLoadState("networkidle");
    await page.waitForTimeout(1500);
    expect(page.url()).not.toContain("/session/");
    // No session: the surface shows the hint card, not a canvas.
    await expect(page.locator("[data-hint]")).toBeVisible({ timeout: 5000 });

    // Manual connect still works (choice belongs to the user) — via the
    // dock's Connect pill → picker → the device card's Connect button.
    await openConnectPopover(page);
    const pop = page.locator('[role="dialog"][aria-label="Connect a device"]');
    await pop.locator("button:has-text('Connect')").first().click();
    await expect(page.locator("#mirror-canvas")).toBeVisible({ timeout: 5000 });
    await expect(page).toHaveURL("/"); // in-place, never /session/
  });

  test("failed first auto-connect attempt never retries", async ({ page }) => {
    await installTauriMock(page, "fit", { failPortForward: true });
    await page.goto("/");
    await page.waitForLoadState("networkidle");
    await page.waitForTimeout(1500);
    const forwards = await page.evaluate(
      () => window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "forward_port").length,
    );
    expect(forwards).toBe(1); // exactly one attempt — no 500ms retry loop
    expect(page.url()).not.toContain("/session/");
    await expect(page.locator("[data-hint]")).toBeVisible({ timeout: 5000 });
  });
});

test.describe("HF 3 — lost-pointer cancel", () => {
  test("drag off-canvas still terminates the pointer", async ({ page }) => {
    await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    const box = (await page.locator("#mirror-canvas").boundingBox())!;
    const cx = box.x + box.width / 2;
    const cy = box.y + box.height / 2;

    await page.mouse.move(cx, cy);
    await page.mouse.down();
    await page.mouse.move(4, 4); // outside the canvas — capture keeps it alive
    await page.mouse.up();
    const touches = await readTouches(page);
    expect(touches.at(-1)?.action).toBe("up");
    expect(touches.at(-1)?.x).toBeLessThan(0); // out-of-canvas offset, Rust clamps
  });

  test("window blur mid-press sends cancel", async ({ page }) => {
    await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    const box = (await page.locator("#mirror-canvas").boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.evaluate(() => window.dispatchEvent(new Event("blur")));
    const touches = await readTouches(page);
    expect(touches.at(-1)?.action).toBe("cancel");
    await page.mouse.up(); // id already cleared — must not double-send
    const after = await readTouches(page);
    expect(after.at(-1)?.action).toBe("cancel");
  });
});

test.describe("HF 4 — persistent status chip", () => {
  test("dock is permanent: the chip stays visible and reports latency after idle", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await page.mouse.move(640, 100);
    await keepAlive(page, 3600); // frames flowing the whole time (no stall)

    // §1.1 retires the 3s auto-hide: the dock (and the chip inside it) never
    // leaves. This replaces the old "hides at 3s" pin — the hide is GONE.
    const dock = page.locator('[role="toolbar"]');
    await expect(dock).toHaveClass(/opacity-100/);
    await expect(dock).toHaveCSS("opacity", "1");
    await expect(dock).toHaveCSS("pointer-events", "auto");
    const chip = page.locator("[data-status-chip]");
    await expect(chip).toBeVisible();
    await expect(chip).toContainText("Live");

    // Latency >100ms flips the digits to the amber warning token.
    await page.waitForTimeout(300); // metrics throttle window
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("render:metrics", { latency_ms: 150 }),
    );
    await expect(chip).toContainText("150 ms");
    expect(await chip.innerHTML()).toContain("color-warning");
  });
});

test.describe("HF 5 — scale state visible", () => {
  test("scale chip cycles Fit → Native → 2× and labels the next state", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    // §2 moved Scale into the session menu — open it once and drive the row
    // directly (the pill would TOGGLE the menu closed on a second open).
    await openSessionMenu(page);
    const chip = page.locator("[data-scale-chip]");
    const row = page.locator('[data-key="scale"]');
    await expect(chip).toHaveText("Fit");
    await expect(row).toHaveAttribute("aria-label", /Scale Fit — switch to Native/);

    await row.click();
    await expect(chip).toHaveText("Native");
    await expect(row).toHaveAttribute(
      "aria-label",
      /Scale Native — switch to 2×/,
    );

    await row.click();
    await expect(chip).toHaveText("2×");
    await row.click();
    await expect(chip).toHaveText("Fit");
  });
});

test.describe("HF 7 + 10 — success-gated actions, Rotate", () => {
  test("screenshot arms with a live frame; Rotate sends quarter-turns", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit"); // no frame yet
    const shot = page.locator('[data-key="screenshot"]');
    await expect(shot).toHaveAttribute("aria-disabled", "true");
    await shot.click({ force: true });
    let cmds = await page.evaluate(() => window.__TAURI_MOCK__.calls.map((c) => c.cmd));
    expect(cmds).not.toContain("take_screenshot"); // guard, not just styling

    // Rotate lives in the session menu and is gated on a live frame.
    await openSessionMenu(page);
    const rot = page.locator(
      '[role="dialog"][aria-label="Session menu"] [data-key="rotate"]',
    );
    await expect(rot).toHaveAttribute("aria-disabled", "true");
    await expect(rot).toHaveAttribute("aria-label", /Waiting for a live frame/);
    await rot.click({ force: true });
    cmds = await page.evaluate(() => window.__TAURI_MOCK__.calls.map((c) => c.cmd));
    expect(cmds).not.toContain("send_rotate");
    await page.keyboard.press("Escape");

    await feedFrame(page, FRAME_W, FRAME_H);
    await expect(shot).not.toHaveAttribute("aria-disabled", "true");
    await shot.click();
    cmds = await page.evaluate(() => window.__TAURI_MOCK__.calls.map((c) => c.cmd));
    expect(cmds).toContain("take_screenshot");

    await openSessionMenu(page);
    await expect(rot).not.toHaveAttribute("aria-disabled", "true");
    await rot.click();
    await rot.click();
    const rotations = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls
        .filter((c) => c.cmd === "send_rotate")
        .map((c) => c.args),
    );
    expect(rotations).toEqual([
      { serial: "MOCKUSB1", rotation: 1 },
      { serial: "MOCKUSB1", rotation: 2 },
    ]);
  });

  test("Rotate stays honestly disabled when the capability is off", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit", { capabilities: { rotate: false } });
    await feedFrame(page, FRAME_W, FRAME_H);
    await openSessionMenu(page);
    const rot = page.locator(
      '[role="dialog"][aria-label="Session menu"] [data-key="rotate"]',
    );
    await expect(rot).toHaveAttribute("aria-disabled", "true");
    await expect(rot).toHaveAttribute(
      "aria-label",
      /Rotation control is not available in this build/,
    );
    await rot.click({ force: true });
    const cmds = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.map((c) => c.cmd),
    );
    expect(cmds).not.toContain("send_rotate");
  });
});

test.describe("HF 8 — top-edge dock (3s auto-hide retired by §1.1)", () => {
  test("pass-through: empty strip and display-only groups never block the canvas", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await page.mouse.move(640, 100); // toolbar visible state
    await expect(page.locator('[role="toolbar"]')).toHaveClass(/opacity-100/);

    // Canvas-relative (16,16) = viewport y≈80, inside the old dead band under
    // the display-only left group: must hit the canvas immediately, no wait.
    const pt = await page.evaluate(() => {
      const r = document.querySelector("#mirror-canvas")!.getBoundingClientRect();
      return { x: r.left + 16, y: r.top + 16 };
    });
    const hit = await page.evaluate(
      ([x, y]) => document.elementFromPoint(x as number, y as number)?.id,
      [pt.x, pt.y],
    );
    expect(hit).toBe("mirror-canvas");
  });

  test("wide-frame pass-through: top-left and mid-strip hit the canvas while visible", async ({
    page,
  }) => {
    // Integer = wide frame: its right edge reaches the controls, so this mode
    // pins both the display-only path (top-left) and the empty strip between
    // the center stats and the right-hand controls.
    await openMirrorSession(page, "integer");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await page.mouse.move(640, 100);
    await expect(page.locator('[role="toolbar"]')).toHaveClass(/opacity-100/);

    const pts = await page.evaluate(() => {
      const r = document.querySelector("#mirror-canvas")!.getBoundingClientRect();
      // The strip is measured from the CLUSTER's leading edge: U2's nav
      // cluster leads the controls group (gaps between controls are only
      // 4px), so the first [data-key] — not any later button like rotate —
      // is the group's left anchor. The -40 offset stays ~34px left of the
      // group box (nav-back sits 6px inside it via the group's pl-1.5):
      // still in the empty strip between the center stats and the controls.
      const c = document
        .querySelector('[role="toolbar"] [data-key]')!
        .getBoundingClientRect();
      return [
        { label: "top-left", x: r.left + 16, y: r.top + 16 },
        { label: "mid-strip", x: c.left - 40, y: r.top + 16 },
      ];
    });
    for (const p of pts) {
      const hit = await page.evaluate(
        ([x, y]) => document.elementFromPoint(x as number, y as number)?.id,
        [p.x, p.y],
      );
      expect(hit, `${p.label} must pass through the visible toolbar`).toBe(
        "mirror-canvas",
      );
    }
  });

  test("no yield: parked on a control the permanent dock stays live at 3s", async ({
    page,
  }) => {
    // §1.1 retires the 3s auto-hide (and the C1/C2/C3 yield contract with it).
    // The inverse pins the replacement: idle changes NOTHING — the parked
    // control remains the hit target, pointer-events never flip to none.
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await page.mouse.move(640, 100);
    const dock = page.locator('[role="toolbar"]');
    await expect(dock).toHaveClass(/opacity-100/);

    const disconnect = page.locator('[role="toolbar"] [data-key="disconnect"]');
    await disconnect.hover(); // parks on the control — the old 3s clock

    // Frames fed throughout so the HF 1 watchdog doesn't add its own overlay.
    await keepAlive(page, 3600);
    await expect(dock).toHaveClass(/opacity-100/);
    await expect(dock).toHaveCSS("opacity", "1", { timeout: 150 });
    expect(
      await disconnect.evaluate((el) => getComputedStyle(el).pointerEvents),
    ).toBe("auto");

    // The parked pixel resolves to the CONTROL (a live target) — never the
    // canvas, never a hidden-but-there affordance.
    const parked = await page.evaluate(() => {
      const r = document
        .querySelector('[role="toolbar"] [data-key="disconnect"]')!
        .getBoundingClientRect();
      return (
        document
          .elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)
          ?.closest("[data-key]")
          ?.getAttribute("data-key") ?? null
      );
    });
    expect(parked).toBe("disconnect");

    expect(pageErrors).toEqual([]);
  });

  test("controls remain real targets while visible (Disconnect → confirm dialog)", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await page.mouse.move(640, 100);
    await expect(page.locator('[role="toolbar"]')).toHaveClass(/opacity-100/);

    const disconnect = page.locator('[role="toolbar"] [data-key="disconnect"]');
    const box = await disconnect.boundingBox();
    expect(box).toBeTruthy();
    const hitKey = await page.evaluate(
      ([x, y]) =>
        document
          .elementFromPoint(x as number, y as number)
          ?.closest("[data-key]")
          ?.getAttribute("data-key"),
      [box!.x + box!.width / 2, box!.y + box!.height / 2],
    );
    expect(hitKey).toBe("disconnect");

    await disconnect.click();
    await expect(page.getByRole("dialog")).toContainText("Disconnect from MOCKUSB1?");
    await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
    await expect(page.getByRole("dialog")).toBeHidden();
  });

  test("wide-frame corner: the frame never enters the dock band, corner taps", async ({
    page,
  }) => {
    // The old pin parked the canvas corner UNDER Disconnect and demanded the
    // bar yield ≤3.5s. §1.1 retired the yield AND pt-20 reserves the dock
    // band, so the contested pixel class cannot form: inverse contract.
    const pageErrors = await openMirrorSession(page, "integer");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);

    const geo = await page.evaluate(() => {
      const dock = document
        .querySelector('[role="toolbar"]')!
        .getBoundingClientRect();
      const r = document.querySelector("#mirror-canvas")!.getBoundingClientRect();
      return { dockBottom: dock.bottom, l: r.left, t: r.top, w: r.width, h: r.height };
    });
    // Surface.tsx pt-20: frame top ≥ 80px vs dock ~70px — no overlap ever.
    expect(geo.t).toBeGreaterThan(geo.dockBottom);

    // Bring the top-right corner on-screen (integer scrolls horizontally).
    await page.evaluate(
      ([x, y]) => {
        const canvas = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
        const holder = (document.querySelector(".device-frame") as HTMLElement)
          .parentElement as HTMLElement;
        const r = canvas.getBoundingClientRect();
        const hr = holder.getBoundingClientRect();
        holder.scrollTop += r.top + (y as number) - (hr.top + hr.height / 2);
        holder.scrollLeft += r.left + (x as number) - (hr.left + hr.width / 2);
      },
      [geo.w - 16, 16],
    );
    const rect2 = await page.evaluate(() => {
      const r = document.querySelector("#mirror-canvas")!.getBoundingClientRect();
      return { l: r.left, t: r.top, w: r.width, h: r.height };
    });
    const pt = { x: rect2.l + rect2.w - 16, y: rect2.t + 16 };
    expect(pt.x).toBeLessThan(await page.evaluate(() => window.innerWidth));

    // Corner resolves to the canvas IMMEDIATELY — no 3.5s yield wait.
    const hit = await page.evaluate(
      ([x, y]) => document.elementFromPoint(x as number, y as number)?.id,
      [pt.x, pt.y],
    );
    expect(hit, "corner must be the canvas with no waiting").toBe("mirror-canvas");

    const n = (await readTouches(page)).length;
    await page.mouse.move(pt.x, pt.y);
    await page.mouse.down();
    await page.mouse.up();
    const ts = await readTouches(page);
    // down + up each record a touch (same tolerance pattern as D7.3).
    expect(ts.length, "tap registered").toBeGreaterThan(n);
    const t = ts[ts.length - 1];
    expect(t.width).toBe(Math.round(rect2.w));
    expect(Math.abs(t.x - (rect2.w - 16))).toBeLessThanOrEqual(1.5);
    expect(Math.abs(t.y - 16)).toBeLessThanOrEqual(1.5);

    expect(pageErrors).toEqual([]);
  });
});

test.describe("HF 9 — reduced motion + no loops", () => {
  test("dialog entry runs the dialog-in spring normally, none under RM", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    // Disconnect confirm shares the dialog-in spring (one dialog contract).
    await page.keyboard.press("Control+w");
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    expect(await dialog.evaluate((el) => getComputedStyle(el).animationName)).toBe(
      "dialogIn",
    );
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(dialog).toBeHidden();

    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.keyboard.press("Control+w");
    await expect(dialog).toBeVisible();
    expect(await dialog.evaluate((el) => getComputedStyle(el).animationName)).toBe(
      "none",
    );
    expect(await dialog.evaluate((el) => el.getAnimations().length)).toBe(0);
  });
});
