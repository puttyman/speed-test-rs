import { test, expect, type Page } from "@playwright/test";
import { BASE, hydrated, runToCompletion, watchErrors } from "./helpers";


/** Selects the quick profile (stored per device) and reloads. */
async function useQuickProfile(page: Page, transport = "websocket") {
  await page.goto(`${BASE}/`);
  // Let the first load finish before reloading, so the WASM download isn't aborted.
  await hydrated(page);
  await page.evaluate((t) => {
    localStorage.setItem("speedtest.profile", "quick");
    localStorage.setItem("speedtest.transport", t);
  }, transport);
  await page.reload();
  await hydrated(page);
}

test("home page renders the speed test shell", async ({ page }) => {
  await page.goto(`${BASE}/`);
  await expect(page).toHaveTitle("Speed Test");
  await expect(page.locator("h1")).toHaveText("Ready to test");
  await expect(page.locator(".phase-cell .phase-label")).toHaveText([
    "Latency",
    "Download",
    "Upload",
    "Packet loss",
  ]);
  await expect(page.locator(".stage-server")).toBeVisible();
  await expect(page.locator(".lane")).toHaveCount(1);
  await expect(page.locator(".site-nav a")).toHaveText(["Test", "History"]);
});

test("health endpoint reports ok", async ({ request }) => {
  const res = await request.get(`${BASE}/api/health`);
  expect(res.ok()).toBeTruthy();
  expect((await res.json()).status).toBe("ok");
});

for (const transport of ["websocket", "http"]) {
  test(`quick run over ${transport} completes and is saved`, async ({ page, request }) => {
    test.setTimeout(150_000);
    const errors = watchErrors(page);

    await useQuickProfile(page, transport);
    const label = (await page.locator(".label-text").textContent())!.trim();
    await runToCompletion(page);

    // Latency, download and upload keep their results in the strip.
    for (const phase of ["Latency", "Download", "Upload"]) {
      const cell = page.locator(`.phase-cell[data-phase="${phase}"]`);
      await expect(cell).toHaveClass(/is-done/);
      await expect(cell.locator(".value")).toHaveText(/^\d/);
    }
    // The stream made room for the throughput chart, and the scores say why.
    await expect(page.locator(".stage-chart .chart-svg .series-download")).not.toHaveCount(0);
    await expect(page.locator(".stage")).toHaveCount(0);
    await expect(page.locator(".quality-list li")).toHaveCount(3);
    await expect(page.locator(".quality-hint").first()).toHaveText(/4K stream/);
    // Every measurement is one click away.
    await expect(page.locator(".detail-card").first()).toBeHidden();
    await page.locator(".fold > summary").click();
    await expect(page.locator(".detail-card")).toHaveCount(4);
    await expect(page.locator(".detail-card .chart-svg").first()).toBeVisible();
    await expect(page.locator(".server-card")).toBeVisible();

    const info = await (await request.get(`${BASE}/api/info`)).json();
    if (info.history) {
      await expect(page.locator(".save-notice .saved")).toBeVisible({ timeout: 10_000 });
      // Tests run in parallel, so find this test's run rather than taking the newest one.
      const page1 = await (await request.get(`${BASE}/api/runs?limit=20`)).json();
      const saved = page1.runs.find(
        (r: { transport: string; label: string | null }) =>
          r.transport === transport && r.label === label,
      );
      expect(saved).toBeTruthy();

      // Inline rename.
      await page.locator(".save-notice .link-button").click();
      await page.locator("#rename-input").fill(`Renamed ${transport}`);
      await page.locator("#rename-input").press("Enter");
      await expect(page.locator(".save-notice .saved")).toContainText(`Renamed ${transport}`);
      const run = await (await request.get(`${BASE}/api/runs/${saved.id}`)).json();
      expect(run.label).toBe(`Renamed ${transport}`);
    }
    expect(errors).toEqual([]);
  });
}

test("units and theme persist across reloads", async ({ page }) => {
  await page.goto(`${BASE}/`);
  await hydrated(page);
  await page.locator('.header-units [role="radio"]', { hasText: "MB/s" }).click();
  await page.locator(".theme-toggle").click(); // System -> Light
  await page.locator(".theme-toggle").click(); // Light -> Dark
  await page.reload();
  await hydrated(page);
  await expect(page.locator('.header-units [aria-checked="true"]')).toHaveText("MB/s");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
});

test("settings drawer opens and closes with the keyboard", async ({ page }) => {
  await page.goto(`${BASE}/`);
  await hydrated(page);
  await page.locator("#settings-button").click();
  await expect(page.locator("#settings-drawer")).toHaveClass(/is-open/);
  // The About section shows the same version the server reports.
  const info = await (await page.request.get(`${BASE}/api/info`)).json();
  await expect(page.locator(".about-version")).toHaveText(info.version);
  await page.keyboard.press("Escape");
  await expect(page.locator("#settings-drawer")).not.toHaveClass(/is-open/);
  await expect(page.locator("#settings-button")).toBeFocused();
});

test("360 px wide layout has no horizontal scroll", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: { width: 360, height: 780 } });
  const page = await ctx.newPage();
  await page.goto(`${BASE}/`);
  await hydrated(page);
  const [scroll, client] = await page.evaluate(() => [
    document.documentElement.scrollWidth,
    document.documentElement.clientWidth,
  ]);
  expect(scroll).toBeLessThanOrEqual(client);
  await ctx.close();
});

test("reduced motion draws the stream without movement", async ({ browser }) => {
  const ctx = await browser.newContext({ reducedMotion: "reduce" });
  const page = await ctx.newPage();
  await page.goto(`${BASE}/`);
  await hydrated(page);
  await expect(page.locator(".stream")).toHaveClass(/is-static/);
  // Idle, nothing on the canvas moves: two frames half a second apart are the same.
  const frame = () =>
    page.locator(".stream-canvas").evaluate((c) => (c as HTMLCanvasElement).toDataURL());
  await page.waitForTimeout(600);
  const before = await frame();
  await page.waitForTimeout(600);
  expect(await frame()).toBe(before);
  await ctx.close();
});

test("history link opens the history page", async ({ page }) => {
  await page.goto(`${BASE}/`);
  await hydrated(page);
  await page.locator(".site-nav a", { hasText: "History" }).click();
  await expect(page).toHaveURL(/\/history$/);
  await expect(page.locator("h1")).toHaveText("History");
  await expect(page.locator('.site-nav a[aria-current="page"]')).toHaveText("History");
});
