//! The side scrape before a purge (`prime_tower_side_scrape`, Bambu Studio
//! 2.9.1's; set by the presets of the H3C and the P3C): after a change of
//! filament the nozzle goes down beside the tower, still pulled back, and
//! wipes what hangs from it off on the tower's side, up a slope and along
//! the wall, before it goes to where the purge starts (WipeTower.cpp
//! `toolchange_side_scrape`, `side_wall_straight_along_range`,
//! `outer_wall_extreme_at`).
//!
//! Travel only. How high it goes is left to the G-code's writer, which
//! knows where the layer is laid.

use edge_geom::Polygon;

use super::writer::{V2, unscaled};

const EPSILON: f32 = 1e-4;

/// The settings of the scrape (`prime_tower_side_scrape_*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SideScrape {
    /// On the left and right walls, not the front and back ones (`_face`).
    pub left_right: bool,
    /// How far out the slope starts, in mm (`_length`).
    pub length: f32,
    /// How far down it starts (`_height`).
    pub height: f32,
    /// In mm/min (`_speed`).
    pub speed: f32,
    /// How far off the wall it ends and runs on (`_wall_gap`).
    pub wall_gap: f32,
    /// How far apart its starts along a wall are (`_point_spacing`).
    pub spacing: f32,
    /// How far along the wall it goes after the slope (`_along_length`).
    pub along: f32,
}

impl SideScrape {
    /// How far outside the tower's wall it takes the nozzle
    /// (`prime_tower_side_scrape_margin`).
    pub fn reach(&self) -> f32 {
        (self.wall_gap + self.length).max(0.0)
    }
}

/// How high a scrape goes (`SideScrapeZ`), in mm.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrapeHeight {
    /// Where it starts, on a tower laid at the print's own heights.
    pub low: f32,
    /// How far below the layer's top that is.
    pub depth: f32,
    /// What is to stay between it and the top of the tower's first layer,
    /// for a tower that is lower than the print.
    pub above_base: f32,
}

/// The way a scrape goes, in the tower's frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Way {
    /// Outside the wall, where it goes down.
    pub start: V2,
    /// At the wall, where it is up again.
    pub at_wall: V2,
    /// On along the wall.
    pub along: Vec<V2>,
    pub height: ScrapeHeight,
}

/// The tower at the layer a scrape is on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tower {
    pub width: f32,
    pub depth: f32,
    /// The width of its lines.
    pub line: f32,
    /// The layer's top, its height, and how far up its frame is laid.
    pub z: f32,
    pub height: f32,
    pub y_shift: f32,
    /// The lowest the nozzle may go beside it, and how far that is above
    /// the top of its first layer (`side_scrape_z_floor`).
    pub floor: f32,
    pub above_base: f32,
    /// It is laid in slabs (`m_merged_slabs_active`): a wall is drawn once
    /// for all the layers of its slab, on top.
    pub slabs: bool,
    /// The corners the purges start at are given out by their blocks'
    /// visits (`plan_entry_phases`), not by the layer's number.
    pub planned: bool,
}

/// The walls and brim loops laid so far, by the height of their layer
/// (`m_scrape_walls`), how many scrapes there were (`m_side_scrape_seq`),
/// and how many of them went by their purge's start on the left and the
/// right wall (`m_side_scrape_wall_seq`).
#[derive(Clone, Debug, Default)]
pub(crate) struct Walls {
    laid: Vec<(f32, Vec<Vec<V2>>)>,
    turn: usize,
    turns: [usize; 2],
}

impl Walls {
    /// `record_scrape_wall`.
    pub fn record(&mut self, z: f32, y_shift: f32, wall: &Polygon) {
        let mut ring: Vec<V2> = (wall.points.iter())
            .map(|point| {
                let (x, y) = unscaled(*point);
                (x, y + y_shift)
            })
            .collect();
        ring.extend(ring.first().copied());
        match self.laid.last_mut() {
            Some((at, rings)) if *at == z => rings.push(ring),
            _ => self.laid.push((z, vec![ring])),
        }
    }

