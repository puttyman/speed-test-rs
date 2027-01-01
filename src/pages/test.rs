//! The test page (`/`, SPEC §7.4): the hero says what is happening and holds
//! the controls, the stage draws the live streams between the server and the
//! devices, and the phase strip collects the results. A finished run adds the
//! throughput chart, network quality and, folded away, every measurement.
//! Finished runs are saved automatically (§7.7).

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_query_map;
use uuid::Uuid;

use crate::components::MetricKind;
use crate::components::charts::{LiveArea, LivePoint, PayloadTick, TwoWayOverlay};
use crate::components::devices_panel::DevicesPanel;
use crate::components::group_view::{GroupResultView, pause_title, plan_progress, use_group_total};
use crate::components::hero::HeroTop;
use crate::components::icons;
use crate::components::label_picker::{LabelPicker, clean_label};
use crate::components::length_slider::{format_length, time_left};
use crate::components::lobby::{
    GroupActions, InviteActions, LobbyActions, LobbyOptions, invite_caption, lobby_length,
    lobby_text,
};
use crate::components::motion::FlowMode;
use crate::components::phase_timeline::{PhaseCell, TwoWayCell, phase_label, timeline};
use crate::components::presence::{
    GroupStage, PresenceCtx, countdown_digit, peer_rate, use_presence,
};
use crate::components::quality_card::QualityCard;
use crate::components::result_view::{
    INFO_DOWNLOAD, INFO_LATENCY_JITTER, INFO_LOSS, INFO_UPLOAD, ResultDetails, SharedBadge,
    shared_text,
};
use crate::components::server_card::ServerCard;
use crate::components::stage::{self, Stage};
use crate::components::two_way::{TwoWayCard, TwoWaySwitch, overlay, switch_note};
use crate::components::verdict;
use crate::model::device::default_label;
use crate::model::history::LabelSummary;
use crate::model::profile::{PhaseStatus, Profile, Step};
use crate::model::protocol::{GroupState, Phase};
use crate::model::result::{Concurrency, PacketLossCounts, RunResult};
use crate::model::scores::Scores;
use crate::model::units::{format_ms, format_rate, join_names};
use crate::pages::api::{self, ServerInfo};
use crate::ui_state::{keys, storage_get, storage_set, use_ui_state};

// ---------------------------------------------------------------------------------------------
// Packet loss probe hook
// ---------------------------------------------------------------------------------------------

/// The WebRTC packet loss probe for new runs; `None` marks packet loss steps
/// skipped ("Unavailable").
#[cfg(feature = "hydrate")]
fn packet_loss_probe() -> Option<std::rc::Rc<dyn crate::engine::PacketLossProbe>> {
    crate::engine::default_packet_loss_probe()
}

// ---------------------------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------------------------

/// Message of a run the user stopped.
const STOPPED: &str = "Stopped";

/// Request size from which a step only runs on fast links.
const FAST_LINK_BYTES: u64 = 1_000_000_000;

/// One-line description of a profile step, e.g. `Download · 10 MB × 6`.
pub fn step_label(step: &Step) -> String {
    use crate::components::charts::scale::format_bytes;
    let plural = |n: u32, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let secs = format_length;
    match *step {
        Step::Latency { num_packets } => {
            format!("Latency · {}", plural(num_packets, "probe", "probes"))
        }
        // Sizes of 1 GB and up only run on fast links (ramp halting skips them otherwise).
        Step::Download { bytes, count, .. } if bytes >= FAST_LINK_BYTES => {
            format!("Fast link · Download {} × {count}", format_bytes(bytes))
        }
        Step::Upload { bytes, count, .. } if bytes >= FAST_LINK_BYTES => {
            format!("Fast link · Upload {} × {count}", format_bytes(bytes))
        }
        Step::Download { bytes, count, .. } => {
            format!("Download · {} × {count}", format_bytes(bytes))
        }
        Step::Upload { bytes, count, .. } => format!("Upload · {} × {count}", format_bytes(bytes)),
        Step::PacketLoss { num_packets, .. } => {
            format!("Packet loss · {}", plural(num_packets, "packet", "packets"))
        }
        Step::TimedLatency { duration_ms } => format!("Latency · {}", secs(duration_ms)),
        Step::TimedDownload { duration_ms } => format!("Download · {}", secs(duration_ms)),
        Step::TimedUpload { duration_ms } => format!("Upload · {}", secs(duration_ms)),
        Step::Pause { duration_ms } => format!("Pause · {}", secs(duration_ms)),
        Step::TimedTwoWay { duration_ms } => format!("Two-way · {}", secs(duration_ms)),
    }
}

/// Units of progress a step reports (probes or requests).
fn step_units(step: &Step) -> u32 {
    match *step {
        Step::Latency { num_packets } => num_packets,
        Step::Download { count, .. } | Step::Upload { count, .. } => count,
        _ => 0,
    }
}

/// `"Peak 941 · Avg 902 Mbps"` for a timed run's tile; `None` without both.
pub fn peak_avg_text(
    peak: Option<f64>,
    avg: Option<f64>,
    unit: crate::model::units::Unit,
) -> Option<String> {
    let (peak, avg) = (peak?, avg?);
    let (p, _) = format_rate(peak, unit);
    let (a, u) = format_rate(avg, unit);
    Some(format!("Peak {p} · Avg {a} {u}"))
}

/// Time left and the remaining fraction of a timed step that started
/// `elapsed_ms` ago; `None` for other steps.
pub fn timed_progress(step: &Step, elapsed_ms: f64) -> Option<(f64, f64)> {
    let d = f64::from(step.duration_ms()?).max(1.0);
    let left = (d - elapsed_ms).clamp(0.0, d);
    Some((left, left / d))
}

/// Why packet loss is unavailable for a run.
pub fn loss_reason(profile: &str, steps: &[Step]) -> String {
    if !steps.iter().any(|s| s.phase() == Phase::PacketLoss) {
        let name = crate::ui_state::PROFILES
            .iter()
            .find(|(k, _)| *k == profile)
            .map_or(profile, |(_, v)| v);
        format!("The {name} profile doesn't measure packet loss.")
    } else {
        "Packet loss needs a WebRTC connection, which wasn't available for this run.".into()
    }
}

fn phase_name(phase: Phase) -> &'static str {
    phase_label(phase).unwrap_or("Test")
}

/// The status of every step of a finished run, in the order of `steps`. Steps the ramp passed
/// over get no events, and the two-way stage isn't in the stored `phases`. `None` when the
/// result belongs to other steps.
fn final_statuses(steps: &[Step], result: &RunResult) -> Option<Vec<Option<PhaseStatus>>> {
    let mut phases = result.phases.iter();
    let statuses = steps
        .iter()
        .map(|s| match s {
            Step::TimedTwoWay { .. } => {
                Some(result.two_way.map_or(PhaseStatus::Skipped, |t| t.status))
            }
            _ => phases.next().map(|p| p.status),
        })
        .collect::<Vec<_>>();
    (phases.next().is_none() && statuses.iter().all(Option::is_some)).then_some(statuses)
}

/// What screen readers hear about a finished two-way stage.
fn two_way_done(down: Option<f64>, up: Option<f64>, unit: crate::model::units::Unit) -> String {
    if down.is_none() && up.is_none() {
        return "Two-way unavailable".into();
    }
    let rate = |v: Option<f64>| {
        v.map_or_else(
            || "unavailable".to_string(),
            |v| {
                let (s, u) = format_rate(v, unit);
                format!("{s} {u}")
            },
        )
    };
    format!("Two-way done: download {}, upload {}", rate(down), rate(up))
}

