use crate::shape::{Point2, Shape};
use harfrust::font::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use harfrust::font::name::NameId;
use harfrust::{Buffer, Direction, Font, GlyphId, Language, Script, ShapeOptions, ShaperFont, shape};
use scad_eval::{FontMetrics, TextMeasurer, TextMetrics, TextParams};
use std::collections::BTreeSet;
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};

/// `size` is roughly the height of capital letters; fonts are designed at 72 points per 100 units.
const EM_PER_SIZE: f64 = 100.0 / 72.0;
/// A glyph has dozens of curves, so more would only cost time.
const MAX_CURVE_SEGMENTS: usize = 512;
const DEFAULT_FAMILY: &str = "Liberation Sans";

struct Face {
    family: String,
    style: String,
    font: Font,
}

/// The fonts available to `text()`.
#[derive(Default)]
pub struct Fonts {
    faces: Vec<Face>,
    /// Families that a program asked for and that are not here.
    missing: Mutex<BTreeSet<String>>,
}

struct PlacedGlyph {
    contours: Vec<Vec<Point2>>,
    origin: Point2,
}

#[derive(Default)]
struct Layout {
    glyphs: Vec<PlacedGlyph>,
    metrics: TextMetrics,
}

/// The bundled font that stands in for a missing one, with equal widths where there is a match.
fn substitute(family: &str) -> &'static str {
    match family.to_ascii_lowercase().as_str() {
        "times new roman" | "times" | "serif" => "Liberation Serif",
        "courier new" | "courier" | "monospace" => "Liberation Mono",
        _ => DEFAULT_FAMILY,
    }
}

impl Fonts {
    /// Adds every face of a TrueType or OpenType file. Returns how many it contained.
    pub fn add(&mut self, data: impl Into<Vec<u8>>) -> usize {
        let data: Vec<u8> = data.into();
        let mut added = 0;
        while let Some(font) = Font::new(data.clone(), added as u32) {
            let name = |id| Some(font.names().get(id)?.english_or_first()?.name().to_string());
            let family = name(NameId::TYPOGRAPHIC_FAMILY_NAME).or_else(|| name(NameId::FAMILY_NAME));
            let style = name(NameId::TYPOGRAPHIC_SUBFAMILY_NAME).or_else(|| name(NameId::SUBFAMILY_NAME));
            let Some(family) = family else { break };
            self.faces.push(Face { family, style: style.unwrap_or_else(|| "Regular".into()), font });
            added += 1;
            // Only collections hold more than one face.
            if !data.starts_with(b"ttcf") {
                break;
            }
        }
        added
    }

