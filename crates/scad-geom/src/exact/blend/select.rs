//! Says in the words of `fillet_edges()` which edges are meant.

use super::Solid;
use crate::exact::edges::{Edge, choose};
use crate::mesh::{Point3, length_of};
use meshbrep::Curve;
use scad_eval::{EdgeChoice, EdgeRule};
use std::collections::BTreeSet;
use std::f64::consts::TAU;

/// More pairs of rules than this are not joined with `or`.
const MAX_PARTS: usize = 60;

/// Rules that fit the wanted edges, or some of them.
struct Part {
    text: String,
    rule: EdgeRule,
    mask: Vec<bool>,
}

impl Part {
    fn join(&self, word: &str, other: &Self, rule: fn(Box<EdgeRule>, Box<EdgeRule>) -> EdgeRule) -> Self {
        let pairs = self.mask.iter().zip(&other.mask);
        Self {
            text: format!("{} {word} {}", self.text, other.text),
            rule: rule(Box::new(self.rule.clone()), Box::new(other.rule.clone())),
            mask: if word == "and" {
                pairs.map(|(a, b)| *a && *b).collect()
            } else {
                pairs.map(|(a, b)| *a || *b).collect()
            },
        }
    }
}

impl Solid {
    /// The edges along a line through these points, and how far they are from the points at most. A
    /// polygon with many sides looks like one round edge, so that one line can be several edges.
    pub fn edges_along(&self, line: &[Point3], convex: bool, reach: f64) -> Option<(Vec<usize>, f64)> {
        let mut found: Vec<usize> = Vec::new();
        let mut farthest = 0.0_f64;
        for piece in line.windows(line.len().min(2)) {
            let distance =
                |index: usize| piece.iter().map(|point| self.edges[index].distance(*point)).fold(0.0, f64::max);
            // Most pieces belong to the same edge as the one before.
            let nearest = |edges: &mut dyn Iterator<Item = usize>| {
                let near = edges.map(|index| (index, distance(index))).filter(|(_, distance)| *distance <= reach);
                near.min_by(|a, b| a.1.total_cmp(&b.1))
            };
            let fits = |index: &usize| !self.edges[*index].smooth && self.edges[*index].convex == convex;
            let (index, distance) = nearest(&mut found.iter().rev().copied().take(1))
                .or_else(|| nearest(&mut (0..self.edges.len()).filter(fits)))?;
            farthest = farthest.max(distance);
            if !found.contains(&index) {
                found.push(index);
            }
        }
        (!found.is_empty()).then_some((found, farthest))
    }

    /// The edges along a line that was drawn after `blended` were rounded or slanted. Such a line also
    /// follows the new corners, which these edges do not have yet.
    pub fn edges_along_blended(
        &self,
        line: &[Point3],
        convex: bool,
        reach: f64,
        (blended, size): (&[usize], f64),
    ) -> Option<Vec<usize>> {
        let is_beside = |point: &Point3| blended.iter().any(|&index| self.edges[index].distance(*point) <= 2.0 * size);
        let mut found = Vec::new();
        for piece in line.windows(line.len().min(2)) {
            match self.edges_along(piece, convex, reach) {
                Some((edges, _)) => found.extend(edges),
                None if piece.iter().all(is_beside) => {}
                None => return None,
            }
        }
        found.sort_unstable();
        found.dedup();
        (!found.is_empty()).then_some(found)
    }

    /// How long these edges are at least in a picture, where round ones are a little shorter.
    pub fn shown_length(&self, edges: &[usize]) -> f64 {
        let length = |edge: &Edge| length_of(&edge.points) * if edge.is_line() { 1.0 } else { 0.95 };
        edges.iter().map(|&index| length(&self.edges[index])).sum()
    }

    pub fn points(&self, edge: usize) -> &[Point3] {
        &self.edges[edge].points
    }

    /// The simplest choice that means exactly these edges and those that continue them. Rules still
    /// fit when sizes change, so points are only used if there is none.
    pub fn describe(&self, edges: Vec<usize>) -> EdgeChoice {
        let wanted = self.with_continuations(edges);
        if self.choose(&EdgeChoice::All) == wanted {
            return EdgeChoice::All;
        }
        let rule = self.rule(&wanted).map(|Part { text, rule, .. }| EdgeChoice::Rule { text, rule });
        rule.unwrap_or_else(|| EdgeChoice::Nearest(self.nearest(&wanted)))
    }

