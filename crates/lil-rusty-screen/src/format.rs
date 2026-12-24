use lrs_sensors::{Kind, Sensor, Snapshot};
use lrs_theme::format::value;

const NAME_WIDTH: usize = 24;
/// The longest kind name, `TransferRate`, plus a space.
const KIND_WIDTH: usize = 13;

fn sensor_value(sensor: &Sensor) -> String {
    value(sensor.kind, sensor.value.as_ref())
}

fn kind_name(kind: Kind) -> String {
    // Derived `Debug` ignores width and fill, so format first and let the caller pad.
    format!("{kind:?}")
}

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

const COLUMN_GAP: usize = 3;

/// Longer output is split into columns; if it still does not fit, the last row says how
/// many lines were left out.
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