// ---------------------------------------------------------------------------------------------
// Controller
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SaveState {
    Idle,
    Saving,
    Saved(Uuid),
    Failed(String),
}

/// Signals the page reads, fed by engine events (never the other way round).
#[derive(Clone, Copy)]
struct TestController {
    status: RwSignal<RunStatus>,
    /// Error or stop message.
    message: RwSignal<String>,
    steps: RwSignal<Vec<Step>>,
    statuses: RwSignal<Vec<Option<PhaseStatus>>>,
    current: RwSignal<Option<usize>>,
    /// Probes/requests finished in the current step.
    step_done: RwSignal<u32>,
    /// When the current step started (ms since the run started).
    step_started: RwSignal<f64>,
    /// Ms since the run started, ticking while it runs (countdowns).
    clock: RwSignal<f64>,
    phase: RwSignal<Phase>,
    live_bps: RwSignal<Option<f64>>,
    /// Live download and upload during the two-way stage.
    two_way_live: RwSignal<(Option<f64>, Option<f64>)>,
    two_way_down: RwSignal<Option<f64>>,
    two_way_up: RwSignal<Option<f64>>,
    two_way_latency: RwSignal<Option<f64>>,
    /// When the finished two-way stage ran (ms since the run started, on this page's clock).
    two_way_window: RwSignal<Option<(f64, f64)>>,
    download: RwSignal<Option<f64>>,
    upload: RwSignal<Option<f64>>,
    latency: RwSignal<Option<f64>>,
    jitter: RwSignal<Option<f64>>,
    packet_loss: RwSignal<Option<f64>>,
    loss_counts: RwSignal<Option<PacketLossCounts>>,
    down_samples: RwSignal<Vec<f64>>,
    up_samples: RwSignal<Vec<f64>>,
    latency_samples: RwSignal<Vec<f64>>,
    jitter_samples: RwSignal<Vec<f64>>,
    down_loaded: RwSignal<Vec<f64>>,
    up_loaded: RwSignal<Vec<f64>>,
    live_points: RwSignal<Vec<LivePoint>>,
    payload_ticks: RwSignal<Vec<PayloadTick>>,
    pulses: RwSignal<u32>,
    scores: RwSignal<Option<Scores>>,
    result: RwSignal<Option<RunResult>>,
    duration_ms: RwSignal<Option<u64>>,
    save: RwSignal<SaveState>,
    /// The label the last run was saved with.
    saved_label: RwSignal<String>,
    /// Polite screen reader announcements (phase completions).
    announce: RwSignal<String>,
    info: RwSignal<Option<ServerInfo>>,
    label: RwSignal<String>,
    profile_name: RwSignal<String>,
    /// "Shared network" explanation once the saved run says it overlapped.
    shared: RwSignal<Option<String>>,
    /// Most other devices seen testing during this run (client view).
    peers_seen: RwSignal<u32>,
    /// This device's earlier runs, per label.
    labels: RwSignal<Vec<LabelSummary>>,
    /// Earlier runs with the label of the current run, from before it started.
    earlier: RwSignal<Option<LabelSummary>>,
    /// Waiting for the other devices to finish before starting.
    waiting: RwSignal<bool>,
    ui: crate::ui_state::UiState,
    presence: PresenceCtx,
    #[cfg(feature = "hydrate")]
    handle: StoredValue<Option<crate::engine::EngineHandle>, LocalStorage>,
}

impl TestController {
    fn new(ui: crate::ui_state::UiState, presence: PresenceCtx) -> Self {
        Self {
            ui,
            presence,
            shared: RwSignal::new(None),
            peers_seen: RwSignal::new(0),
            labels: RwSignal::new(Vec::new()),
            earlier: RwSignal::new(None),
            waiting: RwSignal::new(false),
            status: RwSignal::new(RunStatus::Idle),
            message: RwSignal::new(String::new()),
            steps: RwSignal::new(Profile::standard().steps),
            statuses: RwSignal::new(Vec::new()),
            current: RwSignal::new(None),
            step_done: RwSignal::new(0),
            step_started: RwSignal::new(0.0),
            clock: RwSignal::new(0.0),
            phase: RwSignal::new(Phase::Idle),
            live_bps: RwSignal::new(None),
            two_way_live: RwSignal::new((None, None)),
            two_way_down: RwSignal::new(None),
            two_way_up: RwSignal::new(None),
            two_way_latency: RwSignal::new(None),
            two_way_window: RwSignal::new(None),
            download: RwSignal::new(None),
            upload: RwSignal::new(None),
            latency: RwSignal::new(None),
            jitter: RwSignal::new(None),
            packet_loss: RwSignal::new(None),
            loss_counts: RwSignal::new(None),
            down_samples: RwSignal::new(Vec::new()),
            up_samples: RwSignal::new(Vec::new()),
            latency_samples: RwSignal::new(Vec::new()),
            jitter_samples: RwSignal::new(Vec::new()),
            down_loaded: RwSignal::new(Vec::new()),
            up_loaded: RwSignal::new(Vec::new()),
            live_points: RwSignal::new(Vec::new()),
            payload_ticks: RwSignal::new(Vec::new()),
            pulses: RwSignal::new(0),
            scores: RwSignal::new(None),
            result: RwSignal::new(None),
            duration_ms: RwSignal::new(None),
            save: RwSignal::new(SaveState::Idle),
            saved_label: RwSignal::new(String::new()),
            announce: RwSignal::new(String::new()),
            info: RwSignal::new(None),
            label: presence.label,
            profile_name: RwSignal::new("standard".into()),
            #[cfg(feature = "hydrate")]
            handle: StoredValue::new_local(None),
        }
    }

    fn history_on(&self) -> bool {
        self.info.get().is_none_or(|i| i.history)
    }

    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    fn reset(&self, steps: Vec<Step>) {
        let n = steps.len();
        self.steps.set(steps);
        self.statuses.set(vec![None; n]);
        self.current.set(None);
        self.step_done.set(0);
        self.step_started.set(0.0);
        self.clock.set(0.0);
        self.phase.set(Phase::Idle);
        for s in [
            self.live_bps,
            self.two_way_down,
            self.two_way_up,
            self.two_way_latency,
            self.download,
            self.upload,
            self.latency,
            self.jitter,
            self.packet_loss,
        ] {
            s.set(None);
        }
        for v in [
            self.down_samples,
            self.up_samples,
            self.latency_samples,
            self.jitter_samples,
            self.down_loaded,
            self.up_loaded,
        ] {
            v.set(Vec::new());
        }
        self.two_way_live.set((None, None));
        self.two_way_window.set(None);
        self.loss_counts.set(None);
        self.live_points.set(Vec::new());
        self.payload_ticks.set(Vec::new());
        self.scores.set(None);
        self.result.set(None);
        self.duration_ms.set(None);
        self.save.set(SaveState::Idle);
        self.message.set(String::new());
        self.shared.set(None);
        self.peers_seen.set(0);
    }

    /// Other devices are testing (visible or hidden).
    fn others_busy(&self) -> bool {
        !self.presence.others_testing().is_empty() || self.presence.hidden_active.get() > 0
    }

    /// How many other devices are testing (tracked).
    fn busy_count(&self) -> usize {
        self.presence.others_testing().len() + self.presence.hidden_active.get() as usize
    }

    /// "Pixel 8 and a hidden device" (tracked).
    fn busy_names(&self) -> String {
        let mut names: Vec<String> = self
            .presence
            .others_testing()
            .into_iter()
            .map(|p| p.device_name)
            .collect();
        match self.presence.hidden_active.get() {
            0 => {}
            1 => names.push("a hidden device".into()),
            n => names.push(format!("{n} hidden devices")),
        }
        if names.is_empty() {
            return "another device".into();
        }
        join_names(&names)
    }

