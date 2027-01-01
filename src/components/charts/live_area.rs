//! Live throughput over time (SPEC §7.3): download and upload areas drawn as
//! samples arrive, with thin ticks where the payload size changes. In a two-way
//! stage both lie over the same time ([`super::sections`]).

use leptos::html;
use leptos::prelude::*;

use super::scale::{
    Linear, area_path, format_bytes, line_path, rate_axis, tick_label, ticks_between,
    ticks_from_zero,
};
use super::sections::{AloneLine, AloneMarks, SECTION_ROW, Section, SectionMarks};
use super::{ChartTooltip, Series, Tip, TipRow, ValuesTable, pointer_xy, use_width};
use crate::model::profile::Direction;
use crate::model::stats;
use crate::model::units::format_rate;
use crate::ui_state::use_ui_state;

/// One live throughput reading, `t_ms` after the run started.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LivePoint {
    pub t_ms: f64,
    pub bps: f64,
    pub direction: Direction,
}

/// The start of a download/upload step with a new payload size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PayloadTick {
    pub t_ms: f64,
    pub bytes: u64,
    pub direction: Direction,
}

/// The two-way stage of the run on the graph, and the speed of each direction alone (where
/// the two can be compared).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TwoWayOverlay {
    pub start_ms: f64,
    pub end_ms: f64,
    pub alone_down: Option<f64>,
    pub alone_up: Option<f64>,
}

const HEIGHT: f64 = 220.0;
const M_LEFT: f64 = 44.0;
const M_RIGHT: f64 = 12.0;
const M_TOP: f64 = 22.0;
const M_BOTTOM: f64 = 26.0;
/// A gap longer than this starts a new segment; with points further apart, a gap of
/// [`SEGMENT_GAP_STEPS`] times their usual distance.
const SEGMENT_GAP_MS: f64 = 1500.0;
const SEGMENT_GAP_STEPS: f64 = 2.5;

fn series_of(d: Direction) -> Series {
    match d {
        Direction::Download => Series::Download,
        Direction::Upload => Series::Upload,
    }
}

/// The longest gap inside a line. Long runs are stored with fewer points per second, so it
/// follows their usual distance: the lower quartile, which real gaps hardly change even when
/// there are few points.
fn gap_limit(points: &[LivePoint]) -> f64 {
    let gaps: Vec<f64> = [Direction::Download, Direction::Upload]
        .into_iter()
        .flat_map(|d| {
            let times: Vec<f64> = points
                .iter()
                .filter(|p| p.direction == d)
                .map(|p| p.t_ms)
                .collect();
            times.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>()
        })
        .collect();
    stats::percentile(&gaps, 0.25).map_or(SEGMENT_GAP_MS, |usual| {
        SEGMENT_GAP_MS.max(usual * SEGMENT_GAP_STEPS)
    })
}

/// Splits points into same-direction runs without long gaps. From `two_way_start` on, the
/// points of both directions alternate: each direction continues its own line.
pub fn segments(
    points: &[LivePoint],
    two_way_start: Option<f64>,
) -> Vec<(Direction, Vec<LivePoint>)> {
    let limit = gap_limit(points);
    let in_stage = |p: &LivePoint| two_way_start.is_some_and(|s| p.t_ms >= s);
    let mut out: Vec<(Direction, Vec<LivePoint>)> = Vec::new();
    for p in points {
        let both = in_stage(p);
        let open = out
            .iter_mut()
            .rev()
            .take(if both { usize::MAX } else { 1 })
            .find(|(d, _)| *d == p.direction)
            .map(|(_, seg)| seg)
            .filter(|seg| {
                seg.last()
                    .is_some_and(|l| in_stage(l) == both && p.t_ms - l.t_ms <= limit)
            });
        match open {
            Some(seg) => seg.push(*p),
            None => out.push((p.direction, vec![*p])),
        }
    }
    out
}

/// The points to read out at `t_ms`: the nearest one, or one of each direction in the
/// two-way stage (download first).
pub fn hover_points(
    points: &[LivePoint],
    t_ms: f64,
    two_way: Option<&TwoWayOverlay>,
) -> Vec<LivePoint> {
    let Some(i) = nearest(points, t_ms) else {
        return Vec::new();
    };
    let Some(stage) = two_way.filter(|o| points[i].t_ms >= o.start_ms) else {
        return vec![points[i]];
    };
    let from = points.partition_point(|p| p.t_ms < stage.start_ms);
    [Direction::Download, Direction::Upload]
        .into_iter()
        .filter_map(|d| {
            points[from..]
                .iter()
                .filter(|p| p.direction == d)
                .min_by(|a, b| (a.t_ms - t_ms).abs().total_cmp(&(b.t_ms - t_ms).abs()))
                .copied()
        })
        .collect()
}

