//! `fillet_edges()` and `chamfer_edges()`.

use super::{Geometry, Sides, Task, error};
use crate::boolean::separated;
use crate::exact::{Cut, Misfit, Progress, Solid, Stopped};
use crate::fingerprint::Fingerprints;
use crate::mesh::Mesh;
use crate::shape::BooleanOp;
use scad_eval::{EdgeBlend, EdgeChoice, Message, MessageKind, Node};
use std::cell::Cell;
use std::sync::Arc;

/// The sides of circles for display. Where surfaces nearly touch, the edges of the coarse meshes can
/// be wrong or missing. Then finer ones are tried.
pub(super) const ATTEMPTS: [Sides; 3] = [FIRST, Sides::AtLeast(64), Sides::AtLeast(128)];
const FIRST: Sides = Sides::AtLeast(32);

/// The search for a size that fits ends when the tools and results have this many triangles, which
/// are 10 s or less.
const MAX_WORK: usize = 600_000;

/// Finer meshes are not tried when a coarse one took more than this.
const MAX_WORK_TO_REPEAT: usize = 60_000;

/// The search starts at the first share of the size, and goes on with a tenth of that and so on until
/// something fits, or nothing does at the second share and at `SMALL` mm.
const SHARES: [f64; 2] = [0.03, 0.005];
const SMALL: f64 = 0.01;

/// The new round faces have at most this many sides for a full circle, and fewer on solids for which
/// that would be about this many triangles.
const MAX_SIDES: usize = 512;
const MAX_TRIANGLES: usize = 2_000_000;

/// A solid with the edges that a call means.
pub(super) struct Choice {
    solid: Solid,
    edges: Vec<usize>,
    sides: Sides,
}

/// Why an attempt has no result.
pub(super) enum Problem {
    /// There are no children, or their own messages say what is wrong.
    Nothing,
    Text(String),
    Size(Box<(Choice, Misfit)>),
}

impl Problem {
    pub fn text(self) -> Option<String> {
        if let Self::Text(text) = self { Some(text) } else { None }
    }
}

impl From<Stopped> for Problem {
    fn from(_: Stopped) -> Self {
        Self::Nothing
    }
}

