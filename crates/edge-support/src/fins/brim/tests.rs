//! The planner's and the slicer's tests of the reference
//! (tests/fff_print/test_brim_fins.cpp), on outlines worked out by hand.

use std::f64::consts::{FRAC_PI_2, PI, SQRT_2, TAU};

use super::*;
use crate::fins::synth::{Synth, both, even, rect, ring};
use crate::fins::{distance, in_mm};
use edge_clip::Join;
use edge_geom::Point2;

/// A square of 40 mm round the origin, its corners rounded in `steps`.
fn rounded(radius: f64, steps: usize) -> ExPolygon {
    let off = 20.0 - radius;
    let middles = [[off, -off], [off, off], [-off, off], [-off, -off]];
    ring(middles.into_iter().enumerate().flat_map(|(at, middle)| {
        (0..=steps).map(move |step| {
            let turn = (at as f64 - 1.0 + step as f64 / steps as f64) * FRAC_PI_2;
            plus(middle, [radius * turn.cos(), radius * turn.sin()])
        })
    }))
}

fn round(radius: f64, steps: usize) -> ExPolygon {
    ring((0..steps).map(|step| {
        let turn = TAU * step as f64 / steps as f64;
        [radius * turn.cos(), radius * turn.sin()]
    }))
}

/// A square of so many mm, 5 mm tall, by half its side at each height.
fn square(half: impl Fn(f64) -> f64) -> Synth {
    Synth::new(&even(5.0, 0.2), |z| {
        let half = half(z);
        vec![rect(-half, -half, half, half)]
    })
}

fn block() -> Synth {
    square(|_| 20.0)
}

fn bar(half: f64) -> Synth {
    Synth::new(&even(5.0, 0.2), |_| vec![rect(-half, -20.0, half, 20.0)])
}

