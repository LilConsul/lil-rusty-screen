//! What a pointer grabs, and what dragging it means. Everything is in pixels of the display; `zoom`
//! is how many pixels of the PC's screen one of them takes.

use lrs_lcd::Size;
use lrs_theme::{Area, Corner, Selection};

/// All in pixels of the PC's screen.
const REACH: f64 = 4.0;
const HANDLE: f64 = 7.0;
const TURN: f64 = 22.0;
const SNAP: f64 = 6.0;
const SMALLEST_FRAME: f64 = 26.0;
const SMALLEST_ROUNDABLE: f64 = 40.0;
const ROUND_INSET: f64 = 14.0;

/// How much of an element stays on the screen, in pixels of the display.
const REACHABLE: i64 = 10;
const LONGEST_SIDE: f64 = 4096.0;
const TURN_STEP: f64 = 15.0;

pub type Point = [f64; 2];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Body,
    /// In the order of `Selection::corners`.
    Corner(usize),
    /// In the order of `Element::corners`.
    Round(usize),
    /// Top, right, bottom, left, before turning.
    Side(usize),
    /// Beside this corner.
    Turn(usize),
}

/// A line that a moved element snapped to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guide {
    X(i32),
    Y(i32),
}

impl Guide {
    fn on(axis: usize, place: i32) -> Self {
        [Self::X, Self::Y][axis](place)
    }
}

/// What the selected element can do with a pointer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Handles {
    pub resize: Resize,
    pub round: Vec<Corner>,
    pub turns: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Resize {
    #[default]
    Never,
    /// Width and height, from every corner.
    Box,
    /// One number, from the corner farthest from the point the element turns around.
    Number,
}

/// The topmost element at `point`.
pub fn hit(selections: &[Option<Selection>], point: Point, zoom: f64) -> Option<usize> {
    let is_hit = |selection: &Option<Selection>| {
        selection.as_ref().is_some_and(|selection| {
            let quad = Quad::new(&selection.corners);
            // Only thin elements reach beyond their edge, or they would cover their neighbors.
            let half = quad.half.map(|half| {
                if half * 2.0 * zoom < REACH * 2.0 {
                    half + REACH / zoom
                } else {
                    half
                }
            });
            quad.contains(point, half)
        })
    };
    selections.iter().rposition(is_hit)
}

/// The corners of the frame around the selected element. It never gets so small that its handles
/// leave no room to grab the element itself.
pub fn frame(selection: &Selection, zoom: f64) -> [Point; 4] {
    let quad = Quad::new(&selection.corners);
    let half = quad.half.map(|half| half.max(SMALLEST_FRAME / 2.0 / zoom));
    quad.corners(half)
}

/// The corners that have a handle for resizing.
pub fn resize_corners(selection: &Selection, resize: Resize) -> Vec<usize> {
    match resize {
        Resize::Never => Vec::new(),
        Resize::Box => (0..4).collect(),
        Resize::Number => {
            let far = |&index: &usize| distance(selection.corners[index], selection.pivot);
            // For equal distances the one at the bottom right.
            let farthest = [0, 1, 3, 2]
                .into_iter()
                .max_by(|a, b| (far(a) - 1e-6).total_cmp(&far(b)))
                .expect("there are four");
            vec![farthest]
        }
    }
}

/// The places of the round handles; none on an element too small to hold them.
pub fn round_handles(selection: &Selection, corners: &[Corner], zoom: f64) -> Vec<Point> {
    let quad = Quad::new(&selection.corners);
    if quad
        .half
        .iter()
        .any(|half| half * 2.0 * zoom < SMALLEST_ROUNDABLE)
    {
        return Vec::new();
    }
    // The handle of a sharp corner stands a bit inside, beside the one for resizing.
    let place = |corner: &Corner| at_radius(corner, corner.radius.max(ROUND_INSET / zoom));
    corners.iter().map(place).collect()
}

/// The center of the rounding of `corner` with this radius.
pub fn at_radius(corner: &Corner, radius: f64) -> Point {
    add(corner.at, corner.inward.map(|v| v * radius))
}