    /// Fetches the medians of this device's earlier runs.
    fn load_labels(self) {
        let device = self.ui.device_id.get_untracked();
        spawn_local(async move {
            if let Ok(list) = api::labels(&device).await {
                self.labels.try_set(list);
            }
        });
    }

    /// Earlier runs with the selected label (tracked).
    fn earlier_now(&self) -> Option<LabelSummary> {
        let label = self.label.get();
        let label = label.trim();
        self.labels
            .with(|l| l.iter().find(|l| l.label == label).cloned())
    }

    /// Start pressed: waits for other devices that are testing (SPEC §5.11).
    fn request_start(self) {
        if self.status.get_untracked() != RunStatus::Running && untrack(|| self.others_busy()) {
            self.waiting.set(true);
            return;
        }
        self.toggle();
    }

    /// Starts a test, or stops the running one.
    fn toggle(self) {
        #[cfg(feature = "hydrate")]
        {
            if self.status.get_untracked() == RunStatus::Running {
                self.handle.with_value(|h| {
                    if let Some(h) = h {
                        h.abort();
                    }
                });
            } else {
                self.waiting.set(false);
                self.start();
            }
        }
    }

    #[cfg(feature = "hydrate")]
    fn start(self) {
        use std::cell::RefCell;
        use std::rc::Rc;

        use crate::engine::{self, EngineEvent, EngineOptions};
        use crate::model::profile::Direction;
        use crate::model::result::Transport;
        use crate::model::stats;

        let ui = self.ui;
        let transport = match ui.transport.get_untracked().as_str() {
            "http" => Transport::Http,
            _ => Transport::Websocket,
        };
        let profile = untrack(|| ui.test_profile());
        let profile_name = profile.name.clone();
        // Reuse the page's presence session, so the server attributes this
        // run's traffic to this device (live speed, overlap flags).
        let mut opts = match self.presence.handle() {
            Some(h) => h.engine_options(transport, profile),
            None => {
                let mut device = engine::detect_device();
                let name = ui.device_name.get_untracked();
                if !name.trim().is_empty() {
                    device.device_name = name.trim().to_string();
                }
                EngineOptions::new(transport, profile, device)
            }
        };
        let max = self
            .info
            .get_untracked()
            .map_or(8, |i| i.limits.max_streams.max(1));
        opts.config.streams = ui.streams.get_untracked().clamp(1, max);
        opts.packet_loss = packet_loss_probe();
        let session = opts.session;
        let percentile = opts.config.bandwidth_percentile;
        let min_request_ms = opts.config.bandwidth_min_request_ms;

        // Remember the label for the next run on this device.
        let label = clean_label(&self.label.get_untracked());
        if let Some(l) = &label {
            storage_set(keys::LAST_LABEL, l);
        }
        opts.label = label.clone();

        self.earlier.set(untrack(|| self.earlier_now()));
        self.profile_name.set(profile_name);
        self.reset(opts.profile.steps.clone());
        self.status.set(RunStatus::Running);
        self.announce.set("Test started".into());

        #[derive(Default)]
        struct Acc {
            down: Vec<f64>,
            up: Vec<f64>,
        }
        let acc = Rc::new(RefCell::new(Acc::default()));
        let t0 = web_sys::window()
            .and_then(|w| w.performance())
            .map_or(0.0, |p| p.now());
        let elapsed = move || {
            web_sys::window()
                .and_then(|w| w.performance())
                .map_or(0.0, |p| p.now())
                - t0
        };
        let this = self;
        // Tick the clock (timed countdown) while the run lasts.
        // Plain `Rc`, not reactive storage: the page (and its signals) may be
        // disposed before the interval stops.
        let interval = Rc::new(std::cell::Cell::new(None::<IntervalHandle>));
        let tick_handle = interval.clone();
        if let Ok(h) = set_interval_with_handle(
            move || {
                if this.status.try_get_untracked() == Some(RunStatus::Running) {
                    this.clock.try_set(elapsed());
                } else if let Some(h) = tick_handle.get() {
                    h.clear();
                }
            },
            std::time::Duration::from_millis(250),
        ) {
            interval.set(Some(h));
        }
        let on_event = move |ev: EngineEvent| match ev {
            EngineEvent::Connected { .. } => {}
            EngineEvent::PhaseStarted { index, step } => {
                let t = elapsed();
                this.step_started.set(t);
                this.clock.set(t);
                this.current.set(Some(index));
                this.step_done.set(0);
                this.phase.set(step.phase());
                if let (Some(direction), Some(bytes)) = (step.direction(), step.bytes()) {
                    this.payload_ticks.update(|t| {
                        t.push(PayloadTick {
                            t_ms: elapsed(),
                            bytes,
                            direction,
                        })
                    });
                } else {
                    this.live_bps.set(None);
                }
            }
            EngineEvent::Latency { ms } => {
                this.step_done.update(|n| *n += 1);
                this.pulses.update(|n| *n = n.wrapping_add(1));
                this.latency_samples.update(|v| v.push(ms));
                let (median, jitter) = this
                    .latency_samples
                    .with_untracked(|v| (stats::median(v), stats::jitter(v)));
                this.latency.set(median);
                this.jitter.set(jitter);
                if let Some(j) = jitter {
                    this.jitter_samples.update(|v| v.push(j));
                }
            }
            EngineEvent::Bandwidth { direction, point } => {
                this.step_done.update(|n| *n += 1);
                let mut a = acc.borrow_mut();
                let (v, sig, samples) = match direction {
                    Direction::Download => (&mut a.down, this.download, this.down_samples),
                    Direction::Upload => (&mut a.up, this.upload, this.up_samples),
                };
                // Same rule as the final summary (`Measurements::valid_bandwidth`): very
                // short requests (a small body that fits in network buffers) aren't real
                // throughput, so they don't move the live number.
                if point.duration_ms >= min_request_ms {
                    v.push(point.bps);
                    sig.set(stats::percentile(v, percentile));
                }
                samples.update(|s| s.push(point.bps));
            }
            EngineEvent::Live { direction, bps } => {
                if this.phase.get_untracked() == Phase::TwoWay {
                    this.two_way_live.update(|(down, up)| match direction {
                        Direction::Download => *down = Some(bps),
                        Direction::Upload => *up = Some(bps),
                    });
                } else {
                    this.live_bps.set(Some(bps));
                }
                this.live_points.update(|p| {
                    p.push(LivePoint {
                        t_ms: elapsed(),
                        bps,
                        direction,
                    })
                });
            }
            EngineEvent::LoadedLatency { direction, ms } => match direction {
                Direction::Download => this.down_loaded.update(|v| v.push(ms)),
                Direction::Upload => this.up_loaded.update(|v| v.push(ms)),
            },
            EngineEvent::TwoWay {
                download_bps,
                upload_bps,
                latency_ms,
            } => {
                this.two_way_down.set(download_bps);
                this.two_way_up.set(upload_bps);
                this.two_way_latency.set(latency_ms);
                this.two_way_window
                    .set(Some((this.step_started.get_untracked(), elapsed())));
            }
            EngineEvent::PacketLoss(counts) => {
                this.loss_counts.set(Some(counts));
                this.packet_loss.set(counts.ratio());
            }
            EngineEvent::PhaseFinished { index, status } => {
                this.statuses.update(|s| {
                    if let Some(slot) = s.get_mut(index) {
                        *slot = Some(status);
                    }
                });
                // Announce when every step of this phase is finished.
                let phase = this.steps.with_untracked(|s| s.get(index).map(Step::phase));
                if let Some(phase) = phase {
                    let complete = this.steps.with_untracked(|steps| {
                        this.statuses.with_untracked(|st| {
                            steps
                                .iter()
                                .zip(st)
                                .filter(|(s, _)| s.phase() == phase)
                                .all(|(_, st)| st.is_some())
                        })
                    });
                    if complete {
                        this.announce.set(this.phase_summary(phase));
                    }
                }
            }
            EngineEvent::Finished(result) => this.finish(*result, session),
            EngineEvent::Error(msg) => {
                this.live_bps.set(None);
                this.current.set(None);
                this.phase.set(Phase::Idle);
                this.message.set(msg.clone());
                this.status.set(RunStatus::Failed);
                this.announce.set(format!("Test failed: {msg}"));
            }
            EngineEvent::Aborted => {
                this.live_bps.set(None);
                this.current.set(None);
                this.phase.set(Phase::Idle);
                this.message.set(STOPPED.into());
                this.status.set(RunStatus::Failed);
                this.announce.set("Test stopped".into());
            }
        };
        let handle = engine::start(opts, on_event);
        self.handle.set_value(Some(handle));
    }

    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    fn phase_summary(&self, phase: Phase) -> String {
        let unit = self.ui.units.get_untracked();
        let rate = |v: Option<f64>| {
            let (s, u) = format_rate(v.unwrap_or(f64::NAN), unit);
            format!("{s} {u}")
        };
        match phase {
            Phase::Latency => {
                let (s, u) = format_ms(self.latency.get_untracked().unwrap_or(f64::NAN));
                format!("Latency done: {s} {u}")
            }
            Phase::Download => format!("Download done: {}", rate(self.download.get_untracked())),
            Phase::Upload => format!("Upload done: {}", rate(self.upload.get_untracked())),
            Phase::PacketLoss => "Packet loss done".into(),
            Phase::TwoWay => self.two_way_text(),
            _ => String::new(),
        }
    }

    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    fn two_way_text(&self) -> String {
        two_way_done(
            self.two_way_down.get_untracked(),
            self.two_way_up.get_untracked(),
            self.ui.units.get_untracked(),
        )
    }

