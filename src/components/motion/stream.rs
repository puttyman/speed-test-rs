//! The stream canvas of the test page (SPEC §7.3).
//!
//! One stream runs between the server (left edge) and each device (right edge).
//! Its thickness at any point is the speed that passed there: data takes
//! [`TRAVEL_S`] to cross, so a dip leaves one end and travels to the other. With
//! several devices the streams leave the server stacked into one trunk, whose
//! thickness is the total. Latency probes are waves on the line, packets of the
//! loss test cross as rows of dots, and the ones that were lost fall out.
//!
//! The canvas only reads signals and never holds up a measurement: detail scales
//! with the CPU, slow frames switch to a lightweight mode, and the loop stops
//! while the tab is hidden. Reduced motion draws still shapes a few times per
//! second, without packets or waves.

use leptos::html;
use leptos::prelude::*;
use uuid::Uuid;

/// Seconds a moment of throughput takes to cross the canvas.
pub const TRAVEL_S: f64 = 1.5;
/// Thickest trunk at the server (px) with several devices.
const TRUNK_MAX: f64 = 150.0;
/// Space between the two streams of a split lane (px).
const SPLIT_GAP: f64 = 6.0;

/// One line between the server and a device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlowLane {
    pub id: Uuid,
    /// Categorical color `1..=8`; 0 uses the download and upload colors.
    pub slot: u8,
    pub down_bps: f64,
    pub up_bps: f64,
    /// Both directions at once: two streams, one above the other.
    pub split: bool,
    /// Drawn solid; a device that hasn't joined (or dropped out) is dashed.
    pub linked: bool,
}

/// What the canvas shows besides the live speeds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FlowMode {
    #[default]
    Idle,
    /// Lines without traffic ping (latency with several devices, countdown).
    Pinging,
    /// Rows of small packets.
    PacketLoss,
    /// Final shares: still shapes, no packets.
    Settled,
}

/// Height of a device row (px), shared by the CSS rows and the canvas.
pub fn row_height(n: usize) -> f64 {
    match n {
        0..=2 => 84.0,
        3 => 74.0,
        4..=5 => 60.0,
        6..=8 => 50.0,
        _ => 40.0,
    }
}

/// Size of a device's icon (px), which is also the widest a stream arrives.
pub fn chip_size(n: usize) -> f64 {
    match n {
        0..=1 => 48.0,
        2..=5 => 42.0,
        6..=8 => 36.0,
        _ => 30.0,
    }
}