/// What the pointer would grab of the selected element.
pub fn grip(selection: &Selection, handles: &Handles, point: Point, zoom: f64) -> Option<Grip> {
    let frame = frame(selection, zoom);
    let is_near = |place: Point, reach: f64| distance(place, point) * zoom <= reach;
    let resize = resize_corners(selection, handles.resize);
    if let Some(corner) = resize.into_iter().find(|&i| is_near(frame[i], HANDLE)) {
        return Some(Grip::Corner(corner));
    }
    let round = round_handles(selection, &handles.round, zoom);
    if let Some(corner) = round.iter().position(|&place| is_near(place, HANDLE)) {
        return Some(Grip::Round(corner));
    }
    let quad = Quad::new(&frame);
    if handles.resize == Resize::Box
        && let Some(side) = side(&quad, point, zoom)
    {
        return Some(Grip::Side(side));
    }
    if quad.contains(point, quad.half) {
        return Some(Grip::Body);
    }
    let away = |&corner: &usize| distance(frame[corner], point);
    let nearest = (0..4).min_by(|a, b| away(a).total_cmp(&away(b)))?;
    (handles.turns && is_near(frame[nearest], TURN)).then_some(Grip::Turn(nearest))
}

fn side(quad: &Quad, point: Point, zoom: f64) -> Option<usize> {
    let [u, v] = quad.local(point);
    let [across, down] = quad.half;
    let near = |place: f64, line: f64| (place - line).abs() * zoom <= REACH;
    let sides = [
        near(v, -down) && u.abs() <= across,
        near(u, across) && v.abs() <= down,
        near(v, down) && u.abs() <= across,
        near(u, -across) && v.abs() <= down,
    ];
    sides.iter().position(|&is_near| is_near)
}

/// Where `grip` points, away from the element: degrees clockwise from the right.
pub fn direction(frame: &[Point; 4], grip: Grip) -> Option<f64> {
    let [across, down] = Quad::new(frame).axes;
    let [x, y] = way(grip)?;
    let [x, y] = [0, 1].map(|i| across[i] * x + down[i] * y);
    Some(y.atan2(x).to_degrees())
}

/// From the center to `grip`, before turning.
pub fn way(grip: Grip) -> Option<Point> {
    match grip {
        Grip::Corner(corner) | Grip::Turn(corner) => {
            Some([[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]][corner])
        }
        Grip::Side(side) => Some([[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]][side]),
        Grip::Body | Grip::Round(_) => None,
    }
}

/// What something can be in line with: the edges and centers of the screen and of other elements.
#[derive(Clone, Copy)]
pub struct Lines<'a> {
    pub others: &'a [Area],
    pub screen: Size,
    pub zoom: f64,
}

/// How far to move `moving` so that it is in line with the screen or another element.
pub fn snap(moving: Area, others: &[Area], screen: Size, zoom: f64) -> ([i32; 2], Vec<Guide>) {
    let to = Lines {
        others,
        screen,
        zoom,
    };
    let mut offset = [0; 2];
    let mut guides = Vec::new();
    for axis in [0, 1] {
        if let Some((way, target)) = nearest(&lines(moving, axis), to, axis) {
            offset[axis] = (way / 2) as i32;
            guides.push(Guide::on(axis, (target / 2) as i32));
        }
    }
    (offset, guides)
}

/// The same for single edges, across and down: how far each has to move, and the line there.
pub fn snap_edges(edges: [Option<i32>; 2], lines: Lines) -> [Option<(i32, Guide)>; 2] {
    [0, 1].map(|axis| {
        let edge = edges[axis]?;
        let (way, _) = nearest(&[i64::from(edge) * 2], lines, axis)?;
        let offset = (way / 2) as i32;
        Some((offset, Guide::on(axis, edge + offset)))
    })
}

