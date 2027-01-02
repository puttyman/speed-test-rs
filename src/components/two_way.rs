//! The two-way stage in the UI: its switch, and texts shared by the pages that show its
//! result.

use leptos::prelude::*;

use super::charts::{Series, TwoWayOverlay};
use super::icons;
use super::length_slider::format_length;
use crate::model::profile::{Direction, PhaseStatus};
use crate::model::result::RunResult;
use crate::model::units::{Unit, format_ms, format_rate};
use crate::ui_state::use_ui_state;

const UNAVAILABLE: &str = "Unavailable";

/// Both speeds as number and unit, download first; `None` without any. The unit is only
/// given once when the two share it, and a missing speed is called "Unavailable".
pub fn pair_parts(
    down: Option<f64>,
    up: Option<f64>,
    unit: Unit,
) -> Option<[(String, &'static str); 2]> {
    let rate = |v: Option<f64>| {
        v.filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| format_rate(v, unit))
    };
    let missing = || (UNAVAILABLE.to_owned(), "");
    match (rate(down), rate(up)) {
        (None, None) => None,
        (Some((d, du)), Some((u, uu))) if du == uu => Some([(d, ""), (u, uu)]),
        (d, u) => Some([d.unwrap_or_else(missing), u.unwrap_or_else(missing)]),
    }
}

/// Both speeds in one line: "↓ 340  ↑ 210 Mbps" (see [`pair_parts`]).
pub fn pair_text(down: Option<f64>, up: Option<f64>, unit: Unit) -> String {
    let text = |(v, u): (String, &str)| format!("{v} {u}").trim_end().to_owned();
    match pair_parts(down, up, unit) {
        Some([d, u]) => format!("↓ {}  ↑ {}", text(d), text(u)),
        None => UNAVAILABLE.to_owned(),
    }
}

/// The two speeds of [`pair_parts`], each with its arrow and color.
pub fn pair_view(parts: [(String, &'static str); 2]) -> impl IntoView {
    let [down, up] = parts;
    [
        ("Download ", "↓", Series::Download, down),
        ("Upload ", "↑", Series::Upload, up),
    ]
    .map(|(name, arrow, series, (value, unit))| {
        let missing = value == UNAVAILABLE;
        view! {
            <span class=format!("pair-part {}", series.class()) class:is-missing=missing>
                <span class="visually-hidden">{name}</span>
                <span class="pair-arrow" aria-hidden="true">{arrow}</span>
                " "
                <span class="value">{value}</span>
                " "
                {(!unit.is_empty()).then(|| view! { <span class="unit">{unit}</span> })}
            </span>
        }
    })
}

/// What the graph of `r` shows about its two-way stage; `None` when it had none. Without a
/// fair comparison (see [`RunResult::two_way_comparable`]) there are no speeds "alone".
pub fn overlay(r: &RunResult) -> Option<TwoWayOverlay> {
    let stage = r.two_way.filter(|t| t.status != PhaseStatus::Skipped)?;
    let fair = stage.status == PhaseStatus::Done && r.two_way_comparable();
    let alone = |dir| r.alone_bps(dir).filter(|_| fair);
    Some(TwoWayOverlay {
        start_ms: f64::from(stage.start_ms),
        end_ms: f64::from(stage.end_ms),
        alone_down: alone(Direction::Download),
        alone_up: alone(Direction::Upload),
    })
}

/// Down and up speed of one measurement.
type Speeds = (Option<f64>, Option<f64>);

/// A direction that reaches this share of its speed alone "kept its speed".
const KEPT: f64 = 0.9;

fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|v| v.is_finite() && *v > 0.0)
}

