//! Working out how a line is aligned, which PDFs don't say: from the lines
//! above and below it, the box or table cell it's in, and the page.

use serde::Serialize;
use ts_rs::TS;

use super::lines::{Edge, Line, Place};

/// What of a line stays in place when its text changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LineAlign {
    #[default]
    Left,
    Center,
    Right,
    /// Stretched to both sides, like the other lines of its paragraph.
    Justify,
}

/// Sets every line's alignment. `page` is where the page starts and ends
/// from left to right.
pub(super) fn align(lines: &mut [Line], edges: &[Edge], page: (f32, f32)) {
    let places: Vec<Place> = lines.iter().map(|l| l.place).collect();
    for (i, line) in lines.iter_mut().enumerate() {
        line.align = of(i, line.rtl, &places, edges, page).unwrap_or(if line.rtl {
            LineAlign::Right
        } else {
            LineAlign::Left
        });
    }
}

fn of(
    i: usize,
    rtl: bool,
    places: &[Place],
    edges: &[Edge],
    page: (f32, f32),
) -> Option<LineAlign> {
    let place = &places[i];
    // Positions this close (in points) are the same.
    let close = (0.2 * place.size).clamp(1.0, 4.0);
    let upright = place.way.0 > 0.99;
    let cell = upright.then(|| cell(place, edges, close)).flatten();
    let page_width = page.1 - page.0;

    // Words alone rarely fill a line to the same width: these were stretched.
    // (Nearly the same is just two centred lines.)
    let exact = (0.02 * place.size).max(0.3);
    let long = |p: &Place| p.to - p.from > 12.0 * p.size;
    let stretched = |a: &Place, b: &Place| {
        (a.from - b.from).abs() < exact && (a.to - b.to).abs() < exact && long(a)
    };
    let mut votes = [0; 3];
    for other in neighbours(place, places) {
        if stretched(place, other) {
            return Some(LineAlign::Justify);
        }
        let left = (other.from - place.from).abs() < close;
        let right = (other.to - place.to).abs() < close;
        let middle = (other.from + other.to - place.from - place.to).abs() < 2.0 * close;
        // The first line of a stretched paragraph may start further in.
        let end = if rtl {
            other.from - place.from
        } else {
            other.to - place.to
        };
        if end.abs() < exact && long(place) && long(other) {
            return Some(LineAlign::Justify);
        }
        match (left, right, middle) {
            (true, false, false) => votes[0] += 1,
            (false, true, false) => votes[2] += 1,
            (false, false, true) => votes[1] += 1,
            _ => {}
        }
    }

    match votes {
        [l, c, r] if l > c.max(r) => return Some(LineAlign::Left),
        [l, c, r] if r > c.max(l) => return Some(LineAlign::Right),
        [l, c, r] if c > l.max(r) => return Some(LineAlign::Center),
        _ => {}
    }

    // In the middle of a cell or box, with room on both sides.
    if let Some((left, right)) = cell
        && right - left < 0.9 * page_width
        && centred(place, left, right, close)
    {
        return Some(LineAlign::Center);
    }

    // Against one side of its cell.
    if let Some((left, right)) = cell {
        let (before, after) = (place.from - left, right - place.to);
        if before.min(after) < place.size && before.max(after) > 2.0 * place.size {
            return Some(if before < after {
                LineAlign::Left
            } else {
                LineAlign::Right
            });
        }
    }

    // In the middle of the page, and not just as wide as its text.
    let column = places
        .iter()
        .filter(|p| p.same_way(place))
        .fold((f32::MAX, f32::MIN), |c, p| {
            (c.0.min(p.from), c.1.max(p.to))
        });
    let inside = place.from > column.0 + place.size && place.to < column.1 - place.size;
    (upright && inside && centred(place, page.0, page.1, close)).then_some(LineAlign::Center)
}

fn centred(place: &Place, left: f32, right: f32, close: f32) -> bool {
    let (before, after) = (place.from - left, right - place.to);
    (before - after).abs() < 2.0 * close && before.min(after) > 0.5 * place.size
}