/// The shortest way from one of `own` to a line of the screen or of another element, and that line.
/// All times two, as from [`lines`].
fn nearest(
    own: &[i64],
    Lines {
        others,
        screen,
        zoom,
    }: Lines,
    axis: usize,
) -> Option<(i64, i64)> {
    let screen = Area {
        at: [0; 2],
        size: screen,
    };
    let end = lines(screen, axis)[2];
    std::iter::once(&screen)
        .chain(others)
        .flat_map(|&area| lines(area, axis))
        .filter(|line| (0..=end).contains(line))
        .flat_map(|target| own.iter().map(move |line| (target - line, target)))
        .min_by_key(|(way, _)| way.abs())
        .filter(|(way, _)| way.abs() as f64 / 2.0 * zoom <= SNAP)
}

/// The two edges and the center between them, times two to stay whole.
fn lines(area: Area, axis: usize) -> [i64; 3] {
    let start = i64::from(area.at[axis]) * 2;
    let length = i64::from(sides(area.size)[axis]);
    [start, start + length, start + length * 2]
}

fn sides(size: Size) -> [u16; 2] {
    [size.width, size.height]
}

/// How far to move `moving` so that a part of it stays on the screen.
pub fn keep_reachable(moving: Area, screen: Size) -> [i32; 2] {
    [0, 1].map(|axis| {
        let start = i64::from(moving.at[axis]);
        let length = i64::from(sides(moving.size)[axis]);
        let least = REACHABLE.min(length);
        let last = i64::from(sides(screen)[axis]) - least;
        (start.clamp(least - length, last) - start) as i32
    })
}

/// What the held keys ask of a resize.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Resizing {
    pub keeps_ratio: bool,
    pub from_center: bool,
}

/// The new `at` and size of a box when its corner or side `way` is dragged by `by`. The opposite one
/// stays, or the center.
pub fn resized(
    old: &Selection,
    degrees: f64,
    way: Point,
    by: Point,
    keys: Resizing,
) -> ([i32; 2], Size) {
    let quad = Quad::new(&old.corners);
    let old = quad.half.map(|half| half * 2.0);
    let by = turn(by, -degrees);
    let both = if keys.from_center { 2.0 } else { 1.0 };
    let mut wanted = [0, 1].map(|i| (old[i] + way[i] * by[i] * both).max(1.0));
    if keys.keeps_ratio {
        let dragged = [0, 1].into_iter().filter(|&i| way[i] != 0.0);
        let factors = dragged.map(|i| wanted[i] / old[i]);
        let factor = factors.fold(0.0, f64::max);
        wanted = old.map(|side| side * factor);
    }
    let size = wanted.map(|side| side.round().clamp(1.0, LONGEST_SIDE));
    let center = match keys.from_center {
        true => quad.center,
        false => {
            let to_center = [0, 1].map(|i| way[i] * (size[i] - old[i]) / 2.0);
            add(quad.center, turn(to_center, degrees))
        }
    };
    // On its side, a box between two pixels is drawn half a pixel further.
    let is_on_side = is_on_side(degrees);
    let at = [0, 1].map(|i| {
        let edge = center[i] - size[i] / 2.0;
        match is_on_side {
            true => (edge + 1e-6).floor() as i32,
            false => edge.round() as i32,
        }
    });
    let size = Size {
        width: size[0] as u16,
        height: size[1] as u16,
    };
    (at, size)
}

