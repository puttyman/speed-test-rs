# Two-way speed test Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add an optional last stage that downloads and uploads at the same time, for one device and for Test together, and show it next to the ordinary one-way speeds.

**Architecture:** A new step `TimedTwoWay` is appended to any profile. The engine runs the existing timed loop once per direction, at the same time, on separate connections, and keeps the samples in their own bucket. The server only learns a new phase, a third time window for groups and a higher connection limit. The UI adds a switch, a fifth strip cell, a graph section and a result card.

**Tech Stack:** Rust 2024, Leptos 0.8 (SSR + WASM), Axum, Tokio, SQLite (sqlx), SCSS, Playwright (Chromium, Firefox, WebKit). No new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-31-two-way-speed-test-design.md`

## Global Constraints

- Name: "Two-way speed test", short form "Two-way". Off by default. `localStorage` key `speedtest.two_way`, `"1"` or `"0"`.
- **With the switch off, nothing about a test differs from 0.3.0**: same steps, same messages, same stored JSON, same look.
- Two-way samples never enter the ordinary download, upload, latency, loaded-latency, peak, average or rating values.
- Stage length: 5 s for Quick, 10 s for Standard and Extended, the chosen length for Timed and Test together. It is always the last step; in a group the same pause (2 s, or 0.5 s for plans under 10 s) comes first.
- Streams **per direction**: the most parallel streams this run's one-way transfers used. HTTP: at most 2.
- Data connections per session: 16. The advertised `max_streams` stays 8.
- The stage ends at most 3 s after its scheduled end. Its failure never fails the run.
- The stored `phases` list never contains the two-way stage (0.3.x can't read an unknown phase). No database migration.
- `PROTOCOL_VERSION` is 2. A page that sends no version counts as 1. New message and result fields are optional and left out when unset.
- The Wi-Fi sentence is always shown with a result: "On Wi-Fi, both directions share the same air, so lower speeds here are normal."
- Colours stay the app's own: `Series::Download`, `Series::Upload`, `Series::Device(n)`.
- Docs must not claim this is the only tool that does it.
- Version 0.4.0. **Merging to `main` publishes a release, so the merge waits for the owner.**
- Branch: `feat/two-way-speed-test`, from `main`. Commit subjects are short imperative sentences; end each message with the attribution line in force for the session.

**Checks** (called "the checks" below; all must pass before every commit):

```bash
cargo fmt --all --check
cargo clippy --locked --no-default-features --features ssr --all-targets -- -D warnings
cargo clippy --locked --lib --target wasm32-unknown-unknown --no-default-features --features hydrate -- -D warnings
cargo test --locked --no-default-features --features ssr
```

**Browser tests:** `SPEEDTEST_GROUP_TEST_SECONDS=3 cargo leptos end-to-end` runs all of them. For one file, run `SPEEDTEST_GROUP_TEST_SECONDS=3 cargo leptos serve` in one shell and `cd end2end && npx playwright test two-way --project=chromium` in another.

## Review Focus

1. **A slow link** (a few Mbps shared by both directions): both speeds still appear and the stage doesn't run on. → Task 13
2. **The extra connections are refused or dropped:** the ordinary result is kept and saved, and the cell says "Unavailable". → Task 13
3. **Stop during the stage:** the test stops at once, nothing is saved, and the next test works. → Task 13
4. **A one-way speed that is missing or zero:** the card never divides by zero or shows "NaN". → Task 10
5. **A device leaves the group during the two-way stage:** it is marked "Dropped out" and the two-way totals cover the others only. → Task 4

## File map

| File | Change |
|---|---|
| `src/model/profile.rs` | `Step::TimedTwoWay`, `Profile::with_two_way` |
| `src/model/result.rs` | two-way samples, summary fields, `TwoWayRecord`, group fields |
| `src/model/protocol.rs` | `Phase::TwoWay`, version 2, optional `two_way` fields |
| `src/model/history.rs`, `src/server/storage.rs`, `src/server/runs_api.rs` | deltas, list/CSV columns, validation |
| `src/server/ws.rs`, `sessions.rs`, `groups.rs` | 16 connections, page version, two-way groups |
| `src/engine/util.rs`, `runner.rs`, `loaded_latency.rs`, `ws_transport.rs`, `http_transport.rs`, `presence.rs`, `mod.rs` | the stage itself |
| **new** `src/components/two_way.rs` | switch, result card, headline rules, text helpers |
| **new** `src/components/charts/sections.rs` | graph sections: labels, shading, "alone" lines |
| `src/components/charts/live_area.rs`, `stacked_area.rs` | overlapping lines, sections, shared time axis |
| `src/components/phase_timeline.rs`, `hero.rs`, `stage.rs`, `motion/stream.rs`, `group_view.rs`, `lobby.rs`, `length_slider.rs`, `settings_drawer.rs`, `devices_panel.rs`, `presence.rs` | live view, texts, group result |
| `src/ui_state.rs`, `src/pages/{test,run,history,compare}.rs`, `style/components/*.scss` | setting, pages, styles |
| **new** `end2end/tests/two-way.spec.ts`, `slow-link.ts`, `screenshots.spec.ts` | browser tests, slow-link proxy, screenshots |
| `README.md`, `docs/*.md`, `docs/screenshots/*`, `Cargo.toml`, `Cargo.lock` | docs and version |

---

### Task 1: The two-way step

**Files:**
- Modify: `src/model/profile.rs:100-186` (step methods), `:347-367`, tests; `src/model/protocol.rs:52-66` (`Phase`); `src/model/result.rs:319-328` (`phase_records`)
- Modify, only so every `match` compiles: `src/engine/runner.rs:282` (return `Ok(PhaseStatus::Skipped)` until Task 5), `src/pages/test.rs:69` (`step_label`: `"Two-way · 10 s"`)

**Interfaces:**
- Produces: `Step::TimedTwoWay { duration_ms: u32 }`; `Phase::TwoWay` (`"two_way"`); `Step::is_transfer(&self) -> bool` (sized or timed download/upload, and two-way); `Profile::with_two_way(self) -> Self`; `Profile::has_two_way(&self) -> bool`; `Profile::two_way_ms(&self) -> u32`

- [ ] **Step 1: Set up the tools.** This machine has no Rust and only Node 18. Install for this user only: rustup (it reads `rust-toolchain.toml`), the prebuilt cargo-leptos 0.3.11 (same download as `.github/workflows/ci.yml:65`), Node 22, then `cd end2end && npm ci && npx playwright install`. Browsers may lack system libraries that need `sudo`; if one can't start, note it, and rely on CI for that browser.
- [ ] **Step 2: Create the branch and record the baseline.** Run the checks and the browser tests on unchanged code. Expected: PASS. Write down anything that already fails.
- [ ] **Step 3: Write the failing tests** in `profile.rs` and `result.rs`

```rust
#[test]
fn two_way_comes_last_and_changes_nothing_else() {
    for (p, ms) in [
        (Profile::quick(), 5_000),
        (Profile::standard(), 10_000),
        (Profile::extended(), 10_000),
        (Profile::timed(30_000), 30_000),
        (Profile::timed_unclamped(2_500), 2_500),
    ] {
        let with = p.clone().with_two_way();
        assert_eq!(with.name, p.name);
        assert_eq!(with.steps[..p.steps.len()], p.steps[..]);
        assert_eq!(with.steps[p.steps.len()..], [Step::TimedTwoWay { duration_ms: ms }]);
        assert!(!p.has_two_way() && with.has_two_way());
        assert_eq!(with.clone().with_two_way(), with, "adding it twice changes nothing");
    }
}

#[test]
fn a_group_pauses_before_two_way() {
    for (direction, pause) in [(10_000, 2_000), (4_000, 500)] {
        let p = Profile::concurrent_for(direction).with_two_way();
        assert_eq!(
            p.steps[4..],
            [Step::Pause { duration_ms: pause }, Step::TimedTwoWay { duration_ms: direction }]
        );
    }
}

#[test]
fn two_way_step_basics() {
    let s = Step::TimedTwoWay { duration_ms: 5_000 };
    assert_eq!(serde_json::to_string(&s).unwrap(), r#"{"type":"timed_two_way","duration_ms":5000}"#);
    assert_eq!((s.phase(), s.direction(), s.duration_ms()), (Phase::TwoWay, None, Some(5_000)));
    assert!(s.is_transfer() && !Step::default_packet_loss().is_transfer());
    // The 60 s cap never cuts it.
    let p = Profile::standard().with_two_way();
    let mut ramp = RampState::new(&p, &Config::default());
    assert_eq!(ramp.next_step(61_000.0).unwrap().0, 19); // packet loss
    ramp.complete_step(19, PhaseStatus::Done);
    assert_eq!(ramp.next_step(62_000.0).unwrap().0, 20);
}

// result.rs
#[test]
fn stored_phases_leave_out_two_way() {
    let p = Profile::quick().with_two_way();
    let mut ramp = RampState::new(&p, &Config::default());
    ramp.skip_remaining();
    let records = ramp.phase_records();
    assert_eq!(records.len(), p.steps.len() - 1);
    assert!(records.iter().all(|r| r.kind != Phase::TwoWay));
}
```

- [ ] **Step 4: Run them.** `cargo test --locked --no-default-features --features ssr two_way`. Expected: FAIL, "no variant named `TimedTwoWay`".
- [ ] **Step 5: Implement.** `two_way_ms()` is 5 000 for `quick`, else `timed_direction_ms()`, else 10 000. For `concurrent`, `with_two_way` repeats the plan's own `Pause` first.
- [ ] **Step 6: Run the checks.** Expected: PASS.
- [ ] **Step 7: Commit** `Add the two-way step to the profiles`, including `docs/superpowers/`.

---

### Task 2: Two-way numbers

**Files:**
- Modify: `src/model/result.rs` (`Summary`, `Measurements`, `summarize`, `RunResult`, `GroupMemberInput`, `GroupMember`, `GroupResult`), and the struct literals the compiler points to in `runner.rs`, `groups.rs`, `storage.rs`, `protocol.rs`, `group_view.rs`, `verdict.rs`

**Interfaces:**
- Consumes: Task 1
- Produces:

```rust
/// When a two-way stage ran (ms since the run or group plan started) and how it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwoWayRecord { pub status: PhaseStatus, pub start_ms: u32, pub end_ms: u32 }

/// One finished request; `start_ms` counts from the start of the stage.
pub struct TwoWaySample { pub start_ms: f64, pub point: BandwidthPoint }

pub struct TwoWayMeasurements {
    pub record: TwoWayRecord,
    /// Scheduled length of the stage.
    pub duration_ms: u32,
    pub download: Vec<TwoWaySample>,
    pub upload: Vec<TwoWaySample>,
    pub latency: Vec<LoadedLatencySample>,
}
```

  - `Measurements.two_way: Option<TwoWayMeasurements>`; `RunResult.two_way: Option<TwoWayRecord>`; `RunResult::two_way_comparable(&self) -> bool`
  - `Summary.{two_way_download_bps, two_way_upload_bps, two_way_latency_ms, two_way_jitter_ms}: Option<f64>`
  - `GroupMemberInput` and `GroupMember`: `two_way_download_bps`, `two_way_upload_bps`, `two_way_latency_ms`; `GroupResult`: `aggregate_two_way_download_bps`, `aggregate_two_way_upload_bps`, `two_way: Option<TwoWayRecord>` (set by the server after `compute`, whose signature stays)
  - All new fields: `#[serde(default, skip_serializing_if = "Option::is_none")]`

- [ ] **Step 1: Write the failing tests**

```rust
fn tw(start_ms: f64, bytes: u64) -> TwoWaySample {
    TwoWaySample { start_ms, point: BandwidthPoint::new(bytes, 100.0, None) }
}
fn rtt(rtt_ms: f64, transfer_elapsed_ms: f64) -> LoadedLatencySample {
    LoadedLatencySample { rtt_ms, transfer_elapsed_ms }
}
fn stage() -> TwoWayMeasurements {
    TwoWayMeasurements {
        record: TwoWayRecord { status: PhaseStatus::Done, start_ms: 20_000, end_ms: 30_000 },
        duration_ms: 10_000,
        // 10 Mbps in the first second, 100 Mbps after it.
        download: vec![tw(0.0, 125_000), tw(1_000.0, 1_250_000), tw(1_100.0, 1_250_000)],
        // Only early requests: they count after all.
        upload: vec![tw(0.0, 125_000)],
        latency: vec![rtt(500.0, 100.0), rtt(38.0, 400.0), rtt(38.0, 800.0)],
    }
}

#[test]
fn two_way_has_its_own_numbers() {
    let cfg = Config::default();
    let mut m = Measurements::new();
    m.push_latency(2.0);
    m.push_bandwidth(Direction::Download, BandwidthPoint::new(7_500_000, 100.0, None), false);
    m.push_bandwidth(Direction::Upload, BandwidthPoint::new(6_500_000, 100.0, None), false);
    let (before, points) = (summarize(&m, &cfg), m.points(&cfg));
    m.two_way = Some(stage());
    let after = summarize(&m, &cfg);
    assert!(close(after.two_way_download_bps, 100e6));
    assert!(close(after.two_way_upload_bps, 10e6));
    assert_eq!(after.two_way_latency_ms, Some(38.0));
    // Everything else is untouched.
    let ordinary = Summary {
        two_way_download_bps: None, two_way_upload_bps: None,
        two_way_latency_ms: None, two_way_jitter_ms: None, ..after
    };
    assert_eq!(ordinary, before);
    assert_eq!(after.scores(), before.scores());
    assert_eq!(m.points(&cfg), points);
}

#[test]
fn short_stages_skip_a_fifth_and_failed_ones_report_nothing() {
    let cfg = Config::default();
    let mut m = Measurements::new();
    let mut s = stage();
    s.duration_ms = 2_500; // skips 500 ms
    s.download = vec![tw(499.0, 125_000), tw(500.0, 1_250_000)];
    m.two_way = Some(s);
    assert!(close(summarize(&m, &cfg).two_way_download_bps, 100e6));
    m.two_way.as_mut().unwrap().record.status = PhaseStatus::Failed;
    assert_eq!(summarize(&m, &cfg), Summary::default());
}

#[test]
fn speeds_compare_only_when_measured_alike() {
    let run = |profile: &str, transport, streams| RunResult {
        profile: profile.into(), transport, streams, ..sample_run()
    };
    assert!(run("standard", Transport::Websocket, 8).two_way_comparable());
    assert!(run("timed", Transport::Http, 2).two_way_comparable());
    assert!(!run("timed", Transport::Http, 3).two_way_comparable());
    assert!(!run("quick", Transport::Websocket, 1).two_way_comparable());
}

#[test]
fn runs_without_two_way_are_stored_as_before() {
    let mut r = sample_run();
    assert!(!serde_json::to_string(&r).unwrap().contains("two_way"));
    r.two_way = Some(TwoWayRecord { status: PhaseStatus::Done, start_ms: 20_000, end_ms: 30_000 });
    let json = serde_json::to_string(&r).unwrap();
    assert!(json.contains(r#""two_way":{"status":"done","start_ms":20000,"end_ms":30000}"#));
    assert_eq!(serde_json::from_str::<RunResult>(&json).unwrap(), r);
}

#[test]
fn group_two_way_totals_and_bottleneck() {
    let with = |n, down, up, incomplete| GroupMemberInput {
        two_way_download_bps: Some(down), two_way_upload_bps: Some(up),
        ..member(n, 1e6, 1e6, incomplete)
    };
    let group = |link| GroupResult::compute(
        Uuid::nil(), String::new(), 37_000,
        vec![with(1, 200e6, 100e6, false), with(2, 140e6, 110e6, false), with(3, 999e6, 999e6, true)],
        Some(link),
    );
    let g = group(360e6);
    assert!(close(g.aggregate_two_way_download_bps, 340e6));
    assert!(close(g.aggregate_two_way_upload_bps, 210e6));
    assert!(g.bottleneck_warning, "340 of 360 Mbps in one direction");
    // The directions are not added up: 550 Mbps in total doesn't fill a 500 Mbps link.
    assert!(!group(500e6).bottleneck_warning);
}
```

- [ ] **Step 2: Run them.** `cargo test --locked --no-default-features --features ssr model::result`. Expected: FAIL to compile, "cannot find type `TwoWayMeasurements`".
- [ ] **Step 3: Implement.** Move the bodies of `valid_bandwidth` and `loaded_latency` into free functions over slices and use them for both kinds of samples, so the method stays the same. Requests with `start_ms < min(1000, duration_ms / 5)` are dropped unless that leaves none.
- [ ] **Step 4: Run the checks.** Expected: PASS.
- [ ] **Step 5: Commit** `Compute two-way speeds apart from the ordinary ones`

---

### Task 3: Protocol version 2 and 16 data connections

**Files:**
- Modify: `src/model/protocol.rs` (version, messages, tests around `:568`, `:610`, `:641`); `src/server/ws.rs:78`, `:253-305`, `:663-680`, `:799-829`; `src/server/sessions.rs:91-120`, `:131`; `src/engine/ws_transport.rs:28` (`open`)
- Test: `tests/measure.rs`, `tests/presence.rs` (new fields in literals)

**Interfaces:**
- Produces: `ClientMsg::Hello { .., protocol_version: Option<u32> }`; `two_way: Option<bool>` on `ClientMsg::GroupCreate`, `ClientMsg::GroupStart`, `ServerMsg::GroupInvite`, `ServerMsg::GroupUpdate`; `SessionRegistry::set_protocol(&self, session: Uuid, version: u32)`; `SessionSnapshot.protocol: u32`; `ws::MAX_DATA_SOCKETS: usize = 16`

- [ ] **Step 1: Write the failing tests**

```rust
// protocol.rs
#[test]
fn two_way_fields_are_optional() {
    let hello = r#"{"t":"hello","session":"00000000-0000-0000-0000-000000000001","role":"control"}"#;
    assert!(matches!(
        ClientMsg::from_json(hello).unwrap(),
        ClientMsg::Hello { protocol_version: None, .. }
    ));
    let plain = ClientMsg::GroupCreate { direction_ms: None, two_way: None };
    assert_eq!(plain.to_json(), r#"{"t":"group_create"}"#);
    let on = ClientMsg::GroupStart { direction_ms: None, two_way: Some(true) };
    assert_eq!(on.to_json(), r#"{"t":"group_start","two_way":true}"#);
    assert_eq!(PROTOCOL_VERSION, 2);
}

// tests/measure.rs
#[tokio::test]
async fn sixteen_data_connections_per_device() {
    let server = Server::start(Opts::default()).await;
    let session = Uuid::new_v4();
    let mut open = Vec::new();
    for _ in 0..16 {
        open.push(server.open(Role::Data, session).await);
    }
    let (_ws, reply) = server.hello_as("/ws/data", session, Role::Data, None).await;
    assert!(matches!(reply, ServerMsg::Error { code: ErrorCode::LimitExceeded, .. }), "{reply:?}");
}

#[tokio::test]
async fn one_device_downloads_and_uploads_at_once() {
    const BYTES: usize = 32 * 1024 * 1024;
    let server = Server::start(Opts::default()).await;
    let session = Uuid::new_v4();
    let mut down = server.open(Role::Data, session).await;
    let mut up = server.open(Role::Data, session).await;
    let download = async {
        let start = Instant::now();
        send(&mut down, &ClientMsg::Download { id: 1, bytes: BYTES as u64 }).await;
        // A slow reader, so the download outlasts the upload.
        let (got, _) = read_download(&mut down, 1, Some(Duration::from_millis(5))).await;
        assert_eq!(got, BYTES as u64);
        (start, Instant::now())
    };
    let upload = async {
        let start = Instant::now();
        let done = upload(&mut up, 2, BYTES).await;
        assert!(matches!(done, ServerMsg::UploadDone { id: 2, bytes, .. } if bytes == BYTES as u64));
        (start, Instant::now())
    };
    let (d, u) = tokio::join!(download, upload);
    assert!(u.0 < d.1 && d.0 < u.1 && u.1 < d.1, "the upload ran while the download did");
}
```

- [ ] **Step 2: Run them.** `cargo test --locked --no-default-features --features ssr`. Expected: FAIL to compile, then the 9th connection is refused.
- [ ] **Step 3: Implement.** `control_socket` calls `set_protocol` after `attach` with `protocol_version.unwrap_or(1)`. The page sends `Some(PROTOCOL_VERSION)` on every socket. `dispatch` passes `two_way` on once Task 4 accepts it. Update the literal version in the golden tests.
- [ ] **Step 4: Run the checks.** Expected: PASS, including the existing `max_streams == 8` assertions.
- [ ] **Step 5: Commit** `Let a device use 8 connections in each direction`

---

### Task 4: Two-way groups on the server

**Files:**
- Modify: `src/server/groups.rs:100-146`, `:248-281`, `:358-556`, `:619-646`, `:734-846`; `src/server/ws.rs:804-829`
- Test: `src/server/groups.rs` tests, `tests/presence.rs`

**Interfaces:**
- Consumes: `Profile::with_two_way`, `GroupMemberInput` fields, `SessionSnapshot.protocol`
- Produces: `Groups::create(&self, host: Uuid, direction_ms: Option<u32>, two_way: Option<bool>)`; `Groups::start(&self, session: Uuid, direction_ms: Option<u32>, two_way: Option<bool>, ctx: StartContext)`; `GroupError.message: Cow<'static, str>`; `struct Windows { pub down: Option<Range<u64>>, pub up: Option<Range<u64>>, pub two_way: Option<Range<u64>> }`; `transfer_windows(plan: &Profile) -> Windows`

- [ ] **Step 1: Write the failing tests.** In `tests/presence.rs`, `Server::open` gets a `protocol: Option<u32>` parameter, `client(name)` uses `Some(PROTOCOL_VERSION)`, and `old_client(name)` uses `None`. Add three helpers: `form(host, guests, two_way) -> Uuid` creates the group, joins every guest and waits until all are members; `Client::started(group) -> Profile` waits for `GroupStart`; `Client::result(group) -> GroupResult` waits up to 6 s for `GroupResult`.

```rust
// groups.rs
#[test]
fn windows_with_two_way() {
    let plan = Profile::concurrent().with_two_way();
    let w = transfer_windows(&plan);
    assert_eq!((w.down, w.up, w.two_way), (Some(3000..13_000), Some(15_000..25_000), Some(27_000..37_000)));
    assert_eq!(plan_duration_ms(&plan), 37_000);
    assert_eq!(transfer_windows(&Profile::concurrent()).two_way, None);
}

// tests/presence.rs
#[tokio::test]
async fn two_way_group_measures_both_directions_at_once() {
    let server = Server::start(true, true).await;
    let mut a = server.client("Alpha").await;
    let mut b = server.client("Bravo").await;
    let mut c = server.client("Charlie").await;
    let group = form(&mut a, &mut [&mut b, &mut c], Some(true)).await;
    a.send(&ClientMsg::GroupStart { direction_ms: None, two_way: None }).await;
    let plan = b.started(group).await;
    assert_eq!(plan, Profile::concurrent_for(GROUP_SECONDS * 1000).with_two_way());
    // 1 s latency, 4 s down, 0.5 s pause, 4 s up, 0.5 s pause, then both from 10 s to 14 s.
    let t0 = Instant::now() + Duration::from_millis(3000);
    let (from, to) = (t0 + Duration::from_secs(10), t0 + Duration::from_secs(14));
    sleep_until(from - Duration::from_millis(500)).await;
    let mut ws = Vec::new();
    for (client, name) in [(&a, "Alpha"), (&a, "Alpha"), (&b, "Bravo"), (&b, "Bravo")] {
        ws.push(server.open(Role::Data, client.session, name, None).await);
    }
    let [ad, au, bd, bu] = &mut ws[..] else { unreachable!() };
    // Charlie leaves in the middle of the stage.
    let leave = async {
        sleep_until(from + Duration::from_secs(1)).await;
        c.send(&ClientMsg::GroupLeave).await;
    };
    tokio::join!(
        paced(ad, true, 500_000, from, to), paced(au, false, 250_000, from, to),
        paced(bd, true, 1_000_000, from, to), paced(bu, false, 500_000, from, to),
        leave,
    );
    let mut run = minimal_run("concurrent", 14_000, 0);
    run.summary.two_way_latency_ms = Some(38.0);
    for s in [a.session, b.session] {
        post_run(&server, Some(s), &run).await;
    }
    let result = a.result(group).await;
    let near = |v: Option<f64>, want: f64| assert!((v.unwrap() - want).abs() / want < 0.2, "{v:?} vs {want}");
    let member = |name: &str| result.members.iter().find(|m| m.device_name == name).unwrap();
    near(member("Alpha").two_way_download_bps, 40e6);
    near(member("Alpha").two_way_upload_bps, 20e6);
    near(member("Bravo").two_way_download_bps, 80e6);
    near(member("Bravo").two_way_upload_bps, 40e6);
    assert_eq!(member("Alpha").two_way_latency_ms, Some(38.0));
    assert!(member("Charlie").incomplete);
    near(result.aggregate_two_way_download_bps, 120e6);
    near(result.aggregate_two_way_upload_bps, 60e6);
    assert_eq!(
        result.two_way,
        Some(TwoWayRecord { status: PhaseStatus::Done, start_ms: 10_000, end_ms: 14_000 })
    );
}

#[tokio::test]
async fn old_pages_are_told_to_reload() {
    let server = Server::start(true, false).await;
    let mut host = server.client("Host").await;
    let mut old = server.old_client("Old Phone").await;
    host.send(&ClientMsg::GroupCreate { direction_ms: None, two_way: Some(true) }).await;
    let (group, _, _) = host.update(GroupState::Forming).await;
    old.send(&ClientMsg::GroupJoin { group }).await;
    assert_eq!(
        old.error().await,
        (ErrorCode::Conflict, "Reload this page to join the two-way test".to_string())
    );
    host.send(&ClientMsg::GroupLeave).await;

    // Joined a one-way group; the organizer turns two-way on at the start.
    let group = form(&mut host, &mut [&mut old], None).await;
    host.send(&ClientMsg::GroupStart { direction_ms: None, two_way: Some(true) }).await;
    assert_eq!(
        host.error().await,
        (ErrorCode::Conflict, "Reload the page on Old Phone first: it is too old for the two-way test".to_string())
    );
    // The group is still there and starts without two-way.
    host.send(&ClientMsg::GroupStart { direction_ms: None, two_way: Some(false) }).await;
    assert_eq!(old.started(group).await, Profile::concurrent_for(GROUP_SECONDS * 1000));
}
```

- [ ] **Step 2: Run them.** `cargo test --locked --no-default-features --features ssr --test presence`. Expected: FAIL to compile.
- [ ] **Step 3: Implement.** In `start`, `None` keeps the group's value, and the version check runs **before** anything in the group changes. `Report` also carries `two_way_latency_ms`. `GroupInvite` and `GroupUpdate` send `Some(true)` when on and leave the field out when off. The status of `GroupResult.two_way` is `Failed` when no complete member has a two-way speed. With a two-way plan the wait for reports is `RESULT_GRACE` + 3 s, because the stage itself may end 3 s late.
- [ ] **Step 4: Run the checks.** Expected: PASS.
- [ ] **Step 5: Commit** `Measure two-way groups on the server`

---

### Task 5: Run the stage in the browser

**Files:**
- Modify: `src/engine/util.rs`, `src/engine/ws_transport.rs:18-275`, `src/engine/http_transport.rs`, `src/engine/loaded_latency.rs`, `src/engine/runner.rs`, `src/engine/mod.rs:109-150`, `src/engine/presence.rs:195-210` (new message fields); `src/ui_state.rs:27`, `:185-215`, `:312-346` and the persist effects
- Create: `end2end/tests/two-way.spec.ts`

**Interfaces:**
- Consumes: Tasks 1 and 2
- Produces:
  - `util::first_two_way_bytes(one_way_bps: Option<f64>, cap: u64) -> u64`; `util::stage_rtt(stage: &[f64], idle: &[f64]) -> Option<f64>`; `util::two_way_streams(one_way: u8, http: bool) -> u8`
  - `EngineEvent::TwoWay { download_bps: Option<f64>, upload_bps: Option<f64>, latency_ms: Option<f64> }`, sent once, just before the stage's `PhaseFinished`
  - During the stage: `EngineEvent::Live` for both directions; **no** `Bandwidth` and **no** `LoadedLatency` events
  - `UiState.two_way: RwSignal<bool>`; `keys::TWO_WAY`; `UiState::test_profile()` adds the stage when it is on
  - `PresenceHandle::create_group(&self, direction_ms: Option<u32>, two_way: bool) -> bool` and `start_group` alike (callers pass `false` until Task 7)

- [ ] **Step 1: Write the failing unit tests** in `util.rs`

```rust
#[test]
fn first_two_way_request_takes_a_quarter_second() {
    let cap = 1_000_000_000;
    assert_eq!(first_two_way_bytes(Some(600e6), cap), 18_750_000);
    assert_eq!(first_two_way_bytes(Some(1e6), cap), TIMED_MIN_BYTES);
    assert_eq!(first_two_way_bytes(Some(40e9), cap), cap);
    assert_eq!(first_two_way_bytes(None, cap), 1_000_000);
}

#[test]
fn stage_round_trip_and_streams() {
    assert_eq!(stage_rtt(&[38.0, 40.0, 36.0], &[2.0, 1.5]), Some(38.0)); // median of the stage
    assert_eq!(stage_rtt(&[], &[2.0, 1.5]), Some(1.5)); // else the lowest idle one
    assert_eq!(stage_rtt(&[], &[]), None);
    assert_eq!([(8, false), (4, true), (1, true)].map(|(s, h)| two_way_streams(s, h)), [8, 2, 1]);
}
```

- [ ] **Step 2: Write the failing browser test** in `two-way.spec.ts`, with `setupTwoWay` in `helpers.ts`

```ts
/** A two-way run of 2.5 s per stage. */
export async function setupTwoWay(page: Page, label: string, transport = "websocket", base = BASE) {
  await setup(page, { label, transport }, base);
  await page.evaluate(() => {
    localStorage.setItem("speedtest.test_length", "timed");
    localStorage.setItem("speedtest.two_way", "1");
  });
  await page.goto(`${base}/?timed_ms=2500`);
  await hydrated(page);
}

