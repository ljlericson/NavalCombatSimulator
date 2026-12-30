//! Finding a way across the sea that keeps clear of land and shallow water.

use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    rc::Rc,
};

use glam::Vec2;

use crate::terrain::{Heightmap, distance_field};

/// The chart is a grid with squares of at least this size.
const MIN_SQUARE: f32 = 60.0;
/// Larger areas get larger squares, so that a chart never takes much memory.
const MAX_SQUARES_PER_SIDE: f32 = 768.0;
/// Squares of open sea around the land.
const BORDER: f32 = 12.0;
/// Keep at least this many metres away from water that is too shallow, and
/// prefer the second distance where there is room.
const MIN_CLEARANCE: f32 = 80.0;
const GOOD_CLEARANCE: f32 = 500.0;

/// Everything that sticks up from the ocean floor.
#[derive(Default)]
pub struct Seabed {
    pieces: Vec<(Rc<Heightmap>, Vec2)>,
    /// Built when first needed, by draught in whole metres.
    charts: HashMap<u32, Rc<Chart>>,
}

impl Seabed {
    /// Each heightmap comes with the position of its north-west corner.
    pub fn new(pieces: Vec<(Rc<Heightmap>, Vec2)>) -> Self {
        Self {
            pieces,
            charts: HashMap::new(),
        }
    }

    /// No land at all?
    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// The corners of the area that contains all land.
    pub fn bounds(&self) -> Option<(Vec2, Vec2)> {
        self.pieces
            .iter()
            .map(|(map, corner)| (*corner, *corner + map.size()))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// Height of the ground or sea floor, or `None` over open sea.
    pub fn height(&self, position: Vec2) -> Option<f32> {
        self.pieces
            .iter()
            .filter_map(|(map, corner)| map.height(position - corner))
            .reduce(f32::max)
    }

    /// The chart for ships that need this much water, or `None` without land.
    pub fn chart(&mut self, depth: f32) -> Option<Rc<Chart>> {
        if self.pieces.is_empty() {
            return None;
        }
        let depth = depth.max(0.0).ceil() as u32;
        let chart = self
            .charts
            .entry(depth)
            .or_insert_with(|| Rc::new(Chart::new(&self.pieces, depth as f32)));
        Some(chart.clone())
    }
}

/// A grid of where a ship of a certain draught can go. Everything outside it is
/// open sea.
pub struct Chart {
    corner: Vec2,
    square: f32,
    columns: usize,
    rows: usize,
    /// Metres to the nearest square that is too shallow.
    clearance: Vec<f32>,
    /// Squares with the same number can reach each other. 0 can't be entered.
    region: Vec<u32>,
}

impl Chart {
    fn new(pieces: &[(Rc<Heightmap>, Vec2)], depth: f32) -> Self {
        let mut low = Vec2::MAX;
        let mut high = Vec2::MIN;
        let mut square = MIN_SQUARE;
        for (map, corner) in pieces {
            low = low.min(*corner);
            high = high.max(*corner + map.size());
            // Every square must contain points of the heightmap.
            square = square.max(map.cell * 1.5);
        }
        square = square.max((high - low).max_element() / MAX_SQUARES_PER_SIDE);
        let corner = low - BORDER * square;
        let size = ((high - low) / square).ceil() + BORDER * 2.0;
        let (columns, rows) = (size.x as usize, size.y as usize);

        let mut deep = vec![true; columns * rows];
        for (map, map_corner) in pieces {
            for (i, height) in map.heights.iter().enumerate() {
                if *height > -depth {
                    let side = map.side as usize;
                    let point = Vec2::new((i % side) as f32, (i / side) as f32) * map.cell;
                    let at = (*map_corner + point - corner) / square;
                    deep[at.y as usize * columns + at.x as usize] = false;
                }
            }
        }
        let mut clearance = distance_field(&deep, columns);
        clearance.iter_mut().for_each(|c| *c *= square);
        let mut chart = Self {
            corner,
            square,
            columns,
            rows,
            region: Vec::new(),
            clearance,
        };
        chart.region = chart.find_regions();
        chart
    }

    fn find_regions(&self) -> Vec<u32> {
        let mut region = vec![0; self.clearance.len()];
        let mut count = 0;
        for start in 0..region.len() {
            if region[start] != 0 || !self.can_enter(start) {
                continue;
            }
            count += 1;
            region[start] = count;
            let mut queue = vec![start];
            while let Some(i) = queue.pop() {
                for (n, _) in self.neighbours(i) {
                    if region[n] == 0 && self.can_enter(n) {
                        region[n] = count;
                        queue.push(n);
                    }
                }
            }
        }
        region
    }

