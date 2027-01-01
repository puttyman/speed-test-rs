import { expect, test, type Browser } from "@playwright/test";
import { hydrated, runToCompletion, setup, startRun } from "./helpers";
import { slowLink } from "./slow-link";

// Takes pictures for the docs: the two-way speed test, and the others that show the switch for
// it. They are real runs of the built app over links with the speeds of an ordinary home.
// Only on request, never in CI:
//   SCREENSHOTS=1 BASE_URL=http://localhost:3000 npx playwright test screenshots --project=chromium
test.skip(!process.env.SCREENSHOTS, "run with SCREENSHOTS=1");

const DIR = "../docs/screenshots";
/** Both directions together, as on Wi-Fi. */
const LINK_MBPS = 300;

async function open(browser: Browser, label: string, twoWay: boolean, colorScheme: "light" | "dark") {
  const link = await slowLink();
  const context = await browser.newContext({ viewport: { width: 1280, height: 870 }, colorScheme });
  const page = await context.newPage();
  await setup(page, { label, name: "Office Mac", profile: "standard" }, link.url);
  if (twoWay) await page.locator('label[for="two-way-main"]').click();
  link.limit(LINK_MBPS);
  const close = async () => {
    await context.close();
    await link.close();
  };
  return { page, close };
}

// Two runs, because taking a picture slows the test down for a moment.
test("two-way, while it runs", async ({ browser }) => {
  test.setTimeout(180_000);
  const { page, close } = await open(browser, "Living room", true, "light");
  await startRun(page);
  await page.locator(".hero-pair").first().waitFor({ timeout: 120_000 });
  // Both streams have crossed the stage by now.
  await page.waitForTimeout(4_000);
  await page.screenshot({ path: `${DIR}/two-way-running.png` });
  await close();
});

test("two-way result", async ({ browser }) => {
  test.setTimeout(180_000);
  const { page, close } = await open(browser, "Living room", true, "light");
  await runToCompletion(page);
  await page.waitForTimeout(2_000);
  await page.mouse.move(0, 0);
  await page.screenshot({ path: `${DIR}/two-way.png`, fullPage: true });
  await close();
});

test("result in the dark theme", async ({ browser }) => {
  test.setTimeout(180_000);
  const { page, close } = await open(browser, "Kitchen", false, "dark");
  await runToCompletion(page);
  await page.waitForTimeout(2_000);
  await page.mouse.move(0, 0);
  await page.screenshot({ path: `${DIR}/result-dark.png`, fullPage: true });
  await close();
});

test("other devices are testing", async ({ browser }) => {
  test.setTimeout(180_000);
  const ANDROID = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36";
  const IPAD = "Mozilla/5.0 (iPad; CPU OS 16_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.6 Mobile/15E148 Safari/604.1";
  const TV = "Mozilla/5.0 (SMART-TV; Linux; Tizen 6.0) AppleWebKit/538.1 (KHTML, like Gecko) Version/6.0 TV Safari/538.1";
  const close: (() => Promise<void>)[] = [];
  const device = async (name: string, label: string, userAgent?: string, mbps?: number) => {
    const link = await slowLink();
    const context = await browser.newContext({ viewport: { width: 1280, height: 870 }, userAgent });
    close.push(() => context.close(), () => link.close());
    const page = await context.newPage();
    await setup(page, { name, label, profile: "standard" }, link.url);
    if (mbps) {
      await page.evaluate(() => localStorage.setItem("speedtest.test_length", "timed"));
      await page.goto(`${link.url}/?timed_ms=40000`);
      await hydrated(page);
      link.limit(mbps);
    }
    return page;
  };
  const pixel = await device("Pixel 8", "Kitchen", ANDROID, 64);
  await device("Work laptop", "Study");
  await device("Living room TV", "Living room", TV);
  const ipad = await device("iPad", "Bedroom", IPAD, 16);
  const mac = await device("Office Mac", "Office");
  await startRun(pixel);
  await startRun(ipad);
  for (const name of ["Pixel 8", "iPad"])
    await expect(mac.locator(".lane", { hasText: name })).toContainText("Download", { timeout: 30_000 });
  await mac.waitForTimeout(6_000);
  await mac.mouse.move(0, 0);
  await mac.screenshot({ path: `${DIR}/devices.png` });
  for (const c of close) await c();
});
