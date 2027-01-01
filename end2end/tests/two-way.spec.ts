import { expect, type Locator, type Page } from "@playwright/test";
import {
  BASE,
  fetchRun,
  hydrated,
  newDevice,
  recordCaptions,
  recordTexts,
  runToCompletion,
  setup,
  setupTwoWay,
  startRun,
  uid,
  watchErrors,
} from "./helpers";
import { test } from "./slow-link";

// The two-way speed test: download and upload at the same time (SPEC §5.3, §5.5). Every stage
// lasts 2.5 s here, with the test-only `?timed_ms=` override.

for (const transport of ["websocket", "http"]) {
  test(`downloads and uploads at the same time (${transport})`, async ({ page }) => {
    test.setTimeout(90_000);
    const errors = watchErrors(page);
    const label = `Two ${uid()}`;
    await setupTwoWay(page, label, transport);
    await runToCompletion(page);
    const run = await fetchRun(page, label);
    expect(run.two_way).toBeDefined();
    const { status, start_ms, end_ms } = run.two_way;
    expect(status).toBe("done");
    expect(end_ms - start_ms).toBeGreaterThanOrEqual(2400);
    expect(end_ms - start_ms).toBeLessThanOrEqual(5600);
    // Both byte counters moved during the stage, at the same time.
    const busy = (s: { t_ms: number; bps: number }[]) =>
      s.filter((p) => p.t_ms > start_ms + 250 && p.t_ms <= end_ms && p.bps > 0).map((p) => p.t_ms);
    const [down, up] = [busy(run.points.download_series), busy(run.points.upload_series)];
    expect(down.length).toBeGreaterThan(1);
    expect(up.length).toBeGreaterThan(1);
    expect(Math.max(down[0], up[0])).toBeLessThan(Math.min(down.at(-1)!, up.at(-1)!));
    for (const k of ["download_bps", "upload_bps", "two_way_download_bps", "two_way_upload_bps"]) {
      expect(run.summary[k], k).toBeGreaterThan(0);
    }
    // Measured at all: Firefox rounds these times to 1 ms, so on a local connection 0 is right.
    expect(run.summary.two_way_latency_ms).toBeGreaterThanOrEqual(0);
    expect(run.phases.map((p: { kind: string }) => p.kind)).not.toContain("two_way");
    expect(errors).toEqual([]);
  });
}

test("the switch is off at first, remembered, and the same in both places", async ({ page }) => {
  await setup(page, { label: `Sw ${uid()}` });
  const main = page.locator("#two-way-main");
  const setting = page.locator("#two-way-setting");
  await expect(main).not.toBeChecked();
  await expect(page.locator(".phase-cell")).toHaveCount(4);
  await page.locator('label[for="two-way-main"]').click();
  await expect(main).toBeChecked();
  await expect(page.locator(".two-way-note").first()).toHaveText(
    "Also downloads and uploads at the same time. Adds about 5 s.", // Quick
  );
  expect(await page.evaluate(() => localStorage.getItem("speedtest.two_way"))).toBe("1");
  await page.reload();
  await hydrated(page);
  await expect(main).toBeChecked();
  await page.locator("#settings-button").click();
  await expect(setting).toBeChecked();
  await page.locator('label[for="two-way-setting"]').click();
  await page.keyboard.press("Escape");
  await expect(main).not.toBeChecked();
});

test("with the switch off nothing two-way is saved", async ({ page }) => {
  test.setTimeout(90_000);
  const label = `Off ${uid()}`;
  await setup(page, { label });
  await runToCompletion(page);
  await expect(page.locator(".phase-cell")).toHaveCount(4);
  expect(JSON.stringify(await fetchRun(page, label))).not.toContain("two_way");
});

