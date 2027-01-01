//! Parts of a throughput graph with a two-way stage: each part's name, the shaded stage, and
//! dashed lines at the speeds each direction reached alone.

use leptos::prelude::*;

use super::Series;
use super::scale::Linear;
use crate::model::units::sig3;

/// Extra room above the plot for the names.
pub const SECTION_ROW: f64 = 16.0;
/// Average width of a character of the names (px), to leave out names that don't fit.
const CHAR_PX: f64 = 6.2;

/// A dashed line at the speed one direction reached alone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AloneLine {
    /// `None` in group charts: a neutral line for all devices together.
    pub series: Option<Series>,
    pub bps: f64,
    /// The text goes above the line, else below it.
    pub above: bool,
}

/// A named part of the time axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub label: &'static str,
    pub start_ms: f64,
    pub end_ms: f64,
    pub shaded: bool,
    pub alone: Vec<AloneLine>,
}

/// The shade, edge and name of each of `sections`, behind a plot between `top` and `bottom`.
/// `label_y` is the baseline of the names.
#[component]
pub fn SectionMarks(
    sections: Vec<Section>,
    x: Linear,
    top: f64,
    bottom: f64,
    label_y: f64,
) -> impl IntoView {
    sections
        .into_iter()
        .map(|s| {
            let (x1, x2) = (x.map(s.start_ms), x.map(s.end_ms));
            let fits = s.shaded || s.label.len() as f64 * CHAR_PX <= x2 - x1;
            view! {
                <g class="section" class:is-shaded=s.shaded>
                    {s
                        .shaded
                        .then(|| {
                            view! {
                                <rect
                                    class="section-shade"
                                    x=x1
                                    y=top
                                    width=(x2 - x1).max(0.0)
                                    height=bottom - top
                                ></rect>
                            }
                        })}
                    <line class="section-edge" x1=x1 x2=x1 y1=top y2=bottom></line>
                    {fits
                        .then(|| {
                            view! {
                                <text
                                    class="section-label"
                                    x=(x1 + x2) / 2.0
                                    y=label_y
                                    text-anchor="middle"
                                >
                                    {s.label}
                                </text>
                            }
                        })}
                </g>
            }
        })
        .collect_view()
}

/// The dashed lines of `sections`, in front of the plot so that their text stays readable.
/// `per` is bps per unit of the y axis.
#[component]
pub fn AloneMarks(sections: Vec<Section>, x: Linear, y: Linear, per: f64) -> impl IntoView {
    sections
        .into_iter()
        .flat_map(|s| {
            let (x1, x2) = (x.map(s.start_ms), x.map(s.end_ms));
            s.alone.into_iter().map(move |a| (x1, x2, a))
        })
        .map(|(x1, x2, a)| {
            let ly = y.map(a.bps);
            view! {
                <g class=a.series.map_or("", Series::class)>
                    <line class="alone-line" x1=x1 x2=x2 y1=ly y2=ly></line>
                    <text
                        class="alone-label"
                        x=x2 - 4.0
                        y=if a.above { ly - 5.0 } else { ly + 14.0 }
                        text-anchor="end"
                    >
                        {format!("{} alone", sig3(a.bps / per))}
                    </text>
                </g>
            }
        })
        .collect_view()
}