for (const transport of ["websocket", "http"]) {
  test(`downloads and uploads at the same time (${transport})`, async ({ page }) => {
    test.setTimeout(90_000);
    const errors = watchErrors(page);
    const label = `Two ${uid()}`;
    await setupTwoWay(page, label, transport);
    await runToCompletion(page);
    const run = await fetchRun(page, label);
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
    for (const k of ["download_bps", "upload_bps", "two_way_download_bps", "two_way_upload_bps", "two_way_latency_ms"])
      expect(run.summary[k], k).toBeGreaterThan(0);
    expect(run.phases.map((p: { kind: string }) => p.kind)).not.toContain("two_way");
    expect(errors).toEqual([]);
  });
}
```

  `setup` gets the optional `base` too. `fetchRun(page, label)`, also in `helpers.ts`, waits for `.save-notice .saved` and returns the newest run with that label from `/api/runs/{id}`.
- [ ] **Step 3: Run both.** Expected: the unit tests FAIL to compile; the browser test FAILS because `run.two_way` is undefined.
- [ ] **Step 4: Implement the connections.** `WsTransport` keeps its origin, session and token, and `prepare_two_way(&self, streams: u8) -> Result<()>` reuses sockets that are not `is_closed()`, opens the missing ones in parallel (2 × streams in total), and gives each direction its own set for the following transfers. Closed sockets stay in the list, so the byte counters never go backwards. For HTTP it does nothing.
- [ ] **Step 5: Implement the stage** in `runner.rs`:

```rust
/// Longest time the stage may run past its schedule.
const TWO_WAY_GRACE_MS: f64 = 3000.0;

