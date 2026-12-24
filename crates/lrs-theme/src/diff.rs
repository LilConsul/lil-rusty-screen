use lrs_lcd::Rect;

/// Rectangles covering every `(x, y)` in `area` for which `changed` is true. They may overlap.
pub fn changed_rects(
    area: Rect,
    command_cost: u32,
    changed: impl Fn(u16, u16) -> bool,
) -> Vec<Rect> {
    join(stack_runs(area, changed), command_cost)
}

/// Exact rectangles from runs with equal edges on consecutive rows, ordered by top.
fn stack_runs(area: Rect, changed: impl Fn(u16, u16) -> bool) -> Vec<Rect> {
    let right = area.x.saturating_add(area.width);
    let mut rects: Vec<Rect> = Vec::new();
    // Indices of the rectangles that reach the previous row, ordered by x.
    let mut open: Vec<usize> = Vec::new();
    let mut next = Vec::new();
    for y in area.y..area.y.saturating_add(area.height) {
        let mut above = open.iter().copied().peekable();
        let mut x = area.x;
        while x < right {
            if !changed(x, y) {
                x += 1;
                continue;
            }
            let start = x;
            x += 1;
            while x < right && changed(x, y) {
                x += 1;
            }
            let width = x - start;

            while above.next_if(|&i| rects[i].x < start).is_some() {}
            let same = |&i: &usize| rects[i].x == start && rects[i].width == width;
            if let Some(i) = above.next_if(same) {
                rects[i].height += 1;
                next.push(i);
            } else {
                next.push(rects.len());
                rects.push(Rect {
                    x: start,
                    y,
                    width,
                    height: 1,
                });
            }
        }
        std::mem::swap(&mut open, &mut next);
        next.clear();
    }
    rects
}

/// Joins rectangles where one bigger command is no slower than two. `rects` must be ordered by top.
fn join(rects: Vec<Rect>, command_cost: u32) -> Vec<Rect> {
    let cost = u64::from(command_cost);
    let mut joined = Vec::new();
    let mut candidates: Vec<Rect> = Vec::new();
    for mut rect in rects {
        let top = rect.y;
        let mut i = candidates.len();
        while i > 0 {
            i -= 1;
            let other = candidates[i];
            let gap = top.saturating_sub(other.y + other.height);
            // No later rectangle can join it: the empty rows between would already cost too much.
            if u64::from(other.width) * u64::from(gap) > cost {
                joined.push(candidates.swap_remove(i));
                continue;
            }
            let union = union(rect, other);
            if pixels(union) <= pixels(rect) + pixels(other) + cost {
                candidates.swap_remove(i);
                rect = union;
                // The bigger rectangle may now reach candidates that were already passed over.
                i = candidates.len();
            }
        }
        candidates.push(rect);
    }
    joined.append(&mut candidates);
    joined
}

pub(crate) fn union(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Rect {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}

fn pixels(rect: Rect) -> u64 {
    u64::from(rect.width) * u64::from(rect.height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u16, y: u16, width: u16, height: u16) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn contains(r: Rect, x: u16, y: u16) -> bool {
        x >= r.x && x - r.x < r.width && y >= r.y && y - r.y < r.height
    }

    const AREA: Rect = Rect {
        x: 0,
        y: 0,
        width: 100,
        height: 100,
    };

    #[test]
    fn nothing_changed() {
        assert_eq!(changed_rects(AREA, 11, |_, _| false), []);
    }

    #[test]
    fn one_pixel() {
        let rects = changed_rects(AREA, 11, |x, y| (x, y) == (5, 7));
        assert_eq!(rects, [rect(5, 7, 1, 1)]);
    }

    #[test]
    fn solid_block() {
        let block = rect(20, 30, 40, 50);
        assert_eq!(
            changed_rects(AREA, 11, |x, y| contains(block, x, y)),
            [block]
        );
    }

    #[test]
    fn distant_changes_stay_separate() {
        let rects = changed_rects(AREA, 11, |x, y| (x, y) == (0, 0) || (x, y) == (99, 99));
        assert_eq!(rects.len(), 2);
    }

    #[test]
    fn high_cost_joins() {
        let rects = changed_rects(AREA, 50_000, |x, y| (x, y) == (0, 0) || (x, y) == (99, 99));
        assert_eq!(rects, [AREA]);
    }

    #[test]
    fn neighbor_bars_stay_exact() {
        let bars = [
            rect(10, 20, 11, 30),
            rect(25, 20, 11, 30),
            rect(40, 20, 11, 30),
        ];
        let mut rects = changed_rects(AREA, 11, |x, y| bars.iter().any(|&b| contains(b, x, y)));
        rects.sort_by_key(|r| r.x);
        assert_eq!(rects, bars);
    }

    #[test]
    fn only_the_area_is_scanned() {
        let area = rect(10, 20, 3, 2);
        assert_eq!(changed_rects(area, 0, |_, _| true), [area]);
    }

    #[test]
    fn covers_everything() {
        let mut state = 0x9E37_79B9_u32;
        let mut random = move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        let area = rect(3, 5, 40, 30);
        for pattern in 0..200 {
            let density = random() % 100;
            let cost = [0, 11, 100, 4000, u32::MAX][pattern % 5];
            let changed: Vec<bool> = (0..40 * 30).map(|_| random() % 100 < density).collect();
            let at = |x: u16, y: u16| changed[usize::from(y - 5) * 40 + usize::from(x - 3)];
            let rects = changed_rects(area, cost, at);
            for y in 5..35 {
                for x in 3..43 {
                    let covered = rects.iter().any(|&r| contains(r, x, y));
                    assert!(covered || !at(x, y), "pattern {pattern}: ({x}, {y})");
                }
            }
            for r in rects {
                assert!(r.x >= 3 && r.y >= 5 && r.x + r.width <= 43 && r.y + r.height <= 35);
            }
        }
    }

    #[test]
    fn covers_a_full_screen_checkerboard() {
        let area = rect(0, 0, 320, 480);
        for cost in [0, 11, 4000] {
            let rects = changed_rects(area, cost, |x, y| (x + y) % 2 == 0);
            let mut covered = vec![false; 320 * 480];
            for r in rects {
                for y in r.y..r.y + r.height {
                    for x in r.x..r.x + r.width {
                        covered[usize::from(y) * 320 + usize::from(x)] = true;
                    }
                }
            }
            assert!((0..320 * 480).all(|i| covered[i] || (i % 320 + i / 320) % 2 != 0));
        }
    }
}
