//! Human-readable rendering of sensor values and the catalog.

use lrs_sensors::{Kind, Sensor, Snapshot, Value};

/// Width of the sensor name column in the table.
const NAME_WIDTH: usize = 24;
/// Width of the kind column in the table: the longest kind name, `TransferRate`, plus a
/// space.
const KIND_WIDTH: usize = 13;
/// Levels of a spectrum series, lowest to highest.
const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
/// Placeholder for a sensor without a reading.
const MISSING: &str = "--";

/// Formats a reading for display, using the conventions of its `kind`.
pub fn value(kind: Kind, value: Option<&Value>) -> String {
    match value {
        None => MISSING.into(),
        Some(Value::Text(text)) => text.clone(),
        Some(Value::Series(series)) => series.iter().map(|&level| bar(level)).collect(),
        Some(&Value::Number(number)) => number_for(kind, number),
    }
}

fn number_for(kind: Kind, number: f64) -> String {
    match kind {
        Kind::Load | Kind::Ratio => format!("{} %", fixed(number, 1)),
        Kind::Temperature => format!("{number:.0} °C"),
        Kind::Clock if number >= 1000.0 => format!("{:.2} GHz", number / 1000.0),
        Kind::Clock => format!("{number:.0} MHz"),
        Kind::TransferRate => format!("{number:.0} MT/s"),
        Kind::Power => format!("{} W", fixed(number, 1)),
        Kind::Data => bytes(number, ""),
        Kind::Throughput => bytes(number, "/s"),
        Kind::Fan => format!("{number:.0} RPM"),
        Kind::Duration => duration(number),
        Kind::Latency => format!("{} ms", fixed(number, 1)),
        Kind::Count => format!("{number:.0}"),
        // `Kind` is non-exhaustive: a kind added later still shows its number.
        _ => number.to_string(),
    }
}

/// Fixed-point text with ties rounded away from zero (`38.25` -> `38.3`);
/// `format!` alone rounds ties to even, which looks wrong on a dashboard.
fn fixed(number: f64, decimals: i32) -> String {
    let scale = 10f64.powi(decimals);
    format!("{:.*}", decimals as usize, (number * scale).round() / scale)
}

/// Binary-prefixed size: one decimal below 100, none from 100 up.
fn bytes(number: f64, suffix: &str) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut scaled = number;
    let mut unit = 0;
    while scaled.abs() >= 1024.0 && unit < UNITS.len() - 1 {
        scaled /= 1024.0;
        unit += 1;
    }
    let name = UNITS[unit];
    // Plain bytes are whole numbers; a decimal there would be noise.
    if unit == 0 || scaled.abs() >= 99.95 {
        format!("{scaled:.0} {name}{suffix}")
    } else {
        format!("{scaled:.1} {name}{suffix}")
    }
}

/// `Nd HH:MM:SS`, with the day part only from one day up.
fn duration(seconds: f64) -> String {
    // The saturating float-to-int cast is intended for negative or absurd input.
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

fn sensor_value(sensor: &Sensor) -> String {
    value(sensor.kind, sensor.value.as_ref())
}

/// The kind's name, as `--list` and the table's kind column show it.
fn kind_name(kind: Kind) -> String {
    // Derived `Debug` writes unit variants with `write_str`, which ignores width and
    // fill, so the name is formatted first and padded by the caller.
    format!("{kind:?}")
}

/// The live view: a heading per group with its sensors (name, kind, value), then the
/// unavailable collectors.
pub fn table(snapshot: &Snapshot) -> Vec<String> {
    let mut lines = Vec::new();
    for group in &snapshot.groups {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(format!("{} [{}]", group.name, group.id));
        lines.extend(group.sensors.iter().map(|sensor| {
            format!(
                "  {:<NAME_WIDTH$} {:<KIND_WIDTH$} {}",
                sensor.name,
                kind_name(sensor.kind),
                sensor_value(sensor)
            )
        }));
    }
    push_unavailable(&mut lines, snapshot);
    lines
}

/// One line per sensor: full address, kind and current value, then the unavailable
/// collectors.
pub fn list(snapshot: &Snapshot) -> Vec<String> {
    let mut lines: Vec<String> = snapshot
        .groups
        .iter()
        .flat_map(|group| {
            group.sensors.iter().map(move |sensor| {
                format!(
                    "{}/{}  {}  {}",
                    group.id,
                    sensor.id,
                    kind_name(sensor.kind),
                    sensor_value(sensor)
                )
            })
        })
        .collect();
    push_unavailable(&mut lines, snapshot);
    lines
}

/// Spaces between columns in [`fit`].
const COLUMN_GAP: usize = 3;

/// Lays `lines` out to fit a `width` × `height` screen without scrolling.
///
/// Lines that fit the height are returned as they are. Longer output is split into
/// newspaper-style columns (top to bottom, then left to right), using as few columns as
/// needed. If even the widest arrangement does not fit, the last row says how many
/// lines were left out. Every line is clipped to `width` characters.
pub fn fit(lines: &[String], width: usize, height: usize) -> Vec<String> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    if lines.len() <= height {
        return lines.iter().map(|line| clip(line, width)).collect();
    }

    let column_width = lines
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0);
    let max_columns = ((width + COLUMN_GAP) / (column_width + COLUMN_GAP)).max(1);

    let (shown, hidden_note, row_budget) = if lines.len() <= max_columns * height {
        (lines, None, height)
    } else {
        // The last row holds the note, so each column has one row less.
        let room = max_columns * (height - 1);
        let hidden = lines.len() - room;
        let note = format!("… {hidden} more lines, see --list");
        (&lines[..room], Some(note), height - 1)
    };

    let columns = shown
        .len()
        .div_ceil(row_budget.max(1))
        .clamp(1, max_columns);
    let rows = shown.len().div_ceil(columns);
    let mut out: Vec<String> = (0..rows)
        .map(|row| {
            let cells: Vec<&str> = (0..columns)
                .filter_map(|column| shown.get(column * rows + row).map(String::as_str))
                .collect();
            let mut line = String::new();
            for (index, cell) in cells.iter().enumerate() {
                line.push_str(cell);
                if index + 1 < cells.len() {
                    let pad = column_width - cell.chars().count() + COLUMN_GAP;
                    line.extend(std::iter::repeat_n(' ', pad));
                }
            }
            clip(&line, width)
        })
        .collect();
    out.extend(hidden_note.map(|note| clip(&note, width)));
    out
}