    /// Names in the form `text()` accepts, sorted.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.faces.iter().map(|f| format!("{}:style={}", f.family, f.style)).collect();
        names.sort();
        names.dedup();
        names
    }

    /// Whether the family in a font specification such as `Name:style=Bold` is available.
    pub fn has_family(&self, spec: &str) -> bool {
        let (family, _) = split_spec(spec);
        let found = family.is_empty() || self.faces.iter().any(|face| face.family.eq_ignore_ascii_case(family));
        if !found {
            self.missing.lock().unwrap_or_else(PoisonError::into_inner).insert(family.to_owned());
        }
        found
    }

    /// The families that were looked for in vain since the last call.
    pub fn take_missing(&mut self) -> BTreeSet<String> {
        std::mem::take(self.missing.get_mut().unwrap_or_else(PoisonError::into_inner))
    }

    fn find(&self, spec: &str) -> Option<&Face> {
        let (family, style) = split_spec(spec);
        let family = if !family.is_empty() && self.has_family(spec) { family } else { substitute(family) };
        let wanted = style_words(style);
        let score = |face: &&Face| {
            let have = style_words(&face.style);
            let common = wanted.iter().filter(|word| have.contains(word)).count() as i32;
            let extra = have.len() as i32 - common;
            (face.family.eq_ignore_ascii_case(family), common * 2 - extra)
        };
        // The first of equally good faces wins.
        self.faces.iter().rev().max_by_key(score)
    }

    fn layout(&self, params: &TextParams, segments: usize) -> Layout {
        let Some(face) = self.find(&params.font) else { return Layout::default() };
        let mut buffer = Buffer::new();
        buffer.push_str(&params.text);
        buffer.set_direction(match params.direction.as_str() {
            "ltr" => Direction::LeftToRight,
            "rtl" => Direction::RightToLeft,
            "ttb" => Direction::TopToBottom,
            "btt" => Direction::BottomToTop,
            _ => Direction::Invalid,
        });
        buffer.set_script(Script::from_str(&params.script).ok());
        buffer.set_language(Language::new(&params.language));
        buffer.guess_segment_properties();
        let vertical = matches!(buffer.direction(), Direction::TopToBottom | Direction::BottomToTop);
        if shape(&ShaperFont::new(&face.font), &mut buffer, ShapeOptions::new()).is_err() {
            return Layout::default();
        }

        // Vertical text is spaced by the typographic line height, not by the one for screens.
        let metrics = face.font.metrics();
        let height = |line: Option<(f64, f64)>| line.map_or(0.0, |(ascender, descender)| ascender - descender);
        let typographic = height(metrics.typo_line.map(|l| (l.ascender.to_f64(), l.descender.to_f64())));
        let screen = height(metrics.hhea_line.map(|l| (l.ascender.to_f64(), l.descender.to_f64())));
        let tighten = if vertical && metrics.max_v_advance.is_none() { screen - typographic } else { 0.0 };

        let scale = params.size * EM_PER_SIZE / f64::from(face.font.units_per_em());
        let outlines = face.font.outline_glyphs();
        let mut pen = [0.0, 0.0];
        let mut glyphs = Vec::new();
        for (info, position) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
            let mut sink = Contours { scale, segments, ..Contours::default() };
            if let Some(outline) = outlines.get(GlyphId::new(info.glyph_id)) {
                // A glyph that cannot be drawn stays blank but keeps its width.
                let _ = outline.draw(&DrawOptions::new(), DrawMemory::Scratch, &mut sink);
            }
            let origin = [
                pen[0] + f64::from(position.x_offset) * scale,
                pen[1] + (f64::from(position.y_offset) + tighten / 2.0) * scale,
            ];
            glyphs.push(PlacedGlyph { contours: sink.contours, origin });
            pen[0] += f64::from(position.x_advance) * scale * params.spacing;
            pen[1] += (f64::from(position.y_advance) + tighten) * scale * params.spacing;
        }
        let metrics = align(&glyphs, pen, params, vertical);
        Layout { glyphs, metrics }
    }

    /// Outlines of a text. `segments` is the number of fragments of a full circle.
    pub(crate) fn render(&self, params: &TextParams, segments: usize) -> Shape {
        let layout = self.layout(params, (segments / 8 + 1).clamp(2, MAX_CURVE_SEGMENTS));
        let [dx, dy] = layout.metrics.offset;
        let outlines: Vec<Vec<Point2>> = layout
            .glyphs
            .into_iter()
            .flat_map(|glyph| {
                let [x, y] = [glyph.origin[0] + dx, glyph.origin[1] + dy];
                glyph.contours.into_iter().map(move |c| c.into_iter().map(|p| [p[0] + x, p[1] + y]).collect())
            })
            .collect();
        Shape::from_nonzero(&outlines)
    }
}

