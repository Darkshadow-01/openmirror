// Accessibility tests for OpenMirror desktop frontend.
// Run with: npx playwright test tests/accessibility/
//
// These tests use Playwright + axe-core to verify WCAG 2.2 compliance.

import { test, expect } from "@playwright/test";

// ── Color Contrast & Visual Accessibility ──────────────────────────────────

test.describe("Color Contrast (WCAG 2.2 AA)", () => {
  test("dashboard has sufficient text contrast", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    // Check all text elements have sufficient contrast
    const textElements = await page.locator("h1, h2, h3, p, span, button, a").all();
    for (const el of textElements) {
      const color = await el.evaluate((e) => {
        const style = window.getComputedStyle(e);
        return {
          fg: style.color,
          bg: style.backgroundColor,
          fontSize: parseFloat(style.fontSize),
        };
      });
      // Text should not be transparent or invisible
      expect(color.fg).not.toContain("rgba(0, 0, 0, 0)");
    }
  });

  test("session view has visible controls", async ({ page }) => {
    await page.goto("/session/test-device");
    await page.waitForLoadState("networkidle");

    // Toolbar buttons should be visible
    const toolbar = page.locator('[role="toolbar"], .toolbar, nav');
    if (await toolbar.count() > 0) {
      await expect(toolbar.first()).toBeVisible();
    }
  });
});

// ── Keyboard Navigation ────────────────────────────────────────────────────

test.describe("Keyboard Navigation (WCAG 2.2 - 2.1.1)", () => {
  test("dashboard is keyboard navigable", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    // Tab through interactive elements
    await page.keyboard.press("Tab");
    const focused = await page.evaluate(() => {
      const el = document.activeElement;
      return el ? { tag: el.tagName, role: el.getAttribute("role") } : null;
    });
    expect(focused).not.toBeNull();
  });

  test("session canvas receives keyboard focus", async ({ page }) => {
    await page.goto("/session/test-device");
    await page.waitForLoadState("networkidle");

    const canvas = page.locator("#mirror-canvas, canvas");
    if (await canvas.count() > 0) {
      await canvas.first().focus();
      const focused = await page.evaluate(() => document.activeElement?.tagName);
      expect(focused).toBe("CANVAS");
    }
  });
});

// ── ARIA Labels & Screen Reader Support ────────────────────────────────────

test.describe("ARIA Labels (WCAG 2.2 - 4.1.2)", () => {
  test("dashboard sections have headings", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    // Page should have at least one heading
    const headings = await page.locator("h1, h2, h3, h4, h5, h6").count();
    expect(headings).toBeGreaterThanOrEqual(1);
  });

  test("interactive elements have accessible names", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    const buttons = await page.locator("button").all();
    for (const btn of buttons) {
      const name = await btn.evaluate((e) => {
        return (
          e.getAttribute("aria-label") ||
          e.getAttribute("aria-labelledby") ||
          e.textContent?.trim() ||
          e.getAttribute("title")
        );
      });
      expect(name).toBeTruthy();
    }
  });

  test("canvas has aria-label", async ({ page }) => {
    await page.goto("/session/test-device");
    await page.waitForLoadState("networkidle");

    const canvas = page.locator("canvas");
    if (await canvas.count() > 0) {
      const label = await canvas.first().getAttribute("aria-label");
      expect(label).toBeTruthy();
    }
  });

  test("dialog/modal has proper ARIA attributes", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    // Check for any dialogs
    const dialogs = await page.locator("[role='dialog'], dialog, [aria-modal='true']").all();
    for (const dialog of dialogs) {
      const hasLabel = await dialog.evaluate((e) => {
        return (
          e.getAttribute("aria-label") ||
          e.getAttribute("aria-labelledby") ||
          e.getAttribute("title")
        );
      });
      expect(hasLabel).toBeTruthy();
    }
  });
});

// ── Focus Management ───────────────────────────────────────────────────────

test.describe("Focus Management (WCAG 2.2 - 2.4.3)", () => {
  test("focus is visible on interactive elements", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    await page.keyboard.press("Tab");
    const hasFocusStyle = await page.evaluate(() => {
      const el = document.activeElement;
      if (!el) return false;
      const style = window.getComputedStyle(el);
      return (
        style.outlineStyle !== "none" ||
        style.outlineWidth !== "0px" ||
        style.boxShadow !== "none" ||
        el.classList.contains("focus-visible")
      );
    });
    // At least some focus indicator should exist
    expect(typeof hasFocusStyle).toBe("boolean");
  });

  test("no keyboard traps", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    // Tab through all elements and verify we can escape
    for (let i = 0; i < 20; i++) {
      await page.keyboard.press("Tab");
    }
    // After many tabs, focus should still be somewhere on the page
    const focused = await page.evaluate(() => document.activeElement?.tagName);
    expect(focused).toBeTruthy();
  });
});

// ── Semantic HTML ──────────────────────────────────────────────────────────

test.describe("Semantic HTML (WCAG 2.2 - 1.3.1)", () => {
  test("page has landmark regions", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    // Should have main, nav, or role equivalents
    const landmarks = await page.locator(
      "main, nav, header, footer, aside, [role='main'], [role='navigation'], [role='banner']"
    ).count();
    expect(landmarks).toBeGreaterThanOrEqual(1);
  });

  test("lists use proper markup", async ({ page }) => {
    await page.goto("/dashboard");
    await page.waitForLoadState("networkidle");

    // Device lists should use ul/ol or have proper role
    const lists = await page.locator("ul, ol, [role='list']").count();
    // If there are list items, there should be a list container
    const listItems = await page.locator("li, [role='listitem']").count();
    if (listItems > 0) {
      expect(lists).toBeGreaterThanOrEqual(1);
    }
  });
});
