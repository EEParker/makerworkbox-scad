//! `fillet_edges()` and `chamfer_edges()`, and the texts that choose edges for them.

use crate::interpreter::{ArgValue, Interpreter};
use crate::message::MessageKind;
use crate::node::Fragments;
use crate::value::Value;
use scad_syntax::{Span, quote};

/// Parts, brackets and `not` in a text, far more than anybody needs.
const MAX_PARTS: usize = 200;

/// Edges of a solid that become round or slanted.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeBlend {
    pub form: EdgeForm,
    /// The radius of a fillet, or the distance of a chamfer from the edge on both faces.
    pub size: f64,
    pub edges: EdgeChoice,
    pub fragments: Fragments,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EdgeForm {
    Fillet,
    Chamfer,
}

impl EdgeForm {
    pub(crate) fn of_module(name: &str) -> Option<Self> {
        [Self::Fillet, Self::Chamfer].into_iter().find(|form| form.module() == name)
    }

    pub fn module(self) -> &'static str {
        match self {
            Self::Fillet => "fillet_edges",
            Self::Chamfer => "chamfer_edges",
        }
    }

    /// The parameter for the size and what it is.
    pub fn size(self) -> (&'static str, &'static str) {
        match self {
            Self::Fillet => ("r", "radius"),
            Self::Chamfer => ("d", "distance"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum EdgeChoice {
    All,
    Rule {
        /// As it is in the source.
        text: String,
        rule: EdgeRule,
    },
    /// The edge nearest to each point.
    Nearest(Vec<[f64; 3]>),
}

/// What a text says about edges. Axes are numbered from 0.
#[derive(Clone, Debug, PartialEq)]
pub enum EdgeRule {
    /// Straight and parallel to an axis.
    Along(usize),
    /// Straight and at a right angle to an axis.
    Across(usize),
    Highest(usize),
    Lowest(usize),
    Line,
    Circle,
    Convex,
    Concave,
    Not(Box<EdgeRule>),
    And(Box<EdgeRule>, Box<EdgeRule>),
    Or(Box<EdgeRule>, Box<EdgeRule>),
}

impl Interpreter<'_> {
    /// Reads the arguments of a call. Nothing after an error, which is reported.
    pub(crate) fn edge_blend(&mut self, form: EdgeForm, args: &[ArgValue], span: Span) -> Option<EdgeBlend> {
        let module = form.module();
        let (name, meaning) = form.size();
        let [size, edges] = self.bind_builtin(args, [name, "edges"], 2, span);
        let fragments = self.fragments(span);
        let positive = size.finite().filter(|size| *size > 0.0);
        if positive.is_none() {
            let text = format!("{module}() needs a {meaning} above 0, such as {name} = 2, not {size}");
            self.message(MessageKind::Error, text, Some(span));
        }
        let edges = edge_choice(&edges).map_err(|problem| {
            self.message(MessageKind::Error, format!("{module}() {problem}"), Some(span));
        });
        Some(EdgeBlend { form, size: positive?, edges: edges.ok()?, fragments })
    }
}

fn edge_choice(value: &Value) -> Result<EdgeChoice, String> {
    let point = |value: &Value| value.vector::<3>().filter(|point| point.iter().all(|x| x.is_finite()));
    let points = || value.list()?.iter().map(point).collect::<Option<Vec<_>>>().filter(|points| !points.is_empty());
    if value.is_undef() {
        Ok(EdgeChoice::All)
    } else if let Some(text) = value.str() {
        let rule = parse(text).map_err(|Mistake { at, expected, found }| {
            let found = if found.is_empty() { "the end".into() } else { quote(&found) };
            format!("has a mistake in edges = {}. Character {at}: expected {expected}, not {found}", quote(text))
        })?;
        Ok(EdgeChoice::Rule { text: text.to_owned(), rule })
    } else if let Some(points) = point(value).map(|point| vec![point]).or_else(points) {
        Ok(EdgeChoice::Nearest(points))
    } else {
        Err(format!("needs edges as a text such as \"|Z\", or as points such as [[0, 0, 10]], not {value}"))
    }
}

#[derive(Debug, PartialEq)]
struct Mistake {
    /// Counted from 1.
    at: usize,
    expected: &'static str,
    found: String,
}

fn parse(text: &str) -> Result<EdgeRule, Mistake> {
    let mut parser = Parser { text, at: 0, parts: 0 };
    let rule = parser.any()?;
    if parser.next().is_empty() { Ok(rule) } else { parser.fail("and, or, or the end") }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    parts: usize,
}

impl<'a> Parser<'a> {
    /// The next word or sign, which is empty at the end.
    fn next(&mut self) -> &'a str {
        let rest = self.text[self.at..].trim_start();
        self.at = self.text.len() - rest.len();
        let word = rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len());
        let sign = rest.chars().next().map_or(0, char::len_utf8);
        &rest[..word.max(sign)]
    }

    fn take(&mut self, wanted: &str) -> bool {
        let found = self.next() == wanted;
        if found {
            self.at += wanted.len();
        }
        found
    }

    fn fail<T>(&mut self, expected: &'static str) -> Result<T, Mistake> {
        let found = self.next().to_owned();
        Err(Mistake { at: self.text[..self.at].chars().count() + 1, expected, found })
    }

    fn any(&mut self) -> Result<EdgeRule, Mistake> {
        let mut rule = self.all()?;
        while self.take("or") {
            rule = EdgeRule::Or(Box::new(rule), Box::new(self.all()?));
        }
        Ok(rule)
    }

    fn all(&mut self) -> Result<EdgeRule, Mistake> {
        let mut rule = self.single()?;
        while self.take("and") {
            rule = EdgeRule::And(Box::new(rule), Box::new(self.single()?));
        }
        Ok(rule)
    }

    fn single(&mut self) -> Result<EdgeRule, Mistake> {
        self.parts += 1;
        if self.parts > MAX_PARTS {
            return self.fail("a shorter text");
        }
        for (sign, rule) in [
            ("|", EdgeRule::Along as fn(usize) -> EdgeRule),
            ("#", EdgeRule::Across),
            (">", EdgeRule::Highest),
            ("<", EdgeRule::Lowest),
        ] {
            if self.take(sign) {
                let axis = ["X", "Y", "Z"].iter().position(|axis| self.take(axis));
                return axis.map_or_else(|| self.fail("X, Y or Z"), |axis| Ok(rule(axis)));
            }
        }
        if self.take("%") {
            let kinds = [("line", EdgeRule::Line), ("circle", EdgeRule::Circle)];
            let kind = kinds.into_iter().find(|(name, _)| self.take(name));
            return kind.map_or_else(|| self.fail("line or circle"), |(_, rule)| Ok(rule));
        }
        if self.take("convex") {
            return Ok(EdgeRule::Convex);
        }
        if self.take("concave") {
            return Ok(EdgeRule::Concave);
        }
        if self.take("not") {
            Ok(EdgeRule::Not(Box::new(self.single()?)))
        } else if self.take("(") {
            let rule = self.any()?;
            if !self.take(")") {
                return self.fail("and, or, or a closing bracket");
            }
            Ok(rule)
        } else {
            self.fail("edges such as |Z, #Z, >Z, <Z, %line, %circle, convex or concave")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::EdgeRule::*;
    use super::*;

    #[test]
    fn reads_texts() {
        assert_eq!(parse("|Z"), Ok(Along(2)));
        assert_eq!(parse(" > X "), Ok(Highest(0)));
        let either = Or(Box::new(Circle), Box::new(And(Box::new(Not(Box::new(Convex))), Box::new(Across(1)))));
        assert_eq!(parse("%circle or not convex and #Y"), Ok(either));
        let both = And(Box::new(Or(Box::new(Line), Box::new(Concave))), Box::new(Lowest(2)));
        assert_eq!(parse("(%line or concave)and<Z"), Ok(both));
    }

    #[test]
    fn says_where_a_mistake_is() {
        let mistake = |text: &str| {
            let Mistake { at, expected, found } = parse(text).unwrap_err();
            (at, expected.split([' ', ',']).next().unwrap(), found)
        };
        assert_eq!(mistake(""), (1, "edges", String::new()));
        assert_eq!(mistake("|Q"), (2, "X", "Q".into()));
        assert_eq!(mistake("|z"), (2, "X", "z".into()));
        assert_eq!(mistake("%ellipse"), (2, "line", "ellipse".into()));
        assert_eq!(mistake("|Z an convex"), (4, "and", "an".into()));
        assert_eq!(mistake("|Z and"), (7, "edges", String::new()));
        assert_eq!(mistake("(|Z or >X"), (10, "and", String::new()));
        assert_eq!(mistake("|Z)"), (3, "and", ")".into()));
        assert_eq!(mistake("größte"), (1, "edges", "größte".into()));
        assert_eq!(mistake("|Z ü"), (4, "and", "ü".into()));
        assert_eq!(mistake(&"(".repeat(100_000)), (201, "a", "(".into()));
        assert_eq!(mistake(&["convex"; 100_000].join(" or ")), (2001, "a", "convex".into()));
    }
}
