// U2 — mirror-session controls, wave 2 (redesign §2 — the old Toolbar's
// controls now live in the SESSION MENU, a popover on the Connect pill):
//   1. Android nav cluster — back/home/recents are raw keycode down+up pairs
//      (4/3/187) on `send_keycode`; honest-disabled on iOS ("view-only") and
//      while paused ("Session paused"), with handleNav re-checking platform +
//      pausedRef (aria-disabled never blocks a click).
//   2. Home modifier guard — a BARE Home key is system nav (`send_keycode`
//      keycode 3); any modifier held keeps the DOM-mapped `send_key("Home")`
//      (Android 122 MOVE_HOME). Pairing remembers which path carried the
//      `down`, so a focus-steal flush releases on the SAME path.
//   3. Window-size presets — 720p/1080p → plugin:window|set_size; fit-to-device
//      is honestly disabled (aria-disabled + reason in the name) until a
//      frame has been fed, then measured off the
//      viewport content box (bounded chrome — never the canvas rect, which
//      counts centering slack and races the 150ms frame morph) and clamped
//      to 400..8192. The presets are INLINE chips in the session menu (no
//      sub-menu) since the step-10 HF pass.
//   4. Drag-region attribute pin — Tauri's own data-tauri-drag-region handler
//      does not exist in a plain Playwright browser (inert), so this pins the
//      ATTRIBUTE on the dock's primary-tier group only.
//
// Runs against the vite dev server with the zero-app-seam Tauri mock.

import { test, expect, type Page } from "@playwright/test";
import {
  installTauriMock,
  openMirrorSession,
  openSessionMenu,
  feedFrame,
  waitForFrameSettle,
  idleStreaming,
  stubClipboard,
  clipboardReads,
  readClipboardSends,
  FRAME_W,
  FRAME_H,
} from "../support/tauri-mock";

/** `send_keycode` calls only — the nav cluster and the bare-Home path. */
const keycodeCalls = (page: Page): Promise<{ keycode: number; action: string }[]> =>
  page.evaluate(() =>
    window.__TAURI_MOCK__.calls
      .filter((c) => c.cmd === "send_keycode")
      .map((c) => ({ keycode: c.args.keycode as number, action: c.args.action as string })),
  );

/** `send_key` payloads — the DOM-mapped path (also what `__TAURI_MOCK__.keys` holds). */
const readKeys = (page: Page): Promise<{ code: string; action: string }[]> =>
  page.evaluate(() =>
    window.__TAURI_MOCK__.keys.map((k) => ({ code: k.code as string, action: k.action as string })),
  );

/** `plugin:window|set_size` args, JSON-stringified — the window-size presets.
 *  Assert on contained digits, never on the exact serialization shape. */
const setSizeJson = (page: Page): Promise<string[]> =>
  page.evaluate(() =>
    window.__TAURI_MOCK__.calls
      .filter((c) => c.cmd === "plugin:window|set_size")
      .map((c) => JSON.stringify(c.args)),
  );

/** The dock is PERMANENT (redesign §1.1 — no auto-hide); the helper stays as
 *  a harmless "toolbar visible" settle so call sites read the same. */
async function revealToolbar(page: Page): Promise<void> {
  await expect(page.locator('[role="toolbar"]')).toHaveClass(/opacity-100/);
}

/** Dispatch a click ON the element (no pointer, no coordinate hit-test) and
 *  report whether the event actually reached it. Required where a layer can
 *  sit over a control — and required while PAUSED: a real pointer move is
 *  session activity and resumes, which would un-disable the control under
 *  test. A bare HTMLElement.click() fires only `click`, never the
 *  mousemove/pointerdown/keydown/wheel activity listeners. */
async function clickReaches(page: Page, key: string): Promise<boolean> {
  return page.locator(`[data-key="${key}"]`).evaluate((el) => {
    let reached = false;
    el.addEventListener("click", () => { reached = true; }, { once: true });
    (el as HTMLElement).click();
    return reached;
  });
}

/** Open the session menu WITHOUT pointer activity — a real click on the
 *  Connect pill is session activity (resumes a paused session). Element-
 *  level dispatch fires only `click`, which the pill handles. */
async function openSessionMenuQuietly(page: Page): Promise<void> {
  await page.locator('[data-key="connect"]').evaluate((el) => (el as HTMLElement).click());
  await page.locator('[role="dialog"][aria-label="Session menu"]').waitFor();
}

