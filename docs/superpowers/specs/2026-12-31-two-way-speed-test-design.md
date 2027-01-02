# Two-way speed test: design

Status: **approved by the owner** on 2026-12-31. Built for 0.4.0. The steps are in
[the build plan](../plans/2026-12-31-two-way-speed-test.md).

Lines marked **(my call)** were decided while writing this, not by the project owner. Each
one can be changed.

## 1. What it is and why

An optional stage that **downloads and uploads at the same time**, on one device or on
several together.

The owner's example: someone downloads a file while uploading a video to YouTube. Today's
test measures one direction at a time, so it can't show what happens then. The two-way test
should help people understand **how well their device or network performs under that load**.

It is meant to be one of the app's key features. Other tools we looked at mostly run one
direction after the other, although some can do both at once (iperf3 `--bidir`, Apple's
`networkQuality`, Flent's RRUL).

### Goals

1. Measure download, upload and delay while both directions are busy.
2. Show it next to the ordinary one-way speeds of the same run, because "340 Mbps" only means
   something beside "600 Mbps alone".
3. Off by default. The user turns it on with a switch.
4. Work for one device and in Test together.
5. Show the result on the graph the owner chose (section 5).
6. Update the docs, with a screenshot, and test the feature in CI.

### Not goals

- Choosing different loads for each direction (for example "upload at 5 Mbps"). Both
  directions always run as fast as they can.
- A test with only the two-way stage. It always comes after the ordinary test.
- A new quality rating. Streaming, gaming and call ratings stay as they are.
- Measuring the internet connection. As today, the test covers the path between the device
  and the server.

### What would make this a failure

- Ordinary results change, or old and new runs stop being comparable.
- Lower two-way speeds look like a fault. On Wi-Fi they are normal, because devices take
  turns on the air.
- With the switch off, anything about a test differs from today.

## 2. Ways to build it

| | Good | Bad |
|---|---|---|
| **A. Separate connections per direction, as a new stage** | Closest to real use (two separate transfers). The server's transfer code already supports it. | Up to twice as many connections during the stage. |
| B. One connection carrying both directions | Fewer connections. | The server handles one transfer at a time per connection, so its core code would have to change. Less like real use. |
| C. Two ordinary tests side by side | Most reuse. | Each device appears twice, uses two test slots, and saves two results to merge. |

**The owner chose A.**

## 3. Decisions

By the owner:

- The name is **Two-way speed test**. The short form is **Two-way**.
- The graph is the **overlaid** one: both directions on one axis.
- Separate connections for each direction.
- Optional, switched on in the settings or on the main page.
- Works with several devices.
- Docs, a screenshot and CI tests are part of the work.
- All three switches stay: in the settings, under Start on the main page, and the organizer's
  in the Test together lobby.

By me, already mentioned to the owner without objection:

- In Test together, the organizer's switch applies to every device.

Changed since it was mentioned to the owner:

- **The stage runs last, after packet loss.** Before, it was planned between upload and packet
  loss. On a slow link, a browser can still be sending queued data when the stage ends, and that
  would spoil the packet loss result and the ratings that use it. Running last means the
  ordinary test is finished before the extra stage starts.

## 4. What the user sees

### The switch

```
                 [ Start ]
        ( o ) Two-way speed test
        Also downloads and uploads at the same time. Adds about 10 s.
```

- It sits under Start on the main page, and again in Settings, under Test. Both are the same
  setting. The browser remembers it (`localStorage` key `speedtest.two_way`, `"1"` or `"0"`).
- It is hidden on the main page and locked in the settings while a test runs.
- The time in the note follows the test length: 5 s for Quick, 10 s for Standard and
  Extended, and the chosen length for Timed.
- The Timed summary becomes "Download 30 s, then upload 30 s, then both 30 s".

### During the test

```
 Latency    Download   Upload     Packet loss  Two-way
 2 ms       600 Mbps   520 Mbps   0%           Measuring
```

- The strip of phases gains a **Two-way** cell at the end when the switch is on, or when the shown
  result has a two-way stage. Otherwise it keeps its four cells.
- The finished cell shows both speeds (`↓ 340  ↑ 210 Mbps`), and the delay below them
  ("38 ms under load"). On narrow screens this cell takes a full row.
- The big number area shows both live speeds side by side, download first.
- The animated stage shows both streams at once, one above the other, for this device and for
  every other device in a two-way stage. Today they would be drawn on top of each other.
- Screen readers hear "Two-way done: download 340 Mbps, upload 210 Mbps".

### The result, one device

A **Two-way** card, on the test page and on the saved run's page:

```
 Download slowed by 43%, upload by 60%
 Download, alone → two-way    600 → 340 Mbps
 Upload, alone → two-way      520 → 210 Mbps
 Delay, idle → two-way          2 → 38 ms
 On Wi-Fi, both directions share the same air, so lower speeds here are normal.
 These speeds are averages, so they can be a little below the results above.
```

The headline follows fixed rules **(my call)**:

| Case | Headline |
|---|---|
| Both keep at least 90% of their speed alone | "Full speed in both directions at once" |
| Only one keeps at least 90% | "Upload slowed by 60%, download kept its speed" (or the reverse) |
| Neither does | "Download slowed by 43%, upload by 60%" |
| The speeds can't be compared fairly (section 6), or one is missing | "340 Mbps down and 210 Mbps up at the same time" |

A two-way speed above the one-way speed counts as "kept its speed"; it is never shown as a
gain. The Wi-Fi sentence is always shown, because a browser can't tell whether it is on Wi-Fi.

When the speeds can't be compared fairly, the card shows only the two-way speeds and the delay,
and the graph has no "alone" lines. After a Quick test it adds: "Use the Standard profile to see
how much each direction slowed."

### Test together

- The organizer gets the same switch in the lobby, next to Length. It starts from the
  organizer's own setting, and changing it there doesn't change that setting. Other members'
  own switches are ignored.
- The invite and lobby say "10 s download, then 10 s upload, then 10 s both ways". As with
  Length today, a change made in the lobby takes effect when the organizer presses Start.
- While it runs, each device's lane shows both streams. The total counts both directions.
- The result adds two totals ("Two-way download", "Two-way upload"), and a **Two-way** column
  in the device table with each device's two speeds. "Latency under load" stays the one-way
  value, and the two-way delay goes in the new column.
- The headline and the even or uneven rating keep using the one-way stages.

### History, compare and export

- History rows of two-way runs get a small "Two-way" tag with both speeds.
- Compare gets three rows: "Two-way download", "Two-way upload" and "Latency during two-way".
  They appear only if at least one compared item has them.
- The CSV export gets three columns, added **after** the existing ones, so scripts that read
  columns by position keep working. JSON export and the API include the new fields.

## 5. The graph

The owner chose this from a mockup (example numbers):

![Overlaid graph: one device on one graph, three devices on a download graph and an upload graph](2026-12-31-two-way-graph-mockup.png)

- **One device:** the existing speed-over-time graph. In the two-way section, both lines and
  areas are drawn over the same time.
- **Test together:** the existing two stacked graphs, download and upload, now on one shared
  time axis so they line up.
- The two-way section is shaded and labelled. With a two-way stage, the other sections are
  labelled too.
- Dashed lines in that section mark the speed alone ("600 alone").
- For one device, there is a short empty gap before the two-way section, where packet loss ran.
  The mockup doesn't show it.
- The hover tooltip shows both directions in the two-way section, and so does the table for
  screen readers.
- Colours stay the app's own: blue for download, pink for upload, and device colours in
  groups.
- Runs without a two-way stage look exactly as they do today.

## 6. How it measures

### The stage

- A new step type, `TimedTwoWay { duration_ms }`, with its own phase, `Phase::TwoWay`
  (`"two_way"`). A helper adds it to the end of any profile. Profile names don't change.
- Length **(my call)**: 5 s for Quick, 10 s for Standard and Extended. For Timed and Test
  together it equals the chosen length for each direction. In a group, the same pause that
  separates download and upload comes first.
- Both directions start together, run without a pause and are cut off at the end of the stage.
  *(Changed while building; the first plan was the existing timed loop, whose pauses between
  requests made wired links look slower.)* The existing small pings run alongside.
- The first request in each direction is sized from the one-way speed just measured (about a
  quarter of a second's worth), not the fixed 1 MB the loop uses today. Slow links then finish
  enough requests in time.

### Connections

- The stage uses, **in each direction**, the most parallel streams that this run's one-way
  transfers used. That is the user's setting in most tests, 4 for Extended when its large
  transfers ran, and 1 in Test together, which always uses one.
- It reuses the data connections that are still open and opens the rest **just before the
  stage**. The server closes a connection that receives nothing for 30 s, and a Timed download
  can take 5 minutes, so opening them at the start would not work. In a group they are opened
  during the pause, so the shared schedule still holds.
- The server allows 8 data connections per device today. This becomes 16. The advertised limit
  (`max_streams`) stays 8 and now means "per direction".
- **HTTP mode** works too, with 2 streams each way **(my call)**. Browsers allow about
  six HTTP/1.1 connections to a server, and the pings need one.

### The numbers

- Two-way samples go in **their own buckets**. They never enter the ordinary download, upload,
  latency-under-load, peak, average or rating values.
- Two-way speed is the average: bytes moved per time, after the first second (at most a fifth
  of the stage), because the other direction is still getting up to speed then. Both directions
  run without a pause until the end. *(Changed while building. The first plan was the 90th
  percentile of the requests, like the ordinary speed. Measured on links with a known speed, it
  read 16–40% too high, and up to 5 times on a slow link: both directions together "moved" 370
  Mbps on a 300 Mbps link. The average is within 3% of what really passed.)*
- The speeds "alone" in the card and on the graph are averages too, so like is compared with
  like. They can be a little below the Download and Upload results, which are the 90th
  percentile.
- **When "alone" and "two-way" can't be compared (my call).** Quick only sends small requests,
  so its one-way speed can read too low on a fast link. HTTP mode with more than 2 streams uses
  fewer streams in the two-way stage. In both cases the app shows the two-way speeds without a
  percentage.
- Uploads count what the server has confirmed. The browser's own counter runs ahead by what
  waits in the system's buffers, which is too much on a slow link.
- Delay under two-way load uses the same filter and median as latency under load today.
- New summary fields, empty when not measured: `two_way_download_bps`, `two_way_upload_bps`,
  `two_way_latency_ms`, `two_way_jitter_ms`.
- The byte counters keep feeding the same download and upload series, so the graph needs no
  new series. With two-way on, the longest Timed tests store points just over 1.5 s apart, which
  the graph would treat as gaps, so its gap limit must follow the spacing of the points.
- The run stores the stage's result (done, skipped or failed), start and end in a new optional
  `two_way` field. It is **not** added to the stored `phases` list (see section 7).

### When something goes wrong

- If the extra connections can't be opened, or the stage breaks, the **stage** is marked
  failed and the run carries on. The ordinary results are kept and saved, and the Two-way cell
  says "Unavailable".
- The stage ends on time. Only if a direction hasn't finished a single request, on a very slow
  link, it waits up to 3 s longer. A direction that still has none has no two-way speed and
  shows "Unavailable".
- Stop works at any moment, as today.

### Test together, on the server

- The server already counts each device's bytes in both directions, together. It gets a third
  time window and works out each device's two-way speeds in it, the same way as the one-way
  ones (average after the first second).
- Each member's result gains `two_way_download_bps`, `two_way_upload_bps` and
  `two_way_latency_ms`. The group gains the two totals.
- The "server may be the bottleneck" warning also checks the two-way totals, each direction
  separately.
- Group messages gain an optional `two_way` field: `GroupCreate`, `GroupStart` from the
  organizer, `GroupInvite` and `GroupUpdate`. Missing means off.

## 7. Living with older versions

- **Saved runs and groups** from earlier versions open as before. New fields default to empty.
- **No database change (my call).** The list, compare and CSV read the two-way values from the
  full result stored with each run. A database change would stop anyone from going back to
  0.3.x, because that version refuses to open a changed database.
- **Going back to 0.3.x keeps every run readable.** That version ignores fields it doesn't know,
  but fails on an unknown phase, which is why the stage has its own field. Editing a run's label
  or notes there erases its two-way results.
- **A page left open from an older version** can't understand a two-way plan. The page now
  tells the server its protocol version when it connects (missing means old), and
  `PROTOCOL_VERSION` becomes 2.
  - An old page that tries to join a two-way group is told to reload.
  - If an old page is already in the group when the organizer starts with two-way on, the
    start is refused, and the organizer is told which device to reload.
  - An old page's device list may stand still while another device is in a two-way stage. That
    is accepted.

## 8. Docs and screenshots

- **README:** a "Two-way speed test" section beside "Test together", using the YouTube
  example, plus a line in the feature list. It must not claim we are the only one.
- **GUIDE:** how to turn it on and how to read it: why Wi-Fi slows down, why a wired link
  should stay close to full speed, that a slow phone or laptop can be the limit too, and that
  it measures the path to the server and not the internet plan.
- **DOCKERHUB:** a short version of the README text.
- **SPEC and ARCHITECTURE:** the new stage, fields, messages, limits and tests.
- **Screenshots** in `docs/screenshots/`: `two-way.png` (a finished test with the graph and the
  card) and `two-way-running.png` (both streams at once). They come from real runs of the
  finished app over a connection slowed to ordinary home speeds. Existing screenshots that
  show the main page are retaken if the new switch makes them out of date.

## 9. Tests

Everything runs in the existing `cargo test` and Playwright jobs, on every pull request and
before every release, in Chromium, Firefox and WebKit. No new CI job is needed.

**Rust unit tests**
- The stage comes last in every profile, and profiles without it are unchanged.
- Adding two-way samples to a run leaves every ordinary number and rating the same.
- Two-way speed, delay, ramp skipping, stream counts and first request size.
- When a percentage is shown, and when it isn't.
- A stored two-way run has no unknown phase in `phases`.
- Group windows, two-way totals and the bottleneck check.
- Messages and saved results without the new fields still load.
- Graph sections, overlapping lines, the longest Timed test, and the headline rules.

**Server tests** (`tests/measure.rs`, `tests/presence.rs`)
- One device downloads and uploads at the same time on separate connections. Both finish with
  the right byte counts, and their times overlap.
- 16 data connections are accepted and the 17th is refused.
- A group with two-way on gives every member speeds in both directions for the same window.
- An old page is refused with a clear message, both on joining and at the start.

**Browser tests** (new `end2end/tests/two-way.spec.ts`, 2.5 s stages)
- The switch is off at first, is remembered, and matches the one in the settings.
- With it on: the saved run has download and upload readings that overlap in time, and the
  strip, card and graph show them, live and on the saved run's page.
- With it off: four cells, no two-way stage in the saved run.
- A two-way run in HTTP mode.
- Two devices in Test together: the invite text, the running lanes, and the two-way column,
  totals and graph section.

## 10. Release

It ships as version **0.4.0**, set in `Cargo.toml` in the pull request. Merging to `main`
releases by itself, so the merge waits for the owner.

## 11. Left to the builder

- File and function layout, and the names of internal types.
- Exact spacing, animation and the shape of the stream drawing, within the existing style.
- The wording of short messages, keeping the plain style of the rest of the app.
- How the screenshots are captured.