impl Task<'_> {
    pub(super) fn edge_blend(
        &self,
        blend: &EdgeBlend,
        node: &Node,
        prints: &Fingerprints,
        messages: &mut Vec<Message>,
    ) -> Option<Arc<Geometry>> {
        // Inside another call, that one makes the attempts. If all fail, the first that says why counts.
        let attempts = self.exact.map_or(ATTEMPTS.to_vec(), |sides| vec![sides]);
        let searches = matches!(self.exact, None | Some(FIRST));
        let progress = Progress { cancelled: self.cancelled, work: Cell::new(0) };
        let mut first = None;
        for sides in attempts {
            let mut own = Vec::new();
            let result = self.attempt(blend, node, prints, sides, &progress, &mut own);
            if (self.cancelled)() {
                return None;
            }
            let is_complete = result.is_ok() && own.iter().all(|message| message.kind != MessageKind::Error);
            if is_complete {
                first = Some((result, own));
                break;
            }
            let says_nothing = |(result, own): &(_, Vec<_>)| matches!(result, Err(Problem::Nothing)) && own.is_empty();
            if first.as_ref().is_none_or(says_nothing) {
                first = Some((result, own));
            }
            if progress.work.get() > MAX_WORK_TO_REPEAT {
                break;
            }
        }
        let (result, own) = first?;
        messages.extend(own);
        let text = match result {
            Ok(mut mesh) => {
                if self.exact.is_none() {
                    mesh.surfaces = None;
                }
                return Some(Arc::new(Geometry::Solid(mesh)));
            }
            Err(Problem::Nothing) => return None,
            Err(Problem::Text(text)) => format!("{}() {text}", blend.form.module()),
            Err(Problem::Size(size)) => {
                let (choice, misfit) = *size;
                let fitting =
                    if searches { self.largest(&choice, blend, node, &progress).ok()? } else { Largest::Unknown };
                misfit_text(blend, fitting, &misfit)
            }
        };
        messages.push(error(text, node.span));
        None
    }

    /// Does it with these sides of circles.
    fn attempt(
        &self,
        blend: &EdgeBlend,
        node: &Node,
        prints: &Fingerprints,
        sides: Sides,
        progress: &Progress,
        messages: &mut Vec<Message>,
    ) -> Result<Mesh, Problem> {
        let solid = self.solid(node, prints, sides, messages)?;
        let choice = Choice { edges: solid.choose(&blend.edges), solid, sides };
        if choice.edges.is_empty() {
            let edges = match &blend.edges {
                EdgeChoice::Rule { text, .. } => format!("for edges = {}", scad_syntax::quote(text)),
                _ => "on this object".into(),
            };
            return Err(Problem::Text(format!("finds no edge {edges}")));
        }
        self.cut(&choice, blend, blend.size, node, progress)?
            .map_err(|misfit| Problem::Size(Box::new((choice, misfit))))
    }

    /// What the children of a node are together, with its edges.
    pub(super) fn solid(
        &self,
        node: &Node,
        prints: &Fingerprints,
        sides: Sides,
        messages: &mut Vec<Message>,
    ) -> Result<Solid, Problem> {
        let children = Task { exact: Some(sides), ..*self }.combine(BooleanOp::Union, node, prints, messages);
        let mesh = match children.as_deref() {
            None => return Err(Problem::Nothing),
            Some(geometry) if geometry.is_empty() => return Err(Problem::Nothing),
            Some(Geometry::Flat(_)) => return Err(Problem::Text("needs a 3D object, not a 2D one".into())),
            Some(Geometry::Solid(mesh)) => mesh,
        };
        let Some(mesh) = separated(mesh, 0.0) else {
            return Err(Problem::Text("needs a closed object, and this one has gaps".into()));
        };
        Solid::new(mesh, self.cancelled)?
            .map_err(|reason| Problem::Text(format!("cannot find the edges of this object: {reason}")))
    }

    fn cut(
        &self,
        Choice { solid, edges, sides }: &Choice,
        blend: &EdgeBlend,
        size: f64,
        node: &Node,
        progress: &Progress,
    ) -> Result<Result<Mesh, Misfit>, Stopped> {
        if (self.cancelled)() {
            return Err(Stopped);
        }
        let segments = match sides {
            Sides::Exactly(sides) => *sides,
            Sides::AtLeast(least) => {
                // The new faces have about half as many triangles per side as the solid has altogether.
                let most = (2 * MAX_TRIANGLES / solid.mesh.triangles.len().max(1)).clamp(*least, MAX_SIDES);
                sides.of(&blend.fragments, size).min(most.next_multiple_of(4))
            }
        };
        solid.blend(edges, Cut { form: blend.form, size, segments, span: node.span }, progress)
    }

    /// Looks for the largest size with three digits that fits.
    fn largest(
        &self,
        choice: &Choice,
        blend: &EdgeBlend,
        node: &Node,
        progress: &Progress,
    ) -> Result<Largest, Stopped> {
        if blend.size < SMALL {
            let is_too_small = self.cut(choice, blend, SMALL, node, progress)?.is_ok();
            return Ok(if is_too_small { Largest::TooSmall } else { Largest::Unknown });
        }
        let fits = |step: i64| Ok(self.cut(choice, blend, size(step), node, progress)?.is_ok());
        // Nothing larger than the object fits.
        let start = blend.size.min(choice.solid.mesh.bounds().map_or(0.0, |bounds| bounds.size().iter().sum()));
        if start < SMALL {
            return Ok(Largest::Unknown);
        }
        let mut low = last_step(start * SHARES[0]);
        while !fits(low)? {
            if size(low) < SMALL.min(start * SHARES[1]) {
                return Ok(Largest::None);
            }
            if progress.work.get() > MAX_WORK / 4 {
                return Ok(Largest::Unknown);
            }
            low = last_step(size(low) / 10.0);
        }
        let mut high = last_step(start) + 1;
        let mut is_near = false;
        while high - low > 1 {
            if progress.work.get() > MAX_WORK {
                return Ok(Largest::AtLeast(size(low)));
            }
            let middle = if is_near { (low + high) / 2 } else { last_step(size(high) / 2.0).max(low + 1) };
            if fits(middle)? {
                low = middle;
                is_near = true;
            } else {
                high = middle;
            }
        }
        Ok(Largest::Is(size(low)))
    }
}

