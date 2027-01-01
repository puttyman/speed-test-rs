//! The two-way stage in the UI: texts shared by the pages that show its result.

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
}
