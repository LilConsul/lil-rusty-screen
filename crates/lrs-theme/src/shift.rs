use std::time::Duration;

/// How far the picture moves from its place in each direction, in pixels.
pub const MAX_SHIFT: i32 = 4;

const SIDE: u64 = 2 * MAX_SHIFT as u64 + 1;

const DAY: u64 = 24 * 60 * 60;
/// No common divisor with the 160 steps there and back, so that runs at the same time every day
/// start everywhere in turn. Far enough from the day before for short runs to cover it all soon.
const STEPS_PER_DAY: u64 = 61;

/// Where the walk starts at `time` since the Unix epoch, with a step every `every`.
/// A fixed start would favor a few places on a PC restarted daily.
pub fn first_step(time: Duration, every: Duration) -> u64 {
    let (day, second) = (time.as_secs() / DAY, time.as_secs() % DAY);
    day * STEPS_PER_DAY + second / every.as_secs()
}

/// Where the picture is at `step` of a walk through every offset, one pixel at a time:
/// row by row, turning at each end, then the same way back.
pub(crate) fn offset(step: u64) -> [i32; 2] {
    let last = SIDE * SIDE - 1;
    let place = step % (2 * last);
    let place = place.min(2 * last - place);
    let (row, column) = (place / SIDE, place % SIDE);
    let column = if row % 2 == 0 {
        column
    } else {
        SIDE - 1 - column
    };
    [column, row].map(|position| position as i32 - MAX_SHIFT)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_offset_is_visited_and_none_outside_the_limits() {
        let limits = -MAX_SHIFT..=MAX_SHIFT;
        let all: HashSet<_> = limits
            .clone()
            .flat_map(|y| limits.clone().map(move |x| [x, y]))
            .collect();
        for start in [0, 1_000_003] {
            let visited: HashSet<_> = (start..start + 2 * SIDE * SIDE).map(offset).collect();
            assert_eq!(visited, all);
        }
    }

    #[test]
    fn short_daily_runs_visit_every_offset() {
        for minutes in [1, 3, 5, 10] {
            let every = Duration::from_secs(minutes * 60);
            for hour in [0, 8, 19, 23] {
                let starts = (20_000..20_160).map(|day| day * DAY + hour * 3600);
                let first = starts.map(|start| first_step(Duration::from_secs(start), every));
                let steps: Vec<u64> = first.collect();
                let starting: HashSet<_> = steps.iter().copied().map(offset).collect();
                assert_eq!(starting.len(), 81, "{minutes} min, {hour} h");

                let evenings = steps[..7].iter().flat_map(|&step| step..step + 60);
                let week: HashSet<_> = evenings.map(offset).collect();
                assert_eq!(week.len(), 81, "{minutes} min, {hour} h");
            }
        }
    }

    #[test]
    fn a_step_is_one_pixel() {
        for step in 0..1000 {
            let ([x, y], [next_x, next_y]) = (offset(step), offset(step + 1));
            let distance = (next_x - x).abs() + (next_y - y).abs();
            assert_eq!(distance, 1, "step {step}");
        }
    }
}