/// Smoothstep.
fn ease(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn mix(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

/// 0.0 at ≤ 1 Mbps to 1.0 at ≥ 10 Gbps, logarithmic.
pub fn flow_intensity(bps: f64) -> f64 {
    if !(bps.is_finite() && bps > 1e6) {
        return 0.0;
    }
    ((bps / 1e6).log10() / 4.0).clamp(0.0, 1.0)
}

/// Thickness (px) per bit per second. A single stream fills more of the
/// canvas the faster the link is; several share the trunk and never outgrow
/// their row.
pub fn px_per_bps(n: usize, h: f64, lane_peak: f64, total_peak: f64) -> f64 {
    if lane_peak <= 0.0 || total_peak <= 0.0 {
        return 0.0;
    }
    if n <= 1 {
        return h * (0.3 + 0.55 * flow_intensity(lane_peak)) / lane_peak;
    }
    (row_height(n) * 0.84 / lane_peak).min(TRUNK_MAX.min(h * 0.9) / total_peak)
}

/// Space between two streams of these widths: none when one of them is gone.
fn split_gap(down_w: f64, up_w: f64) -> f64 {
    SPLIT_GAP.min(down_w).min(up_w)
}

/// Where the two streams of a split lane go, from the middle of the lane: the download above,
/// the upload below, together centered. A stream that is alone runs in the middle.
pub fn split_offsets(down_w: f64, up_w: f64) -> (f64, f64) {
    let half = (down_w + split_gap(down_w, up_w) + up_w) / 2.0;
    (down_w / 2.0 - half, half - up_w / 2.0)
}

/// Centers of `widths` stacked without gaps around `mid`.
pub fn stack_centers(widths: &[f64], mid: f64) -> Vec<f64> {
    let mut y = mid - widths.iter().sum::<f64>() / 2.0;
    widths
        .iter()
        .map(|w| {
            let c = y + w / 2.0;
            y += w;
            c
        })
        .collect()
}

/// How much of its thickness a stream has at `p` (0 = server, 1 = device).
/// A lone stream is pinched at both ends; one of several leaves the server at
/// full thickness and narrows to its device's icon.
pub fn taper(n: usize, p: f64, width: f64) -> f64 {
    let fit = |max: f64| (max / width.max(1e-6)).min(1.0);
    if n <= 1 {
        let s = (std::f64::consts::PI * p.clamp(0.0, 1.0)).sin().max(0.0);
        mix(fit(chip_size(1) * 0.5), 1.0, s.sqrt())
    } else {
        mix(1.0, fit(chip_size(n) * 0.8), ease((p - 0.68) / 0.3))
    }
}

/// Recent speeds of one lane: `(time s, down bps, up bps)`, oldest first.
#[derive(Debug, Clone, Default)]
pub struct History(std::collections::VecDeque<(f64, f64, f64)>);

impl History {
    pub fn push(&mut self, t: f64, down: f64, up: f64) {
        self.0.push_back((t, down, up));
        // Keep one sample older than the window, to interpolate from.
        while self.0.len() > 2 && self.0[1].0 < t - TRAVEL_S {
            self.0.pop_front();
        }
    }

    /// The speeds at time `t`, linearly interpolated; zero before the first
    /// sample, the latest after the last one.
    pub fn at(&self, t: f64) -> (f64, f64) {
        let i = self.0.partition_point(|s| s.0 <= t);
        if i == 0 {
            return (0.0, 0.0);
        }
        let a = self.0[i - 1];
        let Some(b) = self.0.get(i) else {
            return (a.1, a.2);
        };
        let k = (t - a.0) / (b.0 - a.0).max(1e-9);
        (mix(a.1, b.1, k), mix(a.2, b.2, k))
    }
}

/// Packets drawn on a stream `width` px thick.
pub fn packet_count(width: f64, length: f64, cores: u32, light: bool) -> usize {
    let cpu = match cores {
        0..=2 => 0.5,
        3..=4 => 0.75,
        _ => 1.0,
    };
    let n = (width * length / 380.0 * cpu).clamp(3.0, 260.0);
    (if light { n / 3.0 } else { n }).round() as usize
}

/// Frame-time watchdog: true once frames have been slower than 20 ms for a
/// cumulative second without a fast frame in between.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Watchdog {
    slow_ms: f64,
    pub tripped: bool,
}

impl Watchdog {
    pub fn frame(&mut self, dt_ms: f64) -> bool {
        if dt_ms > 20.0 && dt_ms < 250.0 {
            self.slow_ms += dt_ms;
        } else if dt_ms <= 20.0 {
            self.slow_ms = (self.slow_ms - dt_ms * 2.0).max(0.0);
        }
        if self.slow_ms >= 1000.0 {
            self.tripped = true;
        }
        self.tripped
    }
}

#[component]
pub fn StreamCanvas(
    #[prop(into)] lanes: Signal<Vec<FlowLane>>,
    #[prop(into)] mode: Signal<FlowMode>,
    /// Increments once per latency probe of a solo run.
    #[prop(into)]
    pulses: Signal<u32>,
    /// Packets lost in the finished loss test.
    #[prop(into)]
    lost: Signal<u64>,
) -> impl IntoView {
    let canvas = NodeRef::<html::Canvas>::new();
    let ui = crate::ui_state::use_ui_state();
    let reduced = Memo::new(move |_| ui.reduced_motion());

    #[cfg(feature = "hydrate")]
    imp::run(
        canvas,
        imp::Inputs {
            lanes,
            mode,
            pulses,
            lost,
            reduced,
        },
    );
    #[cfg(not(feature = "hydrate"))]
    let _ = (lanes, mode, pulses, lost);

    view! {
        <div class="stream" class:is-static=move || reduced.get() aria-hidden="true">
            <canvas node_ref=canvas class="stream-canvas"></canvas>
        </div>
    }
}

#[cfg(feature = "hydrate")]
mod imp {
    use std::cell::{Cell, RefCell};
    use std::f64::consts::{PI, TAU};
    use std::rc::Rc;

    use leptos::html;
    use send_wrapper::SendWrapper;
    use wasm_bindgen::JsCast;
    use web_sys::CanvasRenderingContext2d as Ctx;

    use super::*;
    use crate::components::motion::raf_loop;

    /// Space a lane without traffic takes in the trunk (px).
    const IDLE_WIDTH: f64 = 3.0;
    /// Streams thinner than this (px) are drawn as the bare line.
    const MIN_WIDTH: f64 = 1.5;
    /// Seconds a drawn latency probe takes to the server and back.
    const PULSE_S: f64 = 0.5;
    /// Probes on a LAN finish within milliseconds; draw them this far apart.
    const PULSE_GAP_S: f64 = 0.09;
    /// Packets of the loss test: rows, columns per second, seconds to cross.
    const LOSS_ROWS: usize = 9;
    const LOSS_RATE: f64 = 40.0;
    const LOSS_CROSS_S: f64 = 1.2;

    #[derive(Clone, Copy)]
    pub struct Inputs {
        pub lanes: Signal<Vec<FlowLane>>,
        pub mode: Signal<FlowMode>,
        pub pulses: Signal<u32>,
        pub lost: Signal<u64>,
        pub reduced: Memo<bool>,
    }

    struct Track {
        lane: FlowLane,
        down: f64,
        up: f64,
        history: History,
        /// Two streams until this moment (s): the last of a two-way stage still has to cross.
        split_until: f64,
    }

    impl Track {
        /// What the lane's thickness stands for: both streams, or the larger one.
        fn load(&self, now: f64) -> f64 {
            if self.is_split(now) {
                self.down + self.up
            } else {
                self.down.max(self.up)
            }
        }

        fn is_split(&self, now: f64) -> bool {
            now < self.split_until
        }
    }

    #[derive(Default)]
    struct Colors {
        download: String,
        upload: String,
        latency: String,
        lost: String,
        ink: String,
        line: String,
        devices: [String; 8],
        dark: bool,
    }

    #[derive(Default)]
    struct Sim {
        tracks: Vec<Track>,
        lane_peak: f64,
        total_peak: f64,
        /// Start times of the drawn probes.
        pulses: Vec<f64>,
        seen_pulses: u32,
        /// When the loss test's packets started, and stopped, being sent.
        loss: Option<(f64, Option<f64>)>,
        /// When the lost packets started to fall.
        drops: Option<(f64, u64)>,
        colors: Colors,
        colors_at: Option<f64>,
        last_ts: Option<f64>,
        watchdog: Watchdog,
        size: (f64, f64, f64),
    }

    /// A stable pseudo-random number in `0.0..1.0`.
    fn hash(n: usize) -> f64 {
        let x = (n as f64 * 127.1 + 11.7).sin() * 43758.5453;
        x - x.floor()
    }

    pub fn run(canvas: NodeRef<html::Canvas>, inputs: Inputs) {
        let sim = Rc::new(RefCell::new(Sim::default()));
        let alive: Rc<RefCell<Option<Rc<Cell<bool>>>>> = Rc::new(RefCell::new(None));
        let stop = {
            let alive = alive.clone();
            move || {
                if let Some(a) = alive.borrow_mut().take() {
                    a.set(false);
                }
            }
        };
        let start = move |el: web_sys::HtmlCanvasElement| {
            if alive.borrow().as_ref().is_some_and(|a| a.get()) {
                return;
            }
            sim.borrow_mut().last_ts = None;
            let sim = sim.clone();
            let handle = raf_loop(move |ts| frame(&el, &mut sim.borrow_mut(), ts, inputs));
            *alive.borrow_mut() = Some(handle);
        };

        let (start2, stop2) = (start.clone(), stop.clone());
        Effect::new(move |_| {
            let Some(el) = canvas.get() else { return };
            if document().hidden() {
                stop2();
            } else {
                start2(el);
            }
        });

        // Pause while the tab is hidden.
        let doc_cb = SendWrapper::new(wasm_bindgen::prelude::Closure::<dyn Fn()>::new({
            let stop = stop.clone();
            move || {
                if document().hidden() {
                    stop();
                } else if let Some(el) = canvas.get_untracked() {
                    start(el);
                }
            }
        }));
        let _ = document()
            .add_event_listener_with_callback("visibilitychange", doc_cb.as_ref().unchecked_ref());

        let stop = SendWrapper::new(stop);
        on_cleanup(move || {
            let _ = document().remove_event_listener_with_callback(
                "visibilitychange",
                doc_cb.as_ref().unchecked_ref(),
            );
            stop();
        });
    }

    fn read_colors(el: &web_sys::Element) -> Colors {
        let style = window().get_computed_style(el).ok().flatten();
        let var = |name: &str| {
            style
                .as_ref()
                .and_then(|s| s.get_property_value(name).ok())
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "#888888".into())
        };
        Colors {
            download: var("--series-download"),
            upload: var("--series-upload"),
            latency: var("--series-latency"),
            lost: var("--status-poor-fg"),
            ink: var("--color-text-muted"),
            line: var("--color-border-strong"),
            devices: std::array::from_fn(|i| var(&format!("--device-{}", i + 1))),
            dark: var("color-scheme") == "dark",
        }
    }

    fn polyline(ctx: &Ctx, pts: impl IntoIterator<Item = (f64, f64)>) {
        ctx.begin_path();
        for (i, (x, y)) in pts.into_iter().enumerate() {
            if i == 0 {
                ctx.move_to(x, y);
            } else {
                ctx.line_to(x, y);
            }
        }
    }

    fn stroke(ctx: &Ctx, color: &str, width: f64, alpha: f64) {
        ctx.set_global_alpha(alpha);
        ctx.set_stroke_style_str(color);
        ctx.set_line_width(width);
        ctx.stroke();
    }

    fn dot(ctx: &Ctx, (x, y): (f64, f64), r: f64, color: &str, alpha: f64) {
        ctx.set_global_alpha(alpha);
        ctx.set_fill_style_str(color);
        ctx.begin_path();
        let _ = ctx.arc(x, y, r, 0.0, TAU);
        ctx.fill();
    }

    fn dashed(ctx: &Ctx, on: bool) {
        let dash = js_sys::Array::new();
        if on {
            dash.push(&4.0.into());
            dash.push(&6.0.into());
        }
        let _ = ctx.set_line_dash(&dash);
    }

    fn frame(el: &web_sys::HtmlCanvasElement, sim: &mut Sim, ts: f64, inputs: Inputs) -> bool {
        if !el.is_connected() {
            return false;
        }
        let reduced = inputs.reduced.get_untracked();
        // Reduced motion: still shapes, refreshed a few times per second.
        if reduced && sim.last_ts.is_some_and(|l| ts - l < 250.0) {
            return true;
        }
        let dt_ms = sim.last_ts.map_or(16.7, |l| ts - l);
        sim.last_ts = Some(ts);
        let light = !reduced && sim.watchdog.frame(dt_ms);
        let now = ts / 1000.0;

        // Size the backing store to the element (DPR capped at 2).
        let (w, h) = (f64::from(el.client_width()), f64::from(el.client_height()));
        if w <= 0.0 || h <= 0.0 {
            return true;
        }
        let dpr = window().device_pixel_ratio().clamp(1.0, 2.0);
        if sim.size != (w, h, dpr) {
            sim.size = (w, h, dpr);
            el.set_width((w * dpr) as u32);
            el.set_height((h * dpr) as u32);
        }
        if sim.colors_at.is_none_or(|t| now - t > 0.5) {
            sim.colors_at = Some(now);
            sim.colors = read_colors(el);
        }
        let Some(ctx) = el
            .get_context("2d")
            .ok()
            .flatten()
            .and_then(|c| c.dyn_into::<Ctx>().ok())
        else {
            return false;
        };

        // The page may be disposed while a last frame is pending.
        let Some(mode) = inputs.mode.try_get_untracked() else {
            return false;
        };
        let still = reduced || mode == FlowMode::Settled;
        sync(sim, inputs, now, dt_ms / 1000.0, still);

        ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0).ok();
        ctx.clear_rect(0.0, 0.0, w, h);
        ctx.set_line_join("round");
        let n = sim.tracks.len();
        if n == 0 {
            return true;
        }
        if mode == FlowMode::PacketLoss {
            match &mut sim.loss {
                Some((_, stopped @ Some(_))) => *stopped = None,
                Some(_) => {}
                None => sim.loss = Some((now, None)),
            }
        } else if let Some((_, stopped @ None)) = &mut sim.loss {
            *stopped = Some(now);
        }
        streams(&ctx, sim, now, still, light);
        if !still {
            if n == 1 {
                waves(&ctx, sim, now);
                packets(&ctx, sim, now);
            }
            if mode == FlowMode::Pinging {
                pings(&ctx, sim, now);
            } else if mode == FlowMode::Idle && n == 1 && !is_moving(sim, now) {
                // Idle: one dot wanders between the two ends.
                let q = (now / 1.8) % 2.0;
                let u = ease(if q < 1.0 { q } else { 2.0 - q });
                dot(
                    &ctx,
                    (mix(6.0, w - 6.0, u), h / 2.0),
                    3.5,
                    &sim.colors.ink,
                    1.0,
                );
            }
        }
        ctx.set_global_alpha(1.0);
        true
    }

    /// Any stream, wave or packet still on its way.
    fn is_moving(sim: &Sim, now: f64) -> bool {
        !sim.pulses.is_empty()
            || sim.loss.is_some()
            || sim.tracks.iter().any(|t| {
                let (d, u) = t.history.at(now - TRAVEL_S);
                t.down + t.up + d + u > 1e4
            })
    }

    /// Reads the lanes, eases their speeds and updates the scale.
    fn sync(sim: &mut Sim, inputs: Inputs, now: f64, dt: f64, still: bool) {
        let k = if still {
            1.0
        } else {
            // Several lanes are fed by the server, which only reports every 250 ms.
            let tau = if sim.tracks.len() > 1 { 0.3 } else { 0.16 };
            1.0 - (-dt.clamp(0.0, 0.1) / tau).exp()
        };
        inputs.lanes.try_with_untracked(|lanes| {
            sim.tracks
                .retain(|t| lanes.iter().any(|l| l.id == t.lane.id));
            for (i, l) in lanes.iter().enumerate() {
                match sim.tracks.iter().position(|t| t.lane.id == l.id) {
                    Some(j) if j == i => {}
                    Some(j) => sim.tracks.swap(i, j),
                    None => sim.tracks.insert(
                        i,
                        Track {
                            lane: *l,
                            down: 0.0,
                            up: 0.0,
                            history: History::default(),
                            split_until: f64::NEG_INFINITY,
                        },
                    ),
                }
                sim.tracks[i].lane = *l;
            }
        });
        let (mut peak, mut total) = (0.0_f64, 0.0);
        for t in &mut sim.tracks {
            t.down = mix(t.down, t.lane.down_bps.max(0.0), k);
            t.up = mix(t.up, t.lane.up_bps.max(0.0), k);
            t.history.push(now, t.down, t.up);
            if t.lane.split {
                t.split_until = now + 2.0 * TRAVEL_S;
            }
            peak = peak.max(t.load(now));
            total += t.load(now);
        }
        // The scale follows a rise at once and relaxes slowly, so a dip shows
        // as a thinner stream rather than a new scale.
        let relax = if still {
            0.0
        } else {
            (-dt.clamp(0.0, 0.1) / 6.0).exp()
        };
        sim.lane_peak = peak.max(sim.lane_peak * relax);
        sim.total_peak = total.max(sim.total_peak * relax);

        let pulses = inputs.pulses.try_get_untracked().unwrap_or(0);
        if pulses < sim.seen_pulses {
            sim.seen_pulses = pulses;
        }
        if still {
            sim.seen_pulses = pulses;
        }
        while sim.seen_pulses < pulses {
            sim.seen_pulses += 1;
            let at = sim
                .pulses
                .last()
                .map_or(now, |l| (l + PULSE_GAP_S).max(now));
            sim.pulses.push(at);
        }
        sim.pulses.retain(|t| now - t < PULSE_S);

        let lost = inputs.lost.try_get_untracked().unwrap_or(0);
        match sim.drops {
            Some((_, n)) if n == lost => {}
            _ if lost > 0 => sim.drops = Some((now, lost)),
            _ => sim.drops = None,
        }
        if let Some((_, Some(end))) = sim.loss
            && now - end > LOSS_CROSS_S
        {
            sim.loss = None;
        }
    }

    fn streams(ctx: &Ctx, sim: &Sim, now: f64, still: bool, light: bool) {
        let n = sim.tracks.len();
        let (w, h, _) = sim.size;
        let ppb = px_per_bps(n, h, sim.lane_peak, sim.total_peak);
        let steps = if light {
            20
        } else {
            (w / 7.0).clamp(24.0, 120.0) as usize
        };
        let x = |k: usize| w * k as f64 / steps as f64;
        let row = row_height(n);

        // Thickness (down, up) and center of every lane along the way, and how far its two
        // streams are from that center.
        let mut down = vec![vec![0.0; steps + 1]; n];
        let mut up = down.clone();
        let mut center = down.clone();
        let mut offset = vec![vec![(0.0, 0.0); steps + 1]; n];
        for k in 0..=steps {
            let p = k as f64 / steps as f64;
            let mut widths = vec![0.0; n];
            for (i, t) in sim.tracks.iter().enumerate() {
                let (d, u) = if still {
                    (t.down, t.up)
                } else {
                    (
                        t.history.at(now - p * TRAVEL_S).0,
                        t.history.at(now - (1.0 - p) * TRAVEL_S).1,
                    )
                };
                down[i][k] = d * ppb;
                up[i][k] = u * ppb;
                let (d, u) = (down[i][k], up[i][k]);
                widths[i] = if t.is_split(now) {
                    d + split_gap(d, u) + u
                } else {
                    d.max(u)
                }
                .max(IDLE_WIDTH);
            }
            for (i, c) in stack_centers(&widths, h / 2.0).into_iter().enumerate() {
                let y = h / 2.0 + (i as f64 - (n as f64 - 1.0) / 2.0) * row;
                center[i][k] = mix(c, y, ease(p));
                if sim.tracks[i].is_split(now) {
                    // Both together narrow to the device's icon.
                    let f = taper(n, p, down[i][k] + up[i][k]);
                    down[i][k] *= f;
                    up[i][k] *= f;
                    offset[i][k] = split_offsets(down[i][k], up[i][k]);
                } else {
                    down[i][k] *= taper(n, p, down[i][k]);
                    up[i][k] *= taper(n, p, up[i][k]);
                }
            }
        }

        let cores = window().navigator().hardware_concurrency() as u32;
        for (i, t) in sim.tracks.iter().enumerate() {
            let device = usize::from(t.lane.slot)
                .checked_sub(1)
                .map(|s| sim.colors.devices[s.min(7)].as_str());

            // The bare line, where nothing flows. Waves replace a lone one.
            if n > 1 || sim.pulses.is_empty() {
                let color = device.filter(|_| t.lane.linked).unwrap_or(&sim.colors.line);
                dashed(ctx, !t.lane.linked);
                let bare = |k: usize| down[i][k].max(up[i][k]) <= MIN_WIDTH;
                for run in runs(steps, bare) {
                    // Overlap one step, so the line meets the stream.
                    let to = (run.1 + 1).min(steps);
                    polyline(ctx, (run.0..=to).map(|k| (x(k), center[i][k])));
                    stroke(ctx, color, 1.5, 0.9);
                }
                dashed(ctx, false);
            }

            for (thick, forward, color) in [
                (&down[i], true, device.unwrap_or(&sim.colors.download)),
                (&up[i], false, device.unwrap_or(&sim.colors.upload)),
            ] {
                let widest = thick.iter().copied().fold(0.0, f64::max);
                if widest < MIN_WIDTH {
                    continue;
                }
                let middle = |k: usize| {
                    let (d, u) = offset[i][k];
                    center[i][k] + if forward { d } else { u }
                };
                let at = |k: usize, s: f64| (x(k), middle(k) + s * thick[k] / 2.0);
                let strands =
                    ((widest / 7.0).round() as usize).clamp(2, if light { 5 } else { 21 });
                for (a, b) in runs(steps, |k| thick[k] > MIN_WIDTH) {
                    polyline(
                        ctx,
                        (a..=b)
                            .map(|k| at(k, -1.0))
                            .chain((a..=b).rev().map(|k| at(k, 1.0))),
                    );
                    ctx.set_global_alpha(if sim.colors.dark { 0.2 } else { 0.12 });
                    ctx.set_fill_style_str(color);
                    ctx.fill();
                    for q in 0..strands {
                        let s = q as f64 / (strands - 1) as f64 * 2.0 - 1.0;
                        polyline(ctx, (a..=b).map(|k| at(k, s)));
                        stroke(ctx, color, 1.0, if s.abs() > 0.99 { 0.55 } else { 0.22 });
                    }
                }
                if still {
                    continue;
                }
                ctx.set_line_cap("round");
                for j in 0..packet_count(widest, w, cores, light) {
                    let seed = j + i * 401 + if forward { 0 } else { 211 };
                    let speed = 0.85 + 0.4 * hash(seed + 50);
                    let a = (now * speed / TRAVEL_S + hash(seed + 99)) % 1.0;
                    let p = if forward { a } else { 1.0 - a };
                    let k = ((p * steps as f64) as usize).min(steps - 1);
                    // Fewer packets where less data passes.
                    if thick[k] < MIN_WIDTH || hash(seed + 150) > thick[k] / widest + 0.05 {
                        continue;
                    }
                    let s = if widest < 7.0 {
                        0.0
                    } else {
                        hash(seed) * 1.8 - 0.9
                    };
                    let f = p * steps as f64 - k as f64;
                    let lerp = |a: (f64, f64), b: (f64, f64)| (mix(a.0, b.0, f), mix(a.1, b.1, f));
                    let from = lerp(at(k.saturating_sub(1), s), at(k, s));
                    let to = lerp(at(k, s), at(k + 1, s));
                    polyline(ctx, [from, to]);
                    let bold = j % 5 == 0;
                    stroke(
                        ctx,
                        color,
                        if bold { 3.0 } else { 2.0 },
                        0.55 + 0.45 * hash(seed + 7),
                    );
                }
                ctx.set_line_cap("butt");
            }
        }
    }

    /// Runs `(first, last)` of steps `0..=steps` where `keep` holds.
    fn runs(steps: usize, keep: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for k in (0..=steps).filter(|k| keep(*k)) {
            match out.last_mut() {
                Some((_, b)) if *b + 1 == k => *b = k,
                _ => out.push((k, k)),
            }
        }
        out
    }

    /// Latency probes: waves on the line, from the device to the server and back.
    fn waves(ctx: &Ctx, sim: &Sim, now: f64) {
        let live: Vec<(f64, f64)> = sim
            .pulses
            .iter()
            .filter(|t| now >= **t)
            .map(|t| {
                let q = (now - t) / PULSE_S;
                // Position (0 = server), and the side the wave leans to.
                let (p, side) = if q < 0.5 {
                    (1.0 - 2.0 * q, 1.0)
                } else {
                    (2.0 * q - 1.0, -1.0)
                };
                (p, side * (PI * p.clamp(0.04, 0.96)).sin().sqrt())
            })
            .collect();
        if sim.pulses.is_empty() {
            return;
        }
        let (w, h, _) = sim.size;
        let amp = h * 0.2 / (live.len().max(1) as f64).sqrt();
        polyline(
            ctx,
            (0..=160).map(|i| {
                let u = f64::from(i) / 160.0;
                let y: f64 = live
                    .iter()
                    .map(|(p, a)| {
                        let d = u - p;
                        a * (-(d / 0.045).powi(2)).exp() * (d * 46.0).cos()
                    })
                    .sum();
                (u * w, h / 2.0 - y * amp)
            }),
        );
        stroke(ctx, &sim.colors.latency, 2.2, 1.0);
        for (p, a) in &live {
            dot(
                ctx,
                (p * w, h / 2.0 - a * amp),
                4.5,
                &sim.colors.latency,
                1.0,
            );
        }
    }

    /// One dot per line, out and back.
    fn pings(ctx: &Ctx, sim: &Sim, now: f64) {
        let n = sim.tracks.len();
        let (w, h, _) = sim.size;
        let q = now % 1.0 * 2.0;
        let p = ease(if q < 1.0 { 1.0 - q } else { q - 1.0 });
        let trunk = stack_centers(&vec![IDLE_WIDTH; n], h / 2.0);
        for (i, t) in sim.tracks.iter().enumerate() {
            if !t.lane.linked || t.down + t.up > 1e4 {
                continue;
            }
            let color = usize::from(t.lane.slot)
                .checked_sub(1)
                .map_or(&sim.colors.latency, |s| &sim.colors.devices[s.min(7)]);
            let y = h / 2.0 + (i as f64 - (n as f64 - 1.0) / 2.0) * row_height(n);
            dot(ctx, (p * w, mix(trunk[i], y, ease(p))), 4.0, color, 1.0);
        }
    }

    /// The loss test: rows of packets, and the lost ones falling out.
    fn packets(ctx: &Ctx, sim: &Sim, now: f64) {
        let (w, h, _) = sim.size;
        let spread = |r: usize, u: f64| {
            let s = r as f64 - (LOSS_ROWS as f64 - 1.0) / 2.0;
            let round = (PI * u.clamp(0.0, 1.0)).sin().max(0.0).sqrt();
            h / 2.0 + s * h * 0.062 * (0.25 + 0.75 * round)
        };
        if let Some((start, stopped)) = sim.loss {
            let first = ((now - start - LOSS_CROSS_S) * LOSS_RATE).ceil().max(0.0) as usize;
            let last = ((stopped.unwrap_or(now) - start) * LOSS_RATE).max(0.0) as usize;
            for c in first..=last {
                // Sent by the device, so right to left.
                let u = 1.0 - (now - start - c as f64 / LOSS_RATE) / LOSS_CROSS_S;
                if (0.0..=1.0).contains(&u) {
                    for r in 0..LOSS_ROWS {
                        dot(ctx, (u * w, spread(r, u)), 1.9, &sim.colors.ink, 0.7);
                    }
                }
            }
        }
        if let Some((start, lost)) = sim.drops {
            for j in 0..lost.min(12) as usize {
                let g = (now - start - j as f64 * 0.05).max(0.0);
                if g < 1.0 {
                    let u = 0.25 + 0.5 * hash(j + 3);
                    let y = spread(j * 4 % LOSS_ROWS, u) + g * g * h * 0.6;
                    dot(ctx, (u * w - g * 40.0, y), 4.5, &sim.colors.lost, 1.0 - g);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intensity_is_log_scaled() {
        assert_eq!(flow_intensity(0.0), 0.0);
        assert_eq!(flow_intensity(f64::NAN), 0.0);
        assert!((flow_intensity(100e6) - 0.5).abs() < 1e-9);
        assert_eq!(flow_intensity(100e9), 1.0);
    }

    #[test]
    fn a_lone_stream_fits_and_grows_with_the_link() {
        assert_eq!(px_per_bps(1, 240.0, 0.0, 0.0), 0.0);
        let thick = |bps: f64| px_per_bps(1, 240.0, bps, bps) * bps;
        assert!(thick(10e6) < thick(1e9));
        assert!(thick(100e9) <= 240.0 * 0.85 + 1e-9);
    }

    #[test]
    fn several_streams_fit_rows_and_trunk() {
        for n in 2..=16 {
            let h = row_height(n) * n as f64;
            // One device has everything, or all share equally.
            for (lane, total) in [(1e9, 1e9), (1e9 / n as f64, 1e9)] {
                let ppb = px_per_bps(n, h, lane, total);
                assert!(lane * ppb <= row_height(n) * 0.84 + 1e-9);
                assert!(total * ppb <= TRUNK_MAX + 1e-9);
            }
        }
    }

    #[test]
    fn trunk_has_no_gaps() {
        let w = [10.0, 30.0, 20.0];
        let c = stack_centers(&w, 100.0);
        assert_eq!(c, vec![75.0, 95.0, 120.0]);
        for i in 1..3 {
            let gap = (c[i] - w[i] / 2.0) - (c[i - 1] + w[i - 1] / 2.0);
            assert!(gap.abs() < 1e-9);
        }
        assert!(stack_centers(&[], 5.0).is_empty());
    }

    #[test]
    fn tapers_to_the_icons() {
        // Alone: narrow at both ends, full in the middle.
        assert!(taper(1, 0.0, 200.0) * 200.0 <= chip_size(1));
        assert!((taper(1, 0.5, 200.0) - 1.0).abs() < 1e-9);
        // Several: full at the server, no wider than the icon at the device.
        assert_eq!(taper(5, 0.0, 60.0), 1.0);
        assert!(taper(5, 1.0, 60.0) * 60.0 <= chip_size(5));
        // Thin streams are left alone.
        assert_eq!(taper(5, 1.0, 4.0), 1.0);
    }

    #[test]
    fn history_interpolates_and_forgets() {
        let mut h = History::default();
        assert_eq!(h.at(1.0), (0.0, 0.0));
        h.push(1.0, 10.0, 0.0);
        h.push(2.0, 20.0, 4.0);
        assert_eq!(h.at(0.5), (0.0, 0.0));
        assert_eq!(h.at(1.5), (15.0, 2.0));
        assert_eq!(h.at(9.0), (20.0, 4.0));
        for i in 0..1000 {
            h.push(2.0 + f64::from(i) * 0.016, 1.0, 1.0);
        }
        assert!(h.0.len() < 100);
        // The far end of the stream still has a sample to read.
        let now = 2.0 + 999.0 * 0.016;
        assert_eq!(h.at(now - TRAVEL_S), (1.0, 1.0));
    }

    #[test]
    fn packets_scale_with_size_and_cpu() {
        assert!(packet_count(200.0, 900.0, 8, false) <= 260);
        assert!(packet_count(100.0, 600.0, 2, false) < packet_count(100.0, 600.0, 8, false));
        assert!(packet_count(100.0, 600.0, 8, true) < packet_count(100.0, 600.0, 8, false));
        assert!(packet_count(2.0, 100.0, 1, false) >= 3);
    }

    #[test]
    fn watchdog_trips_after_a_slow_second() {
        let mut w = Watchdog::default();
        for _ in 0..29 {
            assert!(!w.frame(33.0));
        }
        w.frame(33.0);
        w.frame(33.0);
        assert!(w.tripped);
        let mut w = Watchdog::default();
        for _ in 0..200 {
            w.frame(16.0);
        }
        assert!(!w.tripped);
    }

    #[test]
    fn both_directions_side_by_side() {
        // One above the other, together centered, 6 px between them.
        assert_eq!(split_offsets(40.0, 20.0), (-13.0, 23.0));
        // No jump when one of them stops.
        assert_eq!(split_offsets(40.0, 0.0).0, 0.0);
        assert_eq!(split_offsets(0.0, 40.0).1, 0.0);
    }
}
