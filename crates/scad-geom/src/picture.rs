//! Draws a scene without a graphics card, for command lines and programs without a window.

use crate::scene::{Part, Role, Scene, read};
use crate::{Bounds, Point3};
use scad_eval::{View, cos_degrees, sin_degrees};

/// Pixels are computed this many times larger in each direction and then averaged.
const SAMPLES: usize = 2;
/// Vertices closer to the camera than this share of its distance are not drawn.
const NEAR: f64 = 1e-3;
/// Moves lines towards the camera, so that they win over the faces they lie on.
const LINE_BIAS: f64 = 1.002;

const PAPER: [f64; 3] = [245.0, 246.0, 248.0];
const DEFAULT_COLOR: [u8; 4] = [249, 215, 44, 255];
const HIGHLIGHT: [u8; 4] = [255, 81, 81, 128];
const BACKGROUND: [u8; 4] = [180, 180, 180, 90];
const EDGE: [f64; 3] = [45.0, 45.0, 50.0];
const AXES: [[f64; 3]; 3] = [[210.0, 50.0, 50.0], [40.0, 150.0, 60.0], [50.0, 90.0, 210.0]];

/// Where a picture is taken from.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub view: View,
    pub orthographic: bool,
}

impl Camera {
    /// Looks in a direction given like `$vpr`, from where the whole box is visible.
    pub fn fit(bounds: Option<Bounds>, rotation: Point3, orthographic: bool, aspect: f64) -> Self {
        let mut view = View { rotation, ..View::default() };
        if let Some(bounds) = bounds {
            let size = bounds.size();
            let radius = (size[0].hypot(size[1]).hypot(size[2]) / 2.0).max(1e-3);
            view.translation = std::array::from_fn(|axis| (bounds.min[axis] + bounds.max[axis]) / 2.0);
            view.distance = radius / sin_degrees(view.field_of_view / 2.0) / aspect.min(1.0) * 1.02;
        }
        Self { view, orthographic }
    }
}

/// A point on the picture. `nearness` grows towards the camera.
#[derive(Clone, Copy)]
struct Pixel {
    x: f64,
    y: f64,
    nearness: f64,
}

struct Projection {
    eye: Point3,
    /// Directions to the right, up and back, away from the scene.
    axes: [Point3; 3],
    center: [f64; 2],
    scale: f64,
    distance: f64,
    orthographic: bool,
}

fn dot(a: Point3, b: Point3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Projection {
    fn new(camera: &Camera, width: usize, height: usize) -> Self {
        let view = &camera.view;
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|axis| rotate(axis, view.rotation));
        let half = view.field_of_view / 2.0;
        let focal = height as f64 / 2.0 * cos_degrees(half) / sin_degrees(half);
        Self {
            eye: std::array::from_fn(|i| view.translation[i] + axes[2][i] * view.distance),
            axes,
            center: [width as f64 / 2.0, height as f64 / 2.0],
            scale: if camera.orthographic { focal / view.distance } else { focal },
            distance: view.distance,
            orthographic: camera.orthographic,
        }
    }

    fn project(&self, point: Point3) -> Option<Pixel> {
        let relative = [point[0] - self.eye[0], point[1] - self.eye[1], point[2] - self.eye[2]];
        let depth = -dot(relative, self.axes[2]) / self.distance;
        if depth < NEAR && !self.orthographic {
            return None;
        }
        // An orthographic picture has no eye that something could be behind.
        let nearness = if self.orthographic { (-depth).exp() } else { 1.0 / depth };
        let scale = if self.orthographic { self.scale } else { self.scale / (depth * self.distance) };
        Some(Pixel {
            x: self.center[0] + dot(relative, self.axes[0]) * scale,
            y: self.center[1] - dot(relative, self.axes[1]) * scale,
            nearness,
        })
    }
}

/// Turns a vector around X, then Y, then Z.
fn rotate([x, y, z]: Point3, [a, b, c]: Point3) -> Point3 {
    let (sin, cos) = (sin_degrees(a), cos_degrees(a));
    let (y, z) = (y * cos - z * sin, y * sin + z * cos);
    let (sin, cos) = (sin_degrees(b), cos_degrees(b));
    let (x, z) = (x * cos + z * sin, z * cos - x * sin);
    let (sin, cos) = (sin_degrees(c), cos_degrees(c));
    [x * cos - y * sin, x * sin + y * cos, z]
}

