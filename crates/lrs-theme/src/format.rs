//! Sensor values as readable text.

use lrs_sensors::{Kind, Value};

const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
pub(crate) const MISSING: &str = "--";

pub fn value(kind: Kind, value: Option<&Value>) -> String {
    match value {
        None => MISSING.into(),
        Some(Value::Text(text)) => text.clone(),
        Some(Value::Series(series)) => series.iter().map(|&level| bar(level)).collect(),
        Some(&Value::Number(number)) => number_for(kind, number),
    }
}

fn number_for(kind: Kind, number: f64) -> String {
    let unit = kind.unit();
    match kind {
        Kind::Load | Kind::Ratio | Kind::Power | Kind::Latency => {
            format!("{} {unit}", fixed(number, 1))
        }
        Kind::Clock if number >= 1000.0 => format!("{:.2} GHz", number / 1000.0),
        Kind::Temperature | Kind::Clock | Kind::TransferRate | Kind::Fan => {
            format!("{number:.0} {unit}")
        }
        Kind::Data | Kind::Throughput => bytes(number, unit),
        Kind::Duration => duration(number),
        Kind::Count => format!("{number:.0}"),
        // `Kind` is non-exhaustive.
        _ => number.to_string(),
    }
}

/// Rounds ties away from zero; `format!` rounds them to even, which looks wrong here.
pub(crate) fn fixed(number: f64, decimals: i32) -> String {
    let scale = 10f64.powi(decimals);
    format!("{:.*}", decimals as usize, (number * scale).round() / scale)
}

fn bytes(number: f64, unit: &str) -> String {
    const PREFIXES: [&str; 5] = ["", "K", "M", "G", "T"];
    let mut scaled = number;
    let mut power = 0;
    while scaled.abs() >= 1024.0 && power < PREFIXES.len() - 1 {
        scaled /= 1024.0;
        power += 1;
    }
    let prefix = PREFIXES[power];
    if power == 0 || scaled.abs() >= 99.95 {
        format!("{scaled:.0} {prefix}{unit}")
    } else {
        format!("{scaled:.1} {prefix}{unit}")
    }
}

fn duration(seconds: f64) -> String {
    // The saturating cast is intended for negative or absurd input.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let total = seconds.round().max(0.0) as u64;
    let (days, rest) = (total / 86_400, total % 86_400);
    let (hours, minutes, secs) = (rest / 3600, rest % 3600 / 60, rest % 60);
    if days > 0 {
        format!("{days}d {hours:02}:{minutes:02}:{secs:02}")
    } else {
        format!("{hours:02}:{minutes:02}:{secs:02}")
    }
}

fn bar(level: f32) -> char {
    // Clamped to 0..=7 first, so the cast cannot truncate or wrap.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let index = (level.clamp(0.0, 1.0) * 7.0).round() as usize;
    BARS[index]
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

    #[test]
    fn formats_by_kind() {
        let n = |x: f64| Value::Number(x);
        assert_eq!(value(Kind::Load, Some(&n(23.44))), "23.4 %");
        assert_eq!(value(Kind::Temperature, Some(&n(54.0))), "54 °C");
        assert_eq!(value(Kind::Clock, Some(&n(4450.0))), "4.45 GHz");
        assert_eq!(value(Kind::Clock, Some(&n(810.0))), "810 MHz");
        assert_eq!(value(Kind::TransferRate, Some(&n(3200.0))), "3200 MT/s");
        assert_eq!(value(Kind::Power, Some(&n(38.25))), "38.3 W");
        assert_eq!(value(Kind::Data, Some(&n(8.0 * GIB))), "8.0 GB");
        assert_eq!(
            value(Kind::Data, Some(&n(512.0 * 1024.0 * 1024.0))),
            "512 MB"
        );
        assert_eq!(
            value(Kind::Throughput, Some(&n(1.5 * 1024.0 * 1024.0))),
            "1.5 MB/s"
        );
        assert_eq!(value(Kind::Fan, Some(&n(1146.0))), "1146 RPM");
        assert_eq!(value(Kind::Duration, Some(&n(93784.0))), "1d 02:03:04");
        assert_eq!(value(Kind::Latency, Some(&n(12.34))), "12.3 ms");
        assert_eq!(value(Kind::Count, Some(&n(8.0))), "8");
        assert_eq!(value(Kind::Ratio, Some(&n(99.96))), "100.0 %");
        assert_eq!(value(Kind::Data, Some(&n(512.0))), "512 B");
        assert_eq!(value(Kind::Throughput, Some(&n(0.0))), "0 B/s");
        assert_eq!(value(Kind::Text, Some(&Value::Text("DDR4".into()))), "DDR4");
        assert_eq!(
            value(Kind::Spectrum, Some(&Value::Series(vec![0.0, 0.5, 1.0]))),
            "▁▅█"
        );
    }

    #[test]
    fn duration_omits_days_below_one_day() {
        assert_eq!(
            value(Kind::Duration, Some(&Value::Number(3725.0))),
            "01:02:05"
        );
    }

    #[test]
    fn missing_value_prints_dashes() {
        assert_eq!(value(Kind::Load, None), "--");
    }
}