    fn can_enter(&self, index: usize) -> bool {
        self.clearance[index] >= MIN_CLEARANCE
    }

    fn square_at(&self, position: Vec2) -> Option<usize> {
        let at = (position - self.corner) / self.square;
        let inside =
            at.min_element() >= 0.0 && at.x < self.columns as f32 && at.y < self.rows as f32;
        inside.then(|| at.y as usize * self.columns + at.x as usize)
    }

    fn center(&self, index: usize) -> Vec2 {
        let at = Vec2::new((index % self.columns) as f32, (index / self.columns) as f32);
        self.corner + (at + 0.5) * self.square
    }

    /// The eight squares around one, with the distance in squares.
    fn neighbours(&self, index: usize) -> impl Iterator<Item = (usize, f32)> + use<> {
        let (columns, rows) = (self.columns as isize, self.rows as isize);
        let (x, y) = (index as isize % columns, index as isize / columns);
        (0..9).filter_map(move |i| {
            let (dx, dy) = (i % 3 - 1, i / 3 - 1);
            let (nx, ny) = (x + dx, y + dy);
            let exists = nx >= 0 && ny >= 0 && nx < columns && ny < rows && i != 4;
            let distance = ((dx * dx + dy * dy) as f32).sqrt();
            exists.then(|| ((ny * columns + nx) as usize, distance))
        })
    }

    /// Can a ship sail straight from one point to the other?
    pub fn is_clear(&self, from: Vec2, to: Vec2) -> bool {
        let steps = (from.distance(to) / (self.square * 0.5)).ceil().max(1.0);
        // A ship that already is too close must still be able to leave.
        let start = self
            .square_at(from)
            .map_or(MIN_CLEARANCE, |i| self.clearance[i]);
        let needed = MIN_CLEARANCE.min(start);
        (1..=steps as usize).all(|i| {
            let at = from.lerp(to, i as f32 / steps);
            self.square_at(at)
                .is_none_or(|i| self.clearance[i] >= needed && self.clearance[i] > 0.0)
        })
    }

    /// The nearest square that can be entered, out to the whole chart. With
    /// `region`, only squares that can be reached from there count.
    fn nearest_open(&self, position: Vec2, region: Option<u32>) -> Option<usize> {
        let suits = |i: usize| match region {
            Some(region) => self.region[i] == region,
            None => self.region[i] != 0,
        };
        let at = ((position - self.corner) / self.square).clamp(
            Vec2::ZERO,
            Vec2::new(self.columns as f32 - 1.0, self.rows as f32 - 1.0),
        );
        let home = at.y as usize * self.columns + at.x as usize;
        if suits(home) {
            return Some(home);
        }
        (0..self.region.len())
            .filter(|&i| suits(i))
            .min_by(|&a, &b| {
                let distance = |i: usize| self.center(i).distance_squared(position);
                distance(a).total_cmp(&distance(b))
            })
    }

    /// Can a ship get from one place to the other, whatever the way?
    pub fn is_reachable(&self, from: Vec2, to: Vec2) -> bool {
        // The first square is open sea and connected to everything outside.
        let region = match self.square_at(to) {
            Some(square) => self.region[square],
            None => self.region[0],
        };
        self.nearest_open(from, None)
            .is_some_and(|start| self.region[start] == region)
    }

    /// The place closest to `to` that can be reached.
    pub fn nearest_reachable(&self, from: Vec2, to: Vec2) -> Vec2 {
        if self.is_reachable(from, to) {
            return to;
        }
        self.nearest_open(from, None)
            .and_then(|start| self.nearest_open(to, Some(self.region[start])))
            .map_or(from, |square| self.center(square))
    }

    /// Points to sail past, the last one being the destination. If that is on
    /// land or out of reach, the route ends at the closest point that isn't.
    pub fn route(&self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        if self.is_clear(from, to) {
            return vec![to];
        }
        let to = self.nearest_reachable(from, to);
        let Some(start) = self.nearest_open(from, None) else {
            return Vec::new();
        };
        let Some(goal) = self.nearest_open(to, Some(self.region[start])) else {
            return Vec::new();
        };
        let mut points: Vec<Vec2> = self
            .search(start, goal)
            .into_iter()
            .map(|i| self.center(i))
            .collect();
        points.push(to);
        self.straighten(from, points)
    }

