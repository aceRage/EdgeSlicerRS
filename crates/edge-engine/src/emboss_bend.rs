//! Curved text set letter by letter on a surface ("Curve" with "Use
//! surface" and "Per glyph"): libslic3r/EmbossBendSurface.cpp and
//! EmbossJob.cpp `cut_curved_glyph_surface`.
//!
//! The flat arc (`edge_text::bend`) is carried over to the surface. The
//! arc's middle is reached from the text's origin by walking along the
//! surface as far as the radius says; the circle is every place that far
//! from the middle, walking straight out of it each way. The letters stand
//! on it as far apart, along it, as they are laid out, each square to the
//! surface where it is, and each is cut from the surface along the way it
//! faces. With a radius asked for that is the radius along the surface;
//! with an angle the radius is looked for that makes the widest line span
//! it.
//!
//! A straight walk is many short steps, each set back on the mesh, the way
//! on laid on the surface there. The surface's normals are smooth across
//! edges under 45 degrees and jump at sharper ones.

use std::f64::consts::PI;
use std::sync::Arc;

use edge_3mf::{EmbossBend, EmbossShape, PartKind, TextConfiguration, TextVolume};
use edge_clip::union;
use edge_geom::{ExPolygon, Point2};
use edge_measure::{Vec3, vec3::*};
use edge_mesh::{Mesh, Transform, raycast::Tree};
use edge_text::bend::{self, Bend, By, Laid};
use rayon::prelude::*;

use super::super::refused;
use super::surface::{NO_SURFACE, Surface, try_on_surface};
use super::{Embossed, NewEmboss, TextFonts, check_text, font_prop, text_name};
use crate::Failure;

/// A curve on the surface with a larger radius than this counts as straight
/// for the letters bent with it (`BEND_MAX_LOCAL_RADIUS_MM`).
const STRAIGHT_MM: f64 = 1e4;

/// The arc on the surface as made, in the text's frame
/// (`SurfaceArcPreview`).
#[derive(Clone, Debug)]
pub struct SurfaceArc {
    pub center: Vec3,
    pub normal: Vec3,
    /// The radius along the surface, in mm.
    pub radius_mm: f64,
    /// What the text spans about the middle, in degrees; 0 where its ends
    /// are not on the circle.
    pub span_deg: f64,
    /// The surface or the letters let the arc be no other than this,
    /// whatever was asked for.
    pub limited: bool,
    /// The circle, a place every four degrees and the normal there; none
    /// where the surface ends before.
    pub circle: Vec<Option<(Vec3, Vec3)>>,
}

impl SurfaceArc {
    /// Two directions square to one another on the surface at the middle.
    pub fn axes(&self) -> [Vec3; 2] {
        let one = square_to(self.normal);
        [one, cross(self.normal, one)]
    }
}

/// The bend a file or the panel gives, as the outlines take it; none for
/// one that bends nothing (`EmbossBend::is_active`).
pub(super) fn asked(bend: Option<&EmbossBend>) -> Option<Bend> {
    let bend = bend?;
    let by = match (bend.radius, bend.angle) {
        (Some(radius), _) => By::Radius(f64::from(radius)),
        (None, Some(angle)) => By::Angle(f64::from(angle)),
        (None, None) => return None,
    };
    let (By::Radius(amount) | By::Angle(amount)) = by;
    (amount.is_finite() && amount > 0.0).then_some(Bend {
        by,
        inside: bend.inside,
        rigid: bend.rigid,
    })
}

#[derive(Clone, Copy, Debug)]
struct Spot {
    at: Vec3,
    normal: Vec3,
}

fn on_face(v: Vec3, normal: Vec3) -> Option<Vec3> {
    unit(along(v, normal, -dot(v, normal)))
}

/// `BendSurface`: a mesh to walk on, in the text's frame.
struct Ground {
    tree: Tree,
    normals: Vec<[Vec3; 3]>,
    /// The text is on the inside of a shell: the way out is into it.
    flipped: bool,
}