test("the strip and the big number show both directions", async ({ page }) => {
  test.setTimeout(90_000);
  const label = `Live ${uid()}`;
  await setupTwoWay(page, label);
  await expect(page.locator(".phase-cell")).toHaveCount(5);
  const captions = await recordCaptions(page);
  const pairs = await recordTexts(page, ".hero-pair");
  const announced = await recordTexts(page, '[aria-live="polite"][role="status"]');
  await runToCompletion(page);
  expect(await captions()).toContainEqual(expect.stringMatching(/^Two-way · \d+ s left/));
  expect(await pairs()).toContainEqual(expect.stringMatching(/\d.*bps.*\d.*bps/));
  expect(await announced()).toContainEqual(
    expect.stringMatching(/^Two-way done: download [\d.]+ [MG]bps, upload [\d.]+ [MG]bps\. Test finished\./),
  );
  const cell = page.locator('.phase-cell[data-phase="Two-way"]');
  await expect(cell).toHaveClass(/is-done/);
  await expect(cell.locator(".phase-value")).toHaveText(/↓ [\d.]+.*↑ [\d.]+ [MG]bps/);
  await expect(cell.locator(".phase-detail")).toHaveText(/ms under load$/);
  // Turning the switch off doesn't change the result on screen.
  await page.locator('label[for="two-way-main"]').click();
  await expect(page.locator(".phase-cell")).toHaveCount(5);
  // The graph marks the stage and the speeds alone, here and on the saved run's page.
  await expectSections(page.locator(".stage-chart"));
  await expectCard(page);
  const run = await fetchRun(page, label);
  await page.goto(`${BASE}/runs/${run.id}`);
  await expectSections(page.locator(".live-card"));
  await expectCard(page);
});

test("after a quick test the card has no comparison", async ({ page }) => {
  test.setTimeout(90_000);
  await setup(page, { label: `Quick ${uid()}` });
  await page.locator('label[for="two-way-main"]').click();
  await runToCompletion(page);
  const card = page.locator(".two-way-card");
  await expect(card.getByRole("heading")).toHaveText(/^[\d.]+ [MG]bps down and [\d.]+ [MG]bps up at the same time$/);
  await expect(card.locator("dt")).toHaveText(["Download", "Upload", "Delay"]);
  await expect(card).toContainText("Use the Standard profile to see how much each direction slowed.");
  await expect(card).not.toContainText("%");
  await expect(card).not.toContainText("alone");
  await expect(page.locator(".stage-chart .section-shade")).toHaveCount(1);
  await expect(page.locator(".stage-chart .alone-line")).toHaveCount(0);
});

test("two devices test two-way together", async ({ browser }) => {
  test.setTimeout(150_000);
  const id = uid();
  const host = await newDevice(browser, `Host ${id}`, `Lab ${id}`);
  const guest = await newDevice(browser, `Guest ${id}`, `Den ${id}`);
  await expect(host.page.locator(".device-card", { hasText: `Guest ${id}` })).toBeVisible();
  await host.page.locator(".devices button", { hasText: "Test together" }).click();
  await host.page.locator('label[for="two-way-lobby"]').click();
  // The organizer's own setting stays off.
  expect(await host.page.evaluate(() => localStorage.getItem("speedtest.two_way"))).not.toBe("1");
  await guest.page.locator(".invite-join").click();
  await expect(host.page.locator(".group-start")).toBeEnabled();
  const notes = await recordTexts(host.page, ".lane-note");
  const titles = await recordTexts(host.page, "h1");
  await host.page.locator(".group-start").click();
  for (const d of [host, guest]) {
    const result = d.page.locator(".group-result");
    await expect(result).toBeVisible({ timeout: 60_000 });
    await expect(result.locator(".group-totals")).toContainText("Two-way download");
    await expect(result.locator(".group-totals")).toContainText("Two-way upload");
    const cells = result.locator('td[data-label="Two-way"]');
    await expect(cells).toHaveCount(2);
    for (const i of [0, 1]) await expect(cells.nth(i)).toHaveText(/↓ [\d.]+.*↑ [\d.]+.*ms/);
    await expect(result.locator(".stacked-area .section-shade")).toHaveCount(2);
    await expect(result.locator(".stacked-area .alone-line")).toHaveCount(2);
    expect(d.errors).toEqual([]);
  }
  // While it ran: each device's share, and the total of both directions.
  expect(await titles()).toContain("Total, both ways");
  expect(await notes()).toContainEqual(expect.stringMatching(/^\d+%$/));
  await host.ctx.close();
  await guest.ctx.close();
});