/// Like [`resized`] without keeping the center, but what moves snaps to lines that are near. Only
/// for boxes with upright sides; the others have no edges that a line could meet.
pub fn resized_to_lines(
    old: &Selection,
    degrees: f64,
    way: Point,
    by: Point,
    keeps_ratio: bool,
    lines: Lines,
) -> ([i32; 2], Size, Vec<Guide>) {
    let keys = Resizing {
        keeps_ratio,
        from_center: false,
    };
    let (at, size) = resized(old, degrees, way, by, keys);
    if degrees % 90.0 != 0.0 {
        return (at, size, Vec::new());
    }
    // From here on everything is as on the screen, across and down.
    let ways = turn(way, degrees).map(f64::round);
    let quad = Quad::new(&old.corners);
    let half = upright(quad.half, degrees);
    let edges = |at, size| moving_edges(at, size, degrees, ways);
    let now = edges(at, size);
    let mut snapped = snap_edges(now, lines);
    if keeps_ratio && let [Some((x, _)), Some((y, _))] = snapped {
        // Both cannot be reached, so the nearer one decides.
        snapped[usize::from(x.abs() <= y.abs())] = None;
    }
    let mut by = by;
    for axis in [0, 1] {
        let (Some((offset, _)), Some(edge)) = (snapped[axis], now[axis]) else {
            continue;
        };
        by[axis] = f64::from(edge + offset) - (quad.center[axis] + ways[axis] * half[axis]);
        if keeps_ratio {
            let other = 1 - axis;
            let growth = ways[axis] * by[axis] / half[axis];
            by[other] = ways[other] * growth * half[other];
        }
    }
    let (at, size) = resized(old, degrees, way, by, keys);
    let reached = edges(at, size);
    let guides = snapped.into_iter().flatten().map(|(_, guide)| guide);
    let guides = guides.filter(|guide| match *guide {
        Guide::X(x) => reached[0] == Some(x),
        Guide::Y(y) => reached[1] == Some(y),
    });
    (at, size, guides.collect())
}

fn is_on_side(degrees: f64) -> bool {
    (degrees / 90.0).rem_euclid(2.0) == 1.0
}

/// Width and height as they are on the screen, for an element turned by quarters.
fn upright([width, height]: [f64; 2], degrees: f64) -> [f64; 2] {
    match is_on_side(degrees) {
        true => [height, width],
        false => [width, height],
    }
}

/// Where the edges are on the screen that a drag in the direction `way` moves.
fn moving_edges(at: [i32; 2], size: Size, degrees: f64, way: Point) -> [Option<i32>; 2] {
    let own = sides(size).map(f64::from);
    let drawn = upright(own, degrees);
    [0, 1].map(|i| {
        let start = (f64::from(at[i]) + (own[i] - drawn[i]) / 2.0).ceil();
        match way[i] {
            0.0 => None,
            way if way > 0.0 => Some((start + drawn[i]) as i32),
            _ => Some(start as i32),
        }
    })
}

/// `number` times how much farther `to` is from the pivot than `from`.
pub fn scaled(number: f64, pivot: Point, from: Point, to: Point) -> f64 {
    let before = distance(from, pivot).max(1.0);
    number * (distance(to, pivot) / before).max(0.01)
}

/// The radius at which the center of the rounding is nearest to `to`.
pub fn rounded(corner: &Corner, to: Point) -> f64 {
    let [x, y] = corner.inward;
    let [dx, dy] = sub(to, corner.at);
    ((dx * x + dy * y) / (x * x + y * y).max(1e-9)).max(0.0)
}

/// `degrees` plus the angle from `from` to `to`, seen from the pivot. From -180 to 180.
pub fn turned(degrees: f64, pivot: Point, from: Point, to: Point, in_steps: bool) -> f64 {
    let angle = |point: Point| {
        let [x, y] = sub(point, pivot);
        y.atan2(x).to_degrees()
    };
    let step = if in_steps { TURN_STEP } else { 0.1 };
    let sum = degrees + angle(to) - angle(from);
    let rounded = (sum / step).round() * step;
    let within = (rounded + 180.0).rem_euclid(360.0) - 180.0;
    // Without the traces of binary fractions, and without -0.
    (within * 10.0).round() / 10.0 + 0.0
}

/// A rectangle that may be turned.
struct Quad {
    center: Point,
    /// Unit vectors along its width and its height.
    axes: [Point; 2],
    half: [f64; 2],
}

impl Quad {
    fn new(corners: &[Point; 4]) -> Self {
        let [across, down] = [1, 3].map(|i| sub(corners[i], corners[0]));
        let half = [across, down].map(|[x, y]| x.hypot(y) / 2.0);
        let unit = |[x, y]: Point, half: f64| [x / half / 2.0, y / half / 2.0];
        let axes = match half {
            [width, _] if width > 0.0 => {
                let [x, y] = unit(across, width);
                [[x, y], [-y, x]]
            }
            [_, height] if height > 0.0 => {
                let [x, y] = unit(down, height);
                [[y, -x], [x, y]]
            }
            _ => [[1.0, 0.0], [0.0, 1.0]],
        };
        let center = [0, 1].map(|i| (corners[0][i] + corners[2][i]) / 2.0);
        Self { center, axes, half }
    }

