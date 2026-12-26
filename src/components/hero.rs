//! The top of the test page (SPEC §7.4): what is being measured with its live
//! number, or a sentence when a number would say less ("Great for streaming,
//! gaming and calls"), and the page's controls (passed as children).

use leptos::prelude::*;

use super::MetricKind;
use super::motion::CountUp;
use crate::ui_state::use_ui_state;

#[component]
pub fn HeroTop(
    #[prop(into)] title: Signal<String>,
    /// The title is the message: large, without a number.
    #[prop(into)]
    headline: Signal<bool>,
    #[prop(into)] value: Signal<Option<f64>>,
    #[prop(into)] kind: Signal<MetricKind>,
    /// Seconds until a group test starts, instead of the value.
    #[prop(into)]
    countdown: Signal<Option<u32>>,
    /// One line under the number (current step, or the run summary).
    #[prop(into)]
    caption: Signal<String>,
    /// Remaining fraction (`1.0..=0.0`) of a timed step: a countdown ring
    /// before the caption.
    #[prop(into)]
    ring: Signal<Option<f64>>,
    /// Lines under the caption (other devices, saved state).
    #[prop(into)]
    notes: ViewFn,
    children: Children,
) -> impl IntoView {
    let ui = use_ui_state();
    let kind = Memo::new(move |_| kind.get());
    let countdown = Memo::new(move |_| countdown.get());
    let headline = Memo::new(move |_| headline.get());
    view! {
        <div class="hero-top" class:is-headline=move || headline.get()>
            <div class="hero-text">
                <h1 id="hero-title" class="hero-title">{move || title.get()}</h1>
                {move || {
                    if headline.get() {
                        return ().into_any();
                    }
                    if let Some(d) = countdown.get() {
                        return view! {
                            <p class="hero-value" role="timer" aria-live="assertive">
                                // Rebuilt for every digit, so each one animates in.
                                <span class="value countdown-digit" data-digit=d.to_string()>
                                    {d.to_string()}
                                </span>
                            </p>
                        }
                            .into_any();
                    }
                    // One count-up per kind, so a unit change never tweens
                    // across units.
                    let k = kind.get();
                    // A running phase without a value yet shows "···"; never a
                    // placeholder dash, which renders as a solid bar at hero size.
                    let format = move |v: Option<f64>| match v {
                        None => ("···".to_string(), ""),
                        v => k.format(v, ui.units.get()),
                    };
                    view! {
                        <p class="hero-value" class:is-pending=move || value.with(Option::is_none)>
                            <CountUp value=value format=format/>
                        </p>
                    }
                        .into_any()
                }}
                <p class="hero-caption">
                    {move || {
                        ring.get()
                            .map(|f| {
                                let offset = format!("{:.2}", 100.0 * (1.0 - f.clamp(0.0, 1.0)));
                                view! {
                                    <svg class="countdown-ring" viewBox="0 0 20 20" aria-hidden="true">
                                        <circle class="ring-track" cx="10" cy="10" r="8"></circle>
                                        <circle
                                            class="ring-fill"
                                            cx="10"
                                            cy="10"
                                            r="8"
                                            pathLength="100"
                                            stroke-dasharray="100"
                                            stroke-dashoffset=offset
                                        ></circle>
                                    </svg>
                                }
                            })
                    }}
                    <span class="hero-caption-text">{move || caption.get()}</span>
                </p>
                {notes.run()}
            </div>
            <div class="hero-actions">{children()}</div>
        </div>
    }
}
