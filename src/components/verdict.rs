//! Plain sentences about results (SPEC §7.4): the headline of a finished run,
//! how it compares with earlier runs, why each quality class was given, and
//! what a group test showed.

use super::quality_card::class_label;
use crate::model::history::LabelSummary;
use crate::model::result::{GroupResult, Summary};
use crate::model::scores::{Classification, Scores};
use crate::model::units::{Unit, format_ms, format_percent, format_rate};

/// Bandwidth a 4K video stream is planned with.
const UHD_STREAM_BPS: f64 = 25e6;
/// Differences below this count as "about the same".
const SAME_RATIO: f64 = 0.05;
/// A group shared evenly when its fastest device got less than this times its slowest.
const EVEN_RATIO: f64 = 1.5;

/// `"A"`, `"A and B"`, `"A, B and C"`.
pub fn join_names<S: AsRef<str>>(names: &[S]) -> String {
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => (*one).to_string(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// `"640 Mbps"`.
pub fn rate_text(bps: f64, unit: Unit) -> String {
    let (v, u) = format_rate(bps, unit);
    format!("{v} {u}")
}

fn ms_text(ms: f64) -> String {
    let (v, u) = format_ms(ms);
    format!("{v} {u}")
}

/// `"Great for streaming, gaming and calls"`, or per class when they differ;
/// `None` for a run without scores.
pub fn headline(scores: &Scores) -> Option<String> {
    let uses = [
        (scores.streaming, "streaming"),
        (scores.gaming, "gaming"),
        (scores.rtc, "calls"),
    ];
    let parts: Vec<String> = Classification::ALL
        .iter()
        .rev()
        .filter_map(|class| {
            let names: Vec<&str> = uses
                .iter()
                .filter(|(s, _)| s.is_some_and(|s| s.class == *class))
                .map(|(_, n)| *n)
                .collect();
            (!names.is_empty()).then(|| {
                let c = class_label(*class).to_lowercase();
                format!("{c} for {}", join_names(&names))
            })
        })
        .collect();
    let text = parts.join(", ");
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect::<String>())
}

/// What the label's earlier runs were like.
pub fn earlier_text(earlier: &LabelSummary, unit: Unit) -> Option<String> {
    let down = rate_text(earlier.median_download_bps?, unit);
    let up = rate_text(earlier.median_upload_bps?, unit);
    Some(if earlier.runs <= 1 {
        format!("Last time: {down} down, {up} up.")
    } else {
        format!("Usually {down} down and {up} up with this label.")
    })
}

/// A finished download against the label's earlier runs.
pub fn compared_text(download_bps: f64, earlier: &LabelSummary) -> Option<String> {
    let before = earlier.median_download_bps.filter(|b| *b > 0.0)?;
    let than = if earlier.runs <= 1 {
        "last time"
    } else {
        "usual"
    };
    let change = download_bps / before - 1.0;
    if !change.is_finite() {
        return None;
    }
    Some(if change.abs() < SAME_RATIO {
        format!("About as fast as {than}.")
    } else if change >= 1.0 {
        format!("{:.1}× as fast as {than}.", change + 1.0)
    } else {
        let word = if change > 0.0 { "faster" } else { "slower" };
        format!("{:.0}% {word} than {than}.", change.abs() * 100.0)
    })
}

/// What was measured behind each class: streaming, gaming, calls.
pub fn quality_reasons(s: &Summary) -> [Option<String>; 3] {
    let streaming = s
        .download_bps
        .map(|d| match (d / UHD_STREAM_BPS).floor() as u64 {
            0 => "Too slow for a 4K stream, which takes 25 Mbps".to_string(),
            1 => "Room for one 4K stream at 25 Mbps".to_string(),
            n => format!("Room for {n} 4K streams at 25 Mbps each"),
        });
    let loaded = [s.down_loaded_latency_ms, s.up_loaded_latency_ms]
        .into_iter()
        .flatten()
        .reduce(f64::max);
    let gaming = s.latency_ms.map(|idle| match loaded {
        Some(l) => format!("{} idle, {} under load", ms_text(idle), ms_text(l)),
        None => format!("{} idle", ms_text(idle)),
    });
    let calls = s.jitter_ms.map(|j| match s.packet_loss_ratio {
        Some(l) => {
            let (v, u) = format_percent(l);
            format!("{v}{u} loss, {} jitter", ms_text(j))
        }
        None => format!("{} jitter", ms_text(j)),
    });
    [streaming, gaming, calls]
}

/// The headline of a group result: evenly shared, or who got how much more.
pub fn group_headline(result: &GroupResult) -> String {
    let mut rates: Vec<(&str, f64)> = result
        .members
        .iter()
        .filter(|m| !m.incomplete)
        .filter_map(|m| Some((m.device_name.as_str(), m.download_bps?)))
        .filter(|(_, r)| *r > 0.0)
        .collect();
    rates.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (Some(hi), Some(lo)) = (rates.first(), rates.last()) else {
        return "Tested together".into();
    };
    if rates.len() < 2 {
        return "Only one device finished".into();
    }
    // Not Jain's index: the more devices there are, the less one slow device moves it.
    let x = hi.1 / lo.1;
    if x < EVEN_RATIO {
        return format!("Shared evenly between {} devices", rates.len());
    }
    let x = if x < 3.0 {
        format!("{x:.1}")
    } else {
        format!("{x:.0}")
    };
    format!("{} got {x}× the speed of {}", hi.0, lo.0)
}

/// Totals of a group result, and what an even split would have been.
pub fn group_caption(result: &GroupResult, unit: Unit) -> String {
    let n = result.members.iter().filter(|m| !m.incomplete).count();
    let mut parts = Vec::new();
    match (result.aggregate_download_bps, result.aggregate_upload_bps) {
        (Some(d), Some(u)) => parts.push(format!(
            "{} down and {} up in total.",
            rate_text(d, unit),
            rate_text(u, unit)
        )),
        (Some(d), None) => parts.push(format!("{} down in total.", rate_text(d, unit))),
        _ => {}
    }
    if let Some(d) = result.aggregate_download_bps.filter(|_| n > 1) {
        parts.push(format!(
            "An even split would be {} down each.",
            rate_text(d / n as f64, unit)
        ));
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::result::GroupMember;
    use crate::model::scores::Score;

    fn scores(a: Classification, b: Classification, c: Classification) -> Scores {
        let s = |class| Some(Score { points: 0, class });
        Scores {
            streaming: s(a),
            gaming: s(b),
            rtc: s(c),
        }
    }

    #[test]
    fn names() {
        assert_eq!(join_names::<&str>(&[]), "");
        assert_eq!(join_names(&["A"]), "A");
        assert_eq!(join_names(&["A", "B"]), "A and B");
        assert_eq!(join_names(&["A", "B", "C"]), "A, B and C");
    }

    #[test]
    fn headlines() {
        use Classification::*;
        let text = |a, b, c| headline(&scores(a, b, c)).unwrap();
        assert_eq!(
            text(Great, Great, Great),
            "Great for streaming, gaming and calls"
        );
        assert_eq!(
            text(Average, Great, Average),
            "Great for gaming, average for streaming and calls"
        );
        assert_eq!(
            text(Good, Bad, Poor),
            "Good for streaming, poor for calls, bad for gaming"
        );
        assert_eq!(
            headline(&Scores {
                streaming: None,
                gaming: None,
                rtc: None
            }),
            None
        );
    }

    fn earlier(runs: u32, down: f64) -> LabelSummary {
        LabelSummary {
            label: "Kitchen".into(),
            runs,
            last_used: String::new(),
            median_download_bps: Some(down),
            median_upload_bps: Some(598e6),
            median_latency_ms: None,
        }
    }

    #[test]
    fn comparisons_with_earlier_runs() {
        assert_eq!(
            earlier_text(&earlier(1, 640e6), Unit::Mbps).unwrap(),
            "Last time: 640 Mbps down, 598 Mbps up."
        );
        assert_eq!(
            earlier_text(&earlier(4, 640e6), Unit::Mbps).unwrap(),
            "Usually 640 Mbps down and 598 Mbps up with this label."
        );
        let text = |now, runs| compared_text(now, &earlier(runs, 640e6)).unwrap();
        assert_eq!(text(800e6, 5), "25% faster than usual.");
        assert_eq!(text(320e6, 1), "50% slower than last time.");
        assert_eq!(text(650e6, 5), "About as fast as usual.");
        assert_eq!(text(1600e6, 5), "2.5× as fast as usual.");
        assert_eq!(compared_text(1e6, &earlier(3, 0.0)), None);
    }

    #[test]
    fn reasons_come_from_the_measurements() {
        let s = Summary {
            download_bps: Some(930e6),
            latency_ms: Some(1.0),
            jitter_ms: Some(0.5),
            down_loaded_latency_ms: Some(4.0),
            up_loaded_latency_ms: Some(6.0),
            packet_loss_ratio: Some(0.0),
            ..Default::default()
        };
        let [a, b, c] = quality_reasons(&s).map(Option::unwrap);
        assert_eq!(a, "Room for 37 4K streams at 25 Mbps each");
        assert!(b.contains(" ms idle, 6") && b.ends_with("under load"));
        assert!(c.contains("loss") && c.contains("jitter"));
        let slow = Summary {
            download_bps: Some(10e6),
            ..Default::default()
        };
        assert!(quality_reasons(&slow)[0].as_ref().unwrap().contains("slow"));
        assert_eq!(quality_reasons(&slow)[1], None);
    }

    fn member(name: &str, down: Option<f64>) -> GroupMember {
        GroupMember {
            session: uuid::Uuid::nil(),
            device_name: name.into(),
            device_kind: Default::default(),
            label: None,
            download_bps: down,
            upload_bps: down,
            download_share: None,
            upload_share: None,
            down_loaded_latency_ms: None,
            up_loaded_latency_ms: None,
            incomplete: down.is_none(),
            download_peak_bps: None,
            upload_peak_bps: None,
            two_way_download_bps: None,
            two_way_upload_bps: None,
            two_way_latency_ms: None,
            series: Vec::new(),
        }
    }

    fn group(members: Vec<GroupMember>, fairness: f64, total: Option<f64>) -> GroupResult {
        GroupResult {
            group_id: uuid::Uuid::nil(),
            created_at: String::new(),
            window_ms: 20_000,
            members,
            aggregate_download_bps: total,
            aggregate_upload_bps: total.map(|t| t - 100e6),
            fairness_download: Some(fairness),
            fairness_upload: None,
            server_link_bps: None,
            bottleneck_warning: false,
            aggregate_two_way_download_bps: None,
            aggregate_two_way_upload_bps: None,
            two_way: None,
        }
    }

    #[test]
    fn group_texts() {
        let mac = |bps| member("Mac", Some(bps));
        let even = group(
            vec![mac(450e6), member("Phone", Some(450e6))],
            1.0,
            Some(900e6),
        );
        assert_eq!(group_headline(&even), "Shared evenly between 2 devices");
        assert_eq!(
            group_caption(&even, Unit::Mbps),
            "900 Mbps down and 800 Mbps up in total. An even split would be 450 Mbps down each."
        );
        let uneven = vec![member("iPad", Some(100e6)), mac(800e6), member("TV", None)];
        assert_eq!(
            group_headline(&group(uneven, 0.6, None)),
            "Mac got 8× the speed of iPad"
        );
        // One slow device among five: Jain's index is still 0.91.
        let mut five = vec![member("iPad", Some(15e6))];
        five.extend(vec![mac(45e6); 4]);
        assert_eq!(
            group_headline(&group(five, 0.91, None)),
            "Mac got 3× the speed of iPad"
        );
        let one = group(vec![mac(1e6), member("TV", None)], 1.0, None);
        assert_eq!(group_headline(&one), "Only one device finished");
    }
}