/// The named parts of a run with a two-way stage.
pub fn sections(points: &[LivePoint], two_way: &TwoWayOverlay) -> Vec<Section> {
    let one_way = [
        ("Download", Direction::Download),
        ("Upload", Direction::Upload),
    ]
    .into_iter()
    .filter_map(|(label, d)| {
        let mut times = points
            .iter()
            .filter(|p| p.direction == d && p.t_ms < two_way.start_ms)
            .map(|p| p.t_ms);
        let first = times.next()?;
        Some(Section {
            label,
            start_ms: first,
            end_ms: times.next_back().unwrap_or(first),
            shaded: false,
            alone: Vec::new(),
        })
    });
    let (down, up) = (two_way.alone_down, two_way.alone_up);
    let higher = down.into_iter().chain(up).fold(0.0, f64::max);
    let mut alone: Vec<AloneLine> = [(Series::Download, down), (Series::Upload, up)]
        .into_iter()
        .filter_map(|(series, bps)| {
            bps.map(|bps| AloneLine {
                series: Some(series),
                bps,
                above: bps >= higher,
            })
        })
        .collect();
    if let [a, b] = &mut alone[..]
        && a.above
    {
        // Two equal speeds: one text on each side.
        b.above = false;
    }
    one_way
        .chain(std::iter::once(Section {
            label: "Two-way",
            start_ms: two_way.start_ms,
            end_ms: two_way.end_ms,
            shaded: true,
            alone,
        }))
        .collect()
}

/// Thins a segment to at most `max` points by averaging consecutive runs of
/// points (long timed tests produce thousands of readings; the path only needs
/// about one point per two pixels).
pub fn thin(seg: &[LivePoint], max: usize) -> Vec<LivePoint> {
    let max = max.max(2);
    if seg.len() <= max {
        return seg.to_vec();
    }
    let chunk = seg.len().div_ceil(max);
    seg.chunks(chunk)
        .map(|c| {
            let n = c.len() as f64;
            LivePoint {
                t_ms: c.iter().map(|p| p.t_ms).sum::<f64>() / n,
                bps: c.iter().map(|p| p.bps).sum::<f64>() / n,
                direction: c[0].direction,
            }
        })
        .collect()
}

/// Index of the point closest in time to `t_ms` (points sorted by time).
pub fn nearest(points: &[LivePoint], t_ms: f64) -> Option<usize> {
    if points.is_empty() {
        return None;
    }
    let i = points.partition_point(|p| p.t_ms < t_ms);
    if i == 0 {
        return Some(0);
    }
    if i >= points.len() {
        return Some(points.len() - 1);
    }
    let (a, b) = (points[i - 1].t_ms, points[i].t_ms);
    Some(if t_ms - a <= b - t_ms { i - 1 } else { i })
}