struct Canvas {
    width: usize,
    height: usize,
    colors: Vec<[f64; 3]>,
    nearness: Vec<f64>,
}

impl Canvas {
    /// Fills a triangle. Transparent ones do not hide what is drawn later.
    fn triangle(&mut self, [a, b, c]: [Pixel; 3], color: [f64; 3], alpha: f64) {
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-12 {
            return;
        }
        let range = |low: f64, high: f64, limit: usize| {
            let clamp = |value: f64| value.clamp(0.0, limit as f64) as usize;
            clamp((low - 0.5).ceil())..clamp((high - 0.5).floor() + 1.0)
        };
        for y in range(a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y), self.height) {
            for x in range(a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x), self.width) {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let u = ((px - a.x) * (c.y - a.y) - (py - a.y) * (c.x - a.x)) / area;
                let v = ((b.x - a.x) * (py - a.y) - (b.y - a.y) * (px - a.x)) / area;
                if u < 0.0 || v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let nearness = a.nearness + u * (b.nearness - a.nearness) + v * (c.nearness - a.nearness);
                self.dot(x, y, nearness, color, alpha);
            }
        }
    }

    fn line(&mut self, a: Pixel, b: Pixel, color: [f64; 3]) {
        // Leaves out the invisible part of lines that reach far outside the picture.
        let limits = [self.width as f64, self.height as f64];
        let (mut from, mut to) = (0.0f64, 1.0f64);
        for (start, delta, limit) in [(a.x, b.x - a.x, limits[0]), (a.y, b.y - a.y, limits[1])] {
            let (t0, t1) = (-start / delta, (limit - start) / delta);
            if delta != 0.0 {
                (from, to) = (from.max(t0.min(t1)), to.min(t0.max(t1)));
            } else if start < 0.0 || start > limit {
                return;
            }
        }
        if from > to {
            return;
        }
        let steps = ((b.x - a.x).abs().max((b.y - a.y).abs()) * (to - from)).ceil().max(1.0);
        for step in 0..=steps as usize {
            let t = from + (to - from) * step as f64 / steps;
            let (x, y) = (a.x + t * (b.x - a.x), a.y + t * (b.y - a.y));
            let nearness = (a.nearness + t * (b.nearness - a.nearness)) * LINE_BIAS;
            for (x, y) in [(x, y), (x + 1.0, y), (x, y + 1.0)] {
                if x >= 0.0 && y >= 0.0 && x < limits[0] && y < limits[1] {
                    self.dot(x as usize, y as usize, nearness, color, 1.0);
                }
            }
        }
    }

    fn dot(&mut self, x: usize, y: usize, nearness: f64, color: [f64; 3], alpha: f64) {
        let index = y * self.width + x;
        if nearness < self.nearness[index] {
            return;
        }
        let below = &mut self.colors[index];
        *below = std::array::from_fn(|i| below[i] + (color[i] - below[i]) * alpha);
        if alpha >= 1.0 {
            self.nearness[index] = nearness;
        }
    }

    /// Averages the samples of each pixel and encodes the picture.
    fn into_png(self) -> Vec<u8> {
        let (width, height) = (self.width / SAMPLES, self.height / SAMPLES);
        let mut pixels = Vec::with_capacity(width * height * 3);
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0.0; 3];
                for row in 0..SAMPLES {
                    let start = (y * SAMPLES + row) * self.width + x * SAMPLES;
                    for color in &self.colors[start..start + SAMPLES] {
                        sum = std::array::from_fn(|i| sum[i] + color[i]);
                    }
                }
                pixels.extend(sum.map(|value| (value / (SAMPLES * SAMPLES) as f64).round() as u8));
            }
        }
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().expect("the size is not zero");
        writer.write_image_data(&pixels).expect("the pixels match the size");
        writer.finish().expect("memory can be written");
        file
    }
}

fn part_color(part: &Part) -> [u8; 4] {
    match part.role {
        Role::Model => part.color.unwrap_or(DEFAULT_COLOR),
        Role::Highlight => HIGHLIGHT,
        Role::Background => BACKGROUND,
    }
}