impl Ground {
    fn new(mesh: &Mesh) -> Ground {
        let tree = Tree::new(mesh);
        let faces: Vec<(Vec3, f64)> = (0..mesh.triangles.len())
            .map(|t| {
                let [a, b, c] = tree.corners(t);
                let n = cross(sub(b, a), sub(c, a));
                (unit(n).unwrap_or([0.0, 0.0, 1.0]), length(n) / 2.0)
            })
            .collect();
        let mut around: Vec<Vec<usize>> = vec![Vec::new(); mesh.vertices.len()];
        for (t, corners) in mesh.triangles.iter().enumerate() {
            for corner in corners {
                around[*corner as usize].push(t);
            }
        }
        let crease = (PI / 4.0).cos();
        let normals = (mesh.triangles.iter().zip(&faces))
            .map(|(corners, (own, _))| {
                corners.map(|corner| {
                    let sum = (around[corner as usize].iter())
                        .map(|t| faces[*t])
                        .filter(|(n, _)| dot(*n, *own) >= crease)
                        .fold([0.0; 3], |sum, (n, area)| along(sum, n, area));
                    unit(sum).unwrap_or(*own)
                })
            })
            .collect();
        let mut ground = Ground {
            tree,
            normals,
            flipped: false,
        };
        ground.flipped = (ground.closest([0.0; 3])).is_some_and(|spot| spot.normal[2] < 0.0);
        ground
    }

    fn closest(&self, p: Vec3) -> Option<Spot> {
        let (at, face, _) = self.tree.closest_point(p)?;
        let [a, b, c] = self.tree.corners(face);
        let (v0, v1, v2) = (sub(b, a), sub(c, a), sub(at, a));
        let (d00, d01, d11) = (dot(v0, v0), dot(v0, v1), dot(v1, v1));
        let (d20, d21) = (dot(v2, v0), dot(v2, v1));
        let den = d00 * d11 - d01 * d01;
        let corners = self.normals[face];
        let normal = if den.abs() > 1e-18 {
            let w1 = (d11 * d20 - d01 * d21) / den;
            let w2 = (d00 * d21 - d01 * d20) / den;
            let sum = scale(corners[0], 1.0 - w1 - w2);
            unit(along(along(sum, corners[1], w1), corners[2], w2)).unwrap_or(corners[0])
        } else {
            corners[0]
        };
        let normal = if self.flipped {
            scale(normal, -1.0)
        } else {
            normal
        };
        Some(Spot { at, normal })
    }

    /// Straight on from `start` for `far` mm: where that ends and the way
    /// on there; none where the surface ends before.
    fn walk(&self, start: Spot, towards: Vec3, far: f64, step: f64) -> Option<(Spot, Vec3)> {
        let mut way = on_face(towards, start.normal)?;
        let (mut spot, mut left) = (start, far);
        // More than a few times as many steps as it should take is a walk
        // that gets nowhere.
        let most = (far / step).ceil() as usize * 4 + 8;
        for _ in 0..most {
            if left <= 1e-9 {
                break;
            }
            let h = step.min(left);
            let next = self.closest(along(spot.at, way, h))?;
            let chord = sub(next.at, spot.at);
            let moved = length(chord);
            if moved < 1e-3 * h {
                break;
            }
            way = on_face(chord, next.normal).or_else(|| on_face(way, next.normal))?;
            left -= moved;
            spot = next;
        }
        (left <= 1e-6 + 1e-3 * far).then_some((spot, way))
    }
}

/// `BsCircle`: the places `rho` mm from `center` along the surface.
struct Circle<'a> {
    ground: &'a Ground,
    center: Spot,
    u: Vec3,
    v: Vec3,
    rho: f64,
    /// 1 where the text reads with growing angles.
    sign: f64,
    step: f64,
}

/// `BsArcTable`: angles about the middle by how far along the circle they
/// are, in the way the text reads.
struct Table(Vec<(f64, f64)>);