async fn two_way(&self, duration_ms: u32) -> PhaseStatus {
    // 1. prepare_two_way (unless the pause before this step already did); an error → Failed.
    // 2. end = timed_window(duration_ms).await, so a group stays on the shared schedule.
    // 3. The loaded-latency clock starts now; it stops when either direction's loop ends,
    //    so pings only count while both are busy.
    // 4. join(loop(Download), loop(Upload)) with live_loop for both directions and one
    //    probe_loop, all cut off at end + TWO_WAY_GRACE_MS.
    // 5. Build TwoWayMeasurements, emit EngineEvent::TwoWay, return the status.
}
```

  - Each loop is `timed_transfer`'s loop with `first_two_way_bytes(one-way p90)` as the first size. It pushes finished requests to a list outside the future, so a cut-off keeps them.
  - Upload times are worked out at the end with `upload_duration_ms` and `stage_rtt`. The loop itself sizes requests with the idle round trip.
  - Status: `Failed` if a connection or transfer failed, or if no request finished in either direction. Otherwise `Done`. The step never returns `Err`.
  - `record.end_ms` is when the stage really ended.
  - `probe_loop` takes `record: &dyn Fn(f64 /* rtt */, f64 /* elapsed */)` instead of a direction, so both uses share it.
  - The run remembers the highest `streams` its one-way transfers really used, for `two_way_streams`.
  - The `Pause` step calls `prepare_two_way` while it waits, but only if the next step is `TimedTwoWay`.
- [ ] **Step 6: Add the setting** to `ui_state.rs`, in the style of `HIDE_ME`. `test_profile()` ends with `if self.two_way.get() { p.with_two_way() } else { p }`.
- [ ] **Step 7: Run the checks, then** `two-way.spec.ts` and `timed.spec.ts` in Chromium. Expected: PASS.
- [ ] **Step 8: Commit** `Download and upload at the same time`

---

### Task 6: Saved runs, history, compare and export

**Files:**
- Create: `src/components/two_way.rs` (registered in `src/components/mod.rs`)
- Modify: `src/server/storage.rs:167-280`, `:1022-1136`; `src/model/history.rs:89-99`; `src/server/runs_api.rs:139-207`; `src/pages/history.rs:654-845`; `src/pages/compare.rs:28-125`; `style/components/_history.scss`
- Test: the same files' test modules

**Interfaces:**
- Produces: `two_way::pair_text(down: Option<f64>, up: Option<f64>, unit: Unit) -> String`; `SummaryDeltas.{two_way_download_bps, two_way_upload_bps, two_way_latency_ms}`; `Metric::{TwoWayDownload, TwoWayUpload, TwoWayLatency}`, last in `Metric::ALL`

- [ ] **Step 1: Write the failing tests**

```rust
// two_way.rs
#[test]
fn both_speeds_in_one_text() {
    let t = |d, u| pair_text(d, u, Unit::Mbps);
    assert_eq!(t(Some(340e6), Some(210e6)), "↓ 340  ↑ 210 Mbps");
    assert_eq!(t(Some(1.2e9), Some(800e6)), "↓ 1.20 Gbps  ↑ 800 Mbps");
    assert_eq!(t(Some(340e6), None), "↓ 340 Mbps  ↑ Unavailable");
    assert_eq!(t(None, None), "Unavailable");
}