    /// How far `point` is along the width and the height from the center.
    fn local(&self, point: Point) -> Point {
        let [dx, dy] = sub(point, self.center);
        self.axes.map(|[x, y]| dx * x + dy * y)
    }

    fn contains(&self, point: Point, half: [f64; 2]) -> bool {
        let along = self.local(point).map(f64::abs);
        along[0] <= half[0] && along[1] <= half[1]
    }

    fn corners(&self, [across, down]: [f64; 2]) -> [Point; 4] {
        [
            [-across, -down],
            [across, -down],
            [across, down],
            [-across, down],
        ]
        .map(|place| self.at(place))
    }

    /// The point that is so far along the width and the height from the center.
    fn at(&self, [u, v]: Point) -> Point {
        let [along, below] = self.axes;
        [0, 1].map(|i| self.center[i] + along[i] * u + below[i] * v)
    }
}

pub fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

pub fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

pub fn distance(a: Point, b: Point) -> f64 {
    let [x, y] = sub(a, b);
    x.hypot(y)
}

/// Around `[0, 0]`, clockwise on the screen.
fn turn([x, y]: Point, degrees: f64) -> Point {
    let (sine, cosine) = degrees.to_radians().sin_cos();
    [cosine * x - sine * y, sine * x + cosine * y]
}

#[cfg(test)]
pub(crate) mod tests {
    use lrs_theme::element_kinds;

    use super::*;
    use crate::tests::theme_text;
    use crate::theme::document::{number_value, pair_value};
    use crate::theme::editing::Editing;

    const SCREEN: Size = size(320, 480);
    const ZOOMS: [f64; 4] = [1.0, 2.0, 3.0, 4.0];

    const fn size(width: u16, height: u16) -> Size {
        Size { width, height }
    }

    fn area(x: i32, y: i32, width: u16, height: u16) -> Area {
        Area {
            at: [x, y],
            size: size(width, height),
        }
    }

    /// Of a real element, so that both crates agree on where its corners are.
    fn rectangle(at: [i64; 2], [width, height]: [i64; 2], degrees: f64) -> Editing {
        let text = format!(
            "[[element]]\ntype = \"rectangle\"\nat = {at:?}\nsize = [{width}, {height}]\n\
             color = \"#ffffff\"\nrotation = {degrees}\n"
        );
        Editing::open(".".into(), &theme_text(&text), element_kinds()).unwrap()
    }

    fn selection(editing: &Editing) -> Selection {
        editing.scene().elements()[0].selection().unwrap()
    }

    pub fn selected(at: [i64; 2], size: [i64; 2], degrees: f64) -> Selection {
        selection(&rectangle(at, size, degrees))
    }

    #[test]
    fn the_topmost_element_is_hit() {
        let boxes = [
            Some(selected([0, 0], [100, 100], 0.0)),
            None,
            Some(selected([50, 50], [100, 100], 0.0)),
        ];
        assert_eq!(hit(&boxes, [75.0, 75.0], 1.0), Some(2));
        assert_eq!(hit(&boxes, [25.0, 25.0], 1.0), Some(0));
        assert_eq!(hit(&boxes, [152.0, 75.0], 1.0), None);
        assert_eq!(hit(&boxes, [125.0, 25.0], 1.0), None);
    }