    /// Shows the final result and saves it (SPEC §7.7).
    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    fn finish(self, mut result: RunResult, session: Uuid) {
        let s = result.summary;
        self.download.set(s.download_bps);
        self.upload.set(s.upload_bps);
        self.latency.set(s.latency_ms);
        self.jitter.set(s.jitter_ms);
        self.packet_loss.set(s.packet_loss_ratio);
        self.two_way_down.set(s.two_way_download_bps);
        self.two_way_up.set(s.two_way_upload_bps);
        self.two_way_latency.set(s.two_way_latency_ms);
        self.loss_counts.set(result.points.packet_loss);
        self.scores.set(Some(result.scores));
        self.live_bps.set(None);
        self.current.set(None);
        self.phase.set(Phase::Idle);
        self.duration_ms.set(Some(result.duration_ms));
        if let Some(statuses) = self.steps.with_untracked(|s| final_statuses(s, &result)) {
            self.statuses.set(statuses);
        }
        result.label = clean_label(&self.label.get_untracked());
        self.saved_label
            .set(result.label.clone().unwrap_or_default());
        self.result.set(Some(result.clone()));
        self.status.set(RunStatus::Done);
        let unit = self.ui.units.get_untracked();
        let (d, du) = format_rate(s.download_bps.unwrap_or(f64::NAN), unit);
        let (u, uu) = format_rate(s.upload_bps.unwrap_or(f64::NAN), unit);
        // The two-way stage is the last one: its own announcement comes in the same moment,
        // so it would never be read.
        let two_way = match result.two_way {
            Some(_) => format!("{}. ", self.two_way_text()),
            None => String::new(),
        };
        self.announce.set(format!(
            "{two_way}Test finished. Download {d} {du}, upload {u} {uu}."
        ));

        // "Shared network": the server's overlap record of the saved run
        // (`GET /api/runs/{id}` after the POST, which only returns the id).
        // Without history, fall back to the other devices this page saw
        // testing during the run.
        let seen = self.peers_seen.get_untracked();
        let client_view = Concurrency {
            peers_max: seen,
            overlap_ms: 0.0,
            overlap_ratio: if seen > 0 { 1.0 } else { 0.0 },
        };
        let history = self.info.get_untracked().is_none_or(|i| i.history);
        if history {
            self.save.set(SaveState::Saving);
        }
        let (save, shared) = (self.save, self.shared);
        spawn_local(async move {
            // Always posted with the session: the server fills in the
            // overlap (and accepts, without storing, when history is off).
            let posted = api::save_run(&result, session).await;
            let state = match &posted {
                Ok(saved) if saved.stored => SaveState::Saved(saved.id),
                Ok(_) => SaveState::Idle,
                Err(e) => SaveState::Failed(e.clone()),
            };
            if history {
                save.set(state);
            }
            let concurrency = match posted {
                Ok(saved) if saved.stored => api::get_run(saved.id)
                    .await
                    .map(|r| r.concurrency)
                    .unwrap_or(client_view),
                _ => client_view,
            };
            shared.set(shared_text(&concurrency));
            if history {
                self.load_labels();
            }
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Page
// ---------------------------------------------------------------------------------------------

/// What the hero is about right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Idle,
    /// Idle, and other devices are testing.
    Busy,
    /// Starts by itself once the other devices are done.
    Waiting,
    Running,
    Done,
    Failed,
    /// Another device wants to test together.
    Invited,
    /// In a group that hasn't started.
    Lobby,
    /// A group test, from the countdown to its result.
    Group,
}

impl View {
    /// Views of this device's own test (with its phase strip).
    fn solo(self) -> bool {
        !matches!(self, View::Invited | View::Lobby | View::Group)
    }
}

#[component]
pub fn TestPage() -> impl IntoView {
    let ui = use_ui_state();
    let presence = use_presence();
    let test = TestController::new(ui, presence);
    let status = test.status;
    let running = Signal::derive(move || status.get() == RunStatus::Running);
    let done = Signal::derive(move || status.get() == RunStatus::Done);
    let stage = presence.stage;
    let group_mode = Memo::new(move |_| stage.with(GroupStage::active));
    let group_done = Memo::new(move |_| stage.with(|s| *s == GroupStage::Done));

    // Server info (name, history on/off, limits).
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(info) = api::server_info().await {
                test.info.set(Some(info));
            }
        });
    });
    // Earlier runs per label, to put a new result in context.
    Effect::new(move |_| {
        if ui.loaded.get() && test.info.get().is_some_and(|i| i.history) {
            test.load_labels();
        }
    });

    // Share run state and limits with the settings drawer.
    Effect::new(move |prev: Option<bool>| {
        let r = running.get();
        // A group run manages the flag itself.
        if prev.is_some() || r {
            ui.running.set(r || group_mode.get_untracked());
        }
        r
    });
    Effect::new(move |_| {
        if let Some(i) = test.info.get() {
            ui.max_streams.set(i.limits.max_streams.max(1));
        }
    });

    // Prefill the label once the device name is known (client only).
    Effect::new(move |_| {
        if !ui.loaded.get() || !test.label.get_untracked().is_empty() {
            return;
        }
        let name = ui.device_name.get();
        let label = storage_get(keys::LAST_LABEL)
            .and_then(|l| clean_label(&l))
            .unwrap_or_else(|| {
                let (day, month) = today();
                default_label(&name, day, month)
            });
        test.label.set(label);
    });
    // Other devices see this device's label.
    Effect::new(move |prev: Option<String>| {
        let l = test.label.get();
        let connected = presence.connected.get();
        if connected && prev.as_deref() != Some(l.as_str()) && !running.get_untracked() {
            presence.announce_label(clean_label(&l));
        }
        if connected { l } else { String::new() }
    });

    // Remember how many other devices tested during this run.
    Effect::new(move |_| {
        if running.get() {
            let n = presence.others_testing().len() as u32 + presence.hidden_active.get();
            if n > test.peers_seen.get_untracked() {
                test.peers_seen.set(n);
            }
        }
    });
    // "Start when free": start once nobody else is testing.
    Effect::new(move |_| {
        if test.waiting.get() && !test.others_busy() {
            test.waiting.set(false);
            test.toggle();
        }
    });

    // Steps shown by the idle strip follow the selected profile.
    Effect::new(move |_| {
        let p = ui.test_profile();
        if test.status.get_untracked() == RunStatus::Idle {
            test.steps.set(p.steps);
        }
    });

    // `?timed_ms=N` (tests only): a timed length below the slider's minimum.
    let query = use_query_map();
    Effect::new(move |_| {
        let ms = query.with(|q| q.get("timed_ms").and_then(|v| v.parse::<u32>().ok()));
        ui.timed_override
            .set(ms.map(|ms| ms.clamp(1000, Profile::TIMED_MAX_MS)));
    });

    // `?autostart=1` starts a run once settings are loaded (SPEC §7.8).
    Effect::new(move |started: Option<bool>| {
        if started == Some(true) {
            return true;
        }
        let wanted = query.with(|q| q.get("autostart").as_deref() == Some("1"));
        if wanted && ui.loaded.get() && !test.label.get().is_empty() {
            test.toggle();
            return true;
        }
        false
    });

    let view = Memo::new(move |_| {
        if group_mode.get() {
            return View::Group;
        }
        let status = status.get();
        if status == RunStatus::Running {
            return View::Running;
        }
        let forming = presence
            .group
            .with(|g| g.as_ref().is_some_and(|g| g.state == GroupState::Forming));
        if forming {
            View::Lobby
        } else if test.waiting.get() {
            View::Waiting
        } else if status == RunStatus::Done {
            // An invite doesn't push a fresh result away: it comes as a toast.
            View::Done
        } else if presence.invite.with(Option::is_some) {
            View::Invited
        } else if status == RunStatus::Failed {
            View::Failed
        } else if test.others_busy() {
            View::Busy
        } else {
            View::Idle
        }
    });
    let solo = Memo::new(move |_| view.get().solo());
    Effect::new(move |_| {
        presence.invite_on_page.set(view.get() == View::Invited);
    });
    on_cleanup(move || {
        presence.invite_on_page.try_set(false);
    });

    let phase_steps = Signal::derive(move || {
        let current = test.current.get();
        let progress = test.steps.with(|steps| {
            current.and_then(|i| steps.get(i)).map_or(0.0, |s| {
                if let Some((_, left)) =
                    timed_progress(s, test.clock.get() - test.step_started.get())
                {
                    return 1.0 - left;
                }
                match step_units(s) {
                    0 => 0.5,
                    n => f64::from(test.step_done.get()) / f64::from(n),
                }
            })
        });
        test.steps.with(|steps| {
            test.statuses
                .with(|st| timeline(steps, st, current, progress))
        })
    });

    // Time left in a timed step: (ms, remaining fraction), solo and group.
    let solo_left = Memo::new(move |_| {
        if status.get() != RunStatus::Running {
            return None;
        }
        let i = test.current.get()?;
        test.steps.with(|s| {
            s.get(i)
                .and_then(|s| timed_progress(s, test.clock.get() - test.step_started.get()))
        })
    });
    let group_left = Memo::new(move |_| {
        if !matches!(stage.get(), GroupStage::Running) {
            return None;
        }
        let steps = presence.group_plan.get();
        let elapsed = presence.clock.get() - presence.group_starts_at.get();
        let (_, cur, p) = plan_progress(&steps, elapsed);
        let step = steps.get(cur?)?;
        // Only the transfers get a countdown.
        if !step.is_transfer() {
            return None;
        }
        let d = f64::from(step.duration_ms()?);
        Some((d * (1.0 - p), 1.0 - p))
    });
    let ring = Signal::derive(move || {
        if group_mode.get() {
            group_left.get().map(|(_, f)| f)
        } else {
            solo_left.get().map(|(_, f)| f)
        }
    });

    // Hero content by view.
    let group_total = use_group_total();
    let group_phase = presence.group_phase;
    let headline = Signal::derive(move || match view.get() {
        View::Running => false,
        View::Group => stage.with(|s| {
            matches!(
                s,
                GroupStage::Waiting | GroupStage::Done | GroupStage::Failed(_)
            )
        }),
        _ => true,
    });
    let countdown = Signal::derive(move || match stage.get() {
        GroupStage::Countdown { starts_at } => countdown_digit(starts_at - presence.clock.get()),
        _ => None,
    });
    let hero_kind = Signal::derive(move || match (view.get(), test.phase.get()) {
        (View::Running, Phase::Latency) => MetricKind::Ms,
        (View::Running, Phase::PacketLoss) => MetricKind::Percent,
        _ => MetricKind::Rate,
    });
    let hero_value = Signal::derive(move || {
        if group_mode.get() {
            return group_total.get();
        }
        match test.phase.get() {
            Phase::Latency => test.latency.get(),
            Phase::Download => test.live_bps.get().or(test.download.get()),
            Phase::Upload => test.live_bps.get().or(test.upload.get()),
            Phase::PacketLoss => test.packet_loss.get(),
            _ => None,
        }
    });
    let hero_pair = Signal::derive(move || {
        (view.get() == View::Running && test.phase.get() == Phase::TwoWay)
            .then(|| test.two_way_live.get())
    });
    // The group's title and caption in the lobby.
    let lobby = Memo::new(move |_| {
        let host = presence.is_host();
        let visible = presence.peers.with(Vec::len);
        let length = lobby_length(presence);
        presence.group.with(|g| {
            g.as_ref()
                .map(|g| lobby_text(g, host, visible, length))
                .unwrap_or_default()
        })
    });
    let hero_title = Signal::derive(move || match view.get() {
        View::Idle | View::Busy => "Ready to test".to_string(),
        View::Waiting => format!("Waiting for {} to finish", test.busy_names()),
        View::Running => match test.phase.get() {
            Phase::Idle | Phase::Pause => "Connecting".to_string(),
            p => phase_name(p).to_string(),
        },
        View::Done => test
            .scores
            .get()
            .and_then(|s| verdict::headline(&s))
            .unwrap_or_else(|| "Test finished".to_string()),
        View::Failed if test.message.with(|m| m == STOPPED) => "Test stopped".to_string(),
        View::Failed => "The test didn't finish".to_string(),
        View::Invited => presence.invite.with(|i| {
            i.as_ref()
                .map(|i| format!("{} wants to test together", i.host))
                .unwrap_or_default()
        }),
        View::Lobby => lobby.with(|l| l.0.clone()),
        View::Group => match stage.get() {
            GroupStage::Countdown { .. } => "Starting together in".to_string(),
            GroupStage::Done => presence
                .group_result
                .with(|r| r.as_ref().map(verdict::group_headline))
                .unwrap_or_default(),
            GroupStage::Waiting => "Collecting results".to_string(),
            GroupStage::Failed(_) => "This device dropped out".to_string(),
            _ => match group_phase.get() {
                Phase::Download => "Total download",
                Phase::Upload => "Total upload",
                Phase::TwoWay => "Total, both ways",
                Phase::Latency => "Latency, together",
                Phase::Pause => presence.group_plan.with(|steps| {
                    let elapsed = presence.clock.get() - presence.group_starts_at.get();
                    let current = plan_progress(steps, elapsed).1.unwrap_or(0);
                    pause_title(steps.iter().skip(current + 1).find(|s| s.is_transfer()))
                }),
                _ => "Testing together",
            }
            .to_string(),
        },
    });
    let hero_caption = Signal::derive(move || match view.get() {
        View::Idle => test
            .earlier_now()
            .and_then(|e| verdict::earlier_text(&e, ui.units.get()))
            .unwrap_or_else(|| "Measures download, upload and latency to this server.".to_string()),
        View::Busy => format!(
            "{} {} testing right now. Testing at the same time slows everyone down.",
            test.busy_names(),
            if test.busy_count() == 1 { "is" } else { "are" }
        ),
        View::Waiting => "Your test starts by itself when the network is free.".to_string(),
        View::Running => {
            let step = test
                .current
                .get()
                .and_then(|i| test.steps.with(|s| s.get(i).cloned()));
            match (&step, solo_left.get()) {
                (Some(s), Some((left, _))) => {
                    format!("{} · {}", phase_name(s.phase()), time_left(left))
                }
                (Some(s), None) => step_label(s),
                (None, _) => "Opening connections…".into(),
            }
        }
        View::Done => {
            let compared = test.earlier.with(|e| {
                e.as_ref()
                    .and_then(|e| verdict::compared_text(test.download.get()?, e))
            });
            let secs = test.duration_ms.get().unwrap_or(0) as f64 / 1000.0;
            let took = format!("Took {secs:.1} s.");
            match compared {
                Some(c) => format!("{c} {took}"),
                None => took,
            }
        }
        View::Failed if test.message.with(|m| m == STOPPED) => {
            "Stopped before the end, so nothing was saved.".to_string()
        }
        View::Failed => test.message.get(),
        View::Invited => presence
            .invite
            .with(|i| i.as_ref().map(invite_caption).unwrap_or_default()),
        View::Lobby => lobby.with(|l| l.1.clone()),
        View::Group => {
            let n = presence.group_members.with(Vec::len);
            match stage.get() {
                GroupStage::Countdown { .. } => format!("{n} devices start at the same moment."),
                GroupStage::Waiting => "Waiting for every device's result…".to_string(),
                GroupStage::Failed(e) => e,
                GroupStage::Done => presence
                    .group_result
                    .with(|r| {
                        r.as_ref()
                            .map(|r| verdict::group_caption(r, ui.units.get()))
                    })
                    .unwrap_or_default(),
                _ => match group_left.get() {
                    Some((left, _)) => format!("{n} devices · {}", time_left(left)),
                    None => format!("{n} devices, measured by the server"),
                },
            }
        }
    });

    // The stage: who is on it and what the streams show.
    let lanes = Memo::new(move |_| {
        let me = presence.session.get();
        match view.get() {
            View::Group if group_done.get() => presence.group_result.with(|r| {
                r.as_ref()
                    .map(|r| stage::result_lanes(r, me, ui.units.get()))
                    .unwrap_or_default()
            }),
            View::Group => {
                let ready = stage.with(|s| matches!(s, GroupStage::Countdown { .. }));
                presence
                    .group_members
                    .with(|m| presence.peers.with(|p| stage::group_lanes(m, p, me, ready)))
            }
            v => presence.peers.with(|peers| {
                presence.order.with(|order| match v {
                    View::Lobby => presence.group.with(|g| {
                        g.as_ref()
                            .map(|g| stage::lobby_lanes(&g.members, g.host, peers, order, me))
                            .unwrap_or_default()
                    }),
                    View::Invited => presence.invite.with(|i| {
                        i.as_ref()
                            .map(|i| stage::invite_lanes(peers, order, &i.host))
                            .unwrap_or_default()
                    }),
                    v => {
                        let live = (v == View::Running).then(|| {
                            let phase = test.phase.get();
                            let one = test.live_bps.get().unwrap_or(0.0);
                            let (down, up) = match phase {
                                Phase::TwoWay => {
                                    let (down, up) = test.two_way_live.get();
                                    (down.unwrap_or(0.0), up.unwrap_or(0.0))
                                }
                                Phase::Upload => (0.0, one),
                                _ => (one, 0.0),
                            };
                            (phase, down, up)
                        });
                        ui.device_name
                            .with(|name| stage::solo_lanes(peers, order, name, live))
                    }
                })
            }),
        }
    });
    let flow_mode = Signal::derive(move || match view.get() {
        View::Group => match stage.get() {
            GroupStage::Countdown { .. } => FlowMode::Pinging,
            GroupStage::Done => FlowMode::Settled,
            _ if group_phase.get() == Phase::Latency => FlowMode::Pinging,
            _ => FlowMode::Idle,
        },
        View::Running => match test.phase.get() {
            Phase::PacketLoss => FlowMode::PacketLoss,
            // Alone, each probe is drawn as its own wave.
            Phase::Latency if lanes.with(Vec::len) > 1 => FlowMode::Pinging,
            _ => FlowMode::Idle,
        },
        _ => FlowMode::Idle,
    });
    let lost = Signal::derive(move || test.loss_counts.get().map_or(0, |c| u64::from(c.lost)));

    let vt_name = Signal::derive(move || match test.save.get() {
        SaveState::Saved(id) => format!("run-{id}"),
        _ => String::new(),
    });
    let loaded_detail = move |v: RwSignal<Vec<f64>>| {
        Signal::derive(move || {
            v.with(|v| crate::model::stats::median(v)).map(|m| {
                let (s, u) = format_ms(m);
                format!("{s} {u} under load")
            })
        })
    };
    // Timed runs: peak and average instead of latency under load.
    let rate_detail =
        move |loaded: RwSignal<Vec<f64>>,
              f: fn(&crate::model::result::Summary) -> (Option<f64>, Option<f64>)| {
            let under_load = loaded_detail(loaded);
            Signal::derive(move || {
                let unit = ui.units.get();
                test.result
                    .with(|r| {
                        r.as_ref().and_then(|r| {
                            let (p, a) = f(&r.summary);
                            peak_avg_text(p, a, unit)
                        })
                    })
                    .or_else(|| under_load.get())
            })
        };
    let loss_detail = Signal::derive(move || {
        test.loss_counts
            .get()
            .map(|c| format!("{} of {} lost", c.lost, c.sent))
    });
    let jitter_detail = Signal::derive(move || {
        test.jitter.get().map(|j| {
            let (s, u) = format_ms(j);
            format!("{s} {u} jitter")
        })
    });
    let loss_reason = Signal::derive(move || {
        test.steps
            .with(|s| loss_reason(&test.profile_name.get(), s))
    });
    let has_result = Memo::new(move |_| test.result.with(Option::is_some));
    let has_two_way = Memo::new(move |_| {
        test.steps
            .with(|s| s.iter().any(|s| s.phase() == Phase::TwoWay))
    });
    // This graph runs on the page's clock, which starts a little before the run's.
    let two_way_overlay = Signal::derive(move || {
        let (start_ms, end_ms) = test.two_way_window.get()?;
        let overlay = test.result.with(|r| r.as_ref().and_then(overlay))?;
        Some(TwoWayOverlay {
            start_ms,
            end_ms,
            ..overlay
        })
    });
    let show_chart =
        Memo::new(move |_| view.get() == View::Done && test.live_points.with(|p| !p.is_empty()));

    view! {
        <div
            class="test-page"
            class:is-revealed=move || done.get() && !group_mode.get()
            class:is-group=move || group_mode.get()
        >
            <section class="hero test-hero" aria-labelledby="hero-title">
                <HeroTop
                    title=hero_title
                    headline=headline
                    value=hero_value
                    kind=hero_kind
                    pair=hero_pair
                    countdown=countdown
                    caption=hero_caption
                    ring=ring
                    notes=move || view! { <HeroNotes test=test view=view/> }
                >
                    {move || match view.get() {
                        View::Invited => view! { <InviteActions/> }.into_any(),
                        View::Lobby => view! { <LobbyActions/> }.into_any(),
                        View::Group => view! { <GroupActions/> }.into_any(),
                        View::Waiting => view! { <WaitingActions test=test/> }.into_any(),
                        _ => ().into_any(),
                    }}
                    <Show when=move || solo.get() && view.get() != View::Waiting>
                        <SoloActions test=test view=view/>
                    </Show>
                    <Show when=move || test.history_on() && !group_mode.get()>
                        <LabelPicker label=test.label device_id=ui.device_id disabled=running/>
                    </Show>
                </HeroTop>

                <Show
                    when=move || show_chart.get()
                    fallback=move || {
                        view! { <Stage lanes=lanes mode=flow_mode pulses=test.pulses lost=lost/> }
                    }
                >
                    <div class="stage-chart">
                        <LiveArea
                            points=test.live_points
                            ticks=test.payload_ticks
                            empty_text=Signal::stored(String::new())
                            two_way=two_way_overlay
                        />
                    </div>
                </Show>

                <Show when=move || solo.get()>
                    <ol
                        class="phase-strip"
                        class:has-two-way=move || has_two_way.get()
                        aria-label="Test phases and results"
                    >
                        <PhaseCell
                            steps=phase_steps
                            phase=Phase::Latency
                            info=INFO_LATENCY_JITTER
                            kind=MetricKind::Ms
                            value=test.latency
                            detail=jitter_detail
                            running=running
                            finished=has_result
                        />
                        <PhaseCell
                            steps=phase_steps
                            phase=Phase::Download
                            info=INFO_DOWNLOAD
                            kind=MetricKind::Rate
                            value=test.download
                            detail=rate_detail(test.down_loaded, |s| (s.download_peak_bps, s.download_avg_bps))
                            running=running
                            finished=has_result
                            vt_name=vt_name
                        />
                        <PhaseCell
                            steps=phase_steps
                            phase=Phase::Upload
                            info=INFO_UPLOAD
                            kind=MetricKind::Rate
                            value=test.upload
                            detail=rate_detail(test.up_loaded, |s| (s.upload_peak_bps, s.upload_avg_bps))
                            running=running
                            finished=has_result
                        />
                        <PhaseCell
                            steps=phase_steps
                            phase=Phase::PacketLoss
                            info=INFO_LOSS
                            kind=MetricKind::Percent
                            value=test.packet_loss
                            detail=loss_detail
                            running=running
                            finished=has_result
                        />
                        <Show when=move || has_two_way.get()>
                            <TwoWayCell
                                steps=phase_steps
                                down=test.two_way_down
                                up=test.two_way_up
                                latency=test.two_way_latency
                                running=running
                                finished=has_result
                            />
                        </Show>
                    </ol>
                </Show>
            </section>

            <p class="visually-hidden" aria-live="polite" role="status">
                {move || test.announce.get()}
            </p>

            // The stage lists the devices in a lobby and a group test.
            <Show when=move || solo.get()>
                <DevicesPanel busy=running/>
            </Show>

            <Show
                when=move || !group_mode.get()
                fallback=move || {
                    presence
                        .group_result
                        .get()
                        .filter(|_| group_done.get())
                        .map(|r| {
                            view! { <GroupResultView result=r me=presence.session.get_untracked().unwrap_or_default()/> }
                        })
                }
            >
                <TwoWayCard result=test.result/>
                <Show when=move || has_result.get()>
                    <QualityCard
                        scores=test.scores
                        summary=Signal::derive(move || test.result.with(|r| r.as_ref().map(|r| r.summary)))
                    />
                </Show>
                <details class="fold">
                    <summary>
                        <span class="fold-chevron" aria-hidden="true">{icons::chevron_down()}</span>
                        {move || {
                            if has_result.get() { "Every measurement and the server" } else { "Server and connection" }
                        }}
                    </summary>
                    <div class="fold-body">
                        <Show when=move || has_result.get()>
                            <ResultDetails result=test.result loss_reason=loss_reason/>
                        </Show>
                        <ServerCard
                            info=test.info
                            transport=ui.transport
                            profile=Signal::derive(move || {
                                if ui.is_timed() {
                                    format!("Timed · {} each way", format_length(ui.effective_timed_ms()))
                                } else {
                                    ui.profile.get()
                                }
                            })
                            streams=ui.streams
                        />
                    </div>
                </details>
            </Show>
        </div>
    }
}