// storage.rs
#[tokio::test]
async fn two_way_values_come_from_the_stored_result() {
    // Insert one run with two-way values (340e6, 210e6, 38.0) and one without.
    // list: the first summary has all three, the second has None.
    // compare: `summary` and `deltas` carry them; higher speed is better, lower delay is better.
    // CSV: the header ends with "duration_ms,two_way_download_bps,two_way_upload_bps,two_way_latency_ms",
    //      the first row with ",340000000,210000000,38" and the second with ",,,".
}

// runs_api.rs: extend the validate_run test
// Rejected: two_way_download_bps = -1, two_way_latency_ms = NaN,
//           two_way { start_ms: 5, end_ms: 4 }, two_way.end_ms over one hour.

// compare.rs
#[test]
fn two_way_rows_only_when_measured() {
    let s = Summary { two_way_latency_ms: Some(38.0), ..Default::default() };
    assert_eq!(Metric::TwoWayLatency.value(&s), Some(38.0));
    assert_eq!(Metric::TwoWayDownload.value(&s), None);
    assert_eq!(Metric::ALL[7..].iter().map(|m| m.label()).collect::<Vec<_>>(),
        ["Two-way download", "Two-way upload", "Latency during two-way"]);
}
```

  Write the bodies of the two commented tests with the values given, using `sample_run` and the module's in-memory helpers.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.** Read the three values in `RUN_COLUMNS` as `CAST(json_extract(detail_json, '$.summary.two_way_download_bps') AS REAL) AS two_way_download_bps`, and so on. The CSV length assertion becomes 31. A history row with a two-way value shows `<span class="two-way-tag">Two-way · ↓ 340  ↑ 210 Mbps</span>` beside its other badges.
- [ ] **Step 4: Run the checks.** Expected: PASS.
- [ ] **Step 5: Commit** `Show two-way speeds in history, compare and CSV`

---

### Task 7: The switches and texts

**Files:**
- Modify: `src/components/two_way.rs`, `settings_drawer.rs` (Test section), `length_slider.rs:53-57`, `lobby.rs:9-60`, `:112-142`, `presence.rs` (`GroupView`, `Invite`, `PresenceCtx`, `create_group`, `start_group`, events), `devices_panel.rs:178`, `:228`; `src/pages/test.rs:1320-1345` (`SoloActions`); `style/components/_devices.scss`, `_hero.scss`
- Test: unit tests in `lobby.rs`, `length_slider.rs`; `end2end/tests/two-way.spec.ts`

**Interfaces:**
- Consumes: `UiState.two_way`, `Profile::two_way_ms`
- Produces: `#[component] TwoWaySwitch(id: &'static str, checked: Signal<bool>, on_change: Callback<bool>, note: Signal<String>, disabled: Signal<bool>)`; `two_way::switch_note(ms: u32) -> String`; `length_summary(ms: u32, two_way: bool) -> String`; `GroupView.two_way: bool`; `Invite.two_way: bool`; `PresenceCtx.group_two_way: RwSignal<Option<bool>>`; `lobby_two_way(presence: PresenceCtx) -> bool`; `PresenceCtx::create_group(&self, direction_ms: Option<u32>, two_way: bool)`