/// The nearest edges on both sides of a line, reaching past its middle.
fn cell(place: &Place, edges: &[Edge], close: f32) -> Option<(f32, f32)> {
    let middle = place.across + 0.3 * place.size;
    let mut found = (f32::MIN, f32::MAX);
    for edge in edges {
        if edge.bottom > middle || edge.top < middle {
            continue;
        }
        if edge.x <= place.from + close {
            found.0 = found.0.max(edge.x);
        } else if edge.x >= place.to - close {
            found.1 = found.1.min(edge.x);
        }
    }
    (found.0 > f32::MIN && found.1 < f32::MAX).then_some(found)
}

/// The lines right above and below that look like part of the same text: two
/// each way, so a paragraph's short last line doesn't decide alone.
fn neighbours<'a>(place: &'a Place, places: &'a [Place]) -> impl Iterator<Item = &'a Place> {
    let near = |up: bool| {
        let mut found: Vec<(f32, &Place)> = places
            .iter()
            .filter_map(|p| {
                let away = (p.across - place.across) * if up { 1.0 } else { -1.0 };
                let alike = p.same_way(place)
                    && (p.size - place.size).abs() < 0.1 * place.size
                    && p.from < place.to
                    && p.to > place.from;
                (alike && away > 0.5 * place.size && away < 5.0 * place.size).then_some((away, p))
            })
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The first has to be close, the second as close to the first.
        let step = found.first().map_or(0.0, |f| f.0);
        let next = found.get(1).is_some_and(|f| f.0 < 2.3 * step);
        let count = if step > 2.6 * place.size {
            0
        } else {
            1 + usize::from(next)
        };
        found.truncate(count);
        found
    };
    near(true).into_iter().chain(near(false)).map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of size 10, 14 apart, from the top.
    fn places(ends: &[(f32, f32)]) -> Vec<Place> {
        let place = |(i, &(from, to))| Place {
            way: (1.0, 0.0),
            across: 700.0 - i as f32 * 14.0,
            from,
            to,
            size: 10.0,
        };
        ends.iter().enumerate().map(place).collect()
    }

    fn all(ends: &[(f32, f32)], edges: &[Edge]) -> Vec<Option<LineAlign>> {
        read(true, ends, edges)
    }

    fn read(rtl: bool, ends: &[(f32, f32)], edges: &[Edge]) -> Vec<Option<LineAlign>> {
        let places = places(ends);
        (0..places.len())
            .map(|i| of(i, rtl, &places, edges, (0.0, 600.0)))
            .collect()
    }

    #[test]
    fn follows_the_lines_around_it() {
        use LineAlign::*;
        let left = [(50.0, 300.0), (50.0, 420.0), (50.0, 390.0)];
        assert_eq!(read(false, &left, &[]), [Some(Left); 3]);
        let right = [(300.0, 550.0), (120.0, 550.0), (200.0, 550.0)];
        assert_eq!(all(&right, &[]), [Some(Right); 3]);
        let middle = [(100.0, 300.0), (150.0, 250.0), (120.0, 280.0)];
        assert_eq!(all(&middle, &[]), [Some(Center); 3]);
        // A stretched paragraph starts further in, and ends in a short line
        // (right to left here); being in a box changes nothing.
        let justified = [(50.0, 530.0), (50.0, 550.0), (50.0, 550.0), (320.0, 550.0)];
        let side = |x| Edge {
            x,
            bottom: 600.0,
            top: 800.0,
        };
        for edges in [&[][..], &[side(30.0), side(570.0)]] {
            assert_eq!(
                all(&justified, edges),
                [Some(Justify), Some(Justify), Some(Justify), Some(Right)]
            );
        }
        assert_eq!(all(&[(50.0, 200.0)], &[]), [None]);
    }

    #[test]
    fn finds_the_middle_of_cells_and_pages() {
        use LineAlign::*;
        let edge = |x| Edge {
            x,
            bottom: 600.0,
            top: 800.0,
        };
        let edges = [edge(50.0), edge(150.0), edge(300.0)];
        assert_eq!(all(&[(85.0, 115.0)], &edges), [Some(Center)]);
        assert_eq!(all(&[(155.0, 190.0)], &edges), [Some(Left)]);
        assert_eq!(all(&[(240.0, 296.0)], &edges), [Some(Right)]);
        // A heading in the middle of the page, far above a wide paragraph.
        let mut places = places(&[(250.0, 350.0), (50.0, 550.0)]);
        places[1].across = 500.0;
        let of = |i| of(i, true, &places, &[], (0.0, 600.0));
        assert_eq!([of(0), of(1)], [Some(Center), None]);
    }
}