    #[test]
    fn small_and_turned_elements_can_be_grabbed() {
        for zoom in ZOOMS {
            let near = 3.9 / zoom;
            let dot = [Some(selected([50, 50], [1, 1], 0.0))];
            let line = [Some(selected([50, 50], [100, 1], 0.0))];
            assert_eq!(hit(&dot, [51.0 + near, 50.0 - near], zoom), Some(0));
            assert_eq!(hit(&line, [100.0, 51.0 + near], zoom), Some(0));
            assert_eq!(hit(&line, [100.0, 51.0 + 4.1 / zoom], zoom), None);

            // The dot is selected: its middle moves it, whatever handles it has.
            let handles = Handles {
                resize: Resize::Box,
                round: Vec::new(),
                turns: true,
            };
            let dot = dot[0].unwrap();
            assert_eq!(grip(&dot, &handles, [50.5, 50.5], zoom), Some(Grip::Body));
            let [_, above, corner, _] = frame(&dot, zoom);
            let side = [0, 1].map(|i| (above[i] + corner[i]) / 2.0);
            assert_eq!(grip(&dot, &handles, side, zoom), Some(Grip::Side(1)));
            assert_eq!(grip(&dot, &handles, corner, zoom), Some(Grip::Corner(2)));
        }
        let turned = [Some(selected([50, 50], [100, 100], 45.0))];
        assert_eq!(hit(&turned, [100.0, 35.0], 1.0), Some(0));
        assert_eq!(hit(&turned, [55.0, 55.0], 1.0), None);
    }

    #[test]
    fn grips_have_their_places() {
        let editing = rectangle([50, 50], [100, 100], 0.0);
        let selection = selection(&editing);
        let mut handles = Handles {
            resize: Resize::Box,
            round: editing.scene().elements()[0].corners(),
            turns: true,
        };
        let grip = |handles: &Handles, point| grip(&selection, handles, point, 1.0);
        assert_eq!(grip(&handles, [152.0, 48.0]), Some(Grip::Corner(1)));
        assert_eq!(grip(&handles, [162.0, 40.0]), Some(Grip::Turn(1)));
        assert_eq!(grip(&handles, [64.0, 136.0]), Some(Grip::Round(3)));
        assert_eq!(grip(&handles, [100.0, 100.0]), Some(Grip::Body));
        assert_eq!(grip(&handles, [100.0, 160.0]), None);
        assert_eq!(grip(&handles, [190.0, 40.0]), None);
        handles = Handles::default();
        assert_eq!(grip(&handles, [152.0, 48.0]), None);
        assert_eq!(grip(&handles, [149.0, 51.0]), Some(Grip::Body));
        // At equal distances from the center, the bottom right one.
        handles.resize = Resize::Number;
        assert_eq!(grip(&handles, [151.0, 151.0]), Some(Grip::Corner(2)));
        assert_eq!(grip(&handles, [49.0, 49.0]), None);
    }

    #[test]
    fn handles_do_not_overlap() {
        let corners = |side| {
            let editing = rectangle([50, 50], [100, side], 0.0);
            let corners = editing.scene().elements()[0].corners();
            assert_eq!(corners.len(), 4);
            round_handles(&selection(&editing), &corners, 2.0)
        };
        assert!(corners(19).is_empty());
        let places = corners(20);
        assert_eq!(places.len(), 4);
        for (i, a) in places.iter().enumerate() {
            for b in &places[..i] {
                assert!(distance(*a, *b) * 2.0 > 10.0);
            }
        }
    }

    #[test]
    fn snapping_finds_edges_and_centers() {
        let other = area(100, 100, 50, 50);
        let snap = |moving, zoom| snap(moving, &[other], SCREEN, zoom);
        // The left edge of the screen, and the bottom of the other element.
        let (offset, guides) = snap(area(3, 153, 20, 9), 1.0);
        assert_eq!(
            (offset, &guides[..]),
            ([-3, -3], &[Guide::X(0), Guide::Y(150)][..])
        );
        // The center of the screen across.
        let (offset, guides) = snap(area(148, 300, 20, 21), 1.0);
        assert_eq!((offset, &guides[..]), ([2, 0], &[Guide::X(160)][..]));
        // Nothing is near, and nearness is measured on the PC's screen.
        assert_eq!(snap(area(35, 300, 21, 21), 1.0), ([0, 0], vec![]));
        assert_eq!(snap(area(4, 300, 21, 21), 1.0).0, [-4, 0]);
        assert_eq!(snap(area(4, 300, 21, 21), 2.0).0, [0, 0]);
        // The nearest one wins.
        assert_eq!(snap(area(98, 300, 60, 21), 1.0).0, [2, 0]);
    }