#[component]
pub fn LiveArea(
    #[prop(into)] points: Signal<Vec<LivePoint>>,
    #[prop(into)] ticks: Signal<Vec<PayloadTick>>,
    /// Shown instead of the plot while there are no points.
    #[prop(into)]
    empty_text: Signal<String>,
    /// The two-way stage, if the run had one.
    #[prop(optional, into)]
    two_way: Signal<Option<TwoWayOverlay>>,
) -> impl IntoView {
    let ui = use_ui_state();
    let node = NodeRef::<html::Div>::new();
    let width = use_width(node, 640.0);
    let (tip, set_tip) = signal(None::<Tip>);
    // Only once the stage has readings: one that failed at once isn't on the graph.
    let two_way = Memo::new(move |_| {
        two_way
            .get()
            .filter(|o| points.with(|pts| pts.last().is_some_and(|last| last.t_ms > o.start_ms)))
    });

    // Scales, recomputed when data, width or units change.
    let geo = Memo::new(move |_| {
        let w = width.get().max(200.0);
        let unit = ui.units.get();
        points.with(|pts| {
            let stage = two_way.get();
            let max_bps = pts
                .iter()
                .map(|p| p.bps)
                .chain(stage.and_then(|o| o.alone_down))
                .chain(stage.and_then(|o| o.alone_up))
                .fold(0.0, f64::max);
            let (per, unit_label) = rate_axis(max_bps, unit);
            let yt = ticks_from_zero(max_bps / per, 4);
            let ymax = *yt.last().unwrap_or(&1.0);
            let t_end = pts
                .last()
                .map_or(0.0, |p| p.t_ms)
                .max(stage.map_or(0.0, |o| o.end_ms))
                .max(4000.0);
            let top = M_TOP + if stage.is_some() { SECTION_ROW } else { 0.0 };
            Geo {
                w,
                x: Linear::new((0.0, t_end), (M_LEFT, w - M_RIGHT)),
                y: Linear::new((0.0, ymax * per), (HEIGHT - M_BOTTOM, top)),
                top,
                per,
                y_ticks: yt.iter().map(|v| (v * per, tick_label(*v))).collect(),
                unit_label,
                t_end,
            }
        })
    });

    let paths = Memo::new(move |_| {
        let g = geo.get();
        points.with(|pts| {
            // Points per segment, in proportion to its share of the time axis.
            let per_ms = ((g.w - M_LEFT - M_RIGHT) / 2.0) / g.t_end.max(1.0);
            segments(pts, two_way.get().map(|o| o.start_ms))
                .into_iter()
                .map(|(d, seg)| {
                    let span = seg.last().map_or(0.0, |l| l.t_ms) - seg[0].t_ms;
                    let seg = thin(&seg, (span * per_ms).ceil() as usize + 2);
                    let xy: Vec<(f64, f64)> = seg
                        .iter()
                        .map(|p| (g.x.map(p.t_ms), g.y.map(p.bps)))
                        .collect();
                    let lone = (xy.len() == 1).then(|| xy[0]);
                    (
                        series_of(d),
                        area_path(&xy, g.y.map(0.0)),
                        line_path(&xy),
                        lone,
                    )
                })
                .collect::<Vec<_>>()
        })
    });

    let on_move = move |ev: leptos::ev::PointerEvent| {
        let Some((px, _)) = pointer_xy(&ev) else {
            return;
        };
        let g = geo.get_untracked();
        let t = g.x.invert(px);
        let unit = ui.units.get_untracked();
        let found =
            points.with_untracked(|pts| hover_points(pts, t, two_way.get_untracked().as_ref()));
        set_tip.set(found.first().map(|first| {
            let top = found.iter().map(|p| p.bps).fold(0.0, f64::max);
            Tip {
                x: g.x.map(first.t_ms),
                y: g.y.map(top).min(HEIGHT - M_BOTTOM - 40.0),
                title: format!("{:.1} s", first.t_ms / 1000.0),
                rows: found
                    .iter()
                    .map(|p| {
                        let (v, u) = format_rate(p.bps, unit);
                        TipRow {
                            series: Some(series_of(p.direction)),
                            value: format!("{v} {u}"),
                            label: series_of(p.direction).label().into(),
                        }
                    })
                    .collect(),
            }
        }));
    };

    let table_rows = Signal::derive(move || {
        let unit = ui.units.get();
        points.with(|pts| {
            // About one row per second (fewer for long runs: at most ~120).
            let every = pts.last().map_or(1000.0, |l| (l.t_ms / 120.0).max(1000.0));
            let stage = two_way.get();
            let mut rows = Vec::new();
            // The next row's time for each direction. They only differ in the two-way stage.
            let mut next = [0.0; 2];
            for p in pts {
                let own = usize::from(p.direction == Direction::Upload);
                if p.t_ms >= next[own] {
                    let (v, u) = format_rate(p.bps, unit);
                    rows.push(vec![
                        format!("{:.1} s", p.t_ms / 1000.0),
                        series_of(p.direction).label().to_string(),
                        format!("{v} {u}"),
                    ]);
                    if stage.is_some_and(|o| p.t_ms >= o.start_ms) {
                        next[own] = p.t_ms + every;
                    } else {
                        next = [p.t_ms + every; 2];
                    }
                }
            }
            rows
        })
    });

    let has_points = move || points.with(|p| !p.is_empty());

    view! {
        <div class="live-chart">
            <div class="chart-head">
                <h3 class="chart-title">"Throughput"</h3>
                <ul class="legend" aria-label="Legend">
                    <li>
                        <span class="line-key series-download"></span>
                        "Download"
                    </li>
                    <li>
                        <span class="line-key series-upload"></span>
                        "Upload"
                    </li>
                </ul>
            </div>
            <div class="chart-wrap" node_ref=node>
                <svg
                    class="chart-svg"
                    width=move || geo.with(|g| g.w)
                    height=HEIGHT
                    viewBox=move || geo.with(|g| format!("0 0 {} {}", g.w, HEIGHT))
                    role="img"
                    aria-label="Throughput over time"
                    on:pointermove=on_move
                    on:pointerleave=move |_| set_tip.set(None)
                >
                    // The two-way stage, behind everything else
                    {move || {
                        two_way
                            .get()
                            .map(|o| {
                                let g = geo.get();
                                let sections = points.with(|pts| sections(pts, &o));
                                view! {
                                    <SectionMarks
                                        sections=sections
                                        x=g.x
                                        top=g.top
                                        bottom=HEIGHT - M_BOTTOM
                                        label_y=M_TOP - 10.0
                                    />
                                }
                            })
                    }}
                    // Grid and y labels
                    {move || {
                        let g = geo.get();
                        g.y_ticks
                            .iter()
                            .map(|(v, label)| {
                                let y = g.y.map(*v);
                                view! {
                                    <line class="grid" x1=M_LEFT x2=g.w - M_RIGHT y1=y y2=y></line>
                                    <text class="axis-label" x=M_LEFT - 8.0 y=y + 4.0 text-anchor="end">
                                        {label.clone()}
                                    </text>
                                }
                            })
                            .collect_view()
                    }}
                    <text class="axis-unit" x=M_LEFT - 8.0 y=move || geo.with(|g| g.top - 10.0) text-anchor="end">
                        {move || geo.with(|g| g.unit_label)}
                    </text>
                    // x labels (seconds)
                    {move || {
                        let g = geo.get();
                        let target = ((g.w - M_LEFT) / 90.0).clamp(2.0, 8.0) as usize;
                        ticks_between(0.0, g.t_end / 1000.0, target)
                            .into_iter()
                            .map(|s| {
                                let x = g.x.map(s * 1000.0);
                                view! {
                                    <text class="axis-label" x=x y=HEIGHT - 6.0 text-anchor="middle">
                                        {format!("{} s", tick_label(s))}
                                    </text>
                                }
                            })
                            .collect_view()
                    }}
                    // Payload-size ticks
                    {move || {
                        let g = geo.get();
                        let mut last_label = f64::NEG_INFINITY;
                        ticks
                            .get()
                            .into_iter()
                            .map(|t| {
                                let x = g.x.map(t.t_ms);
                                let show = x - last_label >= 52.0 && x <= g.w - M_RIGHT - 20.0;
                                if show {
                                    last_label = x;
                                }
                                view! {
                                    <line class="payload-tick" x1=x x2=x y1=g.top y2=HEIGHT - M_BOTTOM></line>
                                    {show
                                        .then(|| {
                                            view! {
                                                <text class="tick-label" x=x + 4.0 y=g.top - 10.0>
                                                    {format_bytes(t.bytes)}
                                                </text>
                                            }
                                        })}
                                }
                            })
                            .collect_view()
                    }}
                    // Series
                    {move || {
                        paths
                            .get()
                            .into_iter()
                            .map(|(s, area, line, lone)| {
                                view! {
                                    <g class=s.class()>
                                        <path class="area" d=area></path>
                                        <path class="line" d=line></path>
                                        // A single reading can't draw a line: show it as a dot.
                                        {lone
                                            .map(|(x, y)| {
                                                view! { <circle class="point" cx=x cy=y r=3></circle> }
                                            })}
                                    </g>
                                }
                            })
                            .collect_view()
                    }}
                    <line
                        class="baseline"
                        x1=M_LEFT
                        x2=move || geo.with(|g| g.w - M_RIGHT)
                        y1=HEIGHT - M_BOTTOM
                        y2=HEIGHT - M_BOTTOM
                    ></line>
                    // The speeds alone, in front of the lines
                    {move || {
                        two_way
                            .get()
                            .map(|o| {
                                let g = geo.get();
                                let sections = points.with(|pts| sections(pts, &o));
                                view! { <AloneMarks sections=sections x=g.x y=g.y per=g.per/> }
                            })
                    }}
                    // Crosshair
                    {move || {
                        tip.get()
                            .map(|t| {
                                view! {
                                    <line class="crosshair" x1=t.x x2=t.x y1=geo.with(|g| g.top) y2=HEIGHT - M_BOTTOM></line>
                                }
                            })
                    }}
                </svg>
                <Show when=move || !has_points()>
                    <p class="chart-empty">{move || empty_text.get()}</p>
                </Show>
                <ChartTooltip tip=tip width=width/>
            </div>
            <ValuesTable
                summary="Throughput values"
                headers=vec!["Time", "Direction", "Speed"].into_iter().map(String::from).collect()
                rows=table_rows
            />
        </div>
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Geo {
    w: f64,
    x: Linear,
    y: Linear,
    y_ticks: Vec<(f64, String)>,
    unit_label: &'static str,
    /// bps per unit of the y axis.
    per: f64,
    t_end: f64,
    /// Upper edge of the plot.
    top: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(t: f64, d: Direction) -> LivePoint {
        LivePoint {
            t_ms: t,
            bps: 1e6,
            direction: d,
        }
    }

    #[test]
    fn splits_segments() {
        use Direction::*;
        let pts = [
            p(0.0, Download),
            p(100.0, Download),
            p(200.0, Upload),
            p(300.0, Upload),
            p(5000.0, Upload),
            p(5100.0, Download),
        ];
        let segs = segments(&pts, None);
        let shape: Vec<(Direction, usize)> = segs.iter().map(|(d, s)| (*d, s.len())).collect();
        assert_eq!(
            shape,
            vec![(Download, 2), (Upload, 2), (Upload, 1), (Download, 1)]
        );
        assert!(segments(&[], None).is_empty());
    }

    #[test]
    fn thins_long_segments() {
        let pts: Vec<_> = (0..3000)
            .map(|i| LivePoint {
                t_ms: f64::from(i) * 100.0,
                bps: if i % 2 == 0 { 1e6 } else { 3e6 },
                direction: Direction::Upload,
            })
            .collect();
        let t = thin(&pts, 300);
        assert_eq!(t.len(), 300);
        assert!(t.iter().all(|p| (p.bps - 2e6).abs() < 1.0));
        assert_eq!(thin(&pts[..10], 300).len(), 10);
    }

    #[test]
    fn finds_nearest() {
        let pts: Vec<_> = [0.0, 100.0, 200.0]
            .iter()
            .map(|&t| p(t, Direction::Download))
            .collect();
        assert_eq!(nearest(&pts, -5.0), Some(0));
        assert_eq!(nearest(&pts, 40.0), Some(0));
        assert_eq!(nearest(&pts, 60.0), Some(1));
        assert_eq!(nearest(&pts, 500.0), Some(2));
        assert_eq!(nearest(&[], 1.0), None);
    }

    /// 2 s down, 2 s up, then 2 s of both, a point every 250 ms.
    fn two_way_run() -> Vec<LivePoint> {
        let at = |from: u32, d| (0..8).map(move |i| p(f64::from(from + i * 250), d));
        let mut v: Vec<_> = at(0, Direction::Download)
            .chain(at(2000, Direction::Upload))
            .chain(at(4000, Direction::Download))
            .chain(at(4000, Direction::Upload))
            .collect();
        v.sort_by(|a, b| a.t_ms.total_cmp(&b.t_ms));
        v
    }

    fn over() -> TwoWayOverlay {
        TwoWayOverlay {
            start_ms: 4000.0,
            end_ms: 5750.0,
            alone_down: Some(600e6),
            alone_up: Some(520e6),
        }
    }

    #[test]
    fn two_way_lines_lie_over_each_other() {
        use Direction::*;
        let shape: Vec<_> = segments(&two_way_run(), Some(4000.0))
            .iter()
            .map(|(d, s)| (*d, s.len()))
            .collect();
        // The upload line is cut at the start of the stage, although only 250 ms lie between.
        assert_eq!(
            shape,
            [(Download, 8), (Upload, 8), (Download, 8), (Upload, 8)]
        );
    }

    #[test]
    fn gaps_follow_the_spacing_of_long_runs() {
        // 5 min each way plus two-way: 600 points over 15 min lie 1.52 s apart.
        let long: Vec<_> = (0..200)
            .map(|i| p(f64::from(i) * 1520.0, Direction::Download))
            .collect();
        assert_eq!(segments(&long, None).len(), 1);
    }

    #[test]
    fn hover_shows_both_directions_in_the_stage() {
        let dirs = |t| {
            hover_points(&two_way_run(), t, Some(&over()))
                .iter()
                .map(|p| p.direction)
                .collect::<Vec<_>>()
        };
        assert_eq!(dirs(4600.0), [Direction::Download, Direction::Upload]);
        assert_eq!(dirs(500.0), [Direction::Download]);
        assert_eq!(hover_points(&two_way_run(), 4600.0, None).len(), 1);
    }

    #[test]
    fn sections_and_alone_lines() {
        let s = sections(&two_way_run(), &over());
        let spans: Vec<_> = s
            .iter()
            .map(|s| (s.label, s.start_ms, s.end_ms, s.shaded))
            .collect();
        assert_eq!(
            spans,
            [
                ("Download", 0.0, 1750.0, false),
                ("Upload", 2000.0, 3750.0, false),
                ("Two-way", 4000.0, 5750.0, true)
            ]
        );
        // The higher speed has its text above the line, the lower one below, so they never
        // collide.
        let alone: Vec<_> = s[2].alone.iter().map(|a| (a.bps, a.above)).collect();
        assert_eq!(alone, [(600e6, true), (520e6, false)]);
    }
}