impl Table {
    /// The angle `s` mm along; none past its ends.
    fn angle(&self, s: f64) -> Option<f64> {
        let list = &self.0;
        let (first, last) = (list.first()?, list.last()?);
        if list.len() < 2 || s < first.0 - 1e-9 || s > last.0 + 1e-9 {
            return None;
        }
        let i = list
            .partition_point(|(at, _)| *at < s)
            .clamp(1, list.len() - 1);
        let ((s0, a0), (s1, a1)) = (list[i - 1], list[i]);
        let t = if s1 > s0 {
            ((s - s0) / (s1 - s0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some(a0 + t * (a1 - a0))
    }

    fn span(&self, [low, high]: [f64; 2]) -> Option<f64> {
        Some((self.angle(high)? - self.angle(low)?).abs())
    }
}

impl<'a> Circle<'a> {
    fn new(
        ground: &'a Ground,
        origin: Spot,
        to_center: Vec3,
        (rho, inside, step): (f64, bool, f64),
    ) -> Option<Circle<'a>> {
        let (center, way) = ground.walk(origin, to_center, rho, step)?;
        let u = on_face(scale(way, -1.0), center.normal)?;
        Some(Circle {
            ground,
            center,
            u,
            v: cross(center.normal, u),
            rho,
            sign: if inside { 1.0 } else { -1.0 },
            step,
        })
    }

    fn at(&self, phi: f64) -> Option<Spot> {
        let way = along(scale(self.u, phi.cos()), self.v, phi.sin());
        (self.ground.walk(self.center, way, self.rho, self.step)).map(|(spot, _)| spot)
    }

    /// `bs_make_arc_table`: from the text's origin as far as `[low, high]`
    /// reaches, at most half round each way.
    fn table(&self, [low, high]: [f64; 2]) -> Table {
        let Some(start) = self.at(0.0) else {
            return Table(Vec::new());
        };
        let step = (0.5 / self.rho).clamp(PI / 720.0, PI / 60.0);
        let march = |way: f64, need: f64| {
            let mut list = Vec::new();
            let (mut last, mut far) = (start, 0.0);
            let mut k = 1;
            while far < need && f64::from(k) * step <= PI + 1e-9 {
                let phi = self.sign * way * f64::from(k) * step;
                let Some(spot) = self.at(phi) else { break };
                far += distance(spot.at, last.at);
                last = spot;
                list.push((way * far, phi));
                k += 1;
            }
            list
        };
        let mut list = march(-1.0, (-low).max(0.0));
        list.reverse();
        list.push((0.0, 0.0));
        list.extend(march(1.0, high.max(0.0)));
        Table(list)
    }

    /// `bs_effective_radius`: mm along the circle for each radian of it,
    /// over the text, were its radius `guess`.
    fn effective(&self, [low, high]: [f64; 2], guess: f64) -> Option<f64> {
        let (from, turn) = (low / guess, (high - low) / guess);
        let count = ((turn.abs() / (PI / 18.0)).ceil()).clamp(4.0, 24.0) as u32;
        let mut far = 0.0;
        let mut last: Option<Spot> = None;
        for i in 0..=count {
            let phi = self.sign * (from + turn * f64::from(i) / f64::from(count));
            let spot = self.at(phi)?;
            if let Some(last) = last {
                far += distance(spot.at, last.at);
            }
            last = Some(spot);
        }
        (turn.abs() > 0.0).then_some(far / turn.abs())
    }
}

/// `SurfaceArcParams` and what of the layout the arc needs, in mm.
#[derive(Clone, Copy, Debug)]
struct Wanted {
    inside: bool,
    /// The widest line's width.
    width: f64,
    /// Where the letters start and end along their lines, all lines
    /// together.
    reach: [f64; 2],
    radius: f64,
    least: f64,
    /// In radians, for a bend by its angle.
    span: Option<f64>,
}

/// Where a letter stands, and the radius the circle has there within the
/// surface; none where that is straight.
type Stand = (Transform, Option<f64>);

/// `place_on_surface_arc`; none where no such circle is on the surface.
fn place(
    ground: &Ground,
    pivots: &[Option<f64>],
    wanted: &Wanted,
) -> Option<(Vec<Option<Stand>>, SurfaceArc)> {
    let origin = ground.closest([0.0; 3])?;
    let up = on_face([0.0, 1.0, 0.0], origin.normal)?;
    let to_center = if wanted.inside { up } else { scale(up, -1.0) };
    let most = bend::MAX_ANGLE_DEG.to_radians();
    let circle =
        |rho: f64, step: f64| Circle::new(ground, origin, to_center, (rho, wanted.inside, step));
    let fine = |rho: f64| circle(rho, (rho / 48.0).clamp(0.05, 0.5));
    // The radius along the surface whose circle has the widest line span
    // this much, and whether there was none and it is the nearest to it.
    let solve = |span: f64| {
        let target = wanted.width / span;
        nearest_root(
            |r| {
                let circle = circle(r, (r / 24.0).clamp(0.1, 1.0))?;
                Some(circle.effective(wanted.reach, target)? - target)
            },
            wanted.least.max(1e-3),
            target,
        )
    };

    let mut rho = wanted.radius.max(wanted.least);
    let mut limited = rho > wanted.radius + 1e-9;
    if let Some(span) = wanted.span
        && let Some((found, held)) = solve(span.min(most))
    {
        rho = found.max(wanted.least);
        limited |= held;
    }
    let mut on = fine(rho)?;
    let mut table = on.table(wanted.reach);
    // A radius asked for: the text has to go round less than once.
    if wanted.span.is_none()
        && table.span(wanted.reach).is_none_or(|span| span > most)
        && let Some((found, _)) = solve(most)
    {
        limited = true;
        on = fine(found.max(rho))?;
        table = on.table(wanted.reach);
    }

    // About 3 mm of the circle, so that the mesh's facets are not taken for
    // turns of it.
    let near = (3.0 / on.rho).clamp(1e-3, 0.2);
    let stands = pivots
        .par_iter()
        .map(|pivot| {
            let phi = table.angle((*pivot)?)?;
            let spot = on.at(phi)?;
            let before = sub(on.at(phi - on.sign * near)?.at, spot.at);
            let after = sub(on.at(phi + on.sign * near)?.at, spot.at);
            let z = spot.normal;
            let x = on_face(sub(after, before), z)?;
            let y = cross(z, x);
            let flat = |p: Vec3| [dot(p, x), dot(p, y)];
            let radius = local_radius(flat(before), flat(after), wanted.inside);
            let frame = Transform {
                rows: [x, y, z, spot.at],
            };
            Some((frame, radius))
        })
        .collect();
    let shown = SurfaceArc {
        center: on.center.at,
        normal: on.center.normal,
        radius_mm: on.rho,
        span_deg: table.span(wanted.reach).unwrap_or(0.0).to_degrees(),
        limited,
        circle: (0..90)
            .map(|k| on.at(2.0 * PI * f64::from(k) / 90.0))
            .map(|spot| spot.map(|spot| (spot.at, spot.normal)))
            .collect(),
    };
    Some((stands, shown))
}

/// The radius of the circle through 0, `a` and `b`; none where it is as
/// good as straight or bends away from the arc's middle.
fn local_radius(a: [f64; 2], b: [f64; 2], inside: bool) -> Option<f64> {
    let cross = a[0] * b[1] - a[1] * b[0];
    if cross.abs() <= 1e-12 {
        return None;
    }
    let (aa, bb) = (
        a[0].hypot(a[1]).powi(2) / 2.0,
        b[0].hypot(b[1]).powi(2) / 2.0,
    );
    let c = [
        (aa * b[1] - bb * a[1]) / cross,
        (bb * a[0] - aa * b[0]) / cross,
    ];
    let towards = if inside { c[1] } else { -c[1] };
    let radius = c[0].hypot(c[1]);
    (towards > 0.0 && radius < STRAIGHT_MM).then_some(radius)
}

/// Where `f`, which grows with the radius, passes nothing, from `least` up,
/// `target` being where it does on a plane; with whether it never does and
/// this is the nearest to it. None where `f` cannot be worked out.
fn nearest_root(f: impl Fn(f64) -> Option<f64>, least: f64, target: f64) -> Option<(f64, bool)> {
    let close = 1e-3 * target;
    let (mut a, mut b) = (least, target.max(least * 1.01));
    let mut fb = f(b);
    if fb.is_some_and(|fb| fb.abs() < close) {
        return Some((b, false));
    }
    let mut fa = f(a)?;
    let mut high = fb.take()?;
    if fa > 0.0 {
        return Some((a, true));
    }
    // On until the circle is long enough, or gets no longer (past the
    // widest part of a ball).
    for _ in 0..24 {
        if high >= 0.0 {
            break;
        }
        match f(b * 1.25) {
            Some(next) if next > high => {
                (a, fa) = (b, high);
                b *= 1.25;
                high = next;
            }
            _ => return Some((b, true)),
        }
    }
    if high < 0.0 {
        return Some((b, true));
    }
    // Regula falsi, the end that stays halved (Illinois).
    let mut stayed = 0;
    for _ in 0..16 {
        let c = (a * high - b * fa) / (high - fa);
        let Some(fc) = f(c) else { break };
        if fc.abs() < close {
            return Some((c, false));
        }
        if fc < 0.0 {
            (a, fa) = (c, fc);
            if stayed == -1 {
                high /= 2.0;
            }
            stayed = -1;
        } else {
            (b, high) = (c, fc);
            if stayed == 1 {
                fa /= 2.0;
            }
            stayed = 1;
        }
        if b - a < 1e-4 * b {
            break;
        }
    }
    Some(((a + b) / 2.0, false))
}

/// `surface_glyph_layout`; none for a text that shows nothing.
fn layout(letters: &[Laid], bend: &Bend, scale: f64) -> Option<(Vec<Option<f64>>, Wanted)> {
    let measured = bend::measure(letters)?;
    let flat = bend.resolve(&measured, scale, bend::SURFACE_TOLERANCE_MM)?;
    let shown = |letter: &&Laid| !letter.shape.is_empty();
    let reach = (letters.iter().filter(shown).filter_map(Laid::reach))
        .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])?
        .map(|x| x * scale);
    let pivots = (letters.iter())
        .map(|letter| {
            (Some(letter).filter(shown))
                .and_then(Laid::pivot)
                .map(|x| x * scale)
        })
        .collect();
    let towards = bend.towards_middle(measured.low, measured.high);
    let wanted = Wanted {
        inside: bend.inside,
        width: measured.width * scale,
        reach,
        // As it was asked for: what fits on a plane need not here.
        radius: match bend.by {
            By::Radius(radius) => radius,
            By::Angle(_) => flat.radius_mm,
        },
        least: bend::MIN_RADIUS_RATIO * towards * scale,
        span: match bend.by {
            By::Radius(_) => None,
            By::Angle(angle) => Some(angle.min(bend::MAX_ANGLE_DEG).to_radians()),
        },
    };
    Some((pivots, wanted))
}

