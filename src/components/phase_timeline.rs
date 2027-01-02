//! Phase strip (SPEC §7.3): Latency → Download → Upload → Packet loss, and Two-way when
//! the test has that stage. Each
//! phase is one cell that fills like a progress bar while it runs and then
//! keeps its result, so progress and results share one row.

use leptos::prelude::*;

use super::MetricKind;
use super::charts::Series;
use super::icons;
use super::info_tip::InfoTip;
use super::result_view::INFO_TWO_WAY;
use super::two_way::{pair_parts, pair_view};
use crate::model::profile::{PhaseStatus, Step};
use crate::model::protocol::Phase;
use crate::model::units::format_ms;
use crate::ui_state::use_ui_state;

/// The four steps every test shows, in order.
pub const PHASES: [(Phase, &str); 4] = [
    (Phase::Latency, "Latency"),
    (Phase::Download, "Download"),
    (Phase::Upload, "Upload"),
    (Phase::PacketLoss, "Packet loss"),
];
/// The optional fifth one.
const TWO_WAY: (Phase, &str) = (Phase::TwoWay, "Two-way");

/// Display name of a measuring phase.
pub fn phase_label(phase: Phase) -> Option<&'static str> {
    PHASES
        .iter()
        .chain([&TWO_WAY])
        .find(|(p, _)| *p == phase)
        .map(|(_, label)| *label)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Pending,
    Active,
    Done,
    Skipped,
}

impl StepState {
    pub fn class(self) -> &'static str {
        match self {
            StepState::Pending => "is-pending",
            StepState::Active => "is-active",
            StepState::Done => "is-done",
            StepState::Skipped => "is-skipped",
        }
    }
}

/// One step of the stepper.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineStep {
    pub phase: Phase,
    pub label: &'static str,
    /// Progress in `0.0..=1.0`.
    pub fill: f64,
    pub state: StepState,
}

/// Derives the stepper from the profile's steps, their statuses so far, the
/// running step and its progress (`0.0..=1.0`). Only a profile with the two-way stage gets
/// its step.
pub fn timeline(
    steps: &[Step],
    statuses: &[Option<PhaseStatus>],
    current: Option<usize>,
    current_progress: f64,
) -> Vec<TimelineStep> {
    let two_way = steps.iter().any(|s| s.phase() == Phase::TwoWay);
    PHASES
        .into_iter()
        .chain(two_way.then_some(TWO_WAY))
        .map(|(phase, label)| {
            let idx: Vec<usize> = steps
                .iter()
                .enumerate()
                .filter(|(_, s)| s.phase() == phase)
                .map(|(i, _)| i)
                .collect();
            if idx.is_empty() {
                return TimelineStep {
                    phase,
                    label,
                    fill: 0.0,
                    state: StepState::Skipped,
                };
            }
            let status = |i: usize| statuses.get(i).copied().flatten();
            // Phases run in blocks (SPEC §5.3): once a later step has started, this phase is
            // over, and steps that never reported (skipped by ramp halting or the time
            // budget) count as skipped.
            let last = idx[idx.len() - 1];
            let passed = current.is_some_and(|c| c > last)
                || statuses.iter().skip(last + 1).any(Option::is_some);
            let status = |i: usize| match status(i) {
                None if passed => Some(PhaseStatus::Skipped),
                s => s,
            };
            let finished = idx.iter().filter(|&&i| status(i).is_some()).count();
            let all_skipped = idx.iter().all(|&i| status(i) == Some(PhaseStatus::Skipped));
            let running_here = current.is_some_and(|c| idx.contains(&c) && status(c).is_none());
            let partial = if running_here {
                current_progress.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let fill = ((finished as f64 + partial) / idx.len() as f64).clamp(0.0, 1.0);
            let state = if all_skipped {
                StepState::Skipped
            } else if finished == idx.len() {
                StepState::Done
            } else if running_here {
                StepState::Active
            } else {
                StepState::Pending
            };
            TimelineStep {
                phase,
                label,
                fill,
                state,
            }
        })
        .collect()
}

/// Text in place of a value that isn't there (yet).
pub fn missing_text(state: StepState, running: bool, finished: bool) -> &'static str {
    match state {
        StepState::Active => "Measuring",
        StepState::Pending if running => "Up next",
        StepState::Pending => "Not tested yet",
        StepState::Skipped if !running && !finished => "Not in this profile",
        StepState::Skipped | StepState::Done => "Unavailable",
    }
}

