//! The little there is to do with three numbers.

pub type Vec3 = [f64; 3];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

/// `a` and `by` times `b`.
pub fn along(a: Vec3, b: Vec3, by: f64) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i] * by)
}

pub fn middle(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| (a[i] + b[i]) / 2.0)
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

/// None for what has no direction.
pub fn unit(a: Vec3) -> Option<Vec3> {
    let long = length(a);
    (long > 0.0 && long.is_finite()).then(|| a.map(|c| c / long))
}

/// A triangle's normal, as long as twice its area.
pub fn across([a, b, c]: [Vec3; 3]) -> Vec3 {
    cross(sub(b, a), sub(c, a))
}