/// Draws the scene, its sharp edges and the axes as a PNG file. `size` must not be zero.
pub fn draw(scene: &Scene, data: &[u8], camera: &Camera, size: (usize, usize)) -> Vec<u8> {
    let (width, height) = (size.0 * SAMPLES, size.1 * SAMPLES);
    let projection = Projection::new(camera, width, height);
    let mut canvas = Canvas { width, height, colors: vec![PAPER; width * height], nearness: vec![0.0; width * height] };
    // Light comes from above the camera's left shoulder.
    let light: Point3 = std::array::from_fn(|i| {
        let [right, up, back] = projection.axes;
        back[i] * 0.8 + up[i] * 0.5 - right[i] * 0.33
    });

    let mut transparent = Vec::new();
    for part in &scene.parts {
        let points = part.points(data);
        let pixels: Vec<Option<Pixel>> = points.iter().map(|point| projection.project(*point)).collect();
        let [red, green, blue, alpha] = part_color(part).map(f64::from);
        let indices: Vec<usize> = read(data, part.triangles).map(|bytes| u32::from_le_bytes(bytes) as usize).collect();
        for &[a, b, c] in indices.as_chunks().0 {
            let (Some(pa), Some(pb), Some(pc)) = (pixels[a], pixels[b], pixels[c]) else { continue };
            let (a, b, c) = (points[a], points[b], points[c]);
            let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
            let normal = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let brightness = 0.4 + 0.6 * (dot(normal, light) / dot(normal, normal).sqrt().max(1e-300)).abs().min(1.0);
            let color = [red, green, blue].map(|value| value * brightness);
            if alpha >= 255.0 {
                canvas.triangle([pa, pb, pc], color, 1.0);
            } else {
                transparent.push(([pa, pb, pc], color, alpha / 255.0));
            }
        }
        if part.role == Role::Model {
            let indices: Vec<usize> = read(data, part.edges).map(|bytes| u32::from_le_bytes(bytes) as usize).collect();
            for &[a, b] in indices.as_chunks().0 {
                if let (Some(a), Some(b)) = (pixels[a], pixels[b]) {
                    canvas.line(a, b, EDGE);
                }
            }
        }
    }

    let length = camera.view.distance * 0.3;
    for (axis, color) in AXES.into_iter().enumerate() {
        let mut end = [0.0; 3];
        end[axis] = length;
        if let (Some(a), Some(b)) = (projection.project([0.0; 3]), projection.project(end)) {
            canvas.line(a, b, color);
        }
    }

    // Farthest first, so that nearer ones cover them.
    let nearness = |triangle: &[Pixel; 3]| triangle.iter().map(|pixel| pixel.nearness).sum::<f64>();
    transparent.sort_by(|a, b| nearness(&a.0).total_cmp(&nearness(&b.0)));
    for (triangle, color, alpha) in transparent {
        canvas.triangle(triangle, color, alpha);
    }
    canvas.into_png()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Geometry, Mesh, Rendered, Shape};
    use std::sync::Arc;

    fn decode(file: &[u8]) -> (usize, Vec<u8>) {
        let mut reader = png::Decoder::new(std::io::Cursor::new(file)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        (info.width as usize, pixels)
    }

    #[test]
    fn draws_a_shape_from_above() {
        let square: Mesh = Shape::rectangle([10.0, 10.0], true).to_mesh();
        let rendered = Rendered { geometry: Some(Arc::new(Geometry::Solid(square))), ..Rendered::default() };
        let (scene, data) = Scene::new(&rendered);
        for orthographic in [false, true] {
            let camera = Camera::fit(scene.bounds(&data), [0.0; 3], orthographic, 2.0);
            let (width, pixels) = decode(&draw(&scene, &data, &camera, (80, 40)));
            let at = |x: usize, y: usize| &pixels[(y * width + x) * 3..][..3];
            assert_eq!(at(1, 1), PAPER.map(|value| value as u8));
            let [red, green, blue] = at(35, 25) else { unreachable!() };
            assert!(red > green && *green > blue + 80, "yellow, not {:?}", at(35, 25));
        }
    }
}