/// One phase of the strip: its progress, then its result.
#[component]
pub fn PhaseCell(
    #[prop(into)] steps: Signal<Vec<TimelineStep>>,
    phase: Phase,
    /// One plain sentence explaining the metric.
    info: &'static str,
    kind: MetricKind,
    #[prop(into)] value: Signal<Option<f64>>,
    /// A second line under the value.
    #[prop(into)]
    detail: Signal<Option<String>>,
    #[prop(into)] running: Signal<bool>,
    #[prop(into)] finished: Signal<bool>,
    /// `view-transition-name` of the value (SPEC §7.3).
    #[prop(optional, into)]
    vt_name: Signal<String>,
) -> impl IntoView {
    let ui = use_ui_state();
    let label = phase_label(phase).unwrap_or_default();
    let (series, icon) = match phase {
        Phase::Download => (Series::Download.class(), icons::arrow_down().into_any()),
        Phase::Upload => (Series::Upload.class(), icons::arrow_up().into_any()),
        Phase::Latency => (Series::Latency.class(), icons::clock().into_any()),
        _ => ("series-none", icons::packets().into_any()),
    };
    let step = Memo::new(move |_| steps.with(|s| s.iter().find(|s| s.phase == phase).copied()));
    let state = Memo::new(move |_| step.get().map_or(StepState::Pending, |s| s.state));
    // The hero shows a running phase's number, so it only lands here when done.
    let shown = Memo::new(move |_| {
        (state.get() != StepState::Active)
            .then(|| value.get())
            .flatten()
            .map(|v| kind.format(Some(v), ui.units.get()))
    });
    view! {
        <Cell step=step class=series icon=icon label=label info=info>
            {move || match shown.get() {
                Some((v, u)) => {
                    view! {
                        <p
                            class="phase-value"
                            style=move || {
                                let n = vt_name.get();
                                (!n.is_empty()).then(|| format!("view-transition-name:{n}"))
                            }
                        >
                            <span class="value">{v}</span>
                            <span class="unit">{u}</span>
                        </p>
                    }
                        .into_any()
                }
                None => {
                    view! {
                        <p class="phase-missing">
                            {move || missing_text(state.get(), running.get(), finished.get())}
                        </p>
                    }
                        .into_any()
                }
            }}
            <p class="phase-detail">
                {move || detail.get().filter(|_| shown.with(Option::is_some)).unwrap_or_default()}
            </p>
        </Cell>
    }
}

/// The two-way stage: both speeds, and the delay while both directions were busy.
#[component]
pub fn TwoWayCell(
    #[prop(into)] steps: Signal<Vec<TimelineStep>>,
    #[prop(into)] down: Signal<Option<f64>>,
    #[prop(into)] up: Signal<Option<f64>>,
    #[prop(into)] latency: Signal<Option<f64>>,
    #[prop(into)] running: Signal<bool>,
    #[prop(into)] finished: Signal<bool>,
) -> impl IntoView {
    let ui = use_ui_state();
    let (phase, label) = TWO_WAY;
    let step = Memo::new(move |_| steps.with(|s| s.iter().find(|s| s.phase == phase).copied()));
    let state = Memo::new(move |_| step.get().map_or(StepState::Pending, |s| s.state));
    let shown = Memo::new(move |_| {
        (state.get() != StepState::Active)
            .then(|| pair_parts(down.get(), up.get(), ui.units.get()))
            .flatten()
    });
    view! {
        <Cell
            step=step
            class="is-two-way"
            icon=icons::arrows_both().into_any()
            label=label
            info=INFO_TWO_WAY
        >
            {move || match shown.get() {
                Some(parts) => {
                    view! { <p class="phase-value phase-pair">{pair_view(parts)}</p> }.into_any()
                }
                None => {
                    view! {
                        <p class="phase-missing">
                            {move || missing_text(state.get(), running.get(), finished.get())}
                        </p>
                    }
                        .into_any()
                }
            }}
            <p class="phase-detail">
                {move || {
                    latency
                        .get()
                        .filter(|_| shown.with(Option::is_some))
                        .map(|ms| {
                            let (v, u) = format_ms(ms);
                            format!("{v} {u} under load")
                        })
                }}
            </p>
        </Cell>
    }
}