    /// How far out the wall of the layer nearest `z` reaches at `along`, on
    /// one side (`outer_wall_extreme_at`).
    fn reach_at(
        &self,
        z: f32,
        tower: &Tower,
        across_x: bool,
        positive: bool,
        along: f32,
    ) -> Option<f32> {
        let near = tower.height * 0.5 + EPSILON;
        let mut best = near;
        let mut rings = None;
        for (at, laid) in self.laid.iter().rev().take(4).rev() {
            let off = (at - z).abs();
            if off <= best {
                best = off;
                rings = Some(laid);
            }
        }
        // Beside a layer between the tops of two slabs is the last wall drawn
        // below it.
        if rings.is_none() && tower.slabs {
            let below = (self.laid.iter().rev()).find(|(at, _)| *at <= z + near);
            rings = below.map(|(_, laid)| laid);
        }
        let turned = |p: V2| if across_x { p } else { (p.1, p.0) };
        (rings?.iter())
            .flat_map(|ring| ring.windows(2))
            .filter_map(|ends| {
                let (a, b) = (turned(ends[0]), turned(ends[1]));
                if (a.1 - along) * (b.1 - along) > 0.0 || (b.1 - a.1).abs() < EPSILON {
                    return None;
                }
                Some(a.0 + (along - a.1) / (b.1 - a.1) * (b.0 - a.0))
            })
            .reduce(|a, b| if positive { a.max(b) } else { a.min(b) })
    }

    /// The further out of the walls of the layer and the one below it.
    fn reach(&self, tower: &Tower, across_x: bool, positive: bool, along: f32) -> Option<f32> {
        [tower.z - tower.height, tower.z]
            .into_iter()
            .filter_map(|z| self.reach_at(z, tower, across_x, positive, along))
            .reduce(|a, b| if positive { a.max(b) } else { a.min(b) })
    }

    /// The stretch of a wall that runs straight, out from its middle: ribs
    /// and rounded corners come near its ends only
    /// (`side_wall_straight_along_range`).
    fn straight(&self, tower: &Tower, across_x: bool, positive: bool) -> Option<(f32, f32)> {
        let extent = if across_x { tower.depth } else { tower.width };
        if extent <= EPSILON {
            return None;
        }
        let count = 32.max((f64::from(extent) / 0.25).round() as usize);
        let step = extent / count as f32;
        let wall: Vec<Option<f32>> = (0..=count)
            .map(|i| self.reach(tower, across_x, positive, step * i as f32))
            .collect();
        let middle = count / 2;
        let seed = (0..=count).find_map(|d| {
            (middle.checked_sub(d).filter(|at| wall[*at].is_some()))
                .or(Some(middle + d).filter(|at| wall.get(*at).is_some_and(Option::is_some)))
        })?;
        let edge = wall[seed]?;
        let tolerance = 0.02f32.max(0.05 * tower.line);
        let flat = |at: usize| wall[at].is_some_and(|reach| (reach - edge).abs() <= tolerance);
        let (mut low, mut high) = (seed, seed);
        while low > 0 && flat(low - 1) {
            low -= 1;
        }
        while high < count && flat(high + 1) {
            high += 1;
        }
        let seed = step * seed as f32;
        Some((
            (step * low as f32 + step).min(seed),
            (step * high as f32 - step).max(seed),
        ))
    }