const NAV = [
  { key: "nav-back", name: "Go back", keycode: 4 },
  { key: "nav-home", name: "Go home", keycode: 3 },
  { key: "nav-recents", name: "Recent apps", keycode: 187 },
] as const;

test.describe("U2 — Android nav cluster", () => {
  test("each button sends a down→up keycode pair (Back 4, Home 3, Recents 187)", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await revealToolbar(page);
    await openSessionMenu(page);

    for (const nav of NAV) {
      const before = (await keycodeCalls(page)).length;
      const btn = page.locator(`[data-key="${nav.key}"]`);
      await expect(btn).toBeVisible();
      await expect(btn).not.toHaveAttribute("aria-disabled", "true");
      await expect(btn).toHaveAttribute("aria-label", nav.name);
      await btn.click();

      // Two SEQUENTIAL invokes — wait on the condition, never on time.
      await expect.poll(() => keycodeCalls(page).then((l) => l.length)).toBe(before + 2);
      const pair = (await keycodeCalls(page)).slice(before);
      expect(pair, `${nav.key}: down before up, same keycode`).toEqual([
        { keycode: nav.keycode, action: "down" },
        { keycode: nav.keycode, action: "up" },
      ]);
    }
    expect(pageErrors).toEqual([]);
  });

  test("iOS: visible but honestly disabled (view-only) — a forced click sends nothing", async ({
    page,
  }) => {
    // HF verdict U1 #3: an iOS serial never rides openMirrorSession's
    // auto-connect — manual Mirror connect from the S2 popover.
    const pageErrors: Error[] = [];
    page.on("pageerror", (e) => pageErrors.push(e));
    await page.setViewportSize({ width: 1280, height: 720 });
    await installTauriMock(page, "fit", { platform: "ios" });
    await page.goto("/");
    await page.locator('[data-key="connect"]').click();
    await expect(page.locator("text=MOCKIOS1").first()).toBeVisible({ timeout: 10000 });
    await page.getByRole("button", { name: "Mirror", exact: true }).click();
    await page.waitForSelector("#mirror-canvas", { timeout: 15000 });
    await feedFrame(page, FRAME_W, FRAME_H); // frame live → no stall overlay
    await waitForFrameSettle(page);
    await openSessionMenu(page);

    for (const nav of NAV) {
      const btn = page.locator(`[data-key="${nav.key}"]`);
      await expect(btn).toBeVisible(); // present, not hidden — the why is the label
      await expect(btn).toHaveAttribute("aria-disabled", "true");
      await expect(btn).toHaveAttribute("aria-label", new RegExp(`${nav.name} — .*view-only`));
    }

    // force: Playwright refuses aria-disabled elements — and forcing IS the
    // point (HF 7/Rotate precedent): the guard under test is handleNav's
    // platform re-check, not the styling.
    const before = (await keycodeCalls(page)).length;
    for (const nav of NAV) {
      await page.locator(`[data-key="${nav.key}"]`).click({ force: true });
    }
    // Non-vacuous: prove the clicks REACHED the controls (a layer over them
    // would otherwise make "zero calls" pass for the wrong reason).
    for (const nav of NAV) {
      expect(await clickReaches(page, nav.key), `${nav.key} receives clicks`).toBe(true);
    }
    expect((await keycodeCalls(page)).length).toBe(before);
    expect(await readKeys(page)).toEqual([]); // nothing leaks onto the mapped path either

    // C3 clipboard rides the SAME honest-disable matrix — it is device
    // input too, so iOS disables it with the view-only reason in the name.
    // (The pill lives in the DOCK, not the menu — closed here on purpose.)
    await page.keyboard.press("Escape"); // close the session menu
    const clip = page.locator('[data-key="clipboard"]');
    await expect(clip).toBeVisible(); // present, not hidden — the why is the label
    await expect(clip).toHaveAttribute("aria-disabled", "true");
    await expect(clip).toHaveAttribute(
      "aria-label",
      "Send clipboard text to phone — iPhone mirroring is view-only",
    );
    await stubClipboard(page, "text", "SHOULD-NOT-BE-READ");
    await clip.click({ force: true }); // Playwright refuses aria-disabled — forcing IS the point
    // Non-vacuous: the click REACHED the control, and the guard dropped it
    // before `send_clipboard` AND before the OS clipboard was even touched.
    expect(await clickReaches(page, "clipboard"), "clipboard receives clicks").toBe(true);
    expect((await readClipboardSends(page)).length).toBe(0);
    expect(await clipboardReads(page)).toBe(0);
    expect(pageErrors).toEqual([]);
  });

  test("paused: nav says 'Session paused' and the handler sends nothing", async ({ page }) => {
    // Frozen clock + sliced feeds = the auto-pause spec's pattern (one idle
    // window). 45s: ~51 feed/fastForward slices at default machine load.
    test.setTimeout(45_000);
    const frozen = new Date("2026-01-01T10:00:00Z");
    await page.clock.install({ time: frozen });
    await page.clock.pauseAt(new Date(frozen.getTime() + 5_000));
    const pageErrors = await openMirrorSession(page, "fit", {
      theme: "light",
      autoPauseMinutes: 1,
    });
    await feedFrame(page, FRAME_W, FRAME_H);
    await idleStreaming(page, 61_000);
    await expect(page.locator('[data-overlay="paused"]')).toBeVisible();

    // NO real pointer input anywhere below: a mousemove is activity and
    // resumes the session (which would un-disable the controls under test).
    await openSessionMenuQuietly(page);

    for (const nav of NAV) {
      const btn = page.locator(`[data-key="${nav.key}"]`);
      await expect(btn).toHaveAttribute("aria-disabled", "true");
      await expect(btn).toHaveAttribute("aria-label", `${nav.name} — Session paused`);
    }

    // Element-level dispatch proves both that the click lands on the control
    // and that handleNav's pausedRef guard — not a layer, not styling —
    // drops it.
    const before = (await keycodeCalls(page)).length;
    for (const nav of NAV) {
      expect(await clickReaches(page, nav.key), `${nav.key} receives clicks`).toBe(true);
    }
    expect((await keycodeCalls(page)).length).toBe(before);

    // C3 clipboard: paused disables it too (no session behind it) — same
    // matrix as nav, and the pausedRef guard must fire BEFORE the OS
    // clipboard is touched (a read would be activity, not to mention a
    // silent side effect on a control that says it is off). The pill is in
    // the DOCK — the menu closed by the same quiet click.
    await page.locator('[data-key="connect"]').evaluate((el) => (el as HTMLElement).click());
    const clip = page.locator('[data-key="clipboard"]');
    await expect(clip).toHaveAttribute("aria-disabled", "true");
    await expect(clip).toHaveAttribute(
      "aria-label",
      "Send clipboard text to phone — Session paused",
    );
    await stubClipboard(page, "text", "SHOULD-NOT-BE-READ");
    expect(await clickReaches(page, "clipboard"), "clipboard receives clicks").toBe(true);
    expect((await readClipboardSends(page)).length).toBe(0);
    expect(await clipboardReads(page)).toBe(0);
    expect(pageErrors).toEqual([]);
  });
});