- [ ] **Step 1: Write the failing tests**

```rust
assert_eq!(switch_note(10_000), "Also downloads and uploads at the same time. Adds about 10 s.");
assert_eq!(length_summary(30_000, false), "Download 30 s, then upload 30 s");
assert_eq!(length_summary(30_000, true), "Download 30 s, then upload 30 s, then both 30 s");
assert_eq!(plan_text(Some(10_000), true), "10 s download, then 10 s upload, then 10 s both ways");
assert_eq!(plan_text(None, false), "10 s download, then 10 s upload");
```

```ts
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
```

- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
  - Use the existing `.switch` markup, with `for` on the label, and class `two-way-switch`, **not** `.setting-switch`: `devices.spec.ts:122` relies on there being only one of those.
  - Main page: under the Start button, hidden while a test runs or waits. Settings: in the Test section, `disabled=locked`.
  - Lobby (`#two-way-lobby`): next to Length, organizer only, starts from the organizer's setting. Changing it sets `group_two_way`, never `UiState.two_way`. `start_group` always sends the value shown.
  - The invite toast adds "and both at once" after "10 s each way" when on.
- [ ] **Step 4: Run the checks and** `two-way`, `devices`, `timed` in Chromium. Expected: PASS.
- [ ] **Step 5: Commit** `Add the two-way switches`

