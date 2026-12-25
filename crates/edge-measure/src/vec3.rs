//! The little there is to do with three numbers.

pub type Vec3 = [f64; 3];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

pub fn scale(a: Vec3, by: f64) -> Vec3 {
    a.map(|c| c * by)
}

/// `a` and `by` times `b`.
pub fn along(a: Vec3, b: Vec3, by: f64) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i] * by)
}

pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn length(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

pub fn distance(a: Vec3, b: Vec3) -> f64 {
    length(sub(a, b))
}

/// One long, or nothing for what has no direction.
pub fn unit(a: Vec3) -> Option<Vec3> {
    let long = length(a);
    (long > 1e-12 && long.is_finite()).then(|| scale(a, 1.0 / long))
}

pub fn middle(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| (a[i] + b[i]) / 2.0)
}

/// A direction square to `a` (one long).
pub fn square_to(a: Vec3) -> Vec3 {
    let least = (0..3)
        .min_by(|&i, &j| a[i].abs().total_cmp(&a[j].abs()))
        .unwrap_or(0);
    let mut axis = [0.0; 3];
    axis[least] = 1.0;
    unit(cross(a, axis)).unwrap_or([1.0, 0.0, 0.0])
}

/// Whether two directions (each one long) run the same way or against one
/// another (`are_parallel`, its `EPSILON`).
pub fn parallel(a: Vec3, b: Vec3) -> bool {
    (dot(a, b).abs() - 1.0).abs() < 1e-4
}

/// Whether two directions (each one long) are square to one another.
pub fn square(a: Vec3, b: Vec3) -> bool {
    dot(a, b).abs() < 1e-4
}
