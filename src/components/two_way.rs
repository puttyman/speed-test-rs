//! The two-way stage in the UI: its switch, and texts shared by the pages that show its
//! result.

use leptos::prelude::*;

use super::length_slider::format_length;
use crate::model::units::{Unit, format_rate};

const UNAVAILABLE: &str = "Unavailable";

/// Both speeds in one line: "↓ 340  ↑ 210 Mbps". The unit is named twice when the two
/// differ, and a missing speed is called "Unavailable".
pub fn pair_text(down: Option<f64>, up: Option<f64>, unit: Unit) -> String {
    let rate = |v: Option<f64>| {
        v.filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| format_rate(v, unit))
    };
    match (rate(down), rate(up)) {
        (None, None) => UNAVAILABLE.to_owned(),
        (Some((d, du)), Some((u, uu))) if du == uu => format!("↓ {d}  ↑ {u} {uu}"),
        (d, u) => {
            let text = |v: Option<(String, &str)>| {
                v.map_or_else(|| UNAVAILABLE.to_owned(), |(v, unit)| format!("{v} {unit}"))
            };
            format!("↓ {}  ↑ {}", text(d), text(u))
        }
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
mod tests {
    use super::*;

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
}
