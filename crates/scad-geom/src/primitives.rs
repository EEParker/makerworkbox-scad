//! Solid primitives with the same vertices OpenSCAD generates.

use crate::mesh::{Mesh, Point3};
use crate::shape::{Point2, circle_points};
use scad_eval::{cos_degrees, sin_degrees};

pub(crate) fn cuboid(size: Point3, center: bool) -> Mesh {
    if size.iter().any(|x| !(*x > 0.0 && x.is_finite())) {
        return Mesh::default();
    }
    let low = if center { size.map(|x| -x / 2.0) } else { [0.0; 3] };
    let corner = |i: u32| [0, 1, 2].map(|axis| if i >> axis & 1 == 1 { low[axis] + size[axis] } else { low[axis] });
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let triangles = quads.into_iter().flat_map(|[a, b, c, d]| [[a, b, c], [a, c, d]]).collect();
    Mesh::new((0..8).map(corner).collect(), triangles)
}

pub(crate) fn sphere(radius: f64, segments: usize) -> Mesh {
    if !(radius > 0.0 && radius.is_finite()) {
        return Mesh::default();
    }
    let rings = segments.div_ceil(2);
    let ring = |i: usize| {
        let phi = 180.0 * (i as f64 + 0.5) / rings as f64;
        (circle_points(radius * sin_degrees(phi), segments), radius * cos_degrees(phi))
    };
    let mut layers: Vec<_> = (0..rings).map(ring).collect();
    layers.reverse();
    stack(&layers)
}

pub(crate) fn cylinder(height: f64, bottom: f64, top: f64, center: bool, segments: usize) -> Mesh {
    let valid = height > 0.0 && bottom >= 0.0 && top >= 0.0 && bottom + top > 0.0;
    if !valid || ![height, bottom, top].iter().all(|x| x.is_finite()) {
        return Mesh::default();
    }
    let z = if center { -height / 2.0 } else { 0.0 };
    let layer =
        |radius: f64, z: f64| (if radius == 0.0 { vec![[0.0, 0.0]] } else { circle_points(radius, segments) }, z);
    stack(&[layer(bottom, z), layer(top, z + height)])
}

/// Connects horizontal rings from bottom to top. A ring with one point is a tip.
pub(crate) fn stack(layers: &[(Vec<Point2>, f64)]) -> Mesh {
    let mut vertices: Vec<Point3> = Vec::new();
    let mut starts = Vec::new();
    for (ring, z) in layers {
        starts.push(vertices.len() as u32);
        vertices.extend(ring.iter().map(|[x, y]| [*x, *y, *z]));
    }
    let mut triangles = Vec::new();
    let count = |layer: usize| layers[layer].0.len() as u32;
    let last = layers.len() - 1;
    for i in 1..count(0).saturating_sub(1) {
        triangles.push([starts[0], starts[0] + i + 1, starts[0] + i]);
    }
    for i in 1..count(last).saturating_sub(1) {
        triangles.push([starts[last], starts[last] + i, starts[last] + i + 1]);
    }
    for layer in 0..last {
        let (lower, upper) = (count(layer), count(layer + 1));
        let n = lower.max(upper);
        for i in 0..n {
            let j = (i + 1) % n;
            let [a, b] = [i, j].map(|k| starts[layer] + k.min(lower - 1));
            let [c, d] = [i, j].map(|k| starts[layer + 1] + k.min(upper - 1));
            if lower > 1 {
                triangles.push([a, b, d]);
            }
            if upper > 1 {
                triangles.push([a, d, c]);
            }
        }
    }
    Mesh::new(vertices, triangles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primitives_are_closed_and_have_the_right_volume() {
        let cube = cuboid([2.0, 3.0, 4.0], true);
        assert!(cube.is_closed());
        assert!((cube.volume() - 24.0).abs() < 1e-12);
        let ball = sphere(10.0, 100);
        assert!(ball.is_closed());
        assert!((ball.volume() / 4188.79 - 1.0).abs() < 0.01, "{}", ball.volume());
        for (r1, r2, expected) in [(1.0, 1.0, 3.0), (1.0, 0.0, 1.0), (0.0, 1.0, 1.0), (2.0, 1.0, 7.0)] {
            let cylinder = cylinder(3.0, r1, r2, false, 360);
            assert!(cylinder.is_closed());
            let volume = cylinder.volume() / std::f64::consts::PI;
            assert!((volume - expected).abs() < 1e-3, "{r1} {r2}: {volume}");
        }
    }
}