test.describe("U2 — keyboard Home modifier guard", () => {
  test("bare Home goes raw (keycode 3); a held modifier keeps send_key('Home')", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await page.locator("#mirror-canvas").focus();
    expect(await page.evaluate(() => document.activeElement?.id)).toBe("mirror-canvas");

    // Bare Home = system navigation: keycode 3 down AND up, no mapped path.
    await page.keyboard.press("Home");
    await expect.poll(() => keycodeCalls(page).then((l) => l.length)).toBe(2);
    expect(await keycodeCalls(page)).toEqual([
      { keycode: 3, action: "down" },
      { keycode: 3, action: "up" },
    ]);
    expect((await readKeys(page)).filter((k) => k.code === "Home")).toEqual([]);

    // Any modifier held → the OLD path: DOM table Home → Android 122, and
    // NOT a second keycode pair.
    await page.keyboard.press("Shift+Home");
    expect(
      (await readKeys(page)).filter((k) => k.code === "Home").map((k) => k.action),
    ).toEqual(["down", "up"]);
    expect((await keycodeCalls(page)).length).toBe(2);

    // Ctrl+Home, same contract (two modifiers held is still the text path).
    await page.keyboard.press("Control+Home");
    expect(
      (await readKeys(page)).filter((k) => k.code === "Home").map((k) => k.action),
    ).toEqual(["down", "up", "down", "up"]);
    expect((await keycodeCalls(page)).length).toBe(2);
    expect(pageErrors).toEqual([]);
  });

  test("focus steal mid-chord flushes the bare-Home up on the SAME (nav) path", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await page.locator("#mirror-canvas").focus();
    expect(await page.evaluate(() => document.activeElement?.id)).toBe("mirror-canvas");

    await page.keyboard.down("Home"); // bare → keycode 3 down, tracked as "nav"
    await expect.poll(() => keycodeCalls(page).then((l) => l.length)).toBe(1);

    await page.keyboard.down("Control"); // lone modifier still rides send_key
    await page.keyboard.down("w"); // chord consumed → dialog opens, focus moves
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    // Focus is on Cancel — the Home keyup below lands on the dialog, not the
    // canvas, so only the window-level flusher can release it (appsec U1 🟡1),
    // and it must remember WHICH path carried the `down` (U2 pairing Map).
    await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
    await page.keyboard.up("w");
    await page.keyboard.up("Control");
    await page.keyboard.up("Home");

    // The up paired on the nav path — never a mapped send_key("Home") up,
    // which would leave Android holding an unmatched MOVE_HOME.
    await expect.poll(() => keycodeCalls(page).then((l) => l.length)).toBe(2);
    expect(await keycodeCalls(page)).toEqual([
      { keycode: 3, action: "down" },
      { keycode: 3, action: "up" },
    ]);
    const keys = await readKeys(page);
    expect(keys.filter((k) => k.code === "Home")).toEqual([]);
    // Ctrl itself still pairs on the mapped path (unchanged U1 behavior).
    expect(keys.filter((k) => k.code === "ControlLeft").map((k) => k.action)).toEqual([
      "down",
      "up",
    ]);
    expect(pageErrors).toEqual([]);
  });
});

