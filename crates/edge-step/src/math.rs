//! Points and placements, in millimetres and double precision.

pub type P3 = [f64; 3];
pub type P2 = [f64; 2];

pub fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn times(a: P3, by: f64) -> P3 {
    a.map(|c| c * by)
}

/// `a + b * by`.
pub fn plus(a: P3, b: P3, by: f64) -> P3 {
    [a[0] + b[0] * by, a[1] + b[1] * by, a[2] + b[2] * by]
}

pub fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn length(a: P3) -> f64 {
    dot(a, a).sqrt()
}

pub fn distance(a: P3, b: P3) -> f64 {
    length(sub(a, b))
}

pub fn unit(a: P3) -> Option<P3> {
    let long = length(a);
    (long > 1e-150 && long.is_finite()).then(|| times(a, 1.0 / long))
}

/// The angle between two directions, 0 when one of them is none.
pub fn angle(a: P3, b: P3) -> f64 {
    length(cross(a, b)).atan2(dot(a, b))
}

/// Where a shape's own axes lie.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub origin: P3,
    pub x: P3,
    pub y: P3,
    pub z: P3,
}

impl Frame {
    #[cfg(test)]
    pub const HOME: Frame = Frame {
        origin: [0.0; 3],
        x: [1.0, 0.0, 0.0],
        y: [0.0, 1.0, 0.0],
        z: [0.0, 0.0, 1.0],
    };

    /// As `axis2_placement_3d` builds it: the axis holds, the reference
    /// direction is made square to it, and either may be left out.
    pub fn new(origin: P3, axis: Option<P3>, reference: Option<P3>) -> Self {
        let z = axis.and_then(unit).unwrap_or([0.0, 0.0, 1.0]);
        let square = |to: P3| unit(plus(to, z, -dot(to, z)));
        let along = |to: P3| length(cross(to, z)) > 1e-9 * length(to);
        let x = reference
            .filter(|&to| along(to))
            .and_then(square)
            .or_else(|| square([1.0, 0.0, 0.0]).filter(|_| z[0].abs() < 1.0 - 1e-9))
            .or_else(|| square([0.0, 1.0, 0.0]))
            .unwrap_or([1.0, 0.0, 0.0]);
        Self {
            origin,
            x,
            y: cross(z, x),
            z,
        }
    }

    pub fn point(&self, x: f64, y: f64, z: f64) -> P3 {
        plus(plus(plus(self.origin, self.x, x), self.y, y), self.z, z)
    }

    pub fn direction(&self, x: f64, y: f64, z: f64) -> P3 {
        add(add(times(self.x, x), times(self.y, y)), times(self.z, z))
    }

    /// A point in these axes.
    pub fn local(&self, point: P3) -> P3 {
        let from = sub(point, self.origin);
        [dot(from, self.x), dot(from, self.y), dot(from, self.z)]
    }

    pub fn placement(&self) -> Placement {
        Placement {
            columns: [self.x, self.y, self.z],
            offset: self.origin,
        }
    }
}

/// Moves, turns and scales a point: the columns are where the axes go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub columns: [P3; 3],
    pub offset: P3,
}

impl Placement {
    pub const HOME: Placement = Placement {
        columns: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        offset: [0.0; 3],
    };

    fn turned(&self, [x, y, z]: P3) -> P3 {
        let [a, b, c] = self.columns;
        plus(plus(times(a, x), b, y), c, z)
    }

    pub fn apply(&self, point: P3) -> P3 {
        add(self.turned(point), self.offset)
    }

    /// `self` after `first`.
    pub fn after(&self, first: &Placement) -> Placement {
        Placement {
            columns: first.columns.map(|column| self.turned(column)),
            offset: self.apply(first.offset),
        }
    }

    pub fn determinant(&self) -> f64 {
        let [a, b, c] = self.columns;
        dot(a, cross(b, c))
    }

    pub fn inverse(&self) -> Option<Placement> {
        let [a, b, c] = self.columns;
        let size = self.determinant();
        if size.abs() < 1e-12 || !size.is_finite() {
            return None;
        }
        let rows = [cross(b, c), cross(c, a), cross(a, b)].map(|row| times(row, 1.0 / size));
        let columns = [0, 1, 2].map(|at| [rows[0][at], rows[1][at], rows[2][at]]);
        let turned = Placement {
            columns,
            offset: [0.0; 3],
        };
        Some(Placement {
            columns,
            offset: times(turned.apply(self.offset), -1.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placement_and_its_inverse_cancel() {
        let frame = Frame::new(
            [1.0, 2.0, 3.0],
            Some([1.0, 1.0, 0.0]),
            Some([0.0, 0.3, 2.0]),
        );
        let there = frame.placement();
        let back = there.inverse().unwrap();
        let point = [4.0, -5.0, 6.0];
        assert!(distance(back.apply(there.apply(point)), point) < 1e-12);
        assert!(distance(back.after(&there).apply(point), point) < 1e-12);
        assert!((there.determinant() - 1.0).abs() < 1e-12);
        assert!(distance(frame.local(frame.point(1.0, 2.0, 3.0)), [1.0, 2.0, 3.0]) < 1e-12);
    }

    #[test]
    fn a_frame_stands_without_a_usable_reference() {
        for reference in [None, Some([0.0, 0.0, 5.0]), Some([0.0; 3])] {
            let frame = Frame::new([0.0; 3], Some([0.0, 0.0, 1.0]), reference);
            assert_eq!(frame.x, [1.0, 0.0, 0.0]);
        }
        let frame = Frame::new([0.0; 3], Some([1.0, 0.0, 0.0]), None);
        assert!((length(frame.x) - 1.0).abs() < 1e-12 && dot(frame.x, frame.z).abs() < 1e-12);
    }
}