    fn rule(&self, wanted: &[usize]) -> Option<Part> {
        let is_wanted: Vec<bool> = (0..self.edges.len()).map(|index| wanted.binary_search(&index).is_ok()).collect();
        let is_part = |part: &Part| {
            part.mask.iter().any(|fits| *fits)
                && part.mask.iter().zip(&is_wanted).all(|(fits, wanted)| !fits || *wanted)
        };
        let is_all = |part: &Part| {
            let chosen = part.mask.iter().enumerate().filter(|(_, fits)| **fits).map(|(index, _)| index);
            is_part(part) && self.with_continuations(chosen.collect()) == wanted
        };
        let single = |text: &str, rule: EdgeRule| {
            let choice = EdgeChoice::Rule { text: text.to_owned(), rule: rule.clone() };
            Part { text: text.to_owned(), rule, mask: choose(&choice, &self.edges) }
        };
        let axes = |sign: char, rule: fn(usize) -> EdgeRule| {
            [2, 0, 1].map(|axis| single(&format!("{sign}{}", ["X", "Y", "Z"][axis]), rule(axis)))
        };
        let mut singles: Vec<Part> = axes('|', EdgeRule::Along).into();
        singles.extend(axes('>', EdgeRule::Highest));
        singles.extend(axes('<', EdgeRule::Lowest));
        singles.push(single("%circle", EdgeRule::Circle));
        singles.push(single("concave", EdgeRule::Concave));
        singles.push(single("convex", EdgeRule::Convex));
        singles.push(single("%line", EdgeRule::Line));
        singles.extend(axes('#', EdgeRule::Across));
        if let Some(index) = singles.iter().position(is_all) {
            return Some(singles.swap_remove(index));
        }

        let mut pairs = Vec::new();
        for (i, first) in singles.iter().enumerate() {
            for second in &singles[i + 1..] {
                let pair = first.join("and", second, EdgeRule::And);
                if is_all(&pair) {
                    return Some(pair);
                }
                // Rules that contradict each other lead nowhere.
                if pair.mask.iter().any(|fits| *fits) {
                    pairs.push((i, pair));
                }
            }
        }
        let either = |parts: &[&Part]| {
            let joined = |(i, first): (usize, &&Part)| {
                parts[i + 1..].iter().map(|second| first.join("or", second, EdgeRule::Or)).find(is_all)
            };
            parts.iter().enumerate().find_map(joined)
        };
        let parts: Vec<&Part> = singles.iter().filter(|part| is_part(part)).collect();
        if let Some(part) = either(&parts) {
            return Some(part);
        }
        for (first, pair) in &pairs {
            for third in singles.iter().skip(first + 1).filter(|third| !pair.text.contains(&third.text)) {
                let three = pair.join("and", third, EdgeRule::And);
                if is_all(&three) {
                    return Some(three);
                }
            }
        }
        let pairs = pairs.iter().map(|(_, pair)| pair).filter(|pair| is_part(pair));
        let parts: Vec<&Part> = parts.into_iter().chain(pairs).take(MAX_PARTS).collect();
        either(&parts)
    }

    /// A point for each edge. The centre of a circle still fits when its radius changes, and round
    /// numbers are easier to read.
    fn nearest(&self, wanted: &[usize]) -> Vec<Point3> {
        let mut points = Vec::new();
        let mut covered = BTreeSet::new();
        for &index in wanted {
            if covered.contains(&index) {
                continue;
            }
            let edge = &self.edges[index];
            let found = |point: &Point3| {
                let found = self.choose(&EdgeChoice::Nearest(vec![*point]));
                let fits = found.contains(&index) && found.iter().all(|edge| wanted.binary_search(edge).is_ok());
                fits.then_some(found)
            };
            let places = middle_of_circle(edge).into_iter().chain([edge.middle]);
            let point =
                places.flat_map(|place| [1e3, 1e6].map(|scale| rounded(place, scale)).into_iter().chain([place]));
            let (point, edges) = point
                .map(|point| (point, found(&point)))
                .find(|(_, found)| found.is_some())
                .unwrap_or((edge.middle, None));
            points.push(point);
            covered.insert(index);
            covered.extend(edges.unwrap_or_default());
        }
        points
    }
}

fn middle_of_circle(edge: &Edge) -> Option<Point3> {
    match edge.curve {
        Curve::Circle { center, .. } if edge.sweep().abs() > TAU - 1e-6 => Some(center),
        _ => None,
    }
}

fn rounded(point: Point3, scale: f64) -> Point3 {
    // The sum turns -0 into 0.
    point.map(|x| (x * scale).round() / scale + 0.0)
}