test.describe("U2 — window-size presets", () => {
  test("720p/1080p resize; fit is frame-gated then measured into sane bounds", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit"); // NO frame fed yet
    await revealToolbar(page);
    await openSessionMenu(page);

    // (a) the window-size SUB-MENU is gone: the 3 presets are inline chips,
    // so the common case is 1 tap from the menu instead of 2, and the live
    // preset is readable without a second hop.
    const row = page.locator('[data-key="wsize"]');
    await expect(row).toBeVisible();
    await expect(row).toContainText("Window size");
    const presets = page.getByRole("group", { name: "Window size presets" });
    await expect(presets.getByRole("button")).toHaveCount(3);
    const c720 = presets.getByRole("button", { name: "720p — 1280×720" });
    const c1080 = presets.getByRole("button", { name: "1080p — 1920×1080" });
    const fit = presets.getByRole("button", { name: "Fit to device — 1:1" });
    await expect(c720).toBeVisible();
    await expect(c1080).toBeVisible();
    await expect(fit).toBeVisible();

    // ── Pre-frame: fit is honestly disabled ────────────────────────────────
    // §3.2 contract: aria-disabled + the reason carried in the accessible
    // NAME — never the `disabled` attribute (which would deaden the tooltip
    // and let a click slip past the handler guard's UI affordance).
    await expect(fit).toHaveAttribute("aria-disabled", "true");
    await expect(fit).not.toHaveAttribute("disabled", "");
    // Case-insensitive: the reason is sentence-cased to match the screenshot
    // pill's shipped casing (CR r3 🟡12).
    await expect(fit).toHaveAccessibleName(/waiting for a live frame/i);

    // ── 720p preset ────────────────────────────────────────────────────────
    await c720.click();
    await expect.poll(() => setSizeJson(page).then((l) => l.length)).toBe(1);
    let sizes = await setSizeJson(page);
    expect(sizes[0]).toContain("1280");
    expect(sizes[0]).toContain("720");

    // ── 1080p preset (the menu never closed — the chips live IN it, so the
    //    old "reopen the dropdown" hop is gone with the sub-menu) ───────────
    await c1080.click();
    await expect.poll(() => setSizeJson(page).then((l) => l.length)).toBe(2);
    sizes = await setSizeJson(page);
    expect(sizes[1]).toContain("1920");
    expect(sizes[1]).toContain("1080");

    // A FORCED click on the disabled chip must be dropped by the handler —
    // honest-disable is behavior, not styling (same forcing rationale as
    // HF 7: Playwright's actionability check refuses aria-disabled, and
    // forcing past it is exactly the case the guard has to survive).
    await fit.click({ force: true });
    expect(await setSizeJson(page)).toHaveLength(2);

    // ── Frame lands → fit enables and measures ─────────────────────────────
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await feedFrame(page, FRAME_W, FRAME_H); // heartbeat: keep the HF 1 watchdog clear
    await expect(fit).not.toHaveAttribute("aria-disabled", "true");
    await expect(fit).toHaveAccessibleName("Fit to device — 1:1");
    await fit.click();

    // Fit is measured off the VIEWPORT content box (constant chrome: the
    // viewport padding — the sidebar is gone in the redesign) and clamped
    // 400..8192 — assert the CALL, sane bounds, AND a bounded chrome: a
    // canvas-rect measurement counts centering slack and blows well past
    // this (CR 🔴1), which pure 400..8192 bounds cannot catch.
    await expect.poll(() => setSizeJson(page).then((l) => l.length)).toBe(3);
    const fitJson = (await setSizeJson(page))[2];
    const dims = [...fitJson.matchAll(/-?\d+(?:\.\d+)?/g)].map((m) => Number(m[0]));
    expect(dims.length, `fit dims serialized: ${fitJson}`).toBeGreaterThanOrEqual(2);
    for (const d of dims) {
      expect(d, `fit dim in bounds: ${fitJson}`).toBeGreaterThanOrEqual(400);
      expect(d, `fit dim in bounds: ${fitJson}`).toBeLessThanOrEqual(8192);
    }
    expect(
      dims[0] - FRAME_W,
      `width chrome bounded (viewport padding, no slack): ${fitJson}`,
    ).toBeLessThanOrEqual(512);
    expect(dims[1] - FRAME_H, `height chrome bounded: ${fitJson}`).toBeLessThanOrEqual(
      512,
    );
    expect(pageErrors).toEqual([]);
  });

  test("fit preset flips native → fit and still measures bounded chrome", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "native");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await revealToolbar(page);
    await openSessionMenu(page);

    const presets = page.getByRole("group", { name: "Window size presets" });
    await presets.getByRole("button", { name: "Fit to device — 1:1" }).click();

    // The preset flips the persisted scale mode as a side effect…
    await expect(page.locator("[data-scale-chip]")).toHaveText("Fit");
    // …and measures the content box, which is invariant under the morph —
    // no settle wait, so the flip path can't race the 150ms transition.
    await expect.poll(() => setSizeJson(page).then((l) => l.length)).toBe(1);
    const fitJson = (await setSizeJson(page))[0];
    const dims = [...fitJson.matchAll(/-?\d+(?:\.\d+)?/g)].map((m) => Number(m[0]));
    expect(
      dims[0] - FRAME_W,
      `flip width chrome bounded: ${fitJson}`,
    ).toBeLessThanOrEqual(512);
    expect(dims[1] - FRAME_H, `flip height chrome bounded: ${fitJson}`).toBeLessThanOrEqual(
      512,
    );
    expect(pageErrors).toEqual([]);
  });
});