/// `surface_glyph_shape`: a letter about its own middle, bent as the circle
/// is where it stands unless letters keep their shape.
fn letter_shape(
    letter: &Laid,
    radius: Option<f64>,
    bend: &Bend,
    scale: f64,
) -> Result<Vec<ExPolygon>, Failure> {
    let united = |shape: &[ExPolygon]| {
        union(shape.iter().flat_map(ExPolygon::rings)).map_err(|e| Failure::from(e.to_string()))
    };
    let mut shape = united(&letter.shape)?;
    let by = Point2 {
        x: -letter.pivot().unwrap_or(0.0).round() as i64,
        y: 0,
    };
    edge_text::translate(&mut shape, by);
    let (Some(radius), false) = (radius, bend.rigid) else {
        return Ok(shape);
    };
    let Some((low, high)) = edge_text::extents(&shape) else {
        return Ok(shape);
    };
    let towards = bend.towards_middle(low.y as f64, high.y as f64);
    let radius = (radius / scale).max(bend::MIN_RADIUS_RATIO * towards);
    let arc = bend::Arc {
        radius,
        inside: bend.inside,
        tolerance: bend::SURFACE_TOLERANCE_MM / scale,
        angle_deg: 0.0,
        radius_mm: radius * scale,
        limited_by_height: false,
        limited_by_length: false,
    };
    united(&arc.bend(&shape))
}