/// Start, Stop, Test again; with others testing, "Start when free".
#[component]
fn SoloActions(test: TestController, view: Memo<View>) -> impl IntoView {
    let ui = test.ui;
    let in_group = Memo::new(move |_| test.presence.group.with(Option::is_some));
    let running = Memo::new(move |_| view.get() == View::Running);
    view! {
        <div class="hero-buttons">
            <button
                type="button"
                class="start-button"
                class:is-idle=move || view.get() == View::Idle
                class:is-running=move || running.get()
                disabled=move || in_group.get() && !running.get()
                on:click=move |_| test.request_start()
            >
                {move || match view.get() {
                    View::Running => "Stop",
                    View::Done | View::Failed => "Test again",
                    View::Busy => "Start when free",
                    _ => "Start",
                }}
            </button>
            <Show when=move || view.get() == View::Busy>
                <TestAnyway test=test/>
            </Show>
        </div>
        <Show when=move || !running.get()>
            <TwoWaySwitch
                id="two-way-main"
                checked=ui.two_way
                on_change=Callback::new(move |on| ui.two_way.set(on))
                note=Signal::derive(move || switch_note(ui.test_profile().two_way_ms()))
            />
        </Show>
    }
}

#[component]
fn WaitingActions(test: TestController) -> impl IntoView {
    view! {
        <div class="hero-buttons">
            <TestAnyway test=test/>
            <button
                type="button"
                class="pill-button pill-ghost"
                on:click=move |_| test.waiting.set(false)
            >
                "Cancel"
            </button>
        </div>
    }
}

