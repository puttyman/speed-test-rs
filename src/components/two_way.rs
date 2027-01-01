//! The two-way stage in the UI: its switch, and texts shared by the pages that show its
//! result.

use leptos::prelude::*;

use super::charts::{Series, TwoWayOverlay};
use super::length_slider::format_length;
use crate::model::profile::PhaseStatus;
use crate::model::result::RunResult;
use crate::model::units::{Unit, format_rate};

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
    let alone = |v: Option<f64>| v.filter(|v| fair && *v > 0.0);
    Some(TwoWayOverlay {
        start_ms: f64::from(stage.start_ms),
        end_ms: f64::from(stage.end_ms),
        alone_down: alone(r.summary.download_bps),
        alone_up: alone(r.summary.upload_bps),
    })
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
    use crate::model::result::{Summary, Transport, TwoWayRecord};

    /// A finished run with a two-way stage.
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
                download_bps: Some(600e6),
                upload_bps: Some(520e6),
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
}
