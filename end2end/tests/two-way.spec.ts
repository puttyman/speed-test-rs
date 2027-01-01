import { test, expect } from "@playwright/test";
import { fetchRun, runToCompletion, setupTwoWay, uid, watchErrors } from "./helpers";

// The two-way speed test: download and upload at the same time (SPEC §5.3, §5.4). Every stage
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
    for (const k of [
      "download_bps",
      "upload_bps",
      "two_way_download_bps",
      "two_way_upload_bps",
      "two_way_latency_ms",
    ]) {
      expect(run.summary[k], k).toBeGreaterThan(0);
    }
    expect(run.phases.map((p: { kind: string }) => p.kind)).not.toContain("two_way");
    expect(errors).toEqual([]);
  });
}