/// A curved text set out on a surface.
struct Set {
    letters: Vec<Laid>,
    stands: Vec<Option<Stand>>,
    arc: SurfaceArc,
    bend: Bend,
    scale: f64,
    around: Mesh,
}

fn set_out(
    fonts: TextFonts<'_>,
    config: &TextConfiguration,
    curve: &EmbossBend,
    surface: &Surface,
) -> Result<Set, Failure> {
    let nothing = || refused("Font doesn't have any shape for given text.");
    let bend = asked(Some(curve)).ok_or_else(|| refused("the curve of the text bends nothing"))?;
    let prop = font_prop(config);
    let mut setter = edge_text::Typesetter::new(fonts.font, fonts.fallback, prop);
    let letters = setter.letters(&config.text).map_err(|e| e.to_string())?;
    let scale = edge_text::shape_scale(fonts.font, &prop);
    let (pivots, wanted) = layout(&letters, &bend, scale).ok_or_else(nothing)?;
    let around = surface.whole()?;
    let ground = Ground::new(&around);
    let (stands, arc) = place(&ground, &pivots, &wanted).ok_or_else(|| refused(NO_SURFACE))?;
    Ok(Set {
        letters,
        stands,
        arc,
        bend,
        scale,
        around,
    })
}

/// The arc [`emboss_on_arc`] sets the text along, without the text.
pub fn surface_arc(
    fonts: TextFonts<'_>,
    config: &TextConfiguration,
    curve: &EmbossBend,
    surface: &Surface,
) -> Result<SurfaceArc, Failure> {
    set_out(fonts, config, curve, surface).map(|set| set.arc)
}