test.describe("U2 — dock chrome", () => {
  test("primary-tier group carries data-tauri-drag-region (attribute pin)", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await revealToolbar(page);
    // Tauri's drag handler does not exist in a plain Playwright browser —
    // the attribute is inert here, so this pins only the ATTRIBUTE on the
    // dock's primary-tier group: the div that holds the 4 sanctioned pills.
    const group = page.locator('[role="toolbar"] [data-tauri-drag-region]');
    await expect(group).toHaveCount(1);
    // …and it really is THE controls group (holds the controls), not a stray.
    expect(
      await group.evaluate((el) => el.querySelectorAll("[data-key]").length),
    ).toBeGreaterThan(0);
    expect(pageErrors).toEqual([]);
  });

  test("dock + session-menu controls expose the documented accessible names", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await revealToolbar(page);

    // Dock tier (redesign §1.1): connect leads the roving order (the dynamic
    // first-[data-key] roving/Home assertions land on it).
    expect(
      await page.evaluate(
        () => document.querySelector('[role="toolbar"] [data-key]')?.getAttribute("data-key"),
      ),
    ).toBe("connect");

    // Session-menu tier (§2): the old Toolbar's names, verbatim.
    await openSessionMenu(page);
    await expect(page.locator('[data-key="nav-back"]')).toHaveAttribute("aria-label", "Go back");
    await expect(page.locator('[data-key="nav-home"]')).toHaveAttribute("aria-label", "Go home");
    await expect(page.locator('[data-key="nav-recents"]')).toHaveAttribute(
      "aria-label",
      "Recent apps",
    );
    // (a) the row label is still visible text, and the presets are exposed as
    // a named group of chips (the sub-menu + its aria-label are gone).
    await expect(page.locator('[data-key="wsize"]')).toContainText("Window size");
    await expect(
      page.getByRole("group", { name: "Window size presets" }).getByRole("button"),
    ).toHaveCount(3);
    expect(pageErrors).toEqual([]);
  });
});