fn align(glyphs: &[PlacedGlyph], advance: Point2, params: &TextParams, vertical: bool) -> TextMetrics {
    let points = || {
        glyphs.iter().flat_map(|g| g.contours.iter().flatten().map(|[x, y]| ([x + g.origin[0], y + g.origin[1]], *y)))
    };
    let Some((first, height)) = points().next() else { return TextMetrics { advance, ..TextMetrics::default() } };
    // Ascent and descent are measured from each glyph's own baseline.
    let (mut min, mut max, mut ascent, mut descent) = (first, first, height, height);
    for (point, y) in points() {
        for axis in 0..2 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
        (ascent, descent) = (ascent.max(y), descent.min(y));
    }
    let along = |align: &str, advance: f64| match align {
        "center" => -advance / 2.0,
        "right" | "bottom" => -advance,
        _ => 0.0,
    };
    let offset = if vertical {
        let x = match params.halign.as_str() {
            "left" => -min[0],
            "right" => -max[0],
            _ => 0.0,
        };
        [x, along(&params.valign, advance[1])]
    } else {
        let y = match params.valign.as_str() {
            "top" => -ascent,
            "center" => -(ascent + descent) / 2.0,
            "bottom" => -descent,
            _ => 0.0,
        };
        [along(&params.halign, advance[0]), y]
    };
    TextMetrics {
        position: [min[0] + offset[0], min[1] + offset[1]],
        size: [max[0] - min[0], max[1] - min[1]],
        ascent,
        descent,
        offset,
        advance,
    }
}

impl TextMeasurer for Fonts {
    fn text_metrics(&self, text: &TextParams) -> TextMetrics {
        self.layout(text, 16).metrics
    }

    fn font_metrics(&self, font: &str, size: f64) -> FontMetrics {
        let Some(face) = self.find(font) else { return FontMetrics::default() };
        let metrics = face.font.metrics();
        let scale = size * EM_PER_SIZE / f64::from(face.font.units_per_em());
        let line = metrics.hhea_line.or(metrics.typo_line);
        let scaled = |value: Option<f64>| value.unwrap_or_default() * scale;
        FontMetrics {
            nominal_ascent: scaled(line.map(|l| l.ascender.to_f64())),
            nominal_descent: scaled(line.map(|l| l.descender.to_f64())),
            max_ascent: scaled(Some(metrics.bounds.y_max.to_f64())),
            max_descent: scaled(Some(metrics.bounds.y_min.to_f64())),
            interline: scaled(line.map(|l| (l.ascender - l.descender + l.line_gap).to_f64())),
            family: face.family.clone(),
            style: face.style.clone(),
        }
    }
}

/// Splits `Family:style=Bold` into family and style.
fn split_spec(spec: &str) -> (&str, &str) {
    let mut parts = spec.split(':');
    let family = parts.next().unwrap_or_default().trim();
    let style = parts.find_map(|part| part.trim().strip_prefix("style=")).unwrap_or_default();
    (family, style)
}

fn style_words(style: &str) -> Vec<String> {
    let words = style.split_whitespace().map(str::to_lowercase);
    words.filter(|word| !matches!(word.as_str(), "regular" | "normal" | "book" | "roman")).collect()
}

/// Collects glyph outlines with curves turned into line segments.
#[derive(Default)]
struct Contours {
    scale: f64,
    segments: usize,
    contours: Vec<Vec<Point2>>,
    current: Point2,
}

impl Contours {
    fn push(&mut self, point: Point2) {
        self.current = point;
        if let Some(contour) = self.contours.last_mut() {
            contour.push(point.map(|x| x * self.scale));
        }
    }

    fn curve(&mut self, at: impl Fn(usize, f64) -> f64) {
        for step in 1..=self.segments {
            let t = step as f64 / self.segments as f64;
            self.push([at(0, t), at(1, t)]);
        }
    }
}

impl PathSink for Contours {
    fn move_to(&mut self, x: f32, y: f32) {
        self.contours.push(Vec::new());
        self.push([x.into(), y.into()]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.push([x.into(), y.into()]);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (from, control, to) = (self.current, [cx, cy].map(f64::from), [x, y].map(f64::from));
        self.curve(|axis, t| {
            let s = 1.0 - t;
            s * s * from[axis] + 2.0 * s * t * control[axis] + t * t * to[axis]
        });
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let from = self.current;
        let (c0, c1, to) = ([cx0, cy0].map(f64::from), [cx1, cy1].map(f64::from), [x, y].map(f64::from));
        self.curve(|axis, t| {
            let s = 1.0 - t;
            s * s * s * from[axis] + 3.0 * s * s * t * c0[axis] + 3.0 * s * t * t * c1[axis] + t * t * t * to[axis]
        });
    }

    fn close(&mut self) {}
}