    #[test]
    fn an_element_cannot_leave_the_screen() {
        let keep = |moving| keep_reachable(moving, SCREEN);
        assert_eq!(keep(area(-90, 470, 100, 100)), [0, 0]);
        assert_eq!(keep(area(-91, 471, 100, 100)), [1, -1]);
        assert_eq!(keep(area(315, -500, 100, 100)), [-5, 410]);
        assert_eq!(keep(area(-4, 479, 4, 4)), [4, -3]);
        assert_eq!(keep(area(i32::MIN, i32::MAX, 1, 1))[1], 479 - i32::MAX);
    }

    #[test]
    fn the_opposite_corner_stays() {
        for degrees in [0.0, 30.0, 90.0, 215.0] {
            for (grip, from_center) in (0..4)
                .flat_map(|i| [Grip::Corner(i), Grip::Side(i)])
                .flat_map(|grip| [(grip, false), (grip, true)])
            {
                let mut editing = rectangle([100, 200], [81, 40], degrees);
                let old = selection(&editing);
                let way = way(grip).unwrap();
                // A place on the element, from -1 to 1 along its sides.
                let place = |corners: &[Point; 4], [x, y]: Point| {
                    let quad = Quad::new(corners);
                    quad.at([x * quad.half[0], y * quad.half[1]])
                };
                let opposite = match from_center {
                    true => [0.0; 2],
                    false => way.map(|v| -v),
                };
                let fixed = place(&old.corners, opposite);
                for by in [[13.0, 24.0], [-300.0, 7.0], [0.0, 0.0], [90.0, -250.0]] {
                    let keys = Resizing {
                        from_center,
                        ..Resizing::default()
                    };
                    let (at, size) = resized(&old, degrees, way, by, keys);
                    editing
                        .change(None, |document| {
                            document.set(0, "at", pair_value(at.map(i64::from)));
                            document.set(0, "size", pair_value(sides(size).map(i64::from)));
                        })
                        .unwrap();
                    let new = selection(&editing).corners;
                    let moved = distance(place(&new, opposite), fixed);
                    let most = match (from_center, degrees % 90.0 == 0.0) {
                        // An odd size has its center between two pixels.
                        (true, _) => 1.0,
                        (false, true) => 1e-6,
                        (false, false) => 1.0,
                    };
                    assert!(moved <= most, "{degrees} {grip:?} {by:?}: {moved}");
                    assert!(size.width >= 1 && size.height >= 1);
                    if let Grip::Corner(corner) = grip
                        && size.width > 1
                        && size.height > 1
                    {
                        let missed = distance(new[corner], add(old.corners[corner], by));
                        assert!(missed <= 1.5, "{degrees} {corner} {by:?}: {missed}");
                    }
                }
            }
        }
    }

    #[test]
    fn keys_decide_what_stays() {
        let old = selected([100, 100], [100, 80], 0.0);
        let resized = |way, keeps_ratio, from_center| {
            let keys = Resizing {
                keeps_ratio,
                from_center,
            };
            resized(&old, 0.0, way, [20.0, 10.0], keys)
        };
        let [corner, side] = [[1.0, 1.0], [1.0, 0.0]];
        assert_eq!(resized(corner, false, false), ([100, 100], size(120, 90)));
        assert_eq!(resized(corner, true, false), ([100, 100], size(120, 96)));
        assert_eq!(resized(corner, false, true), ([80, 90], size(140, 100)));
        assert_eq!(resized(corner, true, true), ([80, 84], size(140, 112)));
        assert_eq!(resized(side, false, false), ([100, 100], size(120, 80)));
        assert_eq!(resized(side, true, false), ([100, 92], size(120, 96)));
        assert_eq!(resized(side, false, true), ([80, 100], size(140, 80)));
        assert_eq!(resized(side, true, true), ([80, 84], size(140, 112)));
        let shrunk = super::resized(
            &selected([0, 0], [80, 40], 0.0),
            0.0,
            [-1.0, -1.0],
            [40.0, 38.0],
            Resizing {
                keeps_ratio: true,
                from_center: false,
            },
        );
        assert_eq!(shrunk, ([40, 20], size(40, 20)));
    }