/// The frame of a cell: its progress, icon, name and explanation.
#[component]
fn Cell(
    step: Memo<Option<TimelineStep>>,
    class: &'static str,
    icon: AnyView,
    label: &'static str,
    info: &'static str,
    children: Children,
) -> impl IntoView {
    let state = Memo::new(move |_| step.get().map_or(StepState::Pending, |s| s.state));
    view! {
        <li
            class=move || format!("phase-cell {class} {}", state.get().class())
            aria-current=move || (state.get() == StepState::Active).then_some("step")
            data-phase=label
        >
            <span
                class="phase-fill"
                aria-hidden="true"
                style=move || format!("transform:scaleX({:.3})", step.get().map_or(0.0, |s| s.fill))
            ></span>
            <div class="phase-head">
                <span class="phase-icon" aria-hidden="true">{icon}</span>
                <span class="phase-label">{label}</span>
                <InfoTip topic=label text=info/>
            </div>
            {children()}
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::profile::Profile;

    fn states(t: &[TimelineStep]) -> Vec<StepState> {
        t.iter().map(|s| s.state).collect()
    }

    #[test]
    fn idle_profile_marks_missing_phases_skipped() {
        let quick = Profile::quick().steps;
        let t = timeline(&quick, &[], None, 0.0);
        use StepState::*;
        assert_eq!(states(&t), vec![Pending, Pending, Pending, Skipped]);
        assert!(t.iter().all(|s| s.fill == 0.0));
    }

    #[test]
    fn progress_fills_the_active_group() {
        let steps = Profile::quick().steps;
        // quick: latency, latency, download x3, upload x2
        let mut statuses = vec![None; steps.len()];
        statuses[0] = Some(PhaseStatus::Done);
        statuses[1] = Some(PhaseStatus::Done);
        statuses[2] = Some(PhaseStatus::Done);
        let t = timeline(&steps, &statuses, Some(3), 0.5);
        use StepState::*;
        assert_eq!(states(&t), vec![Done, Active, Pending, Skipped]);
        assert_eq!(t[0].fill, 1.0);
        // 1 of 3 download steps done + half of the current one.
        assert!((t[1].fill - 0.5).abs() < 1e-9);
    }

    #[test]
    fn passed_phase_is_complete_even_with_unreported_steps() {
        let steps = Profile::standard().steps;
        // Latency done, two downloads done; the larger downloads were skipped by ramp
        // halting and never reported. Upload (index 11) is running.
        let mut statuses = vec![None; steps.len()];
        for s in statuses.iter_mut().take(5) {
            *s = Some(PhaseStatus::Done);
        }
        let t = timeline(&steps, &statuses, Some(11), 0.0);
        use StepState::*;
        assert_eq!(states(&t), vec![Done, Done, Active, Pending]);
        assert_eq!(t[1].fill, 1.0);
        assert_eq!(t[2].fill, 0.0);
    }

    #[test]
    fn skipped_and_done() {
        let steps = Profile::standard().steps;
        let statuses: Vec<_> = steps
            .iter()
            .map(|s| {
                Some(if s.phase() == Phase::PacketLoss {
                    PhaseStatus::Skipped
                } else {
                    PhaseStatus::Done
                })
            })
            .collect();
        let t = timeline(&steps, &statuses, None, 0.0);
        use StepState::*;
        assert_eq!(states(&t), vec![Done, Done, Done, Skipped]);
    }

    #[test]
    fn missing_values_say_why() {
        use StepState::*;
        assert_eq!(missing_text(Active, true, false), "Measuring");
        assert_eq!(missing_text(Pending, true, false), "Up next");
        assert_eq!(missing_text(Pending, false, false), "Not tested yet");
        assert_eq!(missing_text(Skipped, false, false), "Not in this profile");
        assert_eq!(missing_text(Skipped, false, true), "Unavailable");
    }

    #[test]
    fn two_way_adds_a_fifth_cell() {
        let steps = Profile::quick().with_two_way().steps;
        let t = timeline(&steps, &vec![None; steps.len()], None, 0.0);
        assert_eq!(
            (t.len(), t[4].phase, t[4].label),
            (5, Phase::TwoWay, "Two-way")
        );
        assert_eq!(timeline(&Profile::quick().steps, &[], None, 0.0).len(), 4);
        assert_eq!(phase_label(Phase::TwoWay), Some("Two-way"));
        assert_eq!(phase_label(Phase::Upload), Some("Upload"));
        assert_eq!(phase_label(Phase::Pause), None);
    }
}