---

### Task 8: The live view

**Files:**
- Modify: `src/components/phase_timeline.rs`, `hero.rs`, `stage.rs:25-140`, `motion/stream.rs`, `devices_panel.rs` (`phase_title`, speed), `group_view.rs:121-147`; `src/pages/test.rs`; `style/components/_hero.scss`; `end2end/tests/helpers.ts`
- Test: unit tests in those files; `end2end/tests/two-way.spec.ts`

**Interfaces:**
- Consumes: `EngineEvent::TwoWay`, `pair_text`
- Produces: `phase_timeline::phase_label(phase: Phase) -> Option<&'static str>` (used by `phase_name` and `phase_title`); `#[component] TwoWayCell(steps, down, up, latency, running, finished)` with `data-phase="Two-way"`; `HeroTop` prop `pair: Signal<Option<(Option<f64>, Option<f64>)>>`; `StageLane.two_way: bool`; `FlowLane.split: bool`; `solo_lanes(.., live: Option<(Phase, f64, f64)>)` (down, up); `stream::split_offsets(down_w: f64, up_w: f64) -> (f64, f64)`; `group_view::pause_title(next: Option<&Step>) -> &'static str`; `test::final_statuses(steps: &[Step], result: &RunResult) -> Option<Vec<Option<PhaseStatus>>>`; `TestController.two_way_window: RwSignal<Option<(f64, f64)>>` (page clock, ms)

- [ ] **Step 1: Write the failing unit tests**

```rust
// phase_timeline.rs: PHASES stays at four entries.
let steps = Profile::quick().with_two_way().steps;
let t = timeline(&steps, &vec![None; steps.len()], None, 0.0);
assert_eq!((t.len(), t[4].phase, t[4].label), (5, Phase::TwoWay, "Two-way"));
assert_eq!(timeline(&Profile::quick().steps, &[], None, 0.0).len(), 4);

// stream.rs: one above the other, together centered, and no jump when one stops.
assert_eq!(split_offsets(40.0, 20.0), (-13.0, 23.0)); // 6 px between them
assert_eq!(split_offsets(40.0, 0.0).0, 0.0);
assert_eq!(split_offsets(0.0, 40.0).1, 0.0);

// stage.rs
let lanes = solo_lanes(&[], &[], "Laptop", Some((Phase::TwoWay, 340e6, 210e6)));
assert_eq!((lanes[0].down_bps, lanes[0].up_bps, lanes[0].rate), (340e6, 210e6, Some(550e6)));
assert!(lanes[0].two_way);
assert_eq!(lanes[0].note, "Two-way");

// group_view.rs
assert_eq!(pause_title(Some(&Step::TimedUpload { duration_ms: 1 })), "Switching to upload");
assert_eq!(pause_title(Some(&Step::TimedTwoWay { duration_ms: 1 })), "Switching to both directions");

// test.rs: a quick run whose stage failed.
// `final_statuses` returns one status per step, the last one `Some(Failed)`.
```

- [ ] **Step 2: Write the failing browser test.** Generalize `recordCaptions` to `recordTexts(page, selector)`.

```ts
test("the strip and the big number show both directions", async ({ page }) => {
  test.setTimeout(90_000);
  await setupTwoWay(page, `Live ${uid()}`);
  await expect(page.locator(".phase-cell")).toHaveCount(5);
  const captions = await recordCaptions(page);
  const pairs = await recordTexts(page, ".hero-pair");
  await runToCompletion(page);
  expect(await captions()).toContainEqual(expect.stringMatching(/^Two-way · \d+ s left/));
  expect(await pairs()).toContainEqual(expect.stringMatching(/\d.*bps.*\d.*bps/));
  const cell = page.locator('.phase-cell[data-phase="Two-way"]');
  await expect(cell).toHaveClass(/is-done/);
  await expect(cell.locator(".phase-value")).toHaveText(/↓ [\d.]+.*↑ [\d.]+ [MG]bps/);
  await expect(cell.locator(".phase-detail")).toHaveText(/ms under load$/);
  // Turning the switch off doesn't change the result on screen.
  await page.locator('label[for="two-way-main"]').click();
  await expect(page.locator(".phase-cell")).toHaveCount(5);
});
```

- [ ] **Step 3: Run them.** Expected: FAIL.
- [ ] **Step 4: Implement.**
  - `timeline` appends the two-way step only if the steps contain it. The cell takes a full row at the strip's narrow layout; with five cells the wide layout has five columns.
  - `EngineEvent::Live` in the two-way phase updates its own pair of signals, not `live_bps`.
  - `split` is true only for lanes in a two-way phase, so one-way tests draw exactly as before. Where lane widths and the scale use `max(down, up)`, split lanes use the sum plus the gap.
  - `peer_rate`, the device card and `use_group_total` also accept `Phase::TwoWay` (down + up). The group's title is "Total, both ways".
  - `group_left` uses `is_transfer()` instead of `direction()?`.
  - `finish()` uses `final_statuses`; today it drops all statuses when the lengths differ.
  - The page is told about the finished stage and the finished run in the same moment, so a separate announcement would be lost. Put it first in the final one: `"Two-way done: download 340 Mbps, upload 210 Mbps. Test finished. …"`.
- [ ] **Step 5: Run the checks and all browser tests in Chromium.** Expected: PASS.
- [ ] **Step 6: Commit** `Show both directions while the two-way stage runs`

---

### Task 9: The graph for one device

**Files:**
- Create: `src/components/charts/sections.rs`
- Modify: `src/components/charts/live_area.rs`, `charts/mod.rs`, `src/components/two_way.rs`, `result_view.rs:344-358`; `src/pages/test.rs:1204-1212`; `style/components/_charts.scss`

**Interfaces:**
- Consumes: `RunResult.two_way`, `two_way_comparable`, `TestController.two_way_window`
- Produces:

```rust
// sections.rs
/// `above`: the text goes above the line, else below it. `series`: `None` in group charts.
pub struct AloneLine { pub series: Option<Series>, pub bps: f64, pub above: bool }
pub struct Section { pub label: &'static str, pub start_ms: f64, pub end_ms: f64, pub shaded: bool, pub alone: Vec<AloneLine> }
#[component] pub fn SectionMarks(sections: Vec<Section>, x: Linear, y: Linear, per: f64, top: f64, bottom: f64) -> impl IntoView
// live_area.rs
pub struct TwoWayOverlay { pub start_ms: f64, pub end_ms: f64, pub alone_down: Option<f64>, pub alone_up: Option<f64> }
pub fn segments(points: &[LivePoint], two_way_start: Option<f64>) -> Vec<(Direction, Vec<LivePoint>)>
pub fn hover_points(points: &[LivePoint], t_ms: f64, two_way: Option<&TwoWayOverlay>) -> Vec<LivePoint>
pub fn sections(points: &[LivePoint], two_way: &TwoWayOverlay) -> Vec<Section>
// LiveArea gets: #[prop(optional, into)] two_way: Signal<Option<TwoWayOverlay>>
// two_way.rs
pub fn overlay(r: &RunResult) -> Option<TwoWayOverlay>  // None without a stage; no "alone" values if not comparable
```

- [ ] **Step 1: Write the failing tests** in `live_area.rs`

```rust
fn two_way_run() -> Vec<LivePoint> {
    let at = |from: u32, d| (0..8).map(move |i| p(f64::from(from + i * 250), d));
    let mut v: Vec<_> = at(0, Direction::Download).chain(at(2000, Direction::Upload))
        .chain(at(4000, Direction::Download)).chain(at(4000, Direction::Upload)).collect();
    v.sort_by(|a, b| a.t_ms.total_cmp(&b.t_ms));
    v
}
fn over() -> TwoWayOverlay {
    TwoWayOverlay { start_ms: 4000.0, end_ms: 5750.0, alone_down: Some(600e6), alone_up: Some(520e6) }
}

#[test]
fn two_way_lines_lie_over_each_other() {
    use Direction::*;
    let shape: Vec<_> = segments(&two_way_run(), Some(4000.0)).iter().map(|(d, s)| (*d, s.len())).collect();
    // The upload line is cut at the start of the stage, although only 250 ms lie between.
    assert_eq!(shape, [(Download, 8), (Upload, 8), (Download, 8), (Upload, 8)]);
}

#[test]
fn gaps_follow_the_spacing_of_long_runs() {
    // 5 min each way plus two-way: 600 points over 15 min lie 1.52 s apart.
    let long: Vec<_> = (0..200).map(|i| p(f64::from(i) * 1520.0, Direction::Download)).collect();
    assert_eq!(segments(&long, None).len(), 1);
}

#[test]
fn hover_shows_both_directions_in_the_stage() {
    let dirs = |t| hover_points(&two_way_run(), t, Some(&over())).iter().map(|p| p.direction).collect::<Vec<_>>();
    assert_eq!(dirs(4600.0), [Direction::Download, Direction::Upload]);
    assert_eq!(dirs(500.0), [Direction::Download]);
}

#[test]
fn sections_and_alone_lines() {
    let s = sections(&two_way_run(), &over());
    let spans: Vec<_> = s.iter().map(|s| (s.label, s.start_ms, s.end_ms, s.shaded)).collect();
    assert_eq!(spans, [("Download", 0.0, 1750.0, false), ("Upload", 2000.0, 3750.0, false), ("Two-way", 4000.0, 5750.0, true)]);
    // The higher speed has its text above the line, the lower one below, so they never collide.
    let alone: Vec<_> = s[2].alone.iter().map(|a| (a.bps, a.above)).collect();
    assert_eq!(alone, [(600e6, true), (520e6, false)]);
}
```

  The existing `splits_segments` test must still pass with `None`. In the browser test of Task 8, add that `.stage-chart` has one `.section-shade`, two `.alone-line`, and the labels Download, Upload, Two-way; and that the saved run's page shows the same in `.live-card`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
  - A point continues the open line of its own direction if it is on the same side of `two_way_start` and the gap is at most `max(1500 ms, 2.5 × median spacing)`.
  - The y axis also covers the "alone" values. Their text is "600 alone", in the axis's unit.
  - With sections, the plot starts 16 px lower: section names go in the top row, payload sizes stay in theirs.
  - The values table keeps its one-row-per-second pace for each direction separately, so both appear in the stage.
  - Both pages use `overlay`. The test page replaces its two times with `two_way_window`, because its graph runs on the page's own clock, which starts a little earlier.
- [ ] **Step 4: Run the checks and the browser tests.** Expected: PASS. Look at the chart in light and dark, wide and at 375 px, next to `docs/superpowers/specs/2026-12-31-two-way-graph-mockup.png`.
- [ ] **Step 5: Commit** `Draw the two-way stage on the speed graph`

---

### Task 10: The Two-way card

**Files:**
- Modify: `src/components/two_way.rs`, `src/pages/test.rs` (before `QualityCard`), `src/pages/run.rs` (after `ThroughputCard`), `style/components/_cards.scss`

**Interfaces:**
- Produces: `two_way::headline(alone: (Option<f64>, Option<f64>), both: (Option<f64>, Option<f64>), comparable: bool, unit: Unit) -> String` (down, up); `#[component] TwoWayCard(result: Signal<Option<RunResult>>)`, class `two-way-card`, shown only for runs with `two_way`

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn headlines() {
    let m = |v: f64| (v > 0.0).then_some(v * 1e6);
    let h = |a: (f64, f64), b: (f64, f64), c| headline((m(a.0), m(a.1)), (m(b.0), m(b.1)), c, Unit::Mbps);
    let alone = (600.0, 520.0);
    assert_eq!(h(alone, (560.0, 500.0), true), "Full speed in both directions at once");
    assert_eq!(h(alone, (700.0, 700.0), true), "Full speed in both directions at once");
    assert_eq!(h(alone, (590.0, 210.0), true), "Upload slowed by 60%, download kept its speed");
    assert_eq!(h(alone, (340.0, 510.0), true), "Download slowed by 43%, upload kept its speed");
    assert_eq!(h(alone, (340.0, 210.0), true), "Download slowed by 43%, upload by 60%");
    let plain = "340 Mbps down and 210 Mbps up at the same time";
    assert_eq!(h(alone, (340.0, 210.0), false), plain);
    assert_eq!(h((0.0, 520.0), (340.0, 210.0), true), plain);
    assert_eq!(headline((Some(0.0), Some(0.0)), (m(340.0), m(210.0)), true, Unit::Mbps), plain);
    // A direction that never finished a request.
    assert_eq!(h(alone, (340.0, 0.0), true), "340 Mbps down, upload unavailable");
    assert_eq!(h(alone, (0.0, 210.0), true), "210 Mbps up, download unavailable");
    assert_eq!(h(alone, (0.0, 0.0), true), "Two-way speed unavailable");
}
```

  Browser test: `.two-way-card` on the test page and on `/runs/{id}` has a heading that matches one of the patterns above, three rows ("Download, alone → two-way", "Upload, alone → two-way", "Delay, idle → two-way") and the Wi-Fi sentence. After a **Quick** two-way run it has no `%`, no "alone", and contains "Use the Standard profile to see how much each direction slowed."
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.** Rows show `600 → 340 Mbps` and `2 → 38 ms`. Without a fair comparison they are "Download", "Upload" and "Delay" with the two-way values only. Keep five `.metric-tile` and four `.detail-card` on the run page; other tests count them.
- [ ] **Step 4: Run the checks and the browser tests.** Expected: PASS.
- [ ] **Step 5: Commit** `Explain the two-way result in a card`

---

### Task 11: The group result

**Files:**
- Modify: `src/components/group_view.rs`, `charts/stacked_area.rs`, `style/components/_group.scss`
- Test: unit tests in both; `end2end/tests/two-way.spec.ts`

**Interfaces:**
- Consumes: `SectionMarks`, `Section`, `GroupResult.two_way`, `pair_text`
- Produces: `StackedArea` props `#[prop(optional)] range: Option<(f64, f64)>`, `#[prop(optional)] sections: Vec<Section>`; `stacked_area::busy_runs(bands: &[Vec<(f64, f64)>]) -> Vec<Range<usize>>`; `group_view::group_sections(r: &GroupResult, dir: Direction) -> Vec<Section>`; `group_view::shared_range(r: &GroupResult) -> Option<(f64, f64)>` (`None` without two-way)