    /// The A* search: always continue from the most promising square.
    fn search(&self, start: usize, goal: usize) -> Vec<usize> {
        let target = self.center(goal);
        let estimate = |i: usize| self.center(i).distance(target) / self.square;
        // Whole numbers, because the heap needs a strict order.
        let rank = |cost: f32| Reverse((cost * 64.0) as u32);
        let mut cost = vec![f32::MAX; self.region.len()];
        let mut previous = vec![usize::MAX; self.region.len()];
        let mut open = BinaryHeap::from([(rank(estimate(start)), start)]);
        let mut done = vec![false; self.region.len()];
        cost[start] = 0.0;
        while let Some((_, i)) = open.pop() {
            if i == goal {
                break;
            }
            if std::mem::replace(&mut done[i], true) {
                continue;
            }
            for (n, distance) in self.neighbours(i) {
                if !self.can_enter(n) {
                    continue;
                }
                let closeness = 1.0 - (self.clearance[n] / GOOD_CLEARANCE).min(1.0);
                let new_cost = cost[i] + distance * (1.0 + 2.0 * closeness);
                if new_cost < cost[n] {
                    cost[n] = new_cost;
                    previous[n] = i;
                    open.push((rank(new_cost + estimate(n)), n));
                }
            }
        }
        let mut path = vec![goal];
        while let Some(&i) = path.last()
            && previous[i] != usize::MAX
        {
            path.push(previous[i]);
        }
        path.reverse();
        path
    }

    /// Leave out every point that the ship can go past in a straight line.
    fn straighten(&self, from: Vec2, points: Vec<Vec2>) -> Vec<Vec2> {
        let mut kept = Vec::new();
        let mut at = from;
        for pair in points.windows(2) {
            if !self.is_clear(at, pair[1]) {
                kept.push(pair[0]);
                at = pair[0];
            }
        }
        kept.extend(points.last());
        kept
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// 10 km of sea, 40 m deep, with a wall from the north edge to near the
    /// south edge, and a lake in the middle of the wall.
    pub fn walled() -> Seabed {
        let side = 257;
        let heights = (0..side * side)
            .map(|i| {
                let (x, y) = (i % side, i / side);
                let wall = (110..150).contains(&x) && y < 200;
                let lake = (120..140).contains(&x) && (90..110).contains(&y);
                if wall && !lake { 50.0 } else { -40.0 }
            })
            .collect();
        let map = Heightmap {
            heights,
            side: side as u32,
            cell: 10_000.0 / 256.0,
            min: -40.0,
            max: 50.0,
        };
        Seabed::new(vec![(Rc::new(map), Vec2::ZERO)])
    }

    fn is_safe(chart: &Chart, from: Vec2, route: &[Vec2]) -> bool {
        let mut at = from;
        route.iter().all(|&next| {
            let clear = chart.is_clear(at, next);
            at = next;
            clear
        })
    }

    #[test]
    fn routes_go_around_land() {
        let chart = walled().chart(10.0).unwrap();
        let (from, to) = (Vec2::new(2000.0, 3000.0), Vec2::new(8000.0, 3000.0));
        assert!(!chart.is_clear(from, to));
        let route = chart.route(from, to);
        assert_eq!(route.last(), Some(&to));
        assert!(route.len() > 1 && route.len() < 8, "{route:?}");
        assert!(is_safe(&chart, from, &route));
    }

    #[test]
    fn open_water_needs_no_detour() {
        let chart = walled().chart(10.0).unwrap();
        let to = Vec2::new(3000.0, 9000.0);
        assert_eq!(chart.route(Vec2::new(1000.0, 1000.0), to), [to]);
        // Also outside the chart.
        let far = Vec2::new(-30_000.0, 0.0);
        assert_eq!(chart.route(Vec2::new(-20_000.0, 500.0), far), [far]);
    }

    #[test]
    fn impossible_destinations_end_as_close_as_possible() {
        let chart = walled().chart(10.0).unwrap();
        let from = Vec2::new(2000.0, 3000.0);
        let on_land = chart.route(from, Vec2::new(4500.0, 3000.0));
        let end = *on_land.last().unwrap();
        assert!(end.x < 4300.0 && end.x > 3900.0, "{end}");
        // The lake is deep enough, but there is no way in.
        let in_lake = chart.route(from, Vec2::new(5080.0, 3900.0));
        assert!(is_safe(&chart, from, &in_lake));
        assert!(!in_lake.is_empty());
    }
}