fn clip(line: &str, width: usize) -> String {
    line.chars().take(width).collect()
}

/// Appends a blank line and an `Unavailable:` block with every diagnostic, if any.
fn push_unavailable(lines: &mut Vec<String>, snapshot: &Snapshot) {
    if snapshot.diagnostics.is_empty() {
        return;
    }
    lines.push(String::new());
    lines.push("Unavailable:".into());
    lines.extend(
        snapshot
            .diagnostics
            .iter()
            .map(|d| format!("  {}: {}", d.collector, d.message)),
    );
}

#[cfg(test)]
mod tests {
    use lrs_sensors::{Diagnostic, Group, GroupKind};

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

    #[test]
    fn table_has_headings_sensors_and_diagnostics() {
        let mut g = Group::new("cpu", GroupKind::Cpu, "Test CPU");
        g.number("load/total", "Total load", Kind::Load, Some(5.0));
        let snap = Snapshot {
            groups: vec![g],
            diagnostics: vec![Diagnostic {
                collector: "gpu",
                message: "no GPU".into(),
            }],
        };
        assert_eq!(
            table(&snap),
            [
                "Test CPU [cpu]",
                "  Total load               Load          5.0 %",
                "",
                "Unavailable:",
                "  gpu: no GPU",
            ]
        );
    }

    #[test]
    fn table_without_diagnostics_has_no_unavailable_block() {
        let mut g = Group::new("cpu", GroupKind::Cpu, "CPU");
        g.number("load/total", "Total load", Kind::Load, None);
        let snap = Snapshot {
            groups: vec![g],
            diagnostics: vec![],
        };
        assert_eq!(
            table(&snap),
            ["CPU [cpu]", "  Total load               Load          --"]
        );
    }

    #[test]
    fn list_prints_full_ids() {
        let mut g = Group::new("gpu0", GroupKind::Gpu, "GPU");
        g.number(
            "temp/core",
            "Core temperature",
            Kind::Temperature,
            Some(50.0),
        );
        let snap = Snapshot {
            groups: vec![g],
            diagnostics: vec![],
        };
        assert_eq!(list(&snap), ["gpu0/temp/core  Temperature  50 °C"]);
    }

    #[test]
    fn list_ends_with_diagnostics() {
        let mut g = Group::new("cpu", GroupKind::Cpu, "CPU");
        g.number("load/total", "Total load", Kind::Load, Some(5.0));
        let snap = Snapshot {
            groups: vec![g],
            diagnostics: vec![Diagnostic {
                collector: "cpu",
                message: "temperature and power unavailable: supported on Intel CPUs only".into(),
            }],
        };
        assert_eq!(
            list(&snap),
            [
                "cpu/load/total  Load  5.0 %",
                "",
                "Unavailable:",
                "  cpu: temperature and power unavailable: supported on Intel CPUs only",
            ]
        );
    }

    fn lines(items: &[&str]) -> Vec<String> {
        items.iter().map(|&s| s.to_owned()).collect()
    }

    #[test]
    fn fit_keeps_output_that_already_fits() {
        let input = lines(&["a", "bb", "ccc"]);
        assert_eq!(fit(&input, 80, 3), input);
    }

    #[test]
    fn fit_splits_tall_output_into_as_few_columns_as_needed() {
        let input = lines(&["a", "bb", "c", "d", "e", "f"]);
        // Wide enough for many columns, but two are enough for three rows.
        // Columns are as wide as the longest line ("bb") plus a three-space gap.
        assert_eq!(fit(&input, 80, 3), ["a    d", "bb   e", "c    f"]);
    }

    #[test]
    fn fit_reports_what_does_not_fit() {
        let input = lines(&["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"]);
        // Two columns of width 2 + gap 3 fit in 7; three rows each plus the note row.
        assert_eq!(
            fit(&input, 7, 4),
            ["1    4", "2    5", "3    6", "… 4 more lines, see --list"]
                .map(|line| line.chars().take(7).collect::<String>())
        );
    }

    #[test]
    fn fit_never_exceeds_the_screen() {
        let input: Vec<String> = (0..500).map(|i| format!("line {i}")).collect();
        for (width, height) in [(1, 1), (10, 2), (40, 5), (200, 50), (7, 30)] {
            let out = fit(&input, width, height);
            assert!(out.len() <= height, "{width}x{height}: {} rows", out.len());
            assert!(out.iter().all(|line| line.chars().count() <= width));
        }
    }

    #[test]
    fn fit_clips_long_lines() {
        assert_eq!(fit(&lines(&["abcdef"]), 3, 5), ["abc"]);
    }
}