test("the organizer's own setting goes into the invite", async ({ browser }) => {
  test.setTimeout(60_000);
  const id = uid();
  const host = await newDevice(browser, `Host ${id}`, `Lab ${id}`);
  const guest = await newDevice(browser, `Guest ${id}`, `Den ${id}`);
  await host.page.locator('label[for="two-way-main"]').click();
  await expect(host.page.locator(".device-card", { hasText: `Guest ${id}` })).toBeVisible();
  await host.page.locator(".devices button", { hasText: "Test together" }).click();
  await expect(host.page.locator("#two-way-lobby")).toBeChecked();
  await expect(guest.page.locator(".hero-caption")).toContainText(
    "3 s download, then 3 s upload, then 3 s both ways",
  );
  await host.page.locator("button", { hasText: "Cancel" }).first().click();
  await expect(guest.page.locator(".invite-join")).toHaveCount(0);
  await host.ctx.close();
  await guest.ctx.close();
});

test("a slow link still gives both speeds, on time", async ({ page, slowLink }) => {
  test.setTimeout(120_000);
  const link = await slowLink();
  const label = `Slow ${uid()}`;
  await setupTwoWay(page, label, "websocket", link.url);
  link.limit(8);
  const live = await recordTexts(page, ".hero-pair");
  await runToCompletion(page);
  const run = await fetchRun(page, label);
  expect(run.two_way.status).toBe("done");
  expect(run.two_way.end_ms - run.two_way.start_ms).toBeLessThanOrEqual(5600);
  const { two_way_download_bps: down, two_way_upload_bps: up } = run.summary;
  for (const bps of [down, up]) {
    expect(bps).toBeGreaterThan(0);
    expect(bps).toBeLessThan(8e6 * 1.3); // no direction claims more than the whole link
  }
  // Nor do both together: that is what moved at the same time.
  expect(down + up).toBeLessThan(8e6 * 1.3);
  // Nor do the live numbers and the graph: the browser takes in uploads long before they have
  // passed the link.
  const shown = (await live()).flatMap((text) => [...text.matchAll(/([\d.]+)\s*([MG])bps/g)]);
  expect(shown.length).toBeGreaterThan(4);
  for (const [text, value, unit] of shown)
    expect(Number(value) * (unit === "G" ? 1000 : 1), text).toBeLessThan(16);
  const points = [...run.points.download_series, ...run.points.upload_series].filter(
    (p: { t_ms: number }) => p.t_ms > run.two_way.start_ms,
  );
  expect(points.length).toBeGreaterThan(8);
  for (const p of points) expect(p.bps).toBeLessThan(16e6);
});

for (const transport of ["websocket", "http"] as const) {
  test(`a wired link keeps its speed in both directions (${transport})`, async ({ page, slowLink }) => {
    test.setTimeout(120_000);
    const link = await slowLink({ wired: true });
    const label = `Wired ${uid()}`;
    // The shortest stage in the app. Uploads over HTTP count once they are finished, so in an
    // even shorter one a single pause would weigh too much.
    await setupTwoWay(page, label, transport, link.url, 5000);
    link.limit(40);
    await runToCompletion(page);
    const { summary } = await fetchRun(page, label);
    expect(summary.two_way_download_bps).toBeGreaterThan(40e6 * 0.85);
    expect(summary.two_way_upload_bps).toBeGreaterThan(40e6 * 0.85);
  });
}

test("a refused extra connection keeps the ordinary result", async ({ page, slowLink }) => {
  test.setTimeout(120_000);
  const link = await slowLink({ maxDataSockets: 1 });
  const label = `Refused ${uid()}`;
  await setupTwoWay(page, label, "websocket", link.url);
  link.limit(50);
  await runToCompletion(page);
  await expect(page.locator('.phase-cell[data-phase="Two-way"]')).toContainText("Unavailable");
  await expect(page.locator('.phase-cell[data-phase="Download"] .phase-value')).toHaveText(/\d/);
  const run = await fetchRun(page, label);
  expect(run.two_way.status).toBe("failed");
  expect(run.summary.download_bps).toBeGreaterThan(0);
  expect(run.summary.two_way_download_bps).toBeUndefined();
});