    /// The way of the next scrape, which ends at `purge`; none where the
    /// tower is too low yet or has no wall to scrape on. The walls of a pair
    /// take turns, and the starts go along them; but where the purges' own
    /// corners are planned, the left and right walls go by the side the
    /// purge starts at, so that the nozzle does not cross the tower's top
    /// after the scrape, and each counts its own.
    pub fn scrape(&mut self, settings: &SideScrape, tower: &Tower, purge: V2) -> Option<Way> {
        let across_x = settings.left_right;
        let turn = self.turn;
        self.turn += 1;
        let extent = if across_x { tower.width } else { tower.depth };
        let length = settings.length.min(extent / 2.0 - tower.line);
        if length <= EPSILON || settings.height <= EPSILON {
            return None;
        }
        let by_purge = across_x && tower.planned;
        let positive = if by_purge {
            purge.0 > 0.5 * tower.width
        } else {
            turn.is_multiple_of(2)
        };
        let outward = if positive { 1.0f32 } else { -1.0 };
        let (from, to) = self.straight(tower, across_x, positive)?;
        let margin = tower.line.min(0.25 * (to - from));
        let from = from + margin;
        let to = from.max(to - margin);
        let span = to - from;
        let points = (f64::from(span) / f64::from(settings.spacing.max(0.1))).round();
        let points = (points as usize).clamp(1, 64);
        let nth = if by_purge {
            let own = &mut self.turns[usize::from(positive)];
            *own += 1;
            *own - 1
        } else {
            turn / 2
        };
        let start = from + ((nth % points) as f32 + 0.5) * span / points as f32;
        let low = (tower.z - settings.height).max(tower.floor);
        if tower.z - low <= EPSILON {
            return None;
        }
        // Along the wall, towards the purge.
        let purge_along = if across_x {
            purge.1 + tower.y_shift
        } else {
            purge.0
        };
        let far = settings.along.min(span);
        let onward = if purge_along >= start { far } else { -far };
        let mut end = (start + onward).clamp(from, to);
        if (end - start).abs() <= EPSILON {
            end = (start - onward).clamp(from, to);
        }
        let (a, b) = (start.min(end), start.max(end));
        let count = 2.max((f64::from(b - a) / 0.25).round() as usize);
        let wall = (0..=count)
            .filter_map(|i| {
                let at = a + (b - a) * i as f32 / count as f32;
                self.reach(tower, across_x, positive, at)
            })
            .reduce(|a, b| if positive { a.max(b) } else { a.min(b) })?;
        let near = wall + outward * settings.wall_gap;
        let place = |across: f32, along: f32| {
            let (x, y) = if across_x {
                (across, along)
            } else {
                (along, across)
            };
            (x, y - tower.y_shift)
        };
        let mut along = Vec::new();
        if (end - start).abs() > EPSILON {
            let count = 1.max((f64::from((end - start).abs()) / 0.5).round() as usize);
            along.extend((1..=count).map(|i| {
                let at = start + (end - start) * i as f32 / count as f32;
                let across = (self.reach(tower, across_x, positive, at))
                    .map_or(near, |wall| wall + outward * settings.wall_gap);
                place(across, at)
            }));
        }
        Some(Way {
            start: place(near + outward * length, start),
            at_wall: place(near, start),
            along,
            height: ScrapeHeight {
                low,
                depth: tower.z - low,
                above_base: tower.above_base.max(0.0),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use edge_geom::Point2;

    use super::*;

    const SCRAPE: SideScrape = SideScrape {
        left_right: false,
        length: 2.0,
        height: 1.5,
        speed: 84000.0,
        wall_gap: 0.2,
        spacing: 1.0,
        along: 2.0,
    };

    fn tower(z: f32) -> Tower {
        Tower {
            width: 30.0,
            depth: 20.0,
            line: 0.5,
            z,
            height: 0.2,
            y_shift: 0.0,
            floor: 1.0,
            above_base: 0.8,
            slabs: false,
            hanging: &[],
            outline: &[],
            planned: false,
        }
    }

    fn wall(depth: f64) -> Polygon {
        let ring = [(0.0, 0.0), (30.0, 0.0), (30.0, depth), (0.0, depth)];
        Polygon {
            points: ring.map(|(x, y)| Point2::from_mm(x, y)).to_vec(),
        }
    }

    #[test]
    fn it_comes_down_outside_the_wall_and_up_to_it_on_each_side_in_turn() {
        let mut walls = Walls::default();
        walls.record(2.8, 0.0, &wall(20.0));
        walls.record(3.0, 0.0, &wall(20.0));
        let back = walls.scrape(&SCRAPE, &tower(3.0), (25.0, 3.0)).unwrap();
        assert!((back.start.1 - 22.2).abs() < 1e-3, "{back:?}");
        assert!((back.at_wall.1 - 20.2).abs() < 1e-3);
        assert_eq!(back.start.0, back.at_wall.0);
        assert!((back.height.low - 1.5).abs() < 1e-5 && (back.height.depth - 1.5).abs() < 1e-5);
        // On towards the purge, no nearer to the wall.
        let end = back.along.last().unwrap();
        assert!((end.0 - back.at_wall.0 - 2.0).abs() < 1e-3);
        assert!(back.along.iter().all(|p| (p.1 - 20.2).abs() < 1e-3));
        let front = walls.scrape(&SCRAPE, &tower(3.0), (25.0, 3.0)).unwrap();
        assert!((front.start.1 + 2.2).abs() < 1e-3 && (front.at_wall.1 + 0.2).abs() < 1e-3);
        assert_eq!(front.start.0, back.start.0);
        // The next pair starts further along.
        let next = walls.scrape(&SCRAPE, &tower(3.0), (25.0, 3.0)).unwrap();
        assert!((next.start.0 - back.start.0 - 1.0).abs() < 0.05);
    }

    #[test]
    fn on_the_left_and_right_it_goes_where_a_planned_purge_starts() {
        let mut walls = Walls::default();
        walls.record(3.0, 0.0, &wall(20.0));
        let sides = SideScrape {
            left_right: true,
            ..SCRAPE
        };
        let planned = Tower {
            planned: true,
            ..tower(3.0)
        };
        let mut starts = Vec::new();
        for (purge, across) in [(25.0, 32.2), (25.0, 32.2), (3.0, -2.2), (25.0, 32.2)] {
            let way = walls.scrape(&sides, &planned, (purge, 3.0)).unwrap();
            assert!((way.start.0 - across).abs() < 1e-3, "{purge}: {way:?}");
            starts.push(way.start.1);
        }
        // Each wall has starts of its own, none left out.
        assert!((starts[1] - starts[0] - 1.0).abs() < 0.1, "{starts:?}");
        assert!((starts[3] - starts[1] - 1.0).abs() < 0.1, "{starts:?}");
        assert_eq!(starts[2], starts[0]);
        // The front and back walls take turns all the same.
        let ends: Vec<f32> = (0..2)
            .map(|_| {
                walls
                    .scrape(&SCRAPE, &planned, (25.0, 3.0))
                    .unwrap()
                    .start
                    .1
            })
            .collect();
        assert!((ends[0] - ends[1]).abs() > 20.0, "{ends:?}");
    }

    #[test]
    fn between_the_tops_of_two_slabs_it_goes_by_the_wall_below() {
        let mut walls = Walls::default();
        walls.record(2.4, 0.0, &wall(20.0));
        assert_eq!(walls.scrape(&SCRAPE, &tower(3.0), (25.0, 3.0)), None);
        let slabs = Tower {
            slabs: true,
            ..tower(3.0)
        };
        let way = walls.scrape(&SCRAPE, &slabs, (25.0, 3.0)).unwrap();
        assert!((way.start.1 + 2.2).abs() < 1e-3, "{way:?}");
    }

    #[test]
    fn it_keeps_off_the_wall_below_where_that_reaches_further() {
        let mut walls = Walls::default();
        walls.record(2.8, 0.0, &wall(21.0));
        walls.record(3.0, 0.0, &wall(20.0));
        let way = walls.scrape(&SCRAPE, &tower(3.0), (25.0, 3.0)).unwrap();
        assert!((way.at_wall.1 - 21.2).abs() < 1e-3, "{way:?}");
        assert!(way.along.iter().all(|p| (p.1 - 21.2).abs() < 1e-3));
    }

    #[test]
    fn it_stays_above_the_brim_and_there_is_none_without_room() {
        let mut walls = Walls::default();
        walls.record(1.4, 0.0, &wall(20.0));
        let low = walls.scrape(&SCRAPE, &tower(1.4), (25.0, 3.0)).unwrap();
        assert!((low.height.low - 1.0).abs() < 1e-6 && (low.height.depth - 0.4).abs() < 1e-6);
        walls.record(1.0, 0.0, &wall(20.0));
        assert_eq!(walls.scrape(&SCRAPE, &tower(1.0), (25.0, 3.0)), None);
        // Nor with no wall to go by.
        assert_eq!(
            Walls::default().scrape(&SCRAPE, &tower(3.0), (25.0, 3.0)),
            None
        );
    }
}