/// What the two-way stage showed, in one line.
pub fn headline(alone: Speeds, both: Speeds, comparable: bool, unit: Unit) -> String {
    let rate = |v: f64| {
        let (v, u) = format_rate(v, unit);
        format!("{v} {u}")
    };
    let (down, up) = match (positive(both.0), positive(both.1)) {
        (Some(d), Some(u)) => (d, u),
        (Some(d), None) => return format!("{} down, upload unavailable", rate(d)),
        (None, Some(u)) => return format!("{} up, download unavailable", rate(u)),
        (None, None) => return "Two-way speed unavailable".into(),
    };
    let (Some(alone_down), Some(alone_up), true) =
        (positive(alone.0), positive(alone.1), comparable)
    else {
        return format!("{} down and {} up at the same time", rate(down), rate(up));
    };
    let (kept_down, kept_up) = (down / alone_down, up / alone_up);
    let slowed = |kept: f64| format!("{:.0}%", (1.0 - kept) * 100.0);
    match (kept_down >= KEPT, kept_up >= KEPT) {
        (true, true) => "Full speed in both directions at once".into(),
        (true, false) => format!(
            "Upload slowed by {}, download kept its speed",
            slowed(kept_up)
        ),
        (false, true) => format!(
            "Download slowed by {}, upload kept its speed",
            slowed(kept_down)
        ),
        (false, false) => format!(
            "Download slowed by {}, upload by {}",
            slowed(kept_down),
            slowed(kept_up)
        ),
    }
}

/// The headline of `r`'s two-way stage.
fn title(r: &RunResult, unit: Unit) -> String {
    let s = &r.summary;
    headline(
        (
            r.alone_bps(Direction::Download),
            r.alone_bps(Direction::Upload),
        ),
        (s.two_way_download_bps, s.two_way_upload_bps),
        r.two_way_comparable(),
        unit,
    )
}