/// The curved text of `config` set letter by letter on `surface` and cut
/// from it, in the text's own frame, with the arc as it came out.
pub fn emboss_on_arc(
    fonts: TextFonts<'_>,
    config: &TextConfiguration,
    curve: &EmbossBend,
    depth: f64,
    kind: PartKind,
    surface: &Surface,
) -> Result<(NewEmboss, SurfaceArc), Failure> {
    check_text(config, depth)?;
    let Set {
        letters,
        stands,
        arc,
        bend,
        scale,
        around,
    } = set_out(fonts, config, curve, surface)?;
    let cut: Vec<Option<(Mesh, Transform)>> = letters
        .par_iter()
        .zip(stands)
        .map(|(letter, stand)| {
            let Some((frame, radius)) = stand else {
                return Ok(None);
            };
            let shape = letter_shape(letter, radius, &bend, scale)?;
            if shape.is_empty() {
                return Ok(None);
            }
            let back = (frame.inverse()).ok_or_else(|| refused("a letter lies flat"))?;
            // All of the model: a letter past the edge seen from the text
            // looks another way than the text does.
            let Some(seen) = Surface::new([(&around, back)]) else {
                return Ok(None);
            };
            let cut = try_on_surface(&shape, scale, depth, kind, &seen)?;
            Ok(cut.map(|mesh| (mesh, frame)))
        })
        .collect::<Result<_, Failure>>()?;
    let mut mesh = Mesh::default();
    for (letter, frame) in cut.iter().flatten() {
        mesh.append(letter, frame);
    }
    if mesh.triangles.is_empty() {
        return Err(refused(NO_SURFACE));
    }
    let new = NewEmboss {
        name: text_name(&config.text),
        volume: Embossed::Text(Arc::new(TextVolume {
            text: config.clone(),
            shape: EmbossShape {
                scale,
                depth,
                use_surface: true,
                bend: Some(*curve),
                ..EmbossShape::default()
            },
        })),
        mesh,
    };
    Ok((new, arc))
}