test("connections that break during the stage keep the ordinary result", async ({ page, slowLink }) => {
  test.setTimeout(120_000);
  const link = await slowLink();
  const label = `Broken ${uid()}`;
  await setupTwoWay(page, label, "websocket", link.url, 5000);
  link.limit(50);
  await startRun(page);
  await expect(page.locator(".hero-caption")).toContainText("Two-way ·", { timeout: 60_000 });
  // Both directions have moved data by now.
  await page.waitForTimeout(1500);
  expect(link.dropData()).toBeGreaterThanOrEqual(2);
  await expect(page.locator(".start-button")).toHaveText("Test again", { timeout: 30_000 });
  await expect(page.locator('.phase-cell[data-phase="Two-way"]')).toContainText("Unavailable");
  const run = await fetchRun(page, label);
  expect(run.two_way.status).toBe("failed");
  expect(run.summary.download_bps).toBeGreaterThan(0);
  expect(run.summary.upload_bps).toBeGreaterThan(0);
  expect(run.summary.two_way_download_bps).toBeUndefined();
  expect(run.summary.two_way_upload_bps).toBeUndefined();
});

for (const transport of ["websocket", "http"] as const) {
  test(`uploads stay within the server's size limit (${transport})`, async ({ page, slowLink }) => {
    test.setTimeout(120_000);
    const maxBytes = 200_000;
    const link = await slowLink({ wired: true, maxBytes });
    const sizes: number[] = [];
    page.on("response", (r) => {
      const received = r.headers()["x-received-bytes"];
      if (received) sizes.push(Number(received));
    });
    page.on("websocket", (ws) =>
      ws.on("framesent", ({ payload }) => {
        const upload = typeof payload === "string" && /"t":"upload".*"bytes":(\d+)/.exec(payload);
        if (upload) sizes.push(Number(upload[1]));
      }),
    );
    const label = `Limit ${uid()}`;
    await setupTwoWay(page, label, transport, link.url);
    link.limit(40);
    await runToCompletion(page);
    expect((await fetchRun(page, label)).two_way.status).toBe("done");
    expect(sizes.length).toBeGreaterThan(10);
    expect(Math.max(...sizes)).toBeLessThanOrEqual(maxBytes);
  });
}

test("Stop works during the two-way stage", async ({ page, slowLink }) => {
  test.setTimeout(120_000);
  const link = await slowLink();
  const label = `Stop ${uid()}`;
  await setupTwoWay(page, label, "websocket", link.url);
  link.limit(20);
  await startRun(page);
  await expect(page.locator(".hero-caption")).toContainText("Two-way ·", { timeout: 30_000 });
  await page.locator(".start-button").click();
  await expect(page.locator("h1")).toHaveText("Test stopped");
  const list = await (await page.request.get(`${BASE}/api/runs?label=${encodeURIComponent(label)}`)).json();
  expect(list.runs).toEqual([]);
  // The next test runs through.
  await runToCompletion(page);
});

/** The "Two-way" card: what both directions did to each other. */
async function expectCard(page: Page) {
  const card = page.locator(".two-way-card");
  await expect(card.getByRole("heading")).toHaveText(
    /^(Full speed in both directions at once|(Download|Upload) slowed by \d+%, (upload|download) (kept its speed|by \d+%))$/,
  );
  await expect(card.locator("dt")).toHaveText([
    "Download, alone → two-way",
    "Upload, alone → two-way",
    "Delay, idle → two-way",
  ]);
  for (const value of await card.locator("dd").allTextContents())
    expect(value).toMatch(/^[\d.]+( [MG]bps)? → [\d.]+ ([MG]bps|ms)$/);
  await expect(card).toContainText("On Wi-Fi, both directions share the same air");
}

async function expectSections(chart: Locator) {
  await expect(chart.locator(".section-shade")).toHaveCount(1);
  await expect(chart.locator(".alone-line")).toHaveCount(2);
  await expect(chart.locator(".section-label")).toHaveText(["Download", "Upload", "Two-way"]);
}