    #[test]
    fn a_turned_side_follows_the_pointer() {
        let old = selected([100, 100], [100, 80], 90.0);
        // Its right side is at the bottom now.
        let resized = |down| resized(&old, 90.0, [1.0, 0.0], [0.0, down], Resizing::default());
        assert_eq!(resized(20.0), ([90, 110], size(120, 80)));
        // Never less than a pixel.
        assert_eq!(resized(-500.0).1, size(1, 80));
    }

    #[test]
    fn sides_can_be_grabbed() {
        let editing = rectangle([50, 50], [100, 100], 0.0);
        let selection = selection(&editing);
        let mut handles = Handles {
            resize: Resize::Box,
            round: editing.scene().elements()[0].corners(),
            turns: true,
        };
        for (point, expected) in [
            ([153.0, 100.0], Some(Grip::Side(1))),
            ([147.0, 100.0], Some(Grip::Side(1))),
            ([145.0, 100.0], Some(Grip::Body)),
            ([155.0, 100.0], None),
            ([100.0, 47.0], Some(Grip::Side(0))),
            ([100.0, 153.0], Some(Grip::Side(2))),
            ([47.0, 100.0], Some(Grip::Side(3))),
            ([152.0, 48.0], Some(Grip::Corner(1))),
            ([64.0, 136.0], Some(Grip::Round(3))),
            ([158.0, 42.0], Some(Grip::Turn(1))),
        ] {
            let found = grip(&selection, &handles, point, 1.0);
            assert_eq!(found, expected, "{point:?}");
        }
        handles.resize = Resize::Number;
        let inside = grip(&selection, &handles, [147.0, 100.0], 1.0);
        assert_eq!(inside, Some(Grip::Body));
    }

    #[test]
    fn scaling_follows_the_pointer() {
        let scale = |to| scaled(26.0, [10.0, 10.0], [40.0, 50.0], to);
        assert_eq!(scale([70.0, 90.0]), 52.0);
        assert_eq!(scale([40.0, 50.0]), 26.0);
        assert!(scale([10.0, 10.0]) > 0.0);
        let from_pivot = scaled(26.0, [10.0, 10.0], [10.0, 10.0], [12.0, 10.0]);
        assert!(from_pivot.is_finite() && from_pivot > 0.0);
    }

    #[test]
    fn the_radius_follows_the_corner() {
        let corner = Corner {
            at: [100.0, 0.0],
            inward: [-1.0, 1.0],
            radius: 5.0,
        };
        assert_eq!(rounded(&corner, at_radius(&corner, 12.0)), 12.0);
        assert_eq!(rounded(&corner, [90.0, 20.0]), 15.0);
        assert_eq!(rounded(&corner, [120.0, -20.0]), 0.0);
    }

    #[test]
    fn turning_keeps_to_steps() {
        let turned = |degrees, to, in_steps| turned(degrees, [0.0, 0.0], [10.0, 0.0], to, in_steps);
        assert_eq!(turned(0.0, [0.0, 5.0], false), 90.0);
        assert_eq!(turned(170.0, [0.0, 5.0], false), -100.0);
        assert_eq!(turned(0.0, [10.0, 1.0], false), 5.7);
        assert_eq!(turned(0.0, [10.0, 1.0], true), 0.0);
        assert_eq!(turned(7.0, [10.0, 1.0], true), 15.0);
        assert_eq!(turned(-180.0, [10.0, 0.0], false).abs(), 180.0);
        for to in 0..360 {
            let (y, x) = f64::from(to).to_radians().sin_cos();
            let angle = turned(33.3, [x, y], false);
            assert!((-180.0..=180.0).contains(&angle));
            assert!(((angle * 10.0).round() / 10.0 - angle).abs() < 1e-9);
            assert_eq!(
                number_value(turned(33.3, [x, y], true))
                    .as_integer()
                    .unwrap()
                    % 15,
                0
            );
        }
    }
}