- [ ] **Step 1: Write the failing tests**

```rust
// stacked_area.rs: nothing is drawn where no device moves data, except one sample at each edge.
let band = |v: &[f64]| v.iter().map(|x| (0.0, *x)).collect::<Vec<_>>();
assert_eq!(busy_runs(&[band(&[0.0, 5.0, 5.0, 0.0, 0.0, 0.0, 7.0, 7.0])]), [0..4, 5..8]);

// group_view.rs. The result has one sample per second; a sample's rate covers the second before
// it. Download is busy at 4–13 s, upload at 16–25 s, both at 28–37 s; `two_way` is 27–37 s and
// the one-way download total is 600e6.
assert_eq!(shared_range(&r), Some((3000.0, 37_000.0)));
let s = group_sections(&r, Direction::Download);
assert_eq!(s.iter().map(|s| (s.label, s.shaded)).collect::<Vec<_>>(),
    [("Download", false), ("Upload", false), ("Two-way", true)]);
assert_eq!(s[2].alone.iter().map(|a| a.bps).collect::<Vec<_>>(), [600e6]); // the one-way total
// The same result without `two_way`: no sections, no shared range.
```

```ts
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
  await host.page.locator(".group-start").click();
  for (const d of [host, guest]) {
    const result = d.page.locator(".group-result");
    await expect(result).toBeVisible({ timeout: 60_000 });
    await expect(result.locator(".group-totals")).toContainText("Two-way download");
    await expect(result.locator(".group-totals")).toContainText("Two-way upload");
    await expect(result.locator('td[data-label="Two-way"]')).toHaveCount(2);
    await expect(result.locator('td[data-label="Two-way"]').first()).toHaveText(/↓ [\d.]+.*↑ [\d.]+/);
    await expect(result.locator(".stacked-area .section-shade")).toHaveCount(2);
    expect(d.errors).toEqual([]);
  }
  expect(await notes()).toContain("Two-way");
  await host.ctx.close();
  await guest.ctx.close();
});
```

  Add a second short test: the organizer has the setting **on** before pressing "Test together"; the guest's caption contains "3 s download, then 3 s upload, then 3 s both ways", then the organizer cancels.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
  - Both charts use the shared range. The time axis, tooltip and values table count from the start of that range, not from the first sample.
  - Each busy run is drawn as its own shape. Device names go on the last busy run. Without sections there is one run over everything, as today.
  - Totals: two more `.metric-tile` after the existing two. The table's "Two-way" column shows `pair_text` with the two-way delay under it. "Latency under load" and the headline stay one-way.
  - The new column is also visible on phones, as a full row in the device's block.
- [ ] **Step 4: Run the checks and the browser tests.** Expected: PASS. Compare the charts with the mockup by eye.
- [ ] **Step 5: Commit** `Show two-way results for groups`

---

### Task 12: Update the technical docs

**Files:**
- Modify: `docs/SPEC.md` (§5.3, 5.5, 5.6, 5.8, 5.11, 6.1, 6.3, 7.4, 7.7, 7.8, 7.11, 8, 12), `docs/ARCHITECTURE.md` (module tables, life of a test, group tests)

- [ ] **Step 1: Write the changes**, from the design doc and the code as built: the step and its lengths, separate connections, 16 vs 8, the ramp skip, the round-trip correction, the 3 s cut-off, the new fields and messages, protocol version 2 and old pages, why `two_way` isn't in `phases`, the CSV columns, and the new tests.
- [ ] **Step 2: Check them.** `grep -n "8 data\|max_streams\|protocol_version\|28 columns" docs/SPEC.md docs/ARCHITECTURE.md`. Expected: every hit agrees with the code.
- [ ] **Step 3: Commit** `Document the two-way stage`

---

### Task 13: Hard conditions, in all three browsers

**Files:**
- Create: `end2end/tests/slow-link.ts`
- Modify: `end2end/tests/two-way.spec.ts`; the code, if a test finds a fault

**Interfaces:**
- Produces: `slowLink(opts?: { maxDataSockets?: number }): Promise<{ url: string; limit(mbps: number): void; close(): Promise<void> }>`, a Node TCP proxy in front of `BASE`. **Both directions share one budget**, like Wi-Fi. It has no limit until `limit` is called, so the page loads fast. With `maxDataSockets`, further connections whose first bytes are `GET /ws/data` are dropped.

- [ ] **Step 1: Write the tests**

```ts
test("a slow link still gives both speeds, on time", async ({ page }) => {
  test.setTimeout(120_000);
  const link = await slowLink();
  const label = `Slow ${uid()}`;
  await setupTwoWay(page, label, "websocket", link.url);
  link.limit(8);
  await runToCompletion(page);
  const run = await fetchRun(page, label);
  expect(run.two_way.status).toBe("done");
  expect(run.two_way.end_ms - run.two_way.start_ms).toBeLessThanOrEqual(5600);
  const { two_way_download_bps: down, two_way_upload_bps: up } = run.summary;
  for (const bps of [down, up]) {
    expect(bps).toBeGreaterThan(0);
    expect(bps).toBeLessThan(8e6 * 1.3); // no direction claims more than the whole link
  }
  await link.close();
});

test("a refused extra connection keeps the ordinary result", async ({ page }) => {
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
  await link.close();
});

test("Stop works during the two-way stage", async ({ page }) => {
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
  await link.close();
});
```

- [ ] **Step 2: Run them in Chromium.** Expected: PASS. If one fails, use superpowers:systematic-debugging and fix the code, not the limits in the test.
- [ ] **Step 3: Run everything in all browsers:** `SPEEDTEST_GROUP_TEST_SECONDS=3 cargo leptos end-to-end`, then `two-way` again with `--repeat-each=3`. Expected: PASS, no flakes. `.github/workflows/ci.yml` needs no change: it already runs these files on every pull request and before every release.
- [ ] **Step 4: Commit** `Test two-way on slow and broken links`

---

### Task 14: README, guide, screenshots and version

**Files:**
- Create: `end2end/tests/screenshots.spec.ts` (skipped unless `SCREENSHOTS=1`), `docs/screenshots/two-way.png`, `docs/screenshots/two-way-running.png`
- Modify: `README.md`, `docs/GUIDE.md` (Features, Getting accurate results), `docs/DOCKERHUB.md`, `Cargo.toml:3`, `Cargo.lock`; screenshots that show the main page

- [ ] **Step 1: Write the texts.**
  - README: a line in Features, and a section "Two-way speed test" before "Test together" with the YouTube example, how to switch it on, and `two-way.png`.
  - GUIDE: how to switch it on (all three places) and how to read it: Wi-Fi slows down because both directions share the air; a wired link should stay close to full speed; a slow phone or laptop can be the limit; it measures the path to the server, not the internet plan.
  - DOCKERHUB: two or three sentences from the README.
- [ ] **Step 2: Take the screenshots** from real runs through `slowLink` at 600 Mbps with the Standard profile, at the size of the existing ones: the finished test with graph and card, and the running stage with both streams. Retake `test-running.png`, `devices.png`, `result-dark.png` and any other that shows the main page without the switch. Look at every image before using it.
- [ ] **Step 3: Set version 0.4.0** in `Cargo.toml` and `Cargo.lock`.
- [ ] **Step 4: Run the checks and all browser tests once more.** Expected: PASS.
- [ ] **Step 5: Commit** `Present the two-way speed test; version 0.4.0`
- [ ] **Step 6: Hand over.** Use superpowers:finishing-a-development-branch. Push and open the pull request only when the owner says so, and leave the merge to them, because it publishes 0.4.0.