fn asked(more: &str) -> BrimFinSettings {
    let config = Settings::from_json(&format!(r#"{{"brim_fins": "auto"{more}}}"#)).unwrap();
    BrimFinSettings::from_settings(&config).unwrap().unwrap()
}

fn webs(layout: &str) -> BrimFinSettings {
    asked(&format!(r#", "brim_fin_web_layout": "{layout}""#))
}

struct Sliced {
    sites: Vec<Site>,
    slices: Vec<Slice>,
    report: BrimFinReport,
}

impl Sliced {
    /// How many layers there is a fin on: it stands on itself, and nothing
    /// is over it.
    fn layers(&self) -> usize {
        let count = (self.slices.iter())
            .take_while(|slice| !slice.body.is_empty())
            .count();
        let over = &self.slices[count..];
        assert!(
            over.iter()
                .all(|slice| slice.body.is_empty() && slice.tines.is_empty())
        );
        count
    }

    /// The webs of each layer, from fin to part, and all of them in the fin.
    fn webs(&self) -> Vec<Vec<[Vec2; 2]>> {
        (self.slices[..self.layers()].iter())
            .map(|slice| {
                assert_eq!(slice.tines.len(), slice.tine_areas.len());
                let ends = |[from, to]: &[Point2; 2]| {
                    assert!(contains(&slice.body, *from));
                    [in_mm(*from), in_mm(*to)]
                };
                slice.tines.iter().map(ends).collect()
            })
            .collect()
    }
}

fn laid(part: &Synth, settings: &BrimFinSettings, ears: &[(Vec2, f64)]) -> Sliced {
    beside(part, settings, ears, &[])
}

fn beside(
    part: &Synth,
    settings: &BrimFinSettings,
    ears: &[(Vec2, f64)],
    others: &[Vec<ExPolygon>],
) -> Sliced {
    let layers = part.layers();
    let sites = plan(layers[0].islands, settings, ears);
    let mut report = BrimFinReport::default();
    let slices = slice(&layers, settings, &sites, others, &mut report).unwrap();
    Sliced {
        sites,
        slices,
        report,
    }
}

/// How far a place is from the block's nearest corner, and from a part's
/// outline.
fn off_corner([x, y]: Vec2) -> f64 {
    length([x.abs() - 20.0, y.abs() - 20.0])
}

fn off_outline(part: &Synth, at: Vec2) -> f64 {
    let island = Island::new(&part.layers()[0].islands[0], &asked(""));
    island.nearest(at).unwrap().0
}

fn grown(part: &[ExPolygon], by: f64) -> Vec<ExPolygon> {
    edge_clip::offset_by(part, distance(by), Join::MITER).unwrap()
}

fn is(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() < within
}

#[test]
fn corners_are_what_turns_far_enough_within_a_rounding() {
    let of = |shape: &ExPolygon, widest: f64, radius: f64| {
        let found = corners(&shape.contour, widest, radius);
        let mut back = shape.contour.clone();
        back.points.reverse();
        assert_eq!(corners(&back, widest, radius).len(), found.len());
        found
    };
    let square = rect(-20.0, -20.0, 20.0, 20.0);
    assert_eq!(of(&square, 125.0, 0.0).len(), 4);
    let found = of(&square, 125.0, 2.0);
    assert_eq!(found.len(), 4);
    for corner in found {
        assert!(dot(corner.away, corner.tip) > 0.0);
        assert!(dot(corner.into, corner.out).abs() < 1e-6);
    }
    let hexagon = round(10.0, 6);
    assert_eq!(of(&hexagon, 125.0, 2.0).len(), 6);
    assert!(of(&hexagon, 110.0, 2.0).is_empty());
    for (radius, steps) in [(10.0, 64), (3.0, 64), (20.0, 200)] {
        assert!(of(&round(radius, steps), 125.0, 2.0).is_empty());
    }
    for steps in [1, 4, 12] {
        let found = of(&rounded(1.5, steps), 125.0, 2.0);
        assert_eq!(found.len(), 4, "{steps}");
        assert!(found.iter().all(|corner| off_corner(corner.tip) < 0.05));
        assert!(of(&rounded(1.5, steps), 125.0, 1.0).is_empty());
    }
}

#[test]
fn a_block_has_a_cone_round_each_corner() {
    let part = block();
    let settings = webs("side");
    let made = laid(&part, &settings, &[]);
    assert_eq!((made.report.planned, made.report.standing), (4, 4));
    let foot = &made.slices[0].body;
    assert_eq!(foot.len(), 4);
    for piece in foot {
        let reach = piece.contour.points.iter().map(|at| off_corner(in_mm(*at)));
        assert!(reach.fold(0.0, f64::max) < 6.01);
        assert!(piece.area_mm2() > 0.5 * 0.75 * PI * 36.0);
    }
    assert!(both(foot, &grown(part.layers()[0].islands, 0.18)) < 1e-3);
    // 2 mm high, smaller on every layer, down to the top's width.
    assert_eq!(made.layers(), 10);
    for two in made.slices[..10].windows(2) {
        assert!(area(&two[1].body) < area(&two[0].body));
        let over = edge_clip::difference(&two[1].body, &grown(&two[0].body, 0.001)).unwrap();
        assert!(area(&over) < 1e-3);
    }
    let top = made.slices[9]
        .body
        .iter()
        .flat_map(|own| &own.contour.points);
    let top = top.map(|at| off_corner(in_mm(*at))).fold(0.0, f64::max);
    assert!(is(top, settings.top(), 0.42) && settings.top() >= TOP);
}

#[test]
fn webs_run_from_the_fin_to_the_part() {
    let part = block();
    // By layout: how many into the corners' tips and how many to their
    // sides, on every layer.
    for (layout, tips, sides) in [("corner", 4, 0), ("side", 0, 8), ("both", 4, 8)] {
        for aside in [1.5, 3.0] {
            let settings = BrimFinSettings {
                aside,
                ..webs(layout)
            };
            let made = laid(&part, &settings, &[]);
            let lines = made.webs();
            assert_eq!((lines.len(), made.report.webs_lost), (10, 0));
            assert_eq!(made.report.webs, 10 * (tips + sides));
            for own in lines {
                let near = |off: f64| {
                    (own.iter())
                        .filter(|[_, to]| is(off_corner(*to), off, 0.02))
                        .count()
                };
                assert_eq!(
                    (near(0.0), near(aside), own.len()),
                    (tips, sides, tips + sides)
                );
                for [from, to] in own {
                    assert!(length(less(from, to)) < 0.2 * SQRT_2 + 0.44);
                }
            }
        }
    }
    let short = BrimFinSettings {
        web_gap: 0.1,
        ..webs("side")
    };
    for [_, to] in laid(&part, &short, &[]).webs().into_iter().flatten() {
        assert!(!contains(part.layers()[0].islands, placed(to)));
        assert!(is(off_outline(&part, to), 0.1, 0.02));
    }
    let wide = BrimFinSettings {
        web_width: 3.0 * 0.42,
        ..webs("side")
    };
    assert_eq!(laid(&part, &wide, &[]).slices[0].tines.len(), 24);
    // With no gap they touch the part, and there is nothing to cross.
    let touching = BrimFinSettings {
        gap: 0.0,
        ..webs("side")
    };
    let made = laid(&part, &touching, &[]);
    assert_eq!((made.sites.len(), made.report.webs), (4, 0));
    let (foot, island) = (&made.slices[0].body, part.layers()[0].islands);
    assert!(both(foot, &grown(island, 0.05)) > 0.1);
    assert!(both(foot, &grown(island, -0.01)) < 1e-3);
}

#[test]
fn a_web_to_a_sharp_tip_gets_there_on_every_layer() {
    for degrees in [30.0_f64, 40.0, 60.0, 90.0] {
        let half = 30.0 * (0.5 * degrees).to_radians().tan();
        let part = Synth::new(&even(5.0, 0.2), |_| {
            vec![ring([[0.0, -half], [30.0, 0.0], [0.0, half]])]
        });
        for gap in [0.2, 0.5, 1.0] {
            for web_gap in [0.0, 0.2] {
                let settings = BrimFinSettings {
                    gap,
                    web_gap,
                    ..asked("")
                };
                let made = laid(&part, &settings, &[]);
                assert_eq!((made.report.standing, made.report.webs_lost), (3, 0));
                let lines = made.webs();
                assert_eq!(lines.len(), 10);
                for own in lines {
                    assert_eq!(own.len(), 3);
                    let near = |[_, to]: &&[Vec2; 2]| length(less(*to, [30.0, 0.0])) < 0.5;
                    let [from, to] = own.iter().find(near).unwrap();
                    let off = length(less(*to, [30.0, 0.0]));
                    assert!(is(off, web_gap, 0.02) && to[1].abs() < 0.02);
                    assert!(length(less(*from, *to)) < 3.0 * gap + 0.44);
                }
            }
        }
    }
}

#[test]
fn a_thin_or_a_rounded_end_keeps_its_webs() {
    // An end 2 mm wide is one corner, and its webs begin on the middle line.
    let thin = bar(1.0);
    for (layout, tips, sides) in [("corner", 1, 0), ("side", 0, 2), ("both", 1, 2)] {
        let made = laid(&thin, &webs(layout), &[]);
        assert_eq!((made.report.standing, made.report.lost), (2, 0));
        assert_eq!(made.report.webs_lost, 0);
        let lines = made.webs();
        assert_eq!(lines.len(), 10);
        for own in lines {
            let tip = |[_, to]: &&[Vec2; 2]| length(less([to[0], to[1].abs()], [0.0, 20.0])) < 0.02;
            assert_eq!(own.iter().filter(tip).count(), 2 * tips);
            let side = |[_, to]: &&[Vec2; 2]| {
                is(to[0].abs(), 1.0, 0.02) && is(20.0 - to[1].abs(), 1.5, 0.05)
            };
            assert_eq!(own.iter().filter(side).count(), 2 * sides);
        }
    }
    let part = Synth::new(&even(5.0, 0.2), |_| vec![rounded(1.5, 12)]);
    let made = laid(&part, &asked(""), &[]);
    assert_eq!((made.report.standing, made.report.webs_lost), (4, 0));
    for [from, to] in made.webs().into_iter().flatten() {
        assert!(off_outline(&part, to) < 0.02 && length(less(from, to)) < 0.64);
    }
    // 6 mm apart two feet are one, with the webs of both.
    let made = laid(&bar(3.0), &webs("side"), &[]);
    assert_eq!(made.sites.len(), 4);
    assert_eq!(made.slices[0].body.len(), 2);
    assert_eq!(made.slices[0].tines.len(), 8);
}

#[test]
fn a_count_takes_the_furthest_corner_and_spreads_the_others() {
    let few = |count| BrimFinSettings {
        count,
        ..webs("side")
    };
    let made = laid(&block(), &few(2), &[]);
    let [a, b] = &made.sites[..] else {
        panic!("{:?}", made.sites);
    };
    assert!(length(plus(a.middle, b.middle)) < 1e-3);
    // An L: its middle is at 18.6 both ways, and its ends are furthest off.
    let angle = Synth::new(&even(5.0, 0.2), |_| {
        let (long, wide) = (60.0, 10.0);
        vec![ring([
            [0.0, 0.0],
            [long, 0.0],
            [long, wide],
            [wide, wide],
            [wide, long],
            [0.0, long],
        ])]
    });
    assert_eq!(laid(&angle, &few(0), &[]).sites.len(), 5);
    let made = laid(&angle, &few(1), &[]);
    assert_eq!(made.sites.len(), 1);
    assert!(length(made.sites[0].middle) > 1.0);
}

#[test]
fn a_part_that_changes_over_its_first_layer_keeps_the_gap() {
    let settings = webs("side");
    // One that draws away has no web over more than it bridges.
    let made = laid(&square(|z| 20.0 - z), &settings, &[]);
    assert!(made.report.webs_lost > 0 && made.report.webs > 0);
    for [from, to] in made.webs().into_iter().flatten() {
        assert!(length(less(from, to)) < 0.2 + 1.0 + 0.43);
    }
    // One that widens has nothing of a fin under it.
    let bulge = square(|z| 19.0 + z.min(1.0));
    let made = laid(&bulge, &settings, &[]);
    assert!(made.report.standing > 0);
    for (index, slice) in made.slices.iter().enumerate() {
        for layer in bulge.layers().iter().take(index + 2) {
            assert!(both(&slice.body, layer.islands) < 1e-3, "{index}");
        }
    }
    let step = square(|z| if z < 1.0 { 20.0 } else { 25.0 });
    let made = laid(&step, &settings, &[]);
    assert_eq!((made.report.standing, made.layers()), (4, 4));
}

#[test]
fn a_fin_gives_way_to_what_is_laid_already() {
    let part = block();
    let count = part.layers().len();
    // Most of one foot is taken, and that fin is left out.
    let most = vec![vec![rect(18.0, 18.0, 40.0, 40.0)]; count];
    let made = beside(&part, &webs("side"), &[], &most);
    assert_eq!((made.report.standing, made.report.lost), (3, 1));
    assert!((made.slices.iter()).all(|slice| both(&slice.body, &most[0]) < 1e-3));
    let little = vec![vec![rect(24.0, 24.0, 40.0, 40.0)]; count];
    let made = beside(&part, &webs("side"), &[], &little);
    assert_eq!((made.report.standing, made.report.lost), (4, 0));
    assert!(both(&made.slices[0].body, &little[0]) < 1e-3);
}

#[test]
fn an_ear_put_by_hand_makes_a_fin_of_its_size() {
    let part = block();
    let painted = BrimFinSettings {
        auto: false,
        ..webs("side")
    };
    assert!(laid(&part, &painted, &[]).sites.is_empty());
    // On a side it has one web, square to it; too far off it is none.
    let ears = [([0.0, -20.0], 5.0), ([20.0, 4.0], 8.0), ([0.0, -35.0], 6.0)];
    let made = laid(&part, &painted, &ears);
    let [a, b] = &made.sites[..] else {
        panic!("{:?}", made.sites);
    };
    assert!((a.radius, b.radius) == (5.0, 8.0) && a.webs.len() == 1 && b.webs.len() == 1);
    assert!(is(a.webs[0].way[1], -1.0, 1e-9) && is(b.webs[0].way[0], 1.0, 1e-9));
    assert_eq!((made.report.standing, made.slices[0].body.len()), (2, 2));
    assert!(made.webs().iter().all(|own| own.len() == 2));
    // Neither too small nor too large, on the outline, and two on one spot
    // are one.
    let made = laid(&part, &painted, &[([0.0, -20.0], 0.5), ([0.0, 20.0], 50.0)]);
    assert_eq!(made.sites.iter().map(|site| site.radius).sum::<f64>(), 22.0);
    let made = laid(&part, &painted, &[([3.0, -21.0], 6.0), ([3.2, -20.0], 4.0)]);
    assert_eq!((made.sites.len(), made.sites[0].radius), (1, 6.0));
    assert!(is(made.sites[0].middle[1], -20.0, 1e-6));
    // At a corner it is that corner's, with the webs of the layout.
    for (layout, count) in [("corner", 1), ("side", 2), ("both", 3)] {
        let settings = BrimFinSettings {
            auto: false,
            ..webs(layout)
        };
        let made = laid(
            &part,
            &settings,
            &[([20.3, 19.6], 5.0), ([0.0, -20.0], 5.0)],
        );
        assert!(off_corner(made.sites[0].middle) < 1e-3);
        assert_eq!(made.sites[0].webs.len(), count);
        assert_eq!(made.slices[0].tines.len(), count + 1);
    }
    // Beside those there are by themselves, and in place of one.
    let ears = [([20.5, 19.4], 4.0), ([19.0, 20.0], 3.0), ([0.0, 20.0], 6.0)];
    let made = laid(&part, &webs("side"), &ears);
    assert_eq!(made.sites.len(), 5);
    let own = made
        .sites
        .iter()
        .find(|site| length(less(site.middle, [20.0, 20.0])) < 1e-3);
    assert_eq!(own.unwrap().radius, 4.0);
    assert_eq!(made.slices[0].tines.len(), 9);
    // The count is of those by themselves.
    let one = BrimFinSettings {
        count: 1,
        ..webs("side")
    };
    let alone = laid(&part, &one, &[]).sites[0].middle;
    let made = laid(&part, &one, &[(times(alone, -1.0), 4.0)]);
    assert_eq!(made.sites.len(), 2);
}