/// Starts although other devices are testing (SPEC §7.11).
#[component]
fn TestAnyway(test: TestController) -> impl IntoView {
    view! {
        <button type="button" class="pill-button pill-ghost test-anyway" on:click=move |_| test.toggle()>
            "Test anyway"
        </button>
    }
}

/// Lines under the caption: other devices during a run, and what happened to
/// a finished one.
#[component]
fn HeroNotes(test: TestController, view: Memo<View>) -> impl IntoView {
    let presence = test.presence;
    let sharing = Memo::new(move |_| {
        let busy = test.busy_count();
        if view.get() != View::Running || busy == 0 {
            return None;
        }
        let rate: f64 = presence
            .others_testing()
            .iter()
            .filter_map(|p| peer_rate(&p.state))
            .sum();
        let verb = if busy == 1 { "is" } else { "are" };
        let names = test.busy_names();
        Some(if rate > 0.0 {
            let used = verdict::rate_text(rate, test.ui.units.get());
            format!("{names} {verb} using {used} at the same time.")
        } else {
            format!("{names} {verb} testing at the same time.")
        })
    });
    view! {
        {move || sharing.get().map(|t| view! { <p class="hero-note">{t}</p> })}
        <Show when=move || view.get() == View::Lobby>
            <LobbyOptions/>
        </Show>
        <Show when=move || view.get() == View::Done>
            {move || test.shared.get().map(|d| view! { <SharedBadge detail=d long=true/> })}
            <SaveNotice test=test/>
        </Show>
    }
}

