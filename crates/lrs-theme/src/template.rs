use lrs_sensors::{Sensor, Snapshot, Value, is_valid_group_id, is_valid_id};

use crate::format::{self, MISSING};

#[must_use]
pub fn find<'a>(snapshot: &'a Snapshot, id: &str) -> Option<&'a Sensor> {
    let (group, sensor) = id.split_once('/')?;
    snapshot
        .groups
        .iter()
        .find(|g| g.id == group)?
        .sensor(sensor)
}

pub(crate) fn check_id(id: &str) -> Result<(), String> {
    match id.split_once('/') {
        Some((group, sensor)) if is_valid_group_id(group) && is_valid_id(sensor) => Ok(()),
        _ => Err(format!(
            "{id:?} is not a sensor id of the form <group>/<sensor>"
        )),
    }
}

/// Text with `{sensor}` placeholders.
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq)]
enum Part {
    Literal(String),
    Sensor { id: String, format: Format },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Format {
    Readable,
    Number { divisor: f64, decimals: u8 },
}

impl Template {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(['{', '}']) {
            literal.push_str(&rest[..at]);
            let brace = &rest[at..=at];
            rest = &rest[at + 1..];
            if let Some(after) = rest.strip_prefix(brace) {
                literal.push_str(brace);
                rest = after;
                continue;
            }
            if brace == "}" {
                return Err("`}` without `{`; write `}}` to print a brace".into());
            }
            let (placeholder, after) = rest
                .split_once('}')
                .ok_or("`{` without `}`; write `{{` to print a brace")?;
            if !literal.is_empty() {
                parts.push(Part::Literal(std::mem::take(&mut literal)));
            }
            parts.push(sensor_part(placeholder)?);
            rest = after;
        }
        literal.push_str(rest);
        if !literal.is_empty() {
            parts.push(Part::Literal(literal));
        }
        Ok(Self { parts })
    }

    #[must_use]
    pub fn render(&self, snapshot: &Snapshot) -> String {
        let mut out = String::new();
        for part in &self.parts {
            match part {
                Part::Literal(text) => out.push_str(text),
                Part::Sensor { id, format } => {
                    out.push_str(&sensor_text(find(snapshot, id), *format));
                }
            }
        }
        out
    }

    /// Whether the text can hold one of `characters`, whatever the sensors say.
    pub(crate) fn may_show(&self, characters: &[char]) -> bool {
        self.parts.iter().any(|part| match part {
            Part::Literal(text) => text.contains(characters),
            Part::Sensor { format, .. } => match format {
                Format::Readable => true,
                Format::Number { decimals, .. } => *decimals > 0 && characters.contains(&'.'),
            },
        })
    }

    pub fn sensors(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().filter_map(|part| match part {
            Part::Literal(_) => None,
            Part::Sensor { id, .. } => Some(id.as_str()),
        })
    }
}

fn sensor_part(placeholder: &str) -> Result<Part, String> {
    let (id, format) = match placeholder.split_once('|') {
        Some((id, spec)) => (id, number_format(spec)?),
        None => (placeholder, Format::Readable),
    };
    check_id(id)?;
    Ok(Part::Sensor {
        id: id.to_owned(),
        format,
    })
}

fn number_format(spec: &str) -> Result<Format, String> {
    let (unit, decimals) = match spec.split_once('.') {
        Some((unit, decimals)) => (Some(unit), decimals),
        None => (None, spec),
    };
    let power = match unit {
        None => Some(0),
        Some("kb") => Some(1),
        Some("mb") => Some(2),
        Some("gb") => Some(3),
        Some("tb") => Some(4),
        _ => None,
    };
    match (power, decimals.as_bytes()) {
        (Some(power), &[digit @ b'0'..=b'9']) => Ok(Format::Number {
            divisor: 1024f64.powi(power),
            decimals: digit - b'0',
        }),
        _ => Err(format!(
            "unknown format {spec:?}: expected 0 to 9 decimals, as in `1` or `gb.1`"
        )),
    }
}