/// The card's rows: color, label, value. A row only compares when both speeds were measured
/// alike and the one alone exists.
pub fn card_rows(r: &RunResult, unit: Unit) -> [(Series, &'static str, String); 3] {
    type Format = Box<dyn Fn(f64) -> (String, &'static str)>;
    let fair = r.two_way_comparable();
    let value = |before: Option<f64>, now: Option<f64>, format: Format| match (
        before.map(&format),
        now.map(&format),
    ) {
        (Some((a, au)), Some((b, bu))) if au == bu => format!("{a} → {b} {bu}"),
        (Some((a, au)), Some((b, bu))) => format!("{a} {au} → {b} {bu}"),
        (Some((a, au)), None) => format!("{a} {au} → {UNAVAILABLE}"),
        (None, Some((b, bu))) => format!("{b} {bu}"),
        (None, None) => UNAVAILABLE.to_owned(),
    };
    let row = |series, [plain, compared]: [&'static str; 2], before: Option<f64>, now, format| {
        let before = before.filter(|_| fair);
        let label = if before.is_some() { compared } else { plain };
        (series, label, value(before, now, format))
    };
    let s = &r.summary;
    [
        row(
            Series::Download,
            ["Download", "Download, alone → two-way"],
            r.alone_bps(Direction::Download),
            positive(s.two_way_download_bps),
            Box::new(move |v| format_rate(v, unit)),
        ),
        row(
            Series::Upload,
            ["Upload", "Upload, alone → two-way"],
            r.alone_bps(Direction::Upload),
            positive(s.two_way_upload_bps),
            Box::new(move |v| format_rate(v, unit)),
        ),
        row(
            Series::Latency,
            ["Delay", "Delay, idle → two-way"],
            s.latency_ms,
            s.two_way_latency_ms,
            Box::new(format_ms),
        ),
    ]
}

/// The result of a run's two-way stage: what both directions at once did to each speed.
#[component]
pub fn TwoWayCard(#[prop(into)] result: Signal<Option<RunResult>>) -> impl IntoView {
    let ui = use_ui_state();
    move || {
        let unit = ui.units.get();
        result.with(|r| {
            let r = r.as_ref()?;
            r.two_way.filter(|t| t.status != PhaseStatus::Skipped)?;
            Some(view! {
                <section class="card two-way-card" aria-labelledby="two-way-title">
                    <p class="two-way-eyebrow">{icons::arrows_both()} "Two-way"</p>
                    <h2 id="two-way-title" class="card-title">{title(r, unit)}</h2>
                    <dl class="two-way-rows">
                        {card_rows(r, unit)
                            .map(|(series, label, value)| {
                                view! {
                                    <div class=series.class()>
                                        <dt>{label}</dt>
                                        <dd>{value}</dd>
                                    </div>
                                }
                            })}
                    </dl>
                    <p class="card-note">
                        "On Wi-Fi, both directions share the same air, so lower speeds here are normal."
                        {r.two_way_comparable()
                            .then_some(
                                " These speeds are averages, so they can be a little below the results above.",
                            )}
                        {(r.profile == "quick")
                            .then_some(
                                " Use the Standard profile to see how much each direction slowed.",
                            )}
                    </p>
                </section>
            })
        })
    }
}

/// What the switch does and how much time it adds.
pub fn switch_note(ms: u32) -> String {
    format!(
        "Also downloads and uploads at the same time. Adds about {}.",
        format_length(ms)
    )
}

/// The "Two-way speed test" switch with its note: on the test page, in the settings and in
/// the lobby of a group test.
#[component]
pub fn TwoWaySwitch(
    id: &'static str,
    #[prop(into)] checked: Signal<bool>,
    on_change: Callback<bool>,
    #[prop(into)] note: Signal<String>,
    #[prop(optional, into)] disabled: Signal<bool>,
) -> impl IntoView {
    let note_id = format!("{id}-note");
    view! {
        <div class="two-way-control">
            <label class="switch two-way-switch" for=id>
                <input
                    type="checkbox"
                    role="switch"
                    id=id
                    aria-describedby=note_id.clone()
                    prop:checked=move || checked.get()
                    disabled=move || disabled.get()
                    on:change=move |ev| on_change.run(event_target_checked(&ev))
                />
                <span class="switch-track" aria-hidden="true"></span>
                <span class="switch-text">"Two-way speed test"</span>
            </label>
            <p class="two-way-note" id=note_id>
                {move || note.get()}
            </p>
        </div>
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::result::{BandwidthPoint, Summary, Transport, TwoWayRecord};

    /// A finished run with a two-way stage. Its results are a bit above the averages alone.
    pub(crate) fn run() -> RunResult {
        RunResult {
            id: uuid::Uuid::nil(),
            created_at: String::new(),
            label: None,
            notes: None,
            transport: Transport::Websocket,
            profile: "standard".into(),
            streams: 1,
            client: Default::default(),
            tls: false,
            group_id: None,
            concurrency: Default::default(),
            summary: Summary {
                download_bps: Some(640e6),
                upload_bps: Some(550e6),
                download_avg_bps: Some(600e6),
                upload_avg_bps: Some(520e6),
                latency_ms: Some(2.0),
                two_way_download_bps: Some(340e6),
                two_way_upload_bps: Some(210e6),
                two_way_latency_ms: Some(38.0),
                ..Default::default()
            },
            scores: Default::default(),
            points: Default::default(),
            phases: Vec::new(),
            two_way: Some(TwoWayRecord {
                status: PhaseStatus::Done,
                start_ms: 20_000,
                end_ms: 30_000,
            }),
            duration_ms: 30_500,
        }
    }

    #[test]
    fn both_speeds_in_one_text() {
        let t = |d, u| pair_text(d, u, Unit::Mbps);
        assert_eq!(t(Some(340e6), Some(210e6)), "↓ 340  ↑ 210 Mbps");
        assert_eq!(t(Some(1.2e9), Some(800e6)), "↓ 1.20 Gbps  ↑ 800 Mbps");
        assert_eq!(t(Some(340e6), None), "↓ 340 Mbps  ↑ Unavailable");
        assert_eq!(t(None, None), "Unavailable");
    }

    #[test]
    fn the_switch_says_how_long_it_takes() {
        assert_eq!(
            switch_note(10_000),
            "Also downloads and uploads at the same time. Adds about 10 s."
        );
    }

    #[test]
    fn what_the_graph_shows() {
        let r = run();
        let o = overlay(&r).unwrap();
        assert_eq!((o.start_ms, o.end_ms), (20_000.0, 30_000.0));
        assert_eq!((o.alone_down, o.alone_up), (Some(600e6), Some(520e6)));
        // Quick's one-way speeds can't be compared: no "alone" lines.
        let quick = RunResult {
            profile: "quick".into(),
            ..run()
        };
        let o = overlay(&quick).unwrap();
        assert_eq!((o.alone_down, o.alone_up), (None, None));
        let without = RunResult {
            two_way: None,
            ..run()
        };
        assert_eq!(overlay(&without), None);
    }

    #[test]
    fn headlines() {
        let m = |v: f64| (v > 0.0).then_some(v * 1e6);
        let h = |a: (f64, f64), b: (f64, f64), c| {
            headline((m(a.0), m(a.1)), (m(b.0), m(b.1)), c, Unit::Mbps)
        };
        let alone = (600.0, 520.0);
        let full = "Full speed in both directions at once";
        assert_eq!(h(alone, (560.0, 500.0), true), full);
        assert_eq!(h(alone, (700.0, 700.0), true), full);
        assert_eq!(
            h(alone, (590.0, 210.0), true),
            "Upload slowed by 60%, download kept its speed"
        );
        assert_eq!(
            h(alone, (340.0, 510.0), true),
            "Download slowed by 43%, upload kept its speed"
        );
        assert_eq!(
            h(alone, (340.0, 210.0), true),
            "Download slowed by 43%, upload by 60%"
        );
        let plain = "340 Mbps down and 210 Mbps up at the same time";
        assert_eq!(h(alone, (340.0, 210.0), false), plain);
        assert_eq!(h((0.0, 520.0), (340.0, 210.0), true), plain);
        assert_eq!(
            headline(
                (Some(0.0), Some(0.0)),
                (m(340.0), m(210.0)),
                true,
                Unit::Mbps
            ),
            plain
        );
        // A direction that never finished a request.
        assert_eq!(
            h(alone, (340.0, 0.0), true),
            "340 Mbps down, upload unavailable"
        );
        assert_eq!(
            h(alone, (0.0, 210.0), true),
            "210 Mbps up, download unavailable"
        );
        assert_eq!(h(alone, (0.0, 0.0), true), "Two-way speed unavailable");
    }

    /// The result alone is the 90th percentile of the requests, so on an uneven link it is above
    /// the average. A two-way stage that moves as much as before must not read as slower.
    #[test]
    fn an_uneven_link_is_not_slower_both_ways() {
        let points: Vec<_> = [80e6, 90e6, 100e6, 110e6, 120e6]
            .map(|bps: f64| BandwidthPoint {
                bytes: (bps / 8.0) as u64,
                bps,
                duration_ms: 1000.0,
                server_ms: None,
            })
            .into();
        let mut r = run();
        r.points.download = points.clone();
        r.points.upload = points;
        r.summary = Summary {
            download_bps: Some(116e6),
            upload_bps: Some(116e6),
            two_way_download_bps: Some(100e6),
            two_way_upload_bps: Some(100e6),
            ..Default::default()
        };
        assert_eq!(
            title(&r, Unit::Mbps),
            "Full speed in both directions at once"
        );
        assert_eq!(card_rows(&r, Unit::Mbps)[0].2, "100 → 100 Mbps");
        assert_eq!(overlay(&r).unwrap().alone_up, Some(100e6));
    }

    #[test]
    fn what_the_card_compares() {
        let text = |r: &RunResult| card_rows(r, Unit::Mbps).map(|(_, label, value)| (label, value));
        assert_eq!(
            text(&run()),
            [
                ("Download, alone → two-way", "600 → 340 Mbps".to_string()),
                ("Upload, alone → two-way", "520 → 210 Mbps".to_string()),
                ("Delay, idle → two-way", "2.00 → 38.0 ms".to_string()),
            ]
        );
        let quick = RunResult {
            profile: "quick".into(),
            ..run()
        };
        assert_eq!(
            text(&quick),
            [
                ("Download", "340 Mbps".to_string()),
                ("Upload", "210 Mbps".to_string()),
                ("Delay", "38.0 ms".to_string()),
            ]
        );
        // Different units, and a value that is missing on one side.
        let mut r = run();
        r.summary.download_avg_bps = Some(1.2e9);
        r.summary.two_way_upload_bps = None;
        r.summary.latency_ms = None;
        assert_eq!(
            text(&r),
            [
                (
                    "Download, alone → two-way",
                    "1.20 Gbps → 340 Mbps".to_string()
                ),
                (
                    "Upload, alone → two-way",
                    "520 Mbps → Unavailable".to_string()
                ),
                ("Delay", "38.0 ms".to_string()),
            ]
        );
    }
}