/// "Saved · Edit label" with inline rename (`PATCH /api/runs/{id}`).
#[component]
fn SaveNotice(test: TestController) -> impl IntoView {
    let editing = RwSignal::new(false);
    let draft = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let rename_input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if editing.get()
            && let Some(el) = rename_input.get()
        {
            let _ = el.focus();
            el.select();
        }
    });

    let rename = move || {
        let SaveState::Saved(id) = test.save.get_untracked() else {
            return;
        };
        let value = clean_label(&draft.get_untracked());
        editing.set(false);
        if value.as_deref() == Some(test.saved_label.get_untracked().as_str()) {
            return;
        }
        spawn_local(async move {
            match api::rename_run(id, value.as_deref()).await {
                Ok(run) => {
                    let l = run.label.unwrap_or_default();
                    if !l.is_empty() {
                        storage_set(keys::LAST_LABEL, &l);
                        test.label.set(l.clone());
                    }
                    test.saved_label.set(l);
                    error.set(None);
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };

    view! {
        <div class="save-notice" aria-live="polite">
            {move || match test.save.get() {
                SaveState::Idle => ().into_any(),
                SaveState::Saving => view! { <span class="muted">"Saving…"</span> }.into_any(),
                SaveState::Failed(e) => {
                    view! {
                        <span class="save-error" title=e>
                            "Couldn't save this run"
                        </span>
                    }
                        .into_any()
                }
                SaveState::Saved(_) if editing.get() => {
                    view! {
                        <form
                            class="rename-form"
                            on:submit=move |ev| {
                                ev.prevent_default();
                                rename();
                            }
                        >
                            <label class="visually-hidden" for="rename-input">
                                "Label"
                            </label>
                            <input
                                id="rename-input"
                                class="text-input text-input-sm"
                                type="text"
                                maxlength="100"
                                node_ref=rename_input
                                prop:value=move || draft.get()
                                on:input=move |ev| draft.set(event_target_value(&ev))
                                on:keydown=move |ev| {
                                    if ev.key() == "Escape" {
                                        editing.set(false);
                                    }
                                }
                            />
                            <button type="submit" class="pill-button pill-sm">
                                "Save"
                            </button>
                        </form>
                    }
                        .into_any()
                }
                SaveState::Saved(_) => {
                    view! {
                        <span class="saved">
                            <span class="saved-check">{icons::check()}</span>
                            "Saved"
                            {move || {
                                let l = test.saved_label.get();
                                (!l.is_empty()).then(|| format!(" as “{l}”"))
                            }}
                        </span>
                        <span class="dot-sep" aria-hidden="true">
                            "·"
                        </span>
                        <button
                            type="button"
                            class="link-button"
                            on:click=move |_| {
                                draft.set(test.saved_label.get_untracked());
                                editing.set(true);
                            }
                        >
                            "Edit label"
                        </button>
                        {move || error.get().map(|_| view! { <span class="save-error">"Rename failed"</span> })}
                    }
                        .into_any()
                }
            }}
        </div>
    }
}

/// Today's (day, month) in the browser's time zone; (0, 0) on the server.
fn today() -> (u32, u32) {
    #[cfg(feature = "hydrate")]
    {
        let d = js_sys::Date::new_0();
        (d.get_date(), d.get_month() + 1)
    }
    #[cfg(not(feature = "hydrate"))]
    {
        (0, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_labels() {
        assert_eq!(
            step_label(&Step::download(10_000_000, 6)),
            "Download · 10 MB × 6"
        );
        assert_eq!(step_label(&Step::upload(100_000, 8)), "Upload · 100 kB × 8");
        assert_eq!(
            step_label(&Step::download(2_000_000_000, 2)),
            "Fast link · Download 2 GB × 2"
        );
        assert_eq!(
            step_label(&Step::upload(1_000_000_000, 2)),
            "Fast link · Upload 1 GB × 2"
        );
        assert_eq!(
            step_label(&Step::Latency { num_packets: 1 }),
            "Latency · 1 probe"
        );
        assert_eq!(
            step_label(&Step::default_packet_loss()),
            "Packet loss · 1000 packets"
        );
        assert_eq!(
            step_label(&Step::Pause { duration_ms: 2500 }),
            "Pause · 2.5 s"
        );
        assert_eq!(
            step_label(&Step::TimedTwoWay {
                duration_ms: 10_000
            }),
            "Two-way · 10 s"
        );
        assert_eq!(
            step_label(&Step::TimedDownload {
                duration_ms: 120_000
            }),
            "Download · 2 min"
        );
    }

    #[test]
    fn timed_texts() {
        use crate::model::units::Unit;
        assert_eq!(
            peak_avg_text(Some(941e6), Some(902e6), Unit::Mbps).as_deref(),
            Some("Peak 941 · Avg 902 Mbps")
        );
        assert_eq!(peak_avg_text(None, Some(1.0), Unit::Mbps), None);
        let s = Step::TimedUpload {
            duration_ms: 10_000,
        };
        assert_eq!(timed_progress(&s, 2500.0), Some((7500.0, 0.75)));
        assert_eq!(timed_progress(&s, 99_000.0), Some((0.0, 0.0)));
        assert_eq!(timed_progress(&Step::download(1, 1), 1.0), None);
    }

    #[test]
    fn loss_reasons() {
        assert_eq!(
            loss_reason("quick", &Profile::quick().steps),
            "The Quick profile doesn't measure packet loss."
        );
        assert!(loss_reason("standard", &Profile::standard().steps).contains("WebRTC"));
    }

    #[test]
    fn units_per_step() {
        assert_eq!(step_units(&Step::Latency { num_packets: 20 }), 20);
        assert_eq!(step_units(&Step::download(1, 6)), 6);
        assert_eq!(step_units(&Step::default_packet_loss()), 0);
    }

    #[test]
    fn the_final_statuses_include_the_two_way_stage() {
        use crate::model::result::{PhaseRecord, TwoWayRecord};
        let plain = Profile::quick();
        let mut result = crate::components::two_way::tests::run();
        result.phases = plain
            .steps
            .iter()
            .map(|s| PhaseRecord {
                kind: s.phase(),
                bytes: s.bytes(),
                count: s.count(),
                status: PhaseStatus::Done,
                duration_ms: None,
            })
            .collect();
        let n = plain.steps.len();
        result.two_way = None;
        assert_eq!(
            final_statuses(&plain.steps, &result),
            Some(vec![Some(PhaseStatus::Done); n])
        );
        // The stage isn't in the stored `phases`, but it is one of the steps.
        let steps = plain.with_two_way().steps;
        result.two_way = Some(TwoWayRecord {
            status: PhaseStatus::Failed,
            start_ms: 5000,
            end_ms: 5100,
        });
        let statuses = final_statuses(&steps, &result).unwrap();
        assert_eq!(statuses.len(), steps.len());
        assert_eq!(statuses[n - 1], Some(PhaseStatus::Done));
        assert_eq!(statuses[n], Some(PhaseStatus::Failed));
        // A stage the run never reached was skipped.
        result.two_way = None;
        assert_eq!(
            final_statuses(&steps, &result).unwrap()[n],
            Some(PhaseStatus::Skipped)
        );
        // Another run's steps: keep what is there.
        assert_eq!(final_statuses(&steps[1..], &result), None);
    }

    #[test]
    fn the_two_way_announcement() {
        use crate::model::units::Unit;
        assert_eq!(
            two_way_done(Some(340e6), Some(210e6), Unit::Mbps),
            "Two-way done: download 340 Mbps, upload 210 Mbps"
        );
        assert_eq!(
            two_way_done(Some(340e6), None, Unit::Mbps),
            "Two-way done: download 340 Mbps, upload unavailable"
        );
        assert_eq!(two_way_done(None, None, Unit::Mbps), "Two-way unavailable");
    }
}