/// What is known about the sizes that fit.
enum Largest {
    Is(f64),
    AtLeast(f64),
    /// Nothing fits, however small.
    None,
    /// `SMALL` fits.
    TooSmall,
    Unknown,
}

fn misfit_text(blend: &EdgeBlend, largest: Largest, misfit: &Misfit) -> String {
    let (module, (_, meaning), wanted) = (blend.form.module(), blend.form.size(), blend.size);
    let place = |[x, y, z]: [f64; 3]| {
        let round = |x: f64| (x * 100.0).round() / 100.0 + 0.0;
        format!(". A problem is near [{}, {}, {}]", round(x), round(y), round(z))
    };
    let near = misfit.near.map(place).unwrap_or_default();
    match largest {
        Largest::Is(size) => format!("{module}() cannot use a {meaning} of {wanted}. The largest that fits is {size}"),
        Largest::AtLeast(size) => format!("{module}() cannot use a {meaning} of {wanted}, but {size} fits"),
        Largest::None => {
            format!("{module}() cannot do all of these edges at once with any {meaning}. Choose fewer{near}")
        }
        Largest::TooSmall => format!("{module}() cannot use a {meaning} of {wanted}, which is too small. {SMALL} fits"),
        Largest::Unknown => format!("{module}() cannot use a {meaning} of {wanted}{near}"),
    }
}

/// The numbers with three digits in their order: 900 between 1 and 10, 900 between 10 and 100.
fn size(step: i64) -> f64 {
    let (exponent, digits) = (step.div_euclid(900), step.rem_euclid(900) + 100);
    format!("{digits}e{}", exponent - 2).parse().unwrap_or(0.0)
}

/// The last of these numbers that is not above a size.
fn last_step(above: f64) -> i64 {
    let text = format!("{above:.2e}");
    let (digits, exponent) = text.split_once('e').unwrap_or(("0", "0"));
    let digits: i64 = digits.replace('.', "").parse().unwrap_or(100);
    let step = exponent.parse::<i64>().unwrap_or(0) * 900 + digits - 100;
    if size(step) > above { step - 1 } else { step }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scad_eval::{EdgeForm, Fragments};

    #[test]
    fn messages_say_what_is_known() {
        let blend = |form| EdgeBlend {
            form,
            size: 6.0,
            edges: EdgeChoice::All,
            fragments: Fragments { count: 0.0, angle: 12.0, size: 2.0 },
        };
        let mut misfit = Misfit::default();
        misfit.near = Some([-0.001, 2.0, 3.456]);
        let text = |largest| misfit_text(&blend(EdgeForm::Fillet), largest, &misfit);
        assert_eq!(text(Largest::Is(4.99)), "fillet_edges() cannot use a radius of 6. The largest that fits is 4.99");
        assert_eq!(text(Largest::AtLeast(4.5)), "fillet_edges() cannot use a radius of 6, but 4.5 fits");
        assert_eq!(text(Largest::Unknown), "fillet_edges() cannot use a radius of 6. A problem is near [0, 2, 3.46]");
        assert_eq!(
            misfit_text(&blend(EdgeForm::Chamfer), Largest::None, &Misfit::default()),
            "chamfer_edges() cannot do all of these edges at once with any distance. Choose fewer"
        );
    }

    #[test]
    fn sizes_have_three_digits() {
        assert_eq!([0, 1, 899, 900, -1, -900].map(size), [1.0, 1.01, 9.99, 10.0, 0.999, 0.1]);
        for (above, below) in [(5.0, 5.0), (4.9999, 4.99), (9.999, 9.99), (0.012345, 0.0123), (1234.0, 1230.0)] {
            assert_eq!(size(last_step(above)), below);
        }
    }
}
