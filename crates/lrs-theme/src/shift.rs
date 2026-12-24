/// How far the picture moves from its place in each direction, in pixels.
pub const MAX_SHIFT: i32 = 4;

const SIDE: u64 = 2 * MAX_SHIFT as u64 + 1;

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
    fn a_step_is_one_pixel() {
        for step in 0..1000 {
            let ([x, y], [next_x, next_y]) = (offset(step), offset(step + 1));
            let distance = (next_x - x).abs() + (next_y - y).abs();
            assert_eq!(distance, 1, "step {step}");
        }
    }
}