fn sensor_text(sensor: Option<&Sensor>, format: Format) -> String {
    let Some(sensor) = sensor else {
        return MISSING.into();
    };
    match (format, sensor.value.as_ref()) {
        (Format::Readable, value) => format::value(sensor.kind, value),
        (Format::Number { divisor, decimals }, Some(&Value::Number(number))) => {
            format::fixed(number / divisor, decimals.into())
        }
        (Format::Number { .. }, _) => MISSING.into(),
    }
}

#[cfg(test)]
mod tests {
    use lrs_sensors::{Group, GroupKind, Kind, Snapshot};

    use super::*;

    fn snapshot() -> Snapshot {
        let mut cpu = Group::new("cpu", GroupKind::Cpu, "CPU");
        cpu.number("load/total", "Total load", Kind::Load, Some(12.34));
        cpu.number("load/core0", "Core 0", Kind::Load, Some(2.5));
        cpu.number("temp", "Temperature", Kind::Temperature, None);
        cpu.text("model", "Model", Some("X".into()));
        cpu.series("cores", "Cores", Kind::Spectrum, Some(vec![0.0, 1.0]));
        let mut memory = Group::new("memory", GroupKind::Memory, "Memory");
        memory.number("used", "Used", Kind::Data, Some(8_589_934_592.0));
        Snapshot {
            groups: vec![cpu, memory],
            diagnostics: vec![],
        }
    }

    fn render(text: &str) -> String {
        Template::parse(text).unwrap().render(&snapshot())
    }

    #[test]
    fn renders_values() {
        assert_eq!(render("{cpu/load/total|0}%"), "12%");
        assert_eq!(render("{memory/used|gb.1} GB"), "8.0 GB");
        assert_eq!(render("{memory/used}"), "8.0 GB");
        assert_eq!(render("{memory/used|kb.0}"), "8388608");
        assert_eq!(render("{memory/used|mb.0}"), "8192");
        assert_eq!(render("{memory/used|tb.3}"), "0.008");
        assert_eq!(render("{cpu/load/total|9}"), "12.340000000");
        assert_eq!(render("{{x}} {nope/x} {nope/x|1}"), "{x} -- --");
        assert_eq!(render("ЦП {cpu/temp|0}"), "ЦП --");
    }

    #[test]
    fn ties_round_away_from_zero() {
        assert_eq!(render("{cpu/load/core0|0}"), "3");
    }

    #[test]
    fn numeric_formats_need_a_number() {
        assert_eq!(render("{cpu/model} {cpu/model|0}"), "X --");
        assert_eq!(render("{cpu/cores} {cpu/cores|gb.1}"), "▁█ --");
    }

    #[test]
    fn rejects_bad_placeholders() {
        for text in [
            "{cpu/load",
            "a } b",
            "{}",
            "{nogroup}",
            "{a/b|x}",
            "{a/b|gb}",
            "{a/b|10}",
            "{a/b|+1}",
            "{a/b|pb.1}",
            "{a/b|}",
            "{a/b|.1}",
            "{A/b}",
            "{a/}",
            "{a/{b}",
        ] {
            assert!(Template::parse(text).is_err(), "{text:?} parsed");
        }
    }

    #[test]
    fn knows_what_it_may_show() {
        let marks = ['.', ':'];
        for (text, may_show) in [
            ("{cpu/temp|0}%", false),
            ("{cpu/temp|1}", true),
            ("{cpu/temp}", true),
            ("5:", true),
        ] {
            let template = Template::parse(text).unwrap();
            assert_eq!(template.may_show(&marks), may_show, "{text}");
        }
        assert!(!Template::parse("{cpu/temp|1}").unwrap().may_show(&[':']));
    }

    #[test]
    fn lists_its_sensors() {
        let template = Template::parse("a {cpu/temp} b {memory/used|gb.1}").unwrap();
        assert!(template.sensors().eq(["cpu/temp", "memory/used"]));
        assert_eq!(Template::parse("CPU").unwrap().sensors().count(), 0);
    }

    #[test]
    fn find_splits_at_the_first_slash() {
        let snapshot = snapshot();
        assert_eq!(
            find(&snapshot, "cpu/load/total").unwrap().name,
            "Total load"
        );
        assert!(find(&snapshot, "cpu").is_none());
        assert!(find(&snapshot, "memory/load/total").is_none());
    }
}
