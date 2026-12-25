//! Geometry-first page text reconstruction for born-digital exam papers.
//!
//! The PDF text layer (`FPDFText_GetText`) is emitted in CONTENT-STREAM order,
//! which for equation editors (MathType, Word equations, TeX) is not reading
//! order: `y = (4x^3 + x^7)/x^4` arrives as `y =`, `x x +`, `x`, `3 7`, `4`, `4`.
//! No amount of downstream regex repair can recover that faithfully, so this
//! module rebuilds each page from the actual glyph evidence instead:
//!
//! * every source character with its tight box, baseline origin, effective
//!   font size and font name;
//! * thin horizontal paths (fraction bars, radical overbars, rules);
//! * page furniture identified by position/font (rotated margin text,
//!   barcodes, running headers/footers, "do not write" margins).
//!
//! Glyphs are grouped into visual lines by baseline; stacked structures
//! (fractions, scripts, radicals, big delimiters, limits) are recognised from
//! their geometry and emitted as LaTeX. Every non-furniture glyph is consumed
//! exactly once; a glyph whose identity is unknown is emitted as U+FFFD so the
//! quality gates can refuse a strict accept instead of silently guessing.
//!
//! The module is self-contained (pdfium-render + std) so it can be unit
//! tested with synthetic glyphs.

use pdfium_render::prelude::*;

/// Marker emitted for a glyph whose identity cannot be established from the
/// source (unmapped code, control character, unknown private-use glyph).
pub const UNKNOWN_GLYPH: char = '\u{FFFD}';

#[derive(Debug, Clone)]
pub struct Glyph {
    /// pdfium char index on the page text (source accounting anchor).
    pub idx: usize,
    /// Resolved identity. `UNKNOWN_GLYPH` when it cannot be established.
    pub ch: char,
    /// Raw unicode value reported by the text layer.
    pub raw: u32,
    /// Base font name with any subset tag (`ABCDEF+`) removed.
    pub font: String,
    pub italic: bool,
    pub bold: bool,
    pub mono: bool,
    /// Effective (scaled) font size in points.
    pub size: f32,
    /// Tight glyph box in page points, y measured DOWN from the top edge.
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
    /// Baseline origin, y measured down from the top edge.
    pub ox: f32,
    pub oy: f32,
    /// Loose (advance) box x-range: horizontal adjacency is measured on the
    /// advance cell, not the ink, so a narrow "1" does not open a word gap.
    pub lx0: f32,
    pub lx1: f32,
    /// Rotation of the glyph in degrees (0 for horizontal text).
    pub angle: f32,
}

impl Glyph {
    pub fn cx(&self) -> f32 {
        (self.x0 + self.x1) * 0.5
    }
    pub fn cy(&self) -> f32 {
        (self.y0 + self.y1) * 0.5
    }
    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> f32 {
        self.y1 - self.y0
    }
}

/// A thin horizontal rule (fraction bar, overbar, underline, table rule).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rule {
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
}

impl Rule {
    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn cy(&self) -> f32 {
        (self.y0 + self.y1) * 0.5
    }
}

/// A vector path (page space, y down) kept for shape recognition (radicals
/// drawn as paths, vertical table rules, big brackets).
#[derive(Debug, Clone, PartialEq)]
pub struct VPath {
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
    /// Points in drawing order; `true` marks a move-to (sub-path start).
    pub pts: Vec<(bool, [f32; 2])>,
    pub filled: bool,
    pub stroked: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PageGlyphs {
    pub page: usize,
    pub width: f32,
    pub height: f32,
    pub glyphs: Vec<Glyph>,
    pub rules: Vec<Rule>,
    pub paths: Vec<VPath>,
    /// The fonts whose letters are drawn italic though their names do not say
    /// so (see `recognise_italics`).
    pub italic_faces: Vec<String>,
    /// The paths (indices into `paths`) that only paint white: they hide what
    /// lies under them and draw nothing.
    pub masks: Vec<usize>,
    /// The colour of each path (an index into `paths`) that is filled in one
    /// other than white.
    pub fills: std::collections::BTreeMap<usize, [u8; 3]>,
    /// The paths (indices into `paths`) drawn with curves, as the line they
    /// take: `paths` holds a curve's control points, which lie outside it.
    pub curves: std::collections::BTreeMap<usize, Vec<(bool, [f32; 2])>>,
    /// Raster image boxes `[x0, y0, x1, y1]`.
    pub images: Vec<[f32; 4]>,
    /// Images set inside a line of text (a formula printed as a picture),
    /// each also carried in `glyphs` as an [`INLINE_IMAGE`] at its place.
    pub inline_images: Vec<[f32; 4]>,
    /// Real (non-generated) space glyphs as `[baseline, x0, x1]`, sorted by
    /// baseline: word-break evidence independent of glyph spacing.
    pub spaces: Vec<[f32; 3]>,
    /// Word breaks the text layer generated between two glyphs of a line
    /// (`[baseline, x0, x1]`), for documents that position words without
    /// space characters.
    pub generated_spaces: Vec<[f32; 3]>,
    /// Typed thin spaces (`[baseline, x0, x1]`): a kern in "f′", a word
    /// space between two letters ("r cm").
    pub thin_spaces: Vec<[f32; 3]>,
    /// Unidentified glyphs that draw no ink (invisible placeholders), removed.
    pub invisible_dropped: usize,
    /// Overprinted duplicate glyphs removed (same char, same box).
    pub duplicates_dropped: usize,
}

// ── Extraction ──────────────────────────────────────────────────────────────

fn strip_subset(name: &str) -> String {
    let b = name.as_bytes();
    if b.len() > 7 && b[6] == b'+' && b[..6].iter().all(|c| c.is_ascii_uppercase()) {
        name[7..].to_string()
    } else {
        name.to_string()
    }
}

fn font_is_bold(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.contains("bold") || l.contains("black") || l.contains("heavy") || l.contains("semibold") || l.contains("demi")
}

fn font_is_italic_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.contains("italic") || l.contains("oblique") || l.ends_with("-it") || l.contains("-it,") || l.contains("semiboldit") || l.contains("boldit")
}

fn font_is_mono_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.contains("courier") || l.contains("mono") || l.contains("consol") || l.contains("lucidaconsole")
}

/// Page coordinate frame: crop-box relative (the visible page), `/Rotate`
/// applied, y measured down from the top edge. Edexcel papers carry a
/// MediaBox larger than the CropBox, so raw user-space coordinates are offset
/// from the rendered page; every glyph, rule and path goes through this frame.
#[derive(Debug, Clone, Copy)]
struct Frame {
    left: f32,
    bottom: f32,
    raw_w: f32,
    raw_h: f32,
    /// 0 = none, 1 = 90°, 2 = 180°, 3 = 270° (clockwise, as pdfium renders).
    rot: u8,
}

impl Frame {
    fn new(page: &PdfPage) -> Frame {
        let rot = match page.rotation().unwrap_or(PdfPageRenderRotation::None) {
            PdfPageRenderRotation::None => 0,
            PdfPageRenderRotation::Degrees90 => 1,
            PdfPageRenderRotation::Degrees180 => 2,
            PdfPageRenderRotation::Degrees270 => 3,
        };
        let boundaries = page.boundaries();
        let rect = boundaries.crop().or_else(|_| boundaries.media()).map(|b| b.bounds).ok();
        match rect {
            Some(r) if r.width().value > 1.0 && r.height().value > 1.0 => Frame {
                left: r.left().value,
                bottom: r.bottom().value,
                raw_w: r.width().value,
                raw_h: r.height().value,
                rot,
            },
            _ => Frame { left: 0.0, bottom: 0.0, raw_w: page.width().value, raw_h: page.height().value, rot },
        }
    }
    /// Effective (rendered) page size.
    fn size(&self) -> (f32, f32) {
        if self.rot == 1 || self.rot == 3 {
            (self.raw_h, self.raw_w)
        } else {
            (self.raw_w, self.raw_h)
        }
    }
    /// Map a raw PDF user-space point (y up) into the frame (y down). Mirrors
    /// `stroke_census::rotate_rect_for_render`, then flips to y-down.
    fn pt(&self, x: f32, y: f32) -> [f32; 2] {
        let (x, y) = (x - self.left, y - self.bottom);
        match self.rot {
            0 => [x, self.raw_h - y],
            1 => [self.raw_h - y, self.raw_w - x],
            2 => [self.raw_w - x, y],
            _ => [y, x],
        }
    }
    fn rect(&self, l: f32, r: f32, t: f32, b: f32) -> [f32; 4] {
        let p = self.pt(l, t);
        let q = self.pt(r, b);
        [p[0].min(q[0]), p[1].min(q[1]), p[0].max(q[0]), p[1].max(q[1])]
    }
}

/// What an object's clip path leaves in sight, in page space: the common part
/// of the boxes of its paths. `None` where it has none.
fn clip_box(obj: &PdfPageObject, parent: PdfMatrix, frame: &Frame) -> Option<[f32; 4]> {
    let clip = obj.get_clip_path()?;
    let mut out: Option<[f32; 4]> = None;
    for path in clip.iter() {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for s in path.iter() {
            let (x, y) = parent.apply_to_points(s.x(), s.y());
            let p = frame.pt(x.value, y.value);
            b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
        }
        if b[0] <= b[2] && b.iter().all(|v| v.is_finite()) {
            out = Some(out.map_or(b, |o| common_box(&o, &b)));
        }
    }
    out
}

/// The part two boxes share (its sides cross where they share none).
fn common_box(a: &[f32; 4], b: &[f32; 4]) -> [f32; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

/// The box round two.
pub(crate) fn both_boxes(a: impl std::borrow::Borrow<[f32; 4]>, b: impl std::borrow::Borrow<[f32; 4]>) -> [f32; 4] {
    let (a, b): (&[f32; 4], &[f32; 4]) = (a.borrow(), b.borrow());
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// The part of an outline inside a box: the pieces of a stroked one, a filled
/// one drawn in to the box's edges.
fn clipped_points(pts: &[(bool, [f32; 2])], c: &[f32; 4], stroked: bool) -> Vec<(bool, [f32; 2])> {
    if !stroked {
        return pts.iter().map(|&(m, p)| (m, [p[0].clamp(c[0], c[2]), p[1].clamp(c[1], c[3])])).collect();
    }
    let mut out: Vec<(bool, [f32; 2])> = Vec::new();
    let mut at: Option<[f32; 2]> = None;
    for &(is_move, p) in pts {
        let from = if is_move { None } else { at };
        at = Some(p);
        let Some(a) = from else { continue };
        let (mut t0, mut t1) = (0.0f32, 1.0f32);
        let seen = (0..2).all(|k| {
            let d = p[k] - a[k];
            if d.abs() < 1e-6 {
                return a[k] >= c[k] && a[k] <= c[k + 2];
            }
            let (s, e) = ((c[k] - a[k]) / d, (c[k + 2] - a[k]) / d);
            t0 = t0.max(s.min(e));
            t1 = t1.min(s.max(e));
            t0 <= t1
        });
        if !seen {
            continue;
        }
        let on = |t: f32| [a[0] + t * (p[0] - a[0]), a[1] + t * (p[1] - a[1])];
        let (s, e) = (on(t0), on(t1));
        if !out.last().is_some_and(|(_, l)| (l[0] - s[0]).abs() < 0.01 && (l[1] - s[1]).abs() < 0.01) {
            out.push((true, s));
        }
        out.push((false, e));
    }
    out
}

fn walk_objects(objects: &[PdfPageObject], parent: PdfMatrix, frame: &Frame, seen: Option<[f32; 4]>, out: &mut PageGlyphs, depth: usize) {
    if depth > 8 {
        return;
    }
    for obj in objects {
        let clip = match obj {
            PdfPageObject::Path(_) | PdfPageObject::Image(_) | PdfPageObject::XObjectForm(_) => match (clip_box(obj, parent, frame), seen) {
                (Some(a), Some(b)) => Some(common_box(&a, &b)),
                (a, b) => a.or(b),
            },
            _ => None,
        };
        match obj {
            PdfPageObject::Path(p) => {
                let Ok(pm) = p.matrix() else { continue };
                let m = pm.multiply(parent);
                let segs = p.segments().transform(m);
                let mut pts: Vec<(bool, [f32; 2])> = Vec::new();
                let mut bad = false;
                let mut drawn: Vec<(bool, [f32; 2])> = Vec::new();
                let mut control: Vec<[f32; 2]> = Vec::new();
                for seg in segs.iter() {
                    let is_move = matches!(seg.segment_type(), PdfPathSegmentType::MoveTo);
                    let is_curve = matches!(seg.segment_type(), PdfPathSegmentType::BezierTo);
                    let (x, y) = seg.point();
                    if !x.value.is_finite() || !y.value.is_finite() {
                        bad = true;
                        break;
                    }
                    let at = frame.pt(x.value, y.value);
                    pts.push((is_move, at));
                    if !is_curve {
                        drawn.push((is_move, at));
                        continue;
                    }
                    control.push(at);
                    if let ([a, b, c], Some(&(_, from))) = (control.as_slice(), drawn.last()) {
                        for k in 1..=12 {
                            let t = k as f32 / 12.0;
                            let u = 1.0 - t;
                            let p = |i: usize| u * u * u * from[i] + 3.0 * u * u * t * a[i] + 3.0 * u * t * t * b[i] + t * t * t * c[i];
                            drawn.push((false, [p(0), p(1)]));
                        }
                        control.clear();
                    }
                }
                if bad || pts.is_empty() {
                    continue;
                }
                let filled = !matches!(p.fill_mode(), Ok(PdfPathFillMode::None));
                let stroked = p.is_stroked().unwrap_or(false);
                // What a clip path cuts off is not printed: a panel drawn as
                // two halves of one tall frame, each clipped to its own
                // half (Edexcel's German reading texts), or a map's
                // drawing running on under its frame.
                if let Some(c) = clip {
                    let slack = 0.75;
                    let c = [c[0] - slack, c[1] - slack, c[2] + slack, c[3] + slack];
                    let cut = drawn.iter().any(|(_, q)| q[0] < c[0] || q[0] > c[2] || q[1] < c[1] || q[1] > c[3]);
                    if cut {
                        let b = drawn.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, (_, q)| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]);
                        let left = common_box(&b, &c);
                        if left[0] > left[2] || left[1] > left[3] {
                            continue;
                        }
                        drawn = clipped_points(&drawn, &c, stroked);
                        if drawn.is_empty() {
                            continue;
                        }
                        pts = drawn.clone();
                    }
                }
                // (A curve goes as far as it is drawn, not to the points that
                // bend it.)
                let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for (_, q) in &drawn {
                    x0 = x0.min(q[0]);
                    x1 = x1.max(q[0]);
                    y0 = y0.min(q[1]);
                    y1 = y1.max(q[1]);
                }
                // One path object may draw several separate bars (MathType
                // draws every fraction bar of an equation as sub-paths of a
                // single path): each thin horizontal sub-path is its own rule.
                if filled || stroked {
                    for sub in sub_paths(&pts) {
                        let (mut sx0, mut sy0, mut sx1, mut sy1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                        for (_, q) in sub {
                            sx0 = sx0.min(q[0]);
                            sx1 = sx1.max(q[0]);
                            sy0 = sy0.min(q[1]);
                            sy1 = sy1.max(q[1]);
                        }
                        if sy1 - sy0 <= 1.6 && sx1 - sx0 >= 2.0 {
                            out.rules.push(Rule { x0: sx0, x1: sx1, y0: sy0, y1: sy1 });
                        }
                    }
                }
                if filled && !stroked && p.fill_color().is_ok_and(|c| c.red() >= 250 && c.green() >= 250 && c.blue() >= 250) {
                    out.masks.push(out.paths.len());
                }
                if let Some(c) = p.fill_color().ok().filter(|c| filled && c.red().min(c.green()).min(c.blue()) < 250) {
                    out.fills.insert(out.paths.len(), [c.red(), c.green(), c.blue()]);
                }
                if drawn.len() > pts.len() {
                    out.curves.insert(out.paths.len(), drawn);
                }
                out.paths.push(VPath { x0, x1, y0, y1, pts, filled, stroked });
            }
            PdfPageObject::XObjectForm(f) => {
                let Ok(fm) = f.matrix() else { continue };
                let m = fm.multiply(parent);
                let children: Vec<PdfPageObject> = f.iter().collect();
                walk_objects(&children, m, frame, clip, out, depth + 1);
            }
            PdfPageObject::Image(im) => {
                if let Ok(b) = im.bounds() {
                    // Bounds inside a form are in the form's space: place
                    // them on the page through the enclosing forms (a QR code
                    // drawn as an image in nested forms).
                    let corners = [(b.left(), b.top()), (b.right(), b.top()), (b.left(), b.bottom()), (b.right(), b.bottom())].map(|(x, y)| parent.apply_to_points(x, y));
                    let xs = corners.map(|c| c.0.value);
                    let ys = corners.map(|c| c.1.value);
                    let (left, right) = (xs.iter().copied().fold(f32::MAX, f32::min), xs.iter().copied().fold(f32::MIN, f32::max));
                    let (bottom, top) = (ys.iter().copied().fold(f32::MAX, f32::min), ys.iter().copied().fold(f32::MIN, f32::max));
                    let mut r = frame.rect(left, right, top, bottom);
                    if let Some(c) = clip {
                        r = common_box(&r, &c);
                        if r[0] >= r[2] || r[1] >= r[3] {
                            continue;
                        }
                    }
                    // A hairline raster (some typesetters draw fraction bars
                    // as 1-pixel images) is a rule, not a figure.
                    if r[3] - r[1] <= 1.6 && r[2] - r[0] >= 2.0 {
                        out.rules.push(Rule { x0: r[0], x1: r[2], y0: r[1], y1: r[3] });
                    } else if r[2] - r[0] <= 1.6 && r[3] - r[1] >= 3.0 {
                        // (One that stands upright is a table's border: CIE
                        // S1 Jun 2019 Q6.)
                        let corners = [(true, [r[0], r[1]]), (false, [r[2], r[1]]), (false, [r[2], r[3]]), (false, [r[0], r[3]])];
                        out.paths.push(VPath { x0: r[0], x1: r[2], y0: r[1], y1: r[3], pts: corners.to_vec(), filled: true, stroked: false });
                    } else {
                        out.images.push(r);
                    }
                }
            }
            _ => {}
        }
    }
}

/// A glyph its text object's clip path leaves wholly out of sight: it is not
/// printed (Edexcel Jun 2024's MathType equations repeat the "f(x) =" set
/// beside them as text, clipped out, and were read twice: "ff((xx)) ==").
/// Tested only where the glyph lies within its object's bounds: an object
/// drawn inside a form gives its bounds and clip in the form's own space,
/// not the page's.
fn clipped_out(c: &PdfPageTextChar, tb: &PdfRect) -> bool {
    let Ok(text) = c.text_object() else { return false };
    let object = PdfPageObject::from(text);
    let Ok(ob) = object.bounds() else { return false };
    let (l, r, b, t) = (tb.left().value, tb.right().value, tb.bottom().value, tb.top().value);
    let slack = 1.0;
    if l < ob.left().value - slack || r > ob.right().value + slack || b < ob.bottom().value - slack || t > ob.top().value + slack {
        return false;
    }
    let Some(clip) = object.get_clip_path() else { return false };
    // (Every path of a clip clips: outside the box of any one is out.)
    clip.iter().any(|path| {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for s in path.iter() {
            x0 = x0.min(s.x().value);
            x1 = x1.max(s.x().value);
            y0 = y0.min(s.y().value);
            y1 = y1.max(s.y().value);
        }
        x0 <= x1 && (r <= x0 || l >= x1 || t <= y0 || b >= y1)
    })
}

/// Extract glyph + vector evidence for one page. Never fails: a page whose
/// text cannot be read yields an empty glyph list.
pub fn extract_page(page: &PdfPage, page_index: usize) -> PageGlyphs {
    extract_page_with(page, page_index, None)
}

/// As [`extract_page`], resolving simple-font codes that carry no Unicode
/// mapping through the page's font encoding catalog when one is supplied.
pub fn extract_page_with(page: &PdfPage, page_index: usize, fonts: Option<&PageFontCatalog>) -> PageGlyphs {
    let frame = Frame::new(page);
    let (width, height) = frame.size();
    let mut out = PageGlyphs { page: page_index, width, height, ..Default::default() };
    // (Indices in `out.glyphs`, in order: glyphs clipped out of sight, see
    // `clipped_out`, and glyphs filled white.)
    let mut clipped_at: Vec<usize> = Vec::new();
    let mut white_at: Vec<usize> = Vec::new();
    if let Ok(text) = page.text() {
        let text_chars = text.chars();
        let chars: Vec<PdfPageTextChar> = text_chars.iter().collect();
        let mut k = 0;
        // A word break the text layer infers from glyph spacing (a generated
        // space) between two glyphs of one line is word-break evidence too.
        let mut generated_space = false;
        // How far apart the glyphs' advances set each one, in ems.
        let mut generated_gaps: Vec<f32> = Vec::new();
        while k < chars.len() {
            let c = &chars[k];
            k += 1;
            if c.is_generated().unwrap_or(false) {
                generated_space |= c.unicode_value() == 0x20;
                continue;
            }
            let mut raw = c.unicode_value();
            let Ok(tb) = c.tight_bounds() else { continue };
            // A tab, line feed or carriage return with a glyph's extent is a
            // glyph the text layer could not name: a subset numbering its
            // glyphs in order of use puts "2" at code 9 and "4" at code 10
            // (Edexcel S1 Jun 2012). It keeps its code. Whitespace has no
            // height (a tab's box is about 1% of the size; a stop's, 10%).
            // Otherwise a line feed is the text layer's own and a tab a space.
            let has_extent = (tb.top().value - tb.bottom().value).abs() > 0.03 * c.scaled_font_size().value.max(1.0);
            if (raw == 0x0D || raw == 0x0A) && !has_extent {
                continue;
            }
            let clipped = clipped_out(c, &tb);
            // UTF-16 surrogate halves arrive as separate chars (Cambria Math
            // alphanumerics such as U+1D400): recombine them.
            if (0xD800..=0xDBFF).contains(&raw) && k < chars.len() {
                let lo = chars[k].unicode_value();
                if (0xDC00..=0xDFFF).contains(&lo) {
                    raw = 0x10000 + ((raw - 0xD800) << 10) + (lo - 0xDC00);
                    k += 1;
                }
            }
            if raw == 0x09 && !has_extent {
                raw = 0x20;
            }
            let bx = frame.rect(tb.left().value, tb.right().value, tb.top().value, tb.bottom().value);
            let (ox, mut oy) = match c.origin() {
                Ok((x, y)) => {
                    let p = frame.pt(x.value, y.value);
                    (p[0], p[1])
                }
                Err(_) => (bx[0], bx[3]),
            };
            let (lx0, lx1) = match c.loose_bounds() {
                Ok(lb) => {
                    let r = frame.rect(lb.left().value, lb.right().value, lb.top().value, lb.bottom().value);
                    (r[0], r[2])
                }
                Err(_) => (bx[0], bx[2]),
            };
            let font = strip_subset(&c.font_name());
            let size = c.scaled_font_size().value;
            let size = if size.is_finite() && size > 0.0 { size } else { (bx[3] - bx[1]).max(1.0) };
            let italic = c.font_is_italic() || font_is_italic_name(&font);
            let bold = font_is_bold(&font)
                || c.font_weight().map(|w| matches!(w, PdfFontWeight::Weight600 | PdfFontWeight::Weight700Bold | PdfFontWeight::Weight800 | PdfFontWeight::Weight900)).unwrap_or(false);
            // Code fonts by name: the PDF fixed-pitch flag is also set on
            // symbol/maths fonts, whose glyphs are never code.
            let mono = font_is_mono_name(&font);
            let mut angle = c.angle_degrees().unwrap_or(0.0);
            let mut ch = resolve_identity(raw, &font);
            // A dingbat arrow turned to point up or down ("mark with an arrow
            // (↑)", OCR GCSE Jun 2024 Q2) stands upright in its line.
            if ch == '→' && is_decoration_font(&font) {
                let up = (240.0..300.0).contains(&angle.rem_euclid(360.0));
                if up || (60.0..120.0).contains(&angle.rem_euclid(360.0)) {
                    ch = if up { '↑' } else { '↓' };
                    angle = 0.0;
                    oy = bx[3];
                }
            }
            if ch == UNKNOWN_GLYPH {
                let advance = (lx1 - lx0).abs() / size.max(0.1) * 1000.0;
                if let Some(r) = resolve_symbol_fingerprint(raw, &font, advance) {
                    ch = r;
                }
            }
            if std::mem::take(&mut generated_space) && !clipped {
                // (Never beside a glyph clipped out of sight.)
                let prev_clipped = out.glyphs.len().checked_sub(1).is_some_and(|i| clipped_at.last() == Some(&i));
                if let Some(prev) = out.glyphs.last().filter(|_| !prev_clipped) {
                    if (prev.oy - oy).abs() < 0.3 * size && bx[0] >= prev.x1 - 0.5 && bx[0] - prev.x1 < 1.5 * size {
                        out.generated_spaces.push([oy, prev.x1, bx[0]]);
                        // (Between fonts the advances may not meet: "α" from an
                        // old symbol font reaches into the word after it.)
                        generated_gaps.push(if prev.font == font { (lx0 - prev.lx1) / size.max(0.1) } else { f32::MAX });
                    }
                }
            }
            if clipped {
                clipped_at.push(out.glyphs.len());
            }
            if c.fill_color().is_ok_and(|f| f.red() >= 245 && f.green() >= 245 && f.blue() >= 245) {
                white_at.push(out.glyphs.len());
            }
            out.glyphs.push(Glyph {
                idx: c.index() as usize,
                ch,
                raw,
                font,
                italic,
                bold,
                mono,
                size,
                x0: bx[0],
                x1: bx[2],
                y0: bx[1],
                y1: bx[3],
                ox,
                oy,
                lx0,
                lx1,
                angle,
            });
        }
        // A gap under 0.08 em is no word break: words set with a space drawn
        // under each letter ("E ith er", CIE English Literature Jun 2022). On
        // a page of those the letters stand up to 0.12 em apart.
        let close = generated_gaps.iter().filter(|g| **g < 0.08).count();
        let least = if close >= 5 { 0.15 } else { 0.08 };
        let mut gaps = generated_gaps.iter();
        out.generated_spaces.retain(|_| gaps.next().is_none_or(|g| *g >= least));
    }
    if let Some(cat) = fonts {
        resolve_control_codes(&mut out.glyphs, cat);
        resolve_glyph_ids(&mut out.glyphs, cat);
    }
    // Glyphs not printed are dropped only now (the content stream counts
    // them, and control codes are named by occurrence in its order): those
    // clipped out of sight, and white ones on white paper (Madas's difficulty
    // ratings, "(***+)", set white on the page). White on a fill or a tint
    // behind most of its box is printed; a light watermark crossing it is no
    // tint (m3_centre_of_mass's hidden "FM2-Q").
    let unknown = out.glyphs.iter().any(|g| g.ch == UNKNOWN_GLYPH);
    let ink = if unknown || !white_at.is_empty() { render_ink(page) } else { None };
    let unseen_white = ink.as_ref().map(|m| white_on_paper(&out.glyphs, &white_at, m)).unwrap_or_default();
    if !clipped_at.is_empty() || !white_at.is_empty() {
        let mut i = 0;
        out.glyphs.retain(|_| {
            i += 1;
            clipped_at.binary_search(&(i - 1)).is_err() && unseen_white.binary_search(&(i - 1)).is_err()
        });
    }
    // Glyphs whose identity is still unknown: when they leave no ink at all
    // they are invisible placeholders (MathType spacing glyphs) and carry no
    // source content; visible unknowns stay as UNKNOWN_GLYPH for the gates.
    if unknown {
        if let Some(ink) = &ink {
            let before = out.glyphs.len();
            out.glyphs.retain(|g| g.ch != UNKNOWN_GLYPH || ink.has_ink(g.x0, g.y0, g.x1, g.y1));
            out.invisible_dropped = before - out.glyphs.len();
        }
    }
    // A visible unidentified glyph whose ink is a thin horizontal bar (an
    // unmapped overline/macron accent, e.g. Cambria Math Boolean negation)
    // is geometrically a rule: hand it to the structure recogniser as one.
    let mut bars = Vec::new();
    out.glyphs.retain(|g| {
        let (w, h) = (g.x1 - g.x0, g.y1 - g.y0);
        let bar = g.ch == UNKNOWN_GLYPH && h > 0.0 && h <= 0.12 * g.size.max(1.0) && w >= 2.5 * h && w >= 2.0;
        if bar {
            bars.push(Rule { x0: g.x0, x1: g.x1, y0: g.y0, y1: g.y1 });
        }
        !bar
    });
    out.rules.extend(bars);
    // Overprinted duplicates (the same glyph drawn twice at one position,
    // e.g. Word equation text with an accessibility layer) are one glyph.
    // A ligature glyph ("ffi") is expanded by the text layer into
    // consecutive chars sharing the ligature's one box; its repeated
    // letters are source text, not an overprint. The shared advance cell is
    // wider than any single ligature letter, which an overprint never is.
    let ligature_part = |k: &Glyph, g: &Glyph| {
        g.idx == k.idx + 1 && matches!(k.ch, 'f' | 's') && matches!(g.ch, 'f' | 'i' | 'l' | 't') && (k.lx1 - k.lx0) >= 0.5 * k.size.max(1.0)
    };
    // (The second one can come after all the rest: Edexcel Physics Jun 2018
    // Q9 draws each "g" and "f" of a handwritten answer again at the end.)
    let before = out.glyphs.len();
    let mut kept: Vec<Glyph> = Vec::with_capacity(out.glyphs.len());
    let mut places: std::collections::HashMap<(char, i32, i32), Vec<usize>> = std::collections::HashMap::new();
    for g in std::mem::take(&mut out.glyphs) {
        let (x, y) = (g.x0.floor() as i32, g.y0.floor() as i32);
        let near = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy))).filter_map(|(dx, dy)| places.get(&(g.ch, x + dx, y + dy))).flatten();
        let dup = !is_space_char(g.ch)
            && near.map(|&k| &kept[k]).any(|k| {
                (k.x0 - g.x0).abs() < 0.3 && (k.x1 - g.x1).abs() < 0.3 && (k.y0 - g.y0).abs() < 0.3 && (k.y1 - g.y1).abs() < 0.3 && !ligature_part(k, &g)
            });
        if !dup {
            places.entry((g.ch, x, y)).or_default().push(kept.len());
            kept.push(g);
        }
    }
    out.duplicates_dropped = before - kept.len();
    out.glyphs = kept;
    for g in out.glyphs.iter_mut() {
        normalize_math_alnum(g);
    }
    expand_ligatures(&mut out.glyphs);
    apply_negations(&mut out.glyphs);
    recognise_italics(&mut out);
    upright_signs(&mut out.glyphs);
    identify_bracket_extensions(&mut out.glyphs);
    identify_radicals(&mut out.glyphs);
    read_ticks(&mut out.glyphs);
    raise_hyphen_bars(&mut out.glyphs);
    level_low_lines(&mut out.glyphs);
    rule_dash_bars(&mut out);
    level_brackets(&mut out.glyphs);
    drop_broken_braces(&mut out.glyphs);
    close_tall_braces(&mut out.glyphs);
    read_middle_dot_decimals(&mut out.glyphs);
    finalize_spaces(&mut out);
    let root: Vec<PdfPageObject> = page.objects().iter().collect();
    walk_objects(&root, PdfMatrix::IDENTITY, &frame, None, &mut out, 0);
    out.rules = merge_collinear_rules(std::mem::take(&mut out.rules));
    add_vector_arrows(&mut out);
    add_vector_equals(&mut out);
    add_vector_inequalities(&mut out);
    add_vector_bars(&mut out);
    read_boolean_algebra(&mut out);
    add_vector_dots(&mut out);
    add_power_boxes(&mut out);
    add_script_blanks(&mut out);
    add_sentence_boxes(&mut out);
    add_sample_lines(&mut out);
    raise_ring_degrees(&mut out.glyphs);
    add_outline_glyphs(&mut out);
    add_vector_suns(&mut out);
    take_picture_signs(&mut out);
    add_inline_images(&mut out);
    join_boxed_pairs(&mut out);
    doubt_joined_font(&mut out);
    out
}

/// A Symbol font's radical under another code: a "stop" with the radical's
/// own box (Adobe's Symbol draws it from 38 below the baseline to 917 above,
/// 515 wide in 549) is that sign (Edexcel M3 Jan 2013 Q6, "MT-Symbol").
fn identify_radicals(glyphs: &mut [Glyph]) {
    for g in glyphs.iter_mut().filter(|g| g.ch == '.' && g.font.to_ascii_lowercase().contains("symbol")) {
        let s = g.size.max(1.0);
        let near = |a: f32, b: f32| (a - b).abs() <= 0.02;
        if near((g.oy - g.y0) / s, 0.917) && near((g.y1 - g.oy) / s, 0.038) && near((g.x1 - g.x0) / (g.lx1 - g.lx0).max(0.1), 0.92) {
            g.ch = '√';
        }
    }
}

/// WJEC's and Eduqas's tick is the root sign of a font that draws one there
/// (Gadget: "Tick (✓) one box").
fn read_ticks(glyphs: &mut [Glyph]) {
    for g in glyphs.iter_mut().filter(|g| g.ch == '√' && g.font.starts_with("Gadget")) {
        g.ch = '✓';
    }
}

/// A hyphen set over a letter is the bar of a mean ("its mean value t̄",
/// Edexcel Physics Jun 2022 P1 Q17): raised clear of the letter and centred
/// on it, with nothing beside it on its own line.
fn raise_hyphen_bars(glyphs: &mut [Glyph]) {
    let over = |i: usize, g: &Glyph| {
        let s = g.size.max(4.0);
        let base = glyphs.iter().enumerate().any(|(k, o)| {
            k != i && o.ch.is_alphabetic() && (o.cx() - g.cx()).abs() <= 0.2 * s && o.x1 - o.x0 <= 1.6 * (g.x1 - g.x0) && o.oy - g.oy >= 0.3 * s && o.y0 - g.y1 >= -0.05 * s && o.y0 - g.y1 <= 0.3 * s && o.size <= 1.3 * s && s <= 1.3 * o.size
        });
        let alone = !glyphs.iter().enumerate().any(|(k, o)| k != i && !is_space_char(o.ch) && (o.oy - g.oy).abs() < 0.15 * s && (o.x0 - g.x1).max(g.x0 - o.x1) < 1.2 * s);
        base && alone
    };
    let bars: Vec<usize> = glyphs.iter().enumerate().filter(|(i, g)| matches!(g.ch, '-' | '−' | '–' | '\u{2010}' | '\u{2011}') && g.angle == 0.0 && over(*i, g)).map(|(i, _)| i).collect();
    for i in bars {
        glyphs[i].ch = '¯';
    }
}

/// A low line raised to the middle of the figures beside it is a dash
/// ("2007 to 2012–14", Eduqas Economics Jun 2022 C2).
fn level_low_lines(glyphs: &mut [Glyph]) {
    let raised: Vec<(usize, f32)> = glyphs
        .iter()
        .enumerate()
        .filter(|(_, g)| g.ch == '_' && g.angle == 0.0)
        .filter_map(|(i, g)| {
            let beside = |left: bool| {
                glyphs.iter().find(|o| {
                    let gap = if left { g.lx0 - o.lx1 } else { o.lx0 - g.lx1 };
                    o.ch.is_alphanumeric() && gap.abs() <= 0.15 * o.size && g.cy() > o.y0 + 0.2 * o.h() && g.cy() < o.y1 - 0.2 * o.h()
                })
            };
            beside(false)?;
            Some((i, beside(true)?.oy))
        })
        .collect();
    for (i, oy) in raised {
        (glyphs[i].ch, glyphs[i].oy) = ('–', oy);
    }
}

/// A dash set between a number over it and a number under it is a fraction's
/// bar ("R = r₀A^(1/3)", AQA Physics Unit 5 Jun 2015 Q2).
fn rule_dash_bars(out: &mut PageGlyphs) {
    let glyphs = &out.glyphs;
    let bar = |i: usize, g: &Glyph| {
        let s = g.size.max(4.0);
        let digit = |o: &Glyph| o.ch.is_ascii_digit() && o.angle == 0.0 && (o.size - g.size).abs() <= 0.2 * s && o.x0 >= g.x0 - 0.1 * s && o.x1 <= g.x1 + 0.1 * s;
        let over = glyphs.iter().any(|o| digit(o) && (0.0..=0.35 * s).contains(&(g.y0 - o.y1)));
        let under = glyphs.iter().any(|o| digit(o) && (0.0..=0.35 * s).contains(&(o.y0 - g.y1)));
        let alone = !glyphs.iter().enumerate().any(|(k, o)| k != i && !is_space_char(o.ch) && (o.oy - g.oy).abs() < 0.15 * s && (o.x0 - g.x1).max(g.x0 - o.x1) < 0.5 * s);
        over && under && alone
    };
    let bars: Vec<usize> = glyphs.iter().enumerate().filter(|(i, g)| matches!(g.ch, '-' | '−' | '–' | '—') && g.angle == 0.0 && bar(*i, g)).map(|(i, _)| i).collect();
    for &i in &bars {
        let g = &out.glyphs[i];
        out.rules.push(Rule { x0: g.x0, x1: g.x1, y0: g.y0, y1: g.y1 });
    }
    let mut k = 0;
    out.glyphs.retain(|_| {
        k += 1;
        !bars.contains(&(k - 1))
    });
}

/// A bracket drawn a little larger than its text and set a little off its
/// baseline ("(2²)⁴", OCR GCSE Jun 2024 Q12) stands on the text it spans.
fn level_brackets(glyphs: &mut [Glyph]) {
    let mut levels: Vec<(usize, f32)> = Vec::new();
    for (i, g) in glyphs.iter().enumerate().filter(|(_, g)| matches!(g.ch, '(' | ')' | '[' | ']') && g.angle == 0.0) {
        let s = g.size.max(4.0);
        let (h, off) = (g.y1 - g.y0, |o: &Glyph| (o.oy - g.oy).abs());
        if !(1.1 * s..=1.3 * s).contains(&h) || glyphs.iter().any(|o| o.ch.is_alphanumeric() && off(o) < 0.05 * s && (o.x0 - g.x1).max(g.x0 - o.x1) <= 4.0 * s) {
            continue;
        }
        let spanned = |o: &&Glyph| o.ch.is_alphanumeric() && (o.size - s).abs() <= 0.15 * s && off(o) <= 0.35 * s && o.y0 >= g.y0 && o.oy <= g.y1 && (o.x0 - g.x1).max(g.x0 - o.x1) <= 1.5 * s;
        if let Some(o) = glyphs.iter().filter(spanned).min_by(|a, b| (a.cx() - g.cx()).abs().total_cmp(&(b.cx() - g.cx()).abs())) {
            levels.push((i, o.oy));
        }
    }
    for (i, oy) in levels {
        glyphs[i].oy = oy;
    }
}

/// The ends of a brace with no middle and nothing between them are no brace:
/// WJEC sets the unused right one of a piecewise function's pair so (Further
/// Jun 2024 Unit 2 Q2), and only specks of it print.
fn drop_broken_braces(glyphs: &mut Vec<Glyph>) {
    let column = |a: &Glyph, b: &Glyph| (a.lx0 - b.lx0).abs() <= 1.0 && (a.size - b.size).abs() <= 0.5;
    let mut broken: Vec<usize> = Vec::new();
    for (top, foot, middle) in [('⎫', '⎭', '⎬'), ('⎧', '⎩', '⎨')] {
        for (i, a) in glyphs.iter().enumerate().filter(|(_, g)| g.ch == top) {
            let below = |o: &Glyph| column(a, o) && o.y0 >= a.y0 + 1.0;
            let Some((j, b)) = glyphs.iter().enumerate().filter(|(_, o)| o.ch == foot && below(o)).min_by(|x, y| x.1.y0.total_cmp(&y.1.y0)) else { continue };
            let held = glyphs.iter().any(|o| (o.ch == middle || o.ch == '⎪') && below(o) && o.y0 < b.y0);
            if !held && b.y0 - a.y1 > 0.5 * a.size.max(4.0) {
                broken.extend([i, j]);
            }
        }
    }
    let mut i = 0;
    glyphs.retain(|_| {
        i += 1;
        !broken.contains(&(i - 1))
    });
}

/// The text layer leaves out a piece of a tall brace printed close under one
/// just like it: the pieces it gives are drawn out to meet, so the brace
/// spans its rows (WJEC Further Jun 2024 Unit 2 Q2).
fn close_tall_braces(glyphs: &mut [Glyph]) {
    let tops: Vec<usize> = (0..glyphs.len()).filter(|&i| matches!(glyphs[i].ch, '⎧' | '⎫')).collect();
    for t in tops {
        let (foot, middle) = if glyphs[t].ch == '⎧' { ('⎩', '⎨') } else { ('⎭', '⎬') };
        let s = glyphs[t].size.max(4.0);
        let mut column: Vec<usize> = (0..glyphs.len())
            .filter(|&k| k != t && (glyphs[k].lx0 - glyphs[t].lx0).abs() <= 1.0 && (glyphs[k].size - glyphs[t].size).abs() <= 0.5 && glyphs[k].y0 > glyphs[t].y0 && (glyphs[k].ch == '⎪' || glyphs[k].ch == middle || glyphs[k].ch == foot))
            .collect();
        column.sort_by(|&a, &b| glyphs[a].y0.total_cmp(&glyphs[b].y0));
        let Some(end) = column.iter().position(|&k| glyphs[k].ch == foot) else { continue };
        let pieces: Vec<usize> = std::iter::once(t).chain(column[..=end].iter().copied()).collect();
        let gap = |w: &[usize]| glyphs[w[1]].y0 - glyphs[w[0]].y1;
        if !pieces.iter().any(|&k| glyphs[k].ch == '⎪') || pieces.windows(2).any(|w| gap(w) > 1.3 * s) {
            continue;
        }
        for w in pieces.windows(2) {
            if glyphs[w[1]].y0 > glyphs[w[0]].y1 {
                glyphs[w[0]].y1 = glyphs[w[1]].y0;
            }
        }
    }
}

/// An empty square drawn where a power stands ("6³ × 6⁴ = 6□", OCR GCSE Jun
/// 2024 Q12) is the power to write in.
fn add_power_boxes(out: &mut PageGlyphs) {
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    let mut boxes: Vec<Glyph> = Vec::new();
    for b in out.paths.iter().filter(|p| p.stroked).flat_map(|p| axis_rectangles(&p.pts)) {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        if !(7.0..=30.0).contains(&w) || (w - h).abs() > 0.2 * w || boxes.iter().any(|o| (o.x0 - b[0]).abs() < 1.0 && (o.y1 - b[3]).abs() < 1.0) {
            continue;
        }
        if out.glyphs.iter().any(|g| !is_space_char(g.ch) && g.cx() > b[0] && g.cx() < b[2] && g.cy() > b[1] && g.cy() < b[3]) {
            continue;
        }
        let host = out.glyphs.iter().find(|g| {
            let s = g.size.max(4.0);
            (g.ch.is_ascii_digit() || g.ch == ')' || g.italic && g.ch.is_ascii_alphabetic()) && (-1.0..=0.25 * s).contains(&(b[0] - g.lx1)) && (0.2 * s..=0.9 * s).contains(&(g.oy - b[3])) && w <= 2.5 * s
        });
        // (The number is one of a statement, not the last word of a line.)
        let Some(g) = host.filter(|g| out.glyphs.iter().any(|o| matches!(o.ch, '=' | '×' | '÷' | '+') && (o.oy - g.oy).abs() < 0.3 * g.size && (o.cx() - g.cx()).abs() <= 6.0 * g.size)) else { continue };
        boxes.push(box_to_fill(next_idx, b, 0.7 * g.size));
        next_idx += 1;
    }
    out.glyphs.extend(boxes);
}

/// The sign for an empty box to write in, as wide as it is drawn.
fn box_to_fill(idx: usize, b: [f32; 4], size: f32) -> Glyph {
    Glyph { idx, ch: '□', raw: 0x25A1, font: "VectorSymbol".to_string(), italic: false, bold: false, mono: false, size, x0: b[0], x1: b[2], y0: b[3] - 0.7 * size, y1: b[3], ox: b[0], oy: b[3], lx0: b[0], lx1: b[2], angle: 0.0 }
}

/// A short rule low beside an element in a chemical equation, or beside each
/// of two in a formula, is a number to write in ("C₁₂H₂₆ → C₆H₁₄ + C_ H_",
/// AQA Chemistry GCSE Jun 2024 Q1; "Molecular formula = C_ H_", Jun 2022 Q6).
fn add_script_blanks(out: &mut PageGlyphs) {
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    let mut blanks: Vec<Glyph> = Vec::new();
    // The blanks are rules, or typed as underscores.
    let mut typed: Vec<(Vec<usize>, Rule)> = Vec::new();
    for (i, g) in out.glyphs.iter().enumerate().filter(|(_, g)| g.ch == '_') {
        match typed.last_mut().filter(|(_, r)| (r.y0 - g.oy - 0.1 * g.size).abs() < 0.5 && (g.lx0 - r.x1).abs() < 1.0) {
            Some((run, r)) => {
                run.push(i);
                r.x1 = g.lx1;
            }
            None => typed.push((vec![i], Rule { x0: g.lx0, x1: g.lx1, y0: g.oy + 0.1 * g.size, y1: g.oy + 0.15 * g.size })),
        }
    }
    let ruled = out.rules.len();
    let mut taken: Vec<usize> = Vec::new();
    // Those with a letter before them and nothing on them.
    let beside: Vec<(usize, &Rule, &Glyph)> = out
        .rules
        .iter()
        .chain(typed.iter().map(|(_, r)| r))
        .enumerate()
        .filter_map(|(ri, r)| {
            let host = out.glyphs.iter().find(|g| {
                let s = g.size.max(4.0);
                g.ch.is_ascii_alphabetic() && (0.6 * s..=1.8 * s).contains(&r.w()) && (-1.0..=0.5 * s).contains(&(r.x0 - g.x1)) && (0.05 * s..=0.6 * s).contains(&(r.cy() - g.oy))
            })?;
            let bare = !out.glyphs.iter().any(|o| !is_space_char(o.ch) && o.ch != '_' && o.cx() > r.x0 && o.cx() < r.x1 && (o.oy - r.cy()).abs() < 0.7 * host.size);
            bare.then_some((ri, r, host))
        })
        .collect();
    // (An element stands apart from the letters of a word.)
    let element = |g: &Glyph| g.ch.is_ascii_uppercase() && !out.glyphs.iter().any(|o| o.ch.is_alphabetic() && (o.oy - g.oy).abs() < 0.1 * g.size && (-0.5..0.1 * g.size).contains(&(g.lx0 - o.lx1)));
    for &(ri, r, g) in &beside {
        let reaction = out.glyphs.iter().any(|o| matches!(o.ch, '→' | '⇌' | '⟶') && (o.cy() - g.cy()).abs() < 0.6 * g.size);
        let formula = || element(g) && beside.iter().any(|&(k, _, o)| k != ri && element(o) && (o.oy - g.oy).abs() < 1.0 && (o.x0 - g.x0).abs() <= 6.0 * g.size);
        if !reaction && !formula() {
            continue;
        }
        taken.push(ri);
        blanks.push(box_to_fill(next_idx, [r.x0, r.y0, r.x1, r.y1], 0.65 * g.size));
        next_idx += 1;
    }
    let underscores: std::collections::HashSet<usize> = taken.iter().filter(|&&t| t >= ruled).flat_map(|&t| typed[t - ruled].0.iter().copied()).collect();
    let mut at = 0;
    out.glyphs.retain(|_| {
        at += 1;
        !underscores.contains(&(at - 1))
    });
    out.glyphs.extend(blanks);
    for ri in taken.into_iter().rev().filter(|&t| t < ruled) {
        out.rules.remove(ri);
    }
}

/// An empty box drawn in a sentence is a word of it to fill in ("… alzó su
/// voz por los venezolanos a ☐ de las redes sociales.", AQA Spanish A-level
/// Jun 2023 Q8): it stands where a word would, and the sentence goes on after
/// it, on its line or the next. (A box to tick follows an answer.)
fn add_sentence_boxes(out: &mut PageGlyphs) {
    let mut boxes: Vec<[f32; 4]> = Vec::new();
    for b in out.paths.iter().filter(|p| p.stroked).flat_map(|p| axis_rectangles(&p.pts)) {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        if (12.0..=70.0).contains(&w) && (9.0..=45.0).contains(&h) && w >= 0.8 * h && !boxes.iter().any(|o| (0..4).all(|k| (o[k] - b[k]).abs() <= 1.5)) {
            boxes.push(b);
        }
    }
    // (Or ruled as a word processor rules one, a thin bar for each side.)
    let bars: Vec<&VPath> = out.paths.iter().filter(|p| (p.x1 - p.x0).min(p.y1 - p.y0) <= 1.5).collect();
    // (By height: a map's page holds tens of thousands of short strokes.)
    let mut sides: Vec<&VPath> = bars.iter().copied().filter(|p| (9.0..=45.0).contains(&(p.y1 - p.y0))).collect();
    sides.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    let across = |l: &VPath| {
        let from = sides.partition_point(|r| r.y0 < l.y0 - 1.0);
        let to = sides.partition_point(|r| r.y0 <= l.y0 + 1.0);
        from..to
    };
    let level = |x0: f32, x1: f32, y: f32| bars.iter().any(|p| p.x1 - p.x0 >= 9.0 && (p.x0 - x0).abs() <= 2.0 && (p.x1 - x1).abs() <= 2.0 && (p.y0 - y).abs() <= 1.5);
    for (l, r) in sides.iter().flat_map(|l| across(l).map(move |r| (l, r))).map(|(l, r)| (l, sides[r])) {
        let b = [l.x0, l.y0, r.x1, l.y1];
        if (12.0..=70.0).contains(&(b[2] - b[0])) && b[2] - b[0] >= 0.8 * (b[3] - b[1]) && (r.y0 - l.y0).abs() <= 1.0 && (r.y1 - l.y1).abs() <= 1.0 && level(b[0], b[2], b[1]) && level(b[0], b[2], b[3]) && !boxes.iter().any(|o| (0..4).all(|k| (o[k] - b[k]).abs() <= 1.5)) {
            boxes.push(b);
        }
    }
    let ink: Vec<&Glyph> = out.glyphs.iter().filter(|g| !is_space_char(g.ch) && g.angle == 0.0).collect();
    boxes.retain(|b| !ink.iter().any(|g| g.cx() > b[0] && g.cx() < b[2] && g.cy() > b[1] && g.cy() < b[3]));
    if boxes.is_empty() {
        return;
    }
    // The print on one baseline, from the left.
    let row = |base: f32, s: f32| {
        let mut on: Vec<&Glyph> = ink.iter().copied().filter(|g| (g.oy - base).abs() <= 0.15 * s && (g.size - s).abs() <= 1.0).collect();
        on.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        on
    };
    let lower = |g: &&Glyph| g.ch.is_lowercase();
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    // (Boxes drawn alike in a text of several are all its gaps, where a line
    // starts with one or a name takes the sentence up.)
    let mut found: Vec<([f32; 4], Glyph)> = Vec::new();
    for (b, sure) in boxes.iter().map(|b| (b, true)).chain(boxes.iter().map(|b| (b, false))) {
        // (Boxes to tick stand in a column, beside statements that can take
        // two lines.)
        if boxes.iter().filter(|o| (o[0] - b[0]).abs() <= 1.0).count() >= 3 {
            continue;
        }
        let alike = |o: &[f32; 4]| ((o[2] - o[0]) - (b[2] - b[0])).abs() <= 1.0 && ((o[3] - o[1]) - (b[3] - b[1])).abs() <= 1.0;
        if found.iter().any(|f| f.0 == *b) || !sure && found.iter().filter(|f| alike(&f.0)).count() < 3 {
            continue;
        }
        // The word before it, or after it where it opens its line.
        let level = |g: &&&Glyph| g.oy > b[1] + 0.3 * (b[3] - b[1]) && g.oy < b[3] + 0.1 * g.size;
        let before = ink.iter().filter(level).filter(|g| (-1.0..=0.9 * g.size).contains(&(b[0] - g.x1))).max_by(|p, q| p.x1.total_cmp(&q.x1));
        let after = ink.iter().filter(level).filter(|g| (-1.0..=0.9 * g.size).contains(&(g.x0 - b[2]))).min_by(|p, q| p.x0.total_cmp(&q.x0));
        let Some(host) = before.or(after) else { continue };
        let (s, base) = (host.size.max(4.0), host.oy);
        let on = row(base, s);
        let letters = on.iter().filter(|g| g.ch.is_alphabetic()).count();
        // Where the sentence is taken up: past this box, or on the next line.
        let next = ink.iter().filter(|g| (0.8 * s..=4.5 * s).contains(&(g.oy - base)) && (g.size - s).abs() <= 1.0).map(|g| g.oy).reduce(f32::min).map(|y| row(y, s));
        let runs_on = || next.as_ref().and_then(|r| r.first()).is_some_and(|g| lower(g) && on.first().is_some_and(|o| g.x0 <= o.x0 + 2.0 * s));
        let closed = on.last().is_some_and(|g| matches!(g.ch, '.' | '?' | '!'));
        let word_before = before.is_some_and(|g| g.ch.is_alphabetic() || matches!(g.ch, ',' | ')'));
        let word_after = after.is_some_and(|g| g.ch.is_lowercase() || matches!(g.ch, '.' | ','));
        let ends_line = after.is_none() && on.last().is_some_and(|g| g.x1 <= b[0] + 1.0);
        let within = word_before && word_after && (closed || runs_on());
        if letters >= 12 && (!sure || within || word_before && ends_line && runs_on()) {
            found.push((*b, box_to_fill(next_idx, [b[0], base - s, b[2], base], s)));
            next_idx += 1;
        }
    }
    out.glyphs.extend(found.into_iter().map(|f| f.1));
}

/// A sample of the line to draw, in the sentence that asks for it ("Use a
/// dashed line — — — to show where the net would be folded.", Edexcel Design
/// and Technology 2019 Q2; "the single flux loop ——— started inside the
/// rotor", OCR B Physics Nov 2021 Q39): it runs from word to word, at the
/// height of a dash.
fn add_sample_lines(out: &mut PageGlyphs) {
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    let mut found: Vec<Glyph> = Vec::new();
    let mut drawn: Vec<[f32; 3]> = Vec::new();
    for p in out.paths.iter().filter(|p| p.stroked && p.y1 - p.y0 <= 1.0 && (20.0..=110.0).contains(&(p.x1 - p.x0))) {
        let y = 0.5 * (p.y0 + p.y1);
        let on_line = |g: &&Glyph| g.angle == 0.0 && g.ch.is_alphabetic() && (0.1 * g.size..=0.55 * g.size).contains(&(g.oy - y));
        let before = out.glyphs.iter().filter(on_line).filter(|g| (0.0..=1.2 * g.size).contains(&(p.x0 - g.x1))).max_by(|a, b| a.x1.total_cmp(&b.x1));
        let after = out.glyphs.iter().filter(on_line).filter(|g| (0.0..=1.2 * g.size).contains(&(g.x0 - p.x1))).min_by(|a, b| a.x0.total_cmp(&b.x0));
        let (Some(a), Some(b)) = (before, after) else { continue };
        // (A fraction's bar has print close over it and under it.)
        let beside = |from: f32, to: f32| out.glyphs.iter().any(|g| !is_space_char(g.ch) && g.cx() > p.x0 && g.cx() < p.x1 && g.cy() - y >= from * a.size && g.cy() - y <= to * a.size);
        if (a.oy - b.oy).abs() > 1.0 || beside(-1.0, 0.0) && beside(0.0, 1.0) || found.iter().any(|g| (g.oy - a.oy).abs() <= 1.0 && g.x0 < p.x1 && g.x1 > p.x0) {
            continue;
        }
        drawn.push([p.x0, p.x1, y]);
        // ("Oldest ⟶ Newest", OCR A Science Jun 2024 P5 Q10.)
        let head = |right: bool| {
            let x = if right { p.x1 } else { p.x0 };
            out.paths.iter().any(|h| h.filled && h.x1 - h.x0 <= a.size && h.y1 - h.y0 <= a.size && h.y1 - h.y0 >= 2.0 && has_oblique_edge(h) && h.x0 <= x + 1.0 && h.x1 >= x - 1.0 && (0.5 * (h.y0 + h.y1) - y).abs() <= 1.0)
        };
        let arrow = match (head(false), head(true)) {
            (false, true) => Some('→'),
            (true, false) => Some('←'),
            (true, true) => Some('↔'),
            (false, false) => None,
        };
        if let Some(ch) = arrow {
            found.push(Glyph { idx: next_idx, ch, raw: ch as u32, x0: p.x0, x1: p.x1, y0: y - 2.0, y1: y + 2.0, ox: p.x0, lx0: p.x0, lx1: p.x1, italic: false, bold: false, ..a.clone() });
            next_idx += 1;
            continue;
        }
        // (How it is broken is not in its path: the sentence says it.)
        let mut row: Vec<&Glyph> = out.glyphs.iter().filter(|g| (g.oy - a.oy).abs() <= 1.0 && g.x1 <= p.x0 && !is_space_char(g.ch)).collect();
        row.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let said: String = row.iter().map(|g| g.ch).collect::<String>().to_lowercase();
        let broken = ["dashed", "dotted", "broken"].iter().any(|w| said.contains(w));
        let each = (p.x1 - p.x0) / 3.0;
        for k in 0..3 {
            let x0 = p.x0 + k as f32 * each;
            let x1 = x0 + if broken { 0.6 } else { 1.0 } * each;
            found.push(Glyph { idx: next_idx, ch: '—', raw: 0x2014, x0, x1, y0: y - 1.0, y1: y + 1.0, ox: x0, lx0: x0, lx1: x1, italic: false, bold: false, ..a.clone() });
            next_idx += 1;
        }
    }
    out.glyphs.extend(found);
    // (It is read: no fraction's bar, nor a line to write on.)
    out.rules.retain(|r| !drawn.iter().any(|d| (r.x0 - d[0]).abs() <= 1.0 && (r.x1 - d[1]).abs() <= 1.0 && (r.cy() - d[2]).abs() <= 1.0));
}

/// The ring TeX prints for a degree is its composition sign, raised and
/// small ("30◦", CIE Mechanics Jun 2012).
fn raise_ring_degrees(glyphs: &mut [Glyph]) {
    for i in 0..glyphs.len() {
        let g = &glyphs[i];
        if !matches!(g.ch, '◦' | '∘') {
            continue;
        }
        let host = glyphs.iter().find(|o| o.ch.is_alphanumeric() && (-0.5..=0.35 * o.size).contains(&(g.x0 - o.x1)) && g.size <= 0.85 * o.size && (0.15 * o.size..=0.7 * o.size).contains(&(o.oy - g.oy)));
        if let Some((size, oy)) = host.map(|o| (o.size, o.oy)) {
            glyphs[i] = Glyph { ch: '°', size, oy, ..glyphs[i].clone() };
        }
    }
}

/// The "fj" ligature, which has no character of its own ("Eyjafjallajökull").
const LIGATURE_FJ: char = '\u{F0FA}';

/// A ligature identified by its glyph's name is its letters, side by side
/// (the text layer spells out those it can name).
fn expand_ligatures(glyphs: &mut Vec<Glyph>) {
    let letters = |c: char| match c {
        '\u{FB00}' => Some("ff"),
        '\u{FB01}' => Some("fi"),
        '\u{FB02}' => Some("fl"),
        '\u{FB03}' => Some("ffi"),
        '\u{FB04}' => Some("ffl"),
        LIGATURE_FJ => Some("fj"),
        _ => None,
    };
    if !glyphs.iter().any(|g| letters(g.ch).is_some()) {
        return;
    }
    for g in std::mem::take(glyphs) {
        let Some(word) = letters(g.ch) else {
            glyphs.push(g);
            continue;
        };
        let n = word.len() as f32;
        for (k, ch) in word.chars().enumerate() {
            let share = |a: f32, b: f32| (a + (b - a) * k as f32 / n, a + (b - a) * (k + 1) as f32 / n);
            let ((x0, x1), (lx0, lx1)) = (share(g.x0, g.x1), share(g.lx0, g.lx1));
            glyphs.push(Glyph { ch, x0, x1, lx0, lx1, ox: if k == 0 { g.ox } else { lx0 }, ..g.clone() });
        }
    }
}

/// A stroke set over a relation negates it ("=" under U+0338 is "≠").
fn apply_negations(glyphs: &mut Vec<Glyph>) {
    let strokes: Vec<[f32; 4]> = glyphs.iter().filter(|g| g.ch == '\u{338}').map(|g| [g.x0, g.y0, g.x1, g.y1]).collect();
    for s in strokes {
        let over = |g: &Glyph| g.cx() > s[0] && g.cx() < s[2] && g.cy() > s[1] && g.cy() < s[3];
        let negated = |c: char| Some(match c {
            '=' => '≠',
            '≡' => '≢',
            '∈' => '∉',
            '⊂' => '⊄',
            _ => return None,
        });
        let stroke = |g: &Glyph| g.ch == '\u{338}' && (g.x0, g.y0) == (s[0], s[1]);
        if let Some(c) = glyphs.iter_mut().find(|g| over(g) && negated(g.ch).is_some()) {
            c.ch = negated(c.ch).unwrap_or(c.ch);
            glyphs.retain(|g| !stroke(g));
        } else if let Some(g) = glyphs.iter_mut().find(|g| stroke(g)) {
            g.ch = UNKNOWN_GLYPH;
        }
    }
}

/// The character standing for an image set inside a line of text.
pub const INLINE_IMAGE: char = '\u{FFFC}';

/// A picture out of a font of signs (the aeroplane of "Transport", Edexcel
/// IGCSE Physics Jun 2020 P2 Q5), standing by itself and larger than the
/// text, is drawn, not written. (One too small to be a figure stays a sign
/// that cannot be read, and is flagged.)
fn take_picture_signs(out: &mut PageGlyphs) {
    let body = median(out.glyphs.iter().filter(|g| !is_space_char(g.ch)).map(|g| g.size).collect());
    let alone = |g: &Glyph| !out.glyphs.iter().any(|o| !std::ptr::eq(o, g) && !is_space_char(o.ch) && o.angle.abs() < 1.0 && (o.oy - g.oy).abs() < 0.5 * g.size && (o.x0 - g.x1).max(g.x0 - o.x1) < 1.5 * g.size);
    let signs: Vec<[f32; 4]> = out
        .glyphs
        .iter()
        .filter(|g| g.ch == UNKNOWN_GLYPH && (0xF020..=0xF0FF).contains(&g.raw) && g.size >= 1.5 * body && g.x1 - g.x0 >= 20.0 && g.y1 - g.y0 >= 20.0 && alone(g))
        .map(|g| [g.x0, g.y0, g.x1, g.y1])
        .collect();
    out.glyphs.retain(|g| g.ch != UNKNOWN_GLYPH || !signs.contains(&[g.x0, g.y0, g.x1, g.y1]));
    out.images.extend(signs);
}

/// A picture inside a line of text (Naiker Maths prints dy/dx and other
/// formulas as embedded images): it keeps its place in the sentence as an
/// [`INLINE_IMAGE`] glyph, sized and based like the text beside it. Page
/// furniture images (logos in the top and bottom margins) and figure-sized
/// pictures are left to the figure regions.
fn add_inline_images(out: &mut PageGlyphs) {
    let (w, h) = (out.width, out.height);
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    let mut keep: Vec<[f32; 4]> = Vec::new();
    let mut inline: Vec<Glyph> = Vec::new();
    for im in std::mem::take(&mut out.images) {
        let (iw, ih) = (im[2] - im[0], im[3] - im[1]);
        let margin = im[3] < 0.07 * h || im[1] > 0.93 * h;
        let host = out
            .glyphs
            .iter()
            .filter(|g| !is_space_char(g.ch) && g.cy() > im[1] && g.cy() < im[3])
            .filter(|g| (g.x0 - im[2]).max(im[0] - g.x1) >= -0.5 && (g.x0 - im[2]).max(im[0] - g.x1) <= 1.5 * g.size.max(4.0))
            .min_by(|a, b| {
                let da = (a.x0 - im[2]).max(im[0] - a.x1);
                let db = (b.x0 - im[2]).max(im[0] - b.x1);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
            .cloned();
        match host {
            Some(g) if !margin && iw >= 4.0 && ih >= 4.0 && ih <= 4.5 * g.size.max(4.0) && iw <= 0.6 * w => {
                inline.push(Glyph {
                    idx: next_idx,
                    ch: INLINE_IMAGE,
                    raw: INLINE_IMAGE as u32,
                    font: "InlineImage".to_string(),
                    italic: false,
                    bold: false,
                    mono: false,
                    size: g.size,
                    x0: im[0],
                    x1: im[2],
                    y0: im[1],
                    y1: im[3],
                    ox: im[0],
                    oy: g.oy,
                    lx0: im[0],
                    lx1: im[2],
                    angle: 0.0,
                });
                next_idx += 1;
                out.inline_images.push(im);
            }
            _ => keep.push(im),
        }
    }
    out.images = keep;
    out.glyphs.extend(inline);
}

/// A character drawn as filled outlines on a line of text (a symbol
/// converted to curves: physics '21 prints its ω so) is the letter whose
/// outline it is (see `outlines`). One that is none of those has no identity
/// the source establishes: it is carried as an unidentified glyph, so the
/// question keeps its place in the text and can never pass as strict.
fn add_outline_glyphs(out: &mut PageGlyphs) {
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    let mut outlined: Vec<Glyph> = Vec::new();
    let mut spent: Vec<usize> = Vec::new();
    // (A root sign is the only one with fewer turns: Edexcel C4 Jan 2011 Q7.)
    let root = |k: usize, p: &VPath| (8..20).contains(&p.pts.len()) && crate::outlines::read(out.curves.get(&k).unwrap_or(&p.pts)).is_some_and(|r| r.ch == '√');
    for (k, p) in out.paths.iter().enumerate().filter(|(_, p)| p.filled) {
        let (w, h) = (p.x1 - p.x0, p.y1 - p.y0);
        if !(3.0..=15.0).contains(&w) || !(3.0..=15.0).contains(&h) || p.pts.len() < 20 && !root(k, p) {
            continue;
        }
        let cy = (p.y0 + p.y1) * 0.5;
        // (Its own ink: a script set tight after it reaches into its box, as
        // the 1 of AQA Physics Jun 2025 Q26's outlined "ρ₁" does.)
        let inked = out.glyphs.iter().any(|g| !is_space_char(g.ch) && g.x0 < p.x1 && g.x1 > p.x0 && g.y0 < p.y1 && g.y1 > p.y0 && (g.x1.min(p.x1) - g.x0.max(p.x0) > 0.2 * w || g.cx() < p.x1 - 0.2 * w));
        let host = out
            .glyphs
            .iter()
            .filter(|g| !is_space_char(g.ch) && g.font != "VectorOutline" && cy >= g.y0 - 1.0 && cy <= g.y1 + 1.0)
            .filter(|g| (g.x0 - p.x1).max(p.x0 - g.x1) <= 2.0 * g.size.max(4.0))
            .min_by(|a, b| (a.cx() - p.x0).abs().partial_cmp(&(b.cx() - p.x0).abs()).unwrap_or(std::cmp::Ordering::Equal));
        // (Or part of a fraction, with print across the bar from it: "ε/3",
        // AQA Physics Jun 2022 P2 Q19.)
        let host = host.or_else(|| {
            let cx = (p.x0 + p.x1) * 0.5;
            let bar = out.rules.iter().find(|r| r.w() <= 60.0 && cx > r.x0 && cx < r.x1 && (r.cy() - p.y1).max(p.y0 - r.cy()) >= -0.5 && (r.cy() - p.y1).max(p.y0 - r.cy()) <= 6.0)?;
            let over = p.y1 <= bar.cy() + 0.5;
            out.glyphs.iter().find(|g| !is_space_char(g.ch) && g.font != "VectorOutline" && g.cx() > bar.x0 && g.cx() < bar.x1 && if over { (-0.5..=5.0).contains(&(g.y0 - bar.cy())) } else { (-0.5..=5.0).contains(&(bar.cy() - g.y1)) })
        });
        let (Some(host), false) = (host, inked) else { continue };
        let read = crate::outlines::read(out.curves.get(&k).unwrap_or(&p.pts));
        if read.is_some() {
            spent.push(k);
        }
        let ch = read.as_ref().map_or(UNKNOWN_GLYPH, |r| r.ch);
        outlined.push(Glyph {
            idx: next_idx,
            ch,
            raw: ch as u32,
            font: if read.is_some() { "VectorSymbol" } else { "VectorOutline" }.to_string(),
            italic: read.as_ref().is_some_and(|r| r.italic),
            bold: false,
            mono: false,
            size: read.as_ref().map_or(host.size, |r| r.size),
            x0: p.x0,
            x1: p.x1,
            y0: p.y0,
            y1: p.y1,
            ox: p.x0,
            oy: read.as_ref().map_or(host.oy, |r| r.baseline),
            lx0: p.x0,
            lx1: p.x1,
            angle: 0.0,
        });
        next_idx += 1;
    }
    if !spent.is_empty() {
        drop_paths(out, |k| spent.contains(&k));
    }
    out.glyphs.extend(outlined);
}

/// The sun sign "☉" drawn as a small stroked ring with a filled dot at its
/// centre and no character behind it (Edexcel physics prints L☉ and M☉ so):
/// the shape is the symbol. Set after the letter it qualifies.
fn add_vector_suns(out: &mut PageGlyphs) {
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    let round = |p: &VPath| {
        let (w, h) = (p.x1 - p.x0, p.y1 - p.y0);
        let (cx, cy, r) = ((p.x0 + p.x1) * 0.5, (p.y0 + p.y1) * 0.5, 0.25 * (w + h));
        (w - h).abs() <= 0.15 * w.max(h)
            && p.pts.len() >= 8
            && p.pts.iter().all(|(_, q)| {
                let d = (q[0] - cx).hypot(q[1] - cy);
                d >= 0.85 * r && d <= 1.15 * r
            })
    };
    let mut suns: Vec<Glyph> = Vec::new();
    for ring in out.paths.iter().filter(|p| p.stroked && !p.filled && round(p)) {
        let (w, h) = (ring.x1 - ring.x0, ring.y1 - ring.y0);
        let (cx, cy) = ((ring.x0 + ring.x1) * 0.5, (ring.y0 + ring.y1) * 0.5);
        // A round dot at the centre.
        let dotted = out.paths.iter().any(|d| {
            let (dw, dh) = (d.x1 - d.x0, d.y1 - d.y0);
            d.filled && dw >= 0.1 * w && dw <= 0.4 * w && (dw - dh).abs() <= 0.25 * dw.max(dh) && ((d.x0 + d.x1) * 0.5 - cx).abs() <= 0.12 * w && ((d.y0 + d.y1) * 0.5 - cy).abs() <= 0.12 * w
        });
        let inked = out.glyphs.iter().any(|g| !is_space_char(g.ch) && g.x0 < ring.x1 && g.x1 > ring.x0 && g.y0 < ring.y1 && g.y1 > ring.y0);
        if !dotted || inked {
            continue;
        }
        // Script-sized beside a letter of the text it qualifies.
        let host = out
            .glyphs
            .iter()
            .filter(|g| g.ch.is_alphabetic() && w >= 0.2 * g.size && w <= 0.6 * g.size && g.x1 <= ring.x0 + 0.5 && ring.x0 - g.x1 <= 0.6 * g.size.max(4.0) && cy > g.y0 && cy < g.y1 + 0.3 * g.size)
            .max_by(|a, b| a.x1.partial_cmp(&b.x1).unwrap_or(std::cmp::Ordering::Equal));
        if host.is_none() {
            continue;
        }
        suns.push(Glyph {
            idx: next_idx,
            ch: '☉',
            raw: 0x2609,
            font: "VectorSymbol".to_string(),
            italic: false,
            bold: false,
            mono: false,
            // A ring of cap height h is set in type about h / 0.7.
            size: h / 0.7,
            x0: ring.x0,
            x1: ring.x1,
            y0: ring.y0,
            y1: ring.y1,
            ox: ring.x0,
            oy: ring.y1,
            lx0: ring.x0,
            lx1: ring.x1,
            angle: 0.0,
        });
        next_idx += 1;
    }
    out.glyphs.extend(suns);
}

/// An unidentified glyph whose ink is a thin full-height stroke, standing in
/// the advance cell of a tall delimiter between that delimiter's top and
/// bottom pieces, is the delimiter's extension piece (SymbolMT subsets that
/// expose ⎜ under a control code with no usable name).
fn identify_bracket_extensions(glyphs: &mut [Glyph]) {
    let mut found: Vec<(usize, char)> = Vec::new();
    for (i, g) in glyphs.iter().enumerate() {
        let s = g.size.max(1.0);
        if g.ch != UNKNOWN_GLYPH || g.y1 - g.y0 < 0.6 * s {
            continue;
        }
        let column = |o: &Glyph| (o.lx0 - g.lx0).abs() <= 1.0 && (o.size - g.size).abs() <= 0.5;
        // A wide piece directly above (below) a delimiter's extension is
        // that delimiter's top (bottom).
        if g.x1 - g.x0 >= 0.25 * s {
            let touching = |above: bool| {
                glyphs.iter().find_map(|o| {
                    let (d, k) = piece_kind(o.ch)?;
                    let placed = if above { k != 2 && o.y1 <= g.y1 - 0.3 * s && o.y1 >= g.y0 - 2.0 } else { k != 0 && o.y0 >= g.y0 + 0.3 * s && o.y0 <= g.y1 + 2.0 };
                    (column(o) && placed).then_some(d)
                })
            };
            let piece = match (touching(true), touching(false)) {
                (None, Some(d)) => match d {
                    '(' => Some('⎛'),
                    ')' => Some('⎞'),
                    '[' => Some('⎡'),
                    ']' => Some('⎤'),
                    '{' => Some('⎧'),
                    '}' => Some('⎫'),
                    _ => None,
                },
                (Some(d), None) => match d {
                    '(' => Some('⎝'),
                    ')' => Some('⎠'),
                    '[' => Some('⎣'),
                    ']' => Some('⎦'),
                    '{' => Some('⎩'),
                    '}' => Some('⎭'),
                    _ => None,
                },
                _ => None,
            };
            if let Some(c) = piece {
                found.push((i, c));
            }
            continue;
        }
        if g.x1 - g.x0 > 0.15 * s {
            continue;
        }
        let delimiter = |kind: u8, above: bool| {
            glyphs.iter().find_map(|o| {
                let (d, k) = piece_kind(o.ch)?;
                // (Pieces overlap: the last extension runs into the bottom.)
                let placed = if above { o.y1 <= g.y1 - 0.3 * s && g.y0 - o.y1 <= 6.0 * s } else { o.y0 >= g.y0 + 0.3 * s && o.y0 - g.y1 <= 6.0 * s };
                (k == kind && column(o) && placed).then_some(d)
            })
        };
        if let (Some(top), Some(bottom)) = (delimiter(0, true), delimiter(2, false)) {
            if top == bottom {
                let ext = match top {
                    '(' => '⎜',
                    ')' => '⎟',
                    '[' => '⎢',
                    ']' => '⎥',
                    '{' | '}' => '⎪',
                    _ => continue,
                };
                found.push((i, ext));
            }
        }
    }
    for (i, c) in found {
        glyphs[i].ch = c;
    }
}

/// A small filled circle drawn level with a line's characters (the binary
/// point between the bits of a fixed point number) is a '●' of that line.
fn add_vector_dots(out: &mut PageGlyphs) {
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    let mut dots: Vec<Glyph> = Vec::new();
    for p in out.paths.iter().filter(|p| p.filled) {
        let (w, h) = (p.x1 - p.x0, p.y1 - p.y0);
        if !(2.5..=12.0).contains(&w) || (w - h).abs() > 0.2 * w.max(h) || p.pts.len() < 9 {
            continue;
        }
        let (cx, cy, r) = ((p.x0 + p.x1) * 0.5, (p.y0 + p.y1) * 0.5, 0.25 * (w + h));
        let round = p.pts.iter().all(|(_, q)| {
            let d = (q[0] - cx).hypot(q[1] - cy);
            d >= 0.85 * r && d <= 1.2 * r
        });
        if !round || dots.iter().any(|d| (d.cx() - cx).abs() < 1.0 && (d.cy() - cy).abs() < 1.0) {
            continue;
        }
        let host = out
            .glyphs
            .iter()
            .filter(|g| g.ch.is_alphanumeric() && cy > g.y0 && cy < g.y1 && (g.cx() - cx).abs() <= 3.0 * g.size.max(4.0))
            .min_by(|a, b| (a.cx() - cx).abs().partial_cmp(&(b.cx() - cx).abs()).unwrap_or(std::cmp::Ordering::Equal));
        let Some(host) = host else { continue };
        dots.push(Glyph {
            idx: next_idx,
            ch: '●',
            raw: 0x25CF,
            font: "VectorDot".to_string(),
            italic: false,
            bold: false,
            mono: false,
            size: host.size,
            x0: p.x0,
            x1: p.x1,
            y0: p.y0,
            y1: p.y1,
            ox: p.x0,
            oy: host.oy,
            lx0: p.x0,
            lx1: p.x1,
            angle: 0.0,
        });
        next_idx += 1;
    }
    out.glyphs.extend(dots);
}

/// A decimal point typed as a middle dot (Eduqas GCSE Jun 2023 prints "2·5
/// metres" with "·", where other WJEC papers raise a full stop, see
/// [`seat_raised_decimal_points`]): it stands in the number, its cell against
/// the digits' cells on both sides. A product's dot is set with space around
/// it. (Symbol's dot is a relation's, with a little of its own: WJEC Further
/// Maths Jun 2024 Unit 2 Q4's "11503⋅91304".)
fn read_middle_dot_decimals(glyphs: &mut [Glyph]) {
    // (Two dots with nothing but digits between them make a product, "2·3·5".)
    let dots: Vec<usize> = (0..glyphs.len()).filter(|&i| matches!(glyphs[i].ch, '·' | '⋅' | '∙')).collect();
    let in_product = |d: usize| {
        dots.iter().any(|&o| {
            let (a, b) = if glyphs[d].x0 < glyphs[o].x0 { (&glyphs[d], &glyphs[o]) } else { (&glyphs[o], &glyphs[d]) };
            let s = a.size.max(4.0);
            if o == d || (a.oy - b.oy).abs() > 0.1 * s || b.x0 - a.x1 > 3.0 * s {
                return false;
            }
            let between: Vec<&Glyph> = glyphs.iter().filter(|g| (g.oy - a.oy).abs() <= 0.1 * s && g.cx() > a.x1 && g.cx() < b.x0 && !is_space_char(g.ch)).collect();
            !between.is_empty() && between.iter().all(|g| g.ch.is_ascii_digit()) && b.x0 - a.x1 <= 0.75 * s * between.len() as f32
        })
    };
    let products: Vec<usize> = dots.iter().copied().filter(|&d| in_product(d)).collect();
    for d in dots.into_iter().filter(|d| !products.contains(d)) {
        let close = match glyphs[d].ch {
            '·' => 0.1,
            '⋅' | '∙' => 0.15,
            _ => continue,
        };
        let dot = &glyphs[d];
        let s = dot.size.max(4.0);
        let digit = |g: &Glyph| g.ch.is_ascii_digit() && (g.oy - dot.oy).abs() <= 0.1 * s && (g.size - dot.size).abs() <= 0.1 * s;
        let from = d.saturating_sub(40);
        let near = &glyphs[from..(d + 40).min(glyphs.len())];
        let left = near.iter().find(|g| digit(g) && (g.lx1 - dot.lx0).abs() <= close * s).map(|g| g.lx1);
        let right = near.iter().find(|g| digit(g) && (g.lx0 - dot.lx1).abs() <= close * s).map(|g| g.lx0);
        if let (Some(left), Some(right)) = (left, right) {
            // (It fills the space between its digits: "0·24" is one number.)
            glyphs[d].ch = '.';
            (glyphs[d].lx0, glyphs[d].lx1) = (left, right);
        }
    }
}

/// Reaction arrows drawn as lines (OCR B Chemistry Jun 2022 prints every "→"
/// and "⇌" so): a short level stroke with an arrowhead, or with half of one,
/// standing in a line of text with print on both sides of it, is that line's
/// arrow. The head's strokes say which way it points. An arrow between boxes,
/// or with nothing beside it, belongs to a drawing. One that opens or closes
/// its line, over or under another line of the text, is known by the arrows
/// of its length that stand inside one.
fn add_vector_arrows(out: &mut PageGlyphs) {
    struct Shaft {
        x0: f32,
        x1: f32,
        y: f32,
        /// Barbs [above, below] at the left and at the right end.
        left: [bool; 2],
        right: [bool; 2],
        paths: Vec<usize>,
    }
    let body = median(out.glyphs.iter().filter(|g| g.ch.is_alphanumeric()).map(|g| g.size).collect());
    if body <= 0.0 {
        return;
    }
    // Small drawings only: each level stroke, and each other stroke's ends.
    let small = |p: &VPath| p.x1 - p.x0 <= 5.0 * body && p.y1 - p.y0 <= 1.1 * body && p.pts.len() <= 16;
    let mut level: Vec<([f32; 2], [f32; 2], usize)> = Vec::new();
    let mut barbs: Vec<([f32; 2], [f32; 2], usize)> = Vec::new();
    let mut heads: Vec<([f32; 2], bool, usize)> = Vec::new();
    for (k, p) in out.paths.iter().enumerate().filter(|(_, p)| small(p)) {
        for sub in sub_paths(&p.pts) {
            for pair in sub.windows(2) {
                let (a, b) = (pair[0].1, pair[1].1);
                let (dx, dy) = ((a[0] - b[0]).abs(), (a[1] - b[1]).abs());
                if dy <= 0.6 && dx >= 0.6 * body {
                    let (l, r) = if a[0] <= b[0] { (a, b) } else { (b, a) };
                    level.push((l, r, k));
                } else if dx >= 0.8 && dy >= 0.8 && dx <= 1.1 * body && dy <= 0.7 * body {
                    barbs.push((a, b, k));
                }
            }
        }
        // A filled triangle: its apex is alone at one end, its base at the other.
        if p.filled && p.x1 - p.x0 <= 1.2 * body {
            let mid = 0.5 * (p.y0 + p.y1);
            let at = |x: f32| p.pts.iter().filter(|(_, q)| (q[0] - x).abs() <= 0.6).map(|(_, q)| q[1]).collect::<Vec<_>>();
            let point = |ys: &[f32]| !ys.is_empty() && ys.iter().all(|y| (y - mid).abs() <= 0.8);
            let base = |ys: &[f32]| ys.iter().any(|y| *y <= p.y0 + 0.6) && ys.iter().any(|y| *y >= p.y1 - 0.6);
            let (l, r) = (at(p.x0), at(p.x1));
            if p.y1 - p.y0 >= 2.0 && point(&r) && base(&l) {
                heads.push(([p.x1, mid], true, k));
            } else if p.y1 - p.y0 >= 2.0 && point(&l) && base(&r) {
                heads.push(([p.x0, mid], false, k));
            }
        }
    }
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() <= 1.2 && (a[1] - b[1]).abs() <= 1.2;
    // (By height: a map's page holds tens of thousands of short strokes.)
    let mut tips: Vec<([f32; 2], [f32; 2], usize)> = barbs.iter().flat_map(|&(a, b, j)| [(a, b, j), (b, a, j)]).collect();
    tips.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]));
    let level_tips = |y: f32| tips[tips.partition_point(|t| t.0[1] < y - 2.0)..].iter().take_while(move |t| t.0[1] <= y + 2.0);
    let mut shafts: Vec<Shaft> = Vec::new();
    // An arrow in one outline whose head is curved (CIE's assignment arrow):
    // two level edges on its middle, and everything off it at one end.
    for (k, p) in out.paths.iter().enumerate().filter(|(_, p)| p.filled && (17..=48).contains(&p.pts.len())) {
        let (w, h, mid) = (p.x1 - p.x0, p.y1 - p.y0, 0.5 * (p.y0 + p.y1));
        // (Its head can stand a little over the letters about it.)
        if w > 5.0 * body || h > 1.25 * body || h < 2.5 || w < 1.3 * h || sub_paths(&p.pts).count() != 1 {
            continue;
        }
        let edges: Vec<f32> = p.pts.windows(2).filter(|e| (e[0].1[1] - e[1].1[1]).abs() <= 0.3 && (e[0].1[0] - e[1].1[0]).abs() >= 0.5 * w && (e[0].1[1] - mid).abs() <= 0.8).map(|e| e[0].1[1]).collect();
        let off: Vec<f32> = p.pts.iter().filter(|(_, q)| (q[1] - mid).abs() > 1.0).map(|(_, q)| q[0]).collect();
        let (left, right) = (off.iter().all(|x| *x <= p.x0 + 0.45 * w), off.iter().all(|x| *x >= p.x1 - 0.45 * w));
        if edges.len() >= 2 && edges.iter().any(|y| *y < mid) && edges.iter().any(|y| *y > mid) && !off.is_empty() && left != right {
            shafts.push(Shaft { x0: p.x0, x1: p.x1, y: mid, left: [left; 2], right: [right; 2], paths: vec![k] });
        }
    }
    for &(l, r, k) in &level {
        let y = 0.5 * (l[1] + r[1]);
        let mut s = Shaft { x0: l[0], x1: r[0], y, left: [false; 2], right: [false; 2], paths: vec![k] };
        for &(tip, end, j) in level_tips(y) {
            let side = usize::from(end[1] > y);
            if near(tip, r) && end[0] < tip[0] {
                s.right[side] = true;
                s.paths.push(j);
            } else if near(tip, l) && end[0] > tip[0] {
                s.left[side] = true;
                s.paths.push(j);
            }
        }
        for &(apex, right, j) in &heads {
            // (The stroke ends inside its head, or at its base.)
            let reach = 1.2 * body;
            if (apex[1] - y).abs() > 1.0 {
                continue;
            }
            if right && apex[0] >= s.x1 - 0.6 && apex[0] - s.x1 <= reach {
                s.x1 = apex[0];
                s.right = [true; 2];
                s.paths.push(j);
            } else if !right && apex[0] <= s.x0 + 0.6 && s.x0 - apex[0] <= reach {
                s.x0 = apex[0];
                s.left = [true; 2];
                s.paths.push(j);
            }
        }
        if s.left == [false; 2] && s.right == [false; 2] {
            continue;
        }
        // The two long edges of an arrow drawn as an outline are one stroke.
        match shafts.iter_mut().find(|t| t.paths[0] == k && (t.y - s.y).abs() <= 1.2 && t.x0 < s.x1 && s.x0 < t.x1) {
            Some(t) => {
                t.x0 = t.x0.min(s.x0);
                t.x1 = t.x1.max(s.x1);
                t.y = 0.5 * (t.y + s.y);
                for side in 0..2 {
                    t.left[side] |= s.left[side];
                    t.right[side] |= s.right[side];
                }
            }
            None => shafts.push(s),
        }
    }
    // An outline's edges stop at its head: the arrow ends at the head's tip.
    for s in shafts.iter_mut() {
        let p = &out.paths[s.paths[0]];
        if p.filled {
            s.x0 = s.x0.min(p.x0);
            s.x1 = s.x1.max(p.x1);
        }
    }
    // Every arrow of the page: one stroke, or the two of an equilibrium.
    let mut used = vec![false; shafts.len()];
    let mut arrows: Vec<(char, [f32; 4], Vec<usize>, Vec<f32>)> = Vec::new();
    for i in 0..shafts.len() {
        let s = &shafts[i];
        if used[i] || s.right == [false; 2] {
            continue;
        }
        let back = (0..shafts.len()).find(|&j| {
            let t = &shafts[j];
            j != i && !used[j] && t.left != [false; 2] && t.right == [false; 2] && s.left == [false; 2] && t.y > s.y + 0.8 && t.y - s.y <= 0.7 * body && t.x1.min(s.x1) - t.x0.max(s.x0) >= 0.6 * (s.x1 - s.x0)
        });
        if let Some(j) = back {
            let t = &shafts[j];
            used[i] = true;
            used[j] = true;
            arrows.push(('⇌', [s.x0.min(t.x0), s.y - 1.0, s.x1.max(t.x1), t.y + 1.0], [s.paths.clone(), t.paths.clone()].concat(), vec![s.y, t.y]));
        }
    }
    for (s, _) in shafts.iter().zip(&used).filter(|(_, u)| !**u) {
        let ch = match (s.left, s.right) {
            ([false, false], [true, true]) => '→',
            ([true, true], [false, false]) => '←',
            ([true, true], [true, true]) => '↔',
            _ => continue,
        };
        arrows.push((ch, [s.x0, s.y - 1.0, s.x1, s.y + 1.0], s.paths.clone(), vec![s.y]));
    }
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    let mut drawn: Vec<Glyph> = Vec::new();
    let mut spent: Vec<usize> = Vec::new();
    // The lengths of the arrows inside lines.
    let mut inside: Vec<f32> = Vec::new();
    // Where those between two terms close by stand.
    let mut between: Vec<[f32; 2]> = Vec::new();
    let mut queue: std::collections::VecDeque<_> = arrows.into_iter().map(|a| (a, false)).collect();
    while let Some(((ch, b, paths, ys), again)) = queue.pop_front() {
        let y = 0.5 * (b[1] + b[3]);
        // Set close over letters it is their vector arrow (MEI Jun 2025 Q7's
        // AB, which lost its arrow): a line of its own, above theirs.
        let under = out.glyphs.iter().filter(|g| g.ch.is_alphabetic() && g.angle == 0.0 && g.cx() >= b[0] - 1.5 && g.cx() <= b[2] + 1.5 && g.y0 >= y - 1.5 && g.y0 <= y + 0.45 * g.size && y <= g.oy - 0.66 * g.size).max_by(|p, q| p.size.total_cmp(&q.size));
        if let (true, Some(letter)) = (ch == '→', under) {
            drawn.push(Glyph {
                idx: next_idx,
                ch,
                raw: ch as u32,
                font: "VectorArrow".to_string(),
                italic: false,
                bold: false,
                mono: false,
                size: 0.5 * letter.size,
                x0: b[0],
                x1: b[2],
                y0: b[1],
                y1: y,
                ox: b[0],
                oy: y,
                lx0: b[0],
                lx1: b[2],
                angle: 0.0,
            });
            next_idx += 1;
            spent.extend(&paths);
            out.rules.retain(|r| !(r.x0 >= b[0] - 1.0 && r.x1 <= b[2] + 1.0 && ys.iter().any(|y| (r.cy() - y).abs() <= 1.0)));
            continue;
        }
        // The line it stands in: print of one line on both sides, close by,
        // with no edge of a box between.
        let level_with = |g: &&Glyph| !is_space_char(g.ch) && y > g.oy - 0.62 * body && y < g.oy + 0.35 * body && g.angle == 0.0;
        let before = out.glyphs.iter().filter(level_with).filter(|g| g.x1 <= b[0] + 1.5).max_by(|p, q| p.x1.total_cmp(&q.x1));
        let after = out.glyphs.iter().filter(level_with).filter(|g| g.x0 >= b[2] - 1.5).min_by(|p, q| p.x0.total_cmp(&q.x0));
        // (Equations one under another have their arrows in one column, further
        // from the shorter ones: Biology Edexcel IGCSE Nov 2020 P1 Q6.)
        let column = between.iter().any(|a| (a[0] - b[0]).abs() <= 1.0 && (a[1] - b[2]).abs() <= 1.0) && ch == '→' && before.is_some_and(|g| b[0] - g.x1 <= 10.0 * body) && after.is_some_and(|g| g.x0 - b[2] <= 10.0 * body);
        let reach = if column { 10.0 } else { 1.6 } * body;
        let waits = !again && ch == '→' && before.is_some_and(|g| b[0] - g.x1 > reach) != after.is_some_and(|g| g.x0 - b[2] > reach);
        if waits {
            queue.push_back(((ch, b, paths, ys), true));
            continue;
        }
        let before = before.filter(|g| b[0] - g.x1 <= reach);
        let after = after.filter(|g| g.x0 - b[2] <= reach);
        if before.is_some() && after.is_some() {
            between.push([b[0], b[2]]);
        }
        let Some(beside) = before.or(after) else { continue };
        if before.is_none() || after.is_none() {
            // The line it goes on to, or comes from.
            let onward = if before.is_some() { 1.0 } else { -1.0 };
            let next = |g: &&Glyph| g.ch.is_alphabetic() && g.angle == 0.0 && (g.size - beside.size).abs() <= 0.5 && ((g.oy - beside.oy) * onward - 1.25 * body).abs() <= 0.35 * body;
            let row = |line: &dyn Fn(&&Glyph) -> bool| out.glyphs.iter().filter(line).fold((f32::MAX, f32::MIN, 0), |a, g| (a.0.min(g.x0), a.1.max(g.x1), a.2 + 1));
            let (own, other) = (row(&|g| level_with(g) && g.ch.is_alphabetic()), row(&next));
            let ends_line = if before.is_some() { own.1 <= b[0] + 1.5 } else { own.0 >= b[2] - 1.5 };
            if ch != '→' || !ends_line || own.2 < 12 || other.2 < 6 || other.0 > own.1 || other.1 < own.0 {
                continue;
            }
            if !again {
                queue.push_back(((ch, b, paths, ys), true));
                continue;
            }
            if !inside.iter().any(|w| (w - (b[2] - b[0])).abs() <= 1.0) {
                continue;
            }
        }
        let (from, to) = (before.map_or(b[0], |g| g.x1), after.map_or(b[2], |g| g.x0));
        let walled = |x0: f32, x1: f32| out.paths.iter().enumerate().any(|(k, p)| !paths.contains(&k) && p.y0 < y && p.y1 > y && [p.x0, p.x1].iter().any(|x| *x > x0 - 1.0 && *x < x1 + 1.0));
        if before.is_some() && walled(from, b[0]) || after.is_some() && walled(b[2], to) {
            continue;
        }
        // (A script beside it is not the line it stands on.)
        let host = out.glyphs.iter().filter(level_with).filter(|g| g.ch.is_alphanumeric() && g.x1 >= b[0] - 4.0 * body && g.x0 <= b[2] + 4.0 * body && y < g.oy).max_by(|p, q| p.size.total_cmp(&q.size));
        // (Between two gaps to fill in: "……… → ……… + ………".)
        let gaps = || before.filter(|g| matches!(g.ch, '.' | '…' | '_')).filter(|_| after.is_some_and(|g| matches!(g.ch, '.' | '…' | '_')));
        let Some(host) = host.or_else(gaps) else { continue };
        if before.is_some() && after.is_some() {
            inside.push(b[2] - b[0]);
        }
        drawn.push(Glyph {
            idx: next_idx,
            ch,
            raw: ch as u32,
            font: "VectorArrow".to_string(),
            italic: false,
            bold: false,
            mono: false,
            size: host.size,
            x0: b[0],
            x1: b[2],
            y0: y - 0.2 * host.size,
            y1: y + 0.2 * host.size,
            ox: b[0],
            oy: host.oy,
            lx0: b[0],
            lx1: b[2],
            angle: 0.0,
        });
        next_idx += 1;
        spent.extend(&paths);
        // Its stroke is no fraction bar or underline.
        out.rules.retain(|r| !(r.x0 >= b[0] - 1.0 && r.x1 <= b[2] + 1.0 && ys.iter().any(|y| (r.cy() - y).abs() <= 1.0)));
    }
    if drawn.is_empty() {
        return;
    }
    drop_paths(out, |k| spent.contains(&k));
    out.glyphs.extend(drawn);
}

/// Take out the paths that have been read as characters. What names paths by
/// their place is renumbered.
fn drop_paths(out: &mut PageGlyphs, spent: impl Fn(usize) -> bool) {
    let place: Vec<Option<usize>> = (0..out.paths.len()).scan(0, |n, k| Some(if spent(k) { None } else { *n += 1; Some(*n - 1) })).collect();
    let mut k = 0;
    out.paths.retain(|_| {
        k += 1;
        place[k - 1].is_some()
    });
    out.masks = out.masks.iter().filter_map(|&i| place[i]).collect();
    out.curves = std::mem::take(&mut out.curves).into_iter().filter_map(|(i, pts)| Some((place[i]?, pts))).collect();
    out.fills = std::mem::take(&mut out.fills).into_iter().filter_map(|(i, fill)| Some((place[i]?, fill))).collect();
}

/// A double bond or an equals sign drawn as two level strokes, one over the
/// other, between two characters of a line (Edexcel Chemistry Jun 2017's
/// "CH₂═CHCH₂CH₃", which lost its bond). A bond of a structure drawn atom by
/// atom, other strokes meeting its letters, belongs to that drawing.
fn add_vector_equals(out: &mut PageGlyphs) {
    let body = median(out.glyphs.iter().filter(|g| g.ch.is_alphanumeric()).map(|g| g.size).collect());
    if body <= 0.0 {
        return;
    }
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    let mut drawn: Vec<(Glyph, f32, f32)> = Vec::new();
    // (From the top down: a page can hold tens of thousands of strokes.)
    let mut down: Vec<usize> = (0..out.rules.len()).collect();
    down.sort_by(|&a, &b| out.rules[a].cy().total_cmp(&out.rules[b].cy()));
    for (n, &k) in down.iter().enumerate() {
        let a = &out.rules[k];
        for &j in down[n + 1..].iter().take_while(|&&j| out.rules[j].cy() - a.cy() <= 0.4 * body) {
            let b = &out.rules[j];
            let gap = b.cy() - a.cy();
            let (x0, x1, y) = (a.x0.min(b.x0), a.x1.max(b.x1), 0.5 * (a.cy() + b.cy()));
            if gap < 0.08 * body || (a.x0 - b.x0).abs() > 1.0 || (a.x1 - b.x1).abs() > 1.0 || x1 - x0 < 0.3 * body || x1 - x0 > 2.2 * body {
                continue;
            }
            // A third stroke in line with them makes a grid or a triple bond.
            if out.rules.iter().enumerate().any(|(i, r)| i != j && i != k && r.x0 < x1 && r.x1 > x0 && (r.cy() - y).abs() <= 1.2 * body) {
                continue;
            }
            let level = |g: &&Glyph| !is_space_char(g.ch) && g.angle == 0.0 && (0.12 * g.size..=0.5 * g.size).contains(&(g.oy - y));
            let before = out.glyphs.iter().filter(level).filter(|g| g.x1 <= x0 + 1.0 && x0 - g.x1 <= 0.45 * body).max_by(|p, q| p.x1.total_cmp(&q.x1));
            let after = out.glyphs.iter().filter(level).filter(|g| g.x0 >= x1 - 1.0 && g.x0 - x1 <= 0.45 * body).min_by(|p, q| p.x0.total_cmp(&q.x0));
            let (Some(l), Some(r)) = (before, after) else { continue };
            if (l.oy - r.oy).abs() > 0.1 * body {
                continue;
            }
            // Another stroke by either letter: a drawn structure.
            let meets = |g: &Glyph, p: &VPath| p.x1 > g.x0 - 0.5 * body && p.x0 < g.x1 + 0.5 * body && p.y1 > g.y0 - 0.5 * body && p.y0 < g.y1 + 0.5 * body;
            let own = |p: &VPath| p.y1 - p.y0 <= 1.5 && p.x0 >= x0 - 1.0 && p.x1 <= x1 + 1.0 && (p.y0 - y).abs() <= gap;
            let frame = |p: &VPath| p.x1 - p.x0 > 12.0 * body || p.y1 - p.y0 > 12.0 * body;
            if out.paths.iter().any(|p| !own(p) && !frame(p) && (meets(l, p) || meets(r, p))) {
                continue;
            }
            let glyph = Glyph { idx: next_idx, ch: '=', raw: '=' as u32, font: "VectorEquals".to_string(), italic: false, bold: false, mono: false, size: l.size.max(r.size), x0, x1, y0: a.cy(), y1: b.cy(), ox: x0, oy: l.oy, lx0: x0, lx1: x1, angle: 0.0 };
            next_idx += 1;
            drawn.push((glyph, a.cy(), b.cy()));
        }
    }
    for (g, ya, yb) in drawn {
        out.rules.retain(|r| !(r.x0 >= g.x0 - 0.5 && r.x1 <= g.x1 + 0.5 && [ya, yb].iter().any(|y| (r.cy() - y).abs() <= 0.3)));
        out.glyphs.push(g);
    }
}

/// An inequality sign drawn as strokes in a line of text (CIE's GCSE Jun 2007
/// prints "−6 ⩽ x ⩽ −1" so, and lost all four): a chevron of three points,
/// with a stroke under it level or along its lower arm when it is "or equal".
fn add_vector_inequalities(out: &mut PageGlyphs) {
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    let mut drawn: Vec<Glyph> = Vec::new();
    for p in out.paths.iter().filter(|p| p.stroked && p.pts.len() == 3) {
        let [a, v, c] = [p.pts[0].1, p.pts[1].1, p.pts[2].1];
        let (w, h) = (p.x1 - p.x0, p.y1 - p.y0);
        let mid = 0.5 * (a[1] + c[1]);
        // Both arms open the same way, their point at mid height.
        if (a[0] - c[0]).abs() > 0.15 * w || (v[0] - a[0]).abs() < 0.8 * w || (v[1] - mid).abs() > 0.15 * h || !(0.5..=1.6).contains(&(w / h.max(0.1))) {
            continue;
        }
        let less = v[0] < a[0];
        let level = |g: &&Glyph| !is_space_char(g.ch) && g.angle == 0.0 && (0.1 * g.size..=0.6 * g.size).contains(&(g.oy - v[1])) && (0.35 * g.size..=0.95 * g.size).contains(&w);
        let before = out.glyphs.iter().filter(level).filter(|g| g.x1 <= p.x0 + 1.0 && p.x0 - g.x1 <= 0.8 * g.size).max_by(|p, q| p.x1.total_cmp(&q.x1));
        let after = out.glyphs.iter().filter(level).filter(|g| g.x0 >= p.x1 - 1.0 && g.x0 - p.x1 <= 0.8 * g.size).min_by(|p, q| p.x0.total_cmp(&q.x0));
        let (Some(l), Some(r)) = (before, after) else { continue };
        if (l.oy - r.oy).abs() > 0.1 * l.size {
            continue;
        }
        let low = if a[1] > c[1] { a } else { c };
        let under = out.paths.iter().find_map(|q| {
            let [s, t] = [q.pts.first()?.1, q.pts.get(1)?.1];
            let (s, t) = if s[0] <= t[0] { (s, t) } else { (t, s) };
            let along = q.stroked && q.pts.len() == 2 && (s[0] - p.x0).abs() <= 0.2 * w && (t[0] - p.x1).abs() <= 0.2 * w && s[1].min(t[1]) > v[1] && s[1].max(t[1]) <= p.y1 + 0.6 * h;
            if !along {
                return None;
            }
            let (rise, arm) = (t[1] - s[1], if less { low[1] - v[1] } else { v[1] - low[1] });
            if rise.abs() <= 0.1 * h {
                Some(false)
            } else {
                ((rise - arm).abs() <= 0.2 * h).then_some(true)
            }
        });
        let ch = match (less, under) {
            (true, None) => '<',
            (true, Some(false)) => '≤',
            (true, Some(true)) => '⩽',
            (false, None) => '>',
            (false, Some(false)) => '≥',
            (false, Some(true)) => '⩾',
        };
        drawn.push(Glyph { idx: next_idx, ch, raw: ch as u32, font: "VectorSign".to_string(), italic: false, bold: false, mono: false, size: l.size.max(r.size), x0: p.x0, x1: p.x1, y0: p.y0, y1: p.y1 + if under.is_some() { 0.3 * h } else { 0.0 }, ox: p.x0, oy: l.oy, lx0: p.x0, lx1: p.x1, angle: 0.0 });
        next_idx += 1;
    }
    // (Filled and stroked, one path counts once.)
    let mut seen: Vec<[f32; 2]> = Vec::new();
    drawn.retain(|g| {
        let new = !seen.iter().any(|s| (s[0] - g.x0).abs() < 0.5 && (s[1] - g.y0).abs() < 0.5);
        seen.push([g.x0, g.y0]);
        new
    });
    out.glyphs.extend(drawn);
}

/// Letters set in an italic face whose name does not say so ("CIDFont+F2" in
/// WJEC's papers, "AdvPS2B42" in AQA's): every letter whose drawn extent
/// tells Times New Roman's faces apart has the italic one's.
fn recognise_italics(pg: &mut PageGlyphs) {
    pg.italic_faces = drawn_faces(&pg.glyphs).into_iter().filter(|(_, [upright, italic, all])| *upright == 0 && *italic > 0 && 4 * italic >= *all).map(|(font, _)| font).collect();
    for g in pg.glyphs.iter_mut().filter(|g| pg.italic_faces.contains(&g.font)) {
        g.italic = true;
    }
}

/// A face told to be italic by one page's letters is so on every page: an
/// "x" alone tells nothing (AQA Maths Jun 2021 Q7, whose first page has no
/// other letter in it).
fn share_italics(pages: &mut [PageGlyphs]) {
    let mut faces: std::collections::HashSet<String> = pages.iter().flat_map(|pg| pg.italic_faces.iter().cloned()).collect();
    if faces.is_empty() {
        return;
    }
    for pg in pages.iter() {
        for (font, _) in drawn_faces(&pg.glyphs).into_iter().filter(|(_, [upright, ..])| *upright > 0) {
            faces.remove(&font);
        }
    }
    for g in pages.iter_mut().flat_map(|pg| pg.glyphs.iter_mut()).filter(|g| faces.contains(&g.font)) {
        g.italic = true;
    }
}

/// For each font whose name tells no face, how many of its letters are drawn
/// as Times New Roman's upright ones, as its italic ones, and all of them.
/// (Letters known to be italic are not counted.)
fn drawn_faces(glyphs: &[Glyph]) -> std::collections::HashMap<String, [usize; 3]> {
    let named = |f: &str| {
        let l = f.to_ascii_lowercase();
        ["times", "arial", "helvetica", "georgia", "verdana", "calibri", "myriad", "roman", "regular", "bold"].iter().any(|n| l.contains(n))
    };
    let mut fonts: std::collections::HashMap<String, [usize; 3]> = std::collections::HashMap::new();
    for g in glyphs.iter().filter(|g| g.ch.is_ascii_alphabetic() && !g.italic && !g.mono && g.angle == 0.0 && !named(&g.font) && !is_math_font(&g.font)) {
        let Some(ink) = TIMES_NEW_ROMAN_INK.iter().find(|e| e.0 == g.ch).map(|e| e.1) else { continue };
        let em = 1000.0 / g.size.max(0.1);
        let drawn = [(g.x1 - g.x0) * em, (g.oy - g.y0) * em, (g.oy - g.y1) * em];
        let like = |face: usize| drawn.iter().zip(ink[face]).map(|(d, i)| (d - i as f32).abs()).fold(0.0, f32::max);
        let (upright, italic) = (like(0).min(like(2)), like(1).min(like(3)));
        let seen = fonts.entry(g.font.clone()).or_default();
        seen[2] += 1;
        if italic <= 22.0 && upright > 30.0 {
            seen[1] += 1;
        } else if upright <= 22.0 && italic > 30.0 {
            seen[0] += 1;
        }
    }
    fonts
}

/// Delimiter bars drawn as strokes (MathType's |x| is two line segments, not
/// glyphs): a lone vertical segment about a line tall, set beside text and
/// not the edge of a box or table, is a bar glyph of the text it encloses.
fn add_vector_bars(out: &mut PageGlyphs) {
    let body = median(out.glyphs.iter().filter(|g| g.ch.is_alphanumeric()).map(|g| g.size).collect());
    if body <= 0.0 {
        return;
    }
    // Every stroked two-point vertical sub-path (one path may hold all the
    // bars of an expression: "|z − 3i| = 2|z|" is four move-to segments).
    let mut verticals: Vec<(f32, f32, f32)> = Vec::new();
    for p in out.paths.iter().filter(|p| p.stroked && !p.filled) {
        let mut sub: Vec<[f32; 2]> = Vec::new();
        let mut flush = |sub: &mut Vec<[f32; 2]>| {
            if let [a, b] = sub.as_slice() {
                if (a[0] - b[0]).abs() <= 1.0 {
                    verticals.push((0.5 * (a[0] + b[0]), a[1].min(b[1]), a[1].max(b[1])));
                }
            }
            sub.clear();
        };
        for &(moved, q) in &p.pts {
            if moved {
                flush(&mut sub);
            }
            sub.push(q);
        }
        flush(&mut sub);
    }
    let mut next_idx = out.glyphs.iter().map(|g| g.idx + 1).max().unwrap_or(0);
    let mut bars = Vec::new();
    for (k, &(x, y0, y1)) in verticals.iter().enumerate() {
        let h = y1 - y0;
        if h < 0.8 * body || h > 4.0 * body {
            continue;
        }
        // A box or table edge meets a horizontal rule at an end.
        // So does a side drawn in pieces (a collinear segment continues it).
        let boxed = out.rules.iter().any(|r| r.x0 - 1.5 <= x && x <= r.x1 + 1.5 && ((r.cy() - y0).abs() < 1.5 || (r.cy() - y1).abs() < 1.5))
            || verticals.iter().enumerate().any(|(j, &(qx, qy0, qy1))| {
                j != k && (qx - x).abs() < 0.8 && ((qy0 - y1).abs() < 1.5 || (qy1 - y0).abs() < 1.5)
            });
        let beside_text = out.glyphs.iter().any(|g| {
            !is_space_char(g.ch) && g.cy() > y0 && g.cy() < y1 && (g.x0 - x).abs().min((g.x1 - x).abs()) <= 1.5 * body
        });
        if boxed || !beside_text {
            continue;
        }
        bars.push(Glyph {
            idx: next_idx,
            ch: '|',
            raw: '|' as u32,
            font: "VectorBar".to_string(),
            italic: false,
            bold: false,
            mono: false,
            size: h / 1.2,
            x0: x - 0.4,
            x1: x + 0.4,
            y0,
            y1,
            ox: x - 0.1 * body,
            oy: y1 - 0.22 * h,
            lx0: x - 0.15 * body,
            lx1: x + 0.15 * body,
            angle: 0.0,
        });
        next_idx += 1;
    }
    out.glyphs.extend(bars);
}

/// The glyph run `i..j` stands with "Examiner's" in the margin: the "For" or
/// "Use" of "For / Examiner's / Use".
fn beside_examiner(pg: &PageGlyphs, i: usize, j: usize) -> bool {
    let run = &pg.glyphs[i];
    let (x0, x1) = pg.glyphs[i..j].iter().fold((f32::MAX, f32::MIN), |a, g| (a.0.min(g.x0), a.1.max(g.x1)));
    pg.glyphs.windows(8).any(|w| w.iter().map(|g| g.ch).eq("Examiner".chars()) && (w[0].oy - run.oy).abs() <= 1.8 * run.size.max(4.0) && w[0].x0 <= x0 && w[7].x1 + run.size >= x1)
}

/// A sign set by turning its opposite upside down (a right bracket's pieces,
/// "⇒" from "⇐") is the sign it shows, standing upright.
fn upright_signs(glyphs: &mut [Glyph]) {
    const TURNED: [(char, char); 24] = [
        ('(', ')'), (')', '('), ('[', ']'), (']', '['), ('{', '}'), ('}', '{'),
        ('⎡', '⎦'), ('⎢', '⎥'), ('⎣', '⎤'), ('⎤', '⎣'), ('⎥', '⎢'), ('⎦', '⎡'),
        ('⎛', '⎠'), ('⎜', '⎟'), ('⎝', '⎞'), ('⎞', '⎝'), ('⎟', '⎜'), ('⎠', '⎛'),
        ('⇐', '⇒'), ('⇒', '⇐'), ('←', '→'), ('→', '←'), ('⩽', '⩾'), ('⩾', '⩽'),
    ];
    for g in glyphs.iter_mut().filter(|g| (g.angle.abs() - 180.0).abs() <= 2.0) {
        if let Some((_, sign)) = TURNED.iter().find(|(c, _)| *c == g.ch) {
            g.ch = *sign;
            g.angle = 0.0;
            // (Its point of origin turned with it: to its right, on its head.)
            let (x0, x1) = (g.x0.min(g.lx0), g.x1.max(g.lx1));
            (g.lx0, g.lx1) = (x0, x1);
            g.oy = g.oy.max(g.y1);
        }
    }
}

/// Boolean algebra set in code type ("R.S" with a bar drawn over the S,
/// Eduqas Computer Science May 2024) is maths: code carries no bars, and one
/// option read like another. Where a page draws a bar over such letters, its
/// expressions of single letters are read as formulas.
fn read_boolean_algebra(out: &mut PageGlyphs) {
    let mut mono: Vec<usize> = (0..out.glyphs.len()).filter(|&i| out.glyphs[i].mono && out.glyphs[i].angle == 0.0 && !is_space_char(out.glyphs[i].ch)).collect();
    mono.sort_by(|&a, &b| ((out.glyphs[a].oy * 2.0).round(), out.glyphs[a].lx0).partial_cmp(&((out.glyphs[b].oy * 2.0).round(), out.glyphs[b].lx0)).unwrap_or(std::cmp::Ordering::Equal));
    let terms: Vec<Vec<usize>> = mono
        .chunk_by(|&a, &b| {
            let (a, b) = (&out.glyphs[a], &out.glyphs[b]);
            (a.oy - b.oy).abs() <= 0.6 && b.lx0 - a.lx1 <= 1.2 * (a.lx1 - a.lx0).max(1.0)
        })
        .map(<[usize]>::to_vec)
        .filter(|t| {
            let ch: Vec<char> = t.iter().map(|&g| out.glyphs[g].ch).collect();
            ch.iter().any(char::is_ascii_uppercase) && ch.iter().all(|c| c.is_ascii_uppercase() || matches!(c, '0' | '1' | '.' | '+' | '(' | ')' | '=' | '·' | '⊕' | '¬')) && !ch.windows(2).any(|w| w[0].is_ascii_alphanumeric() && w[1].is_ascii_alphanumeric())
        })
        .collect();
    let barred = |t: &Vec<usize>| {
        out.rules.iter().any(|r| {
            t.iter().any(|&g| {
                let g = &out.glyphs[g];
                g.cx() >= r.x0 - 0.5 && g.cx() <= r.x1 + 0.5 && r.w() <= 12.0 * g.size && g.y0 >= r.y1 - 0.8 && g.y0 <= r.y1 + 0.45 * g.size
            }) && {
                let (x0, x1) = t.iter().fold((f32::MAX, f32::MIN), |a, &g| (a.0.min(out.glyphs[g].lx0), a.1.max(out.glyphs[g].lx1)));
                r.x0 >= x0 - 3.0 && r.x1 <= x1 + 3.0
            }
        })
    };
    if !terms.iter().any(barred) {
        return;
    }
    for g in terms.into_iter().flatten() {
        let g = &mut out.glyphs[g];
        g.mono = false;
        g.italic |= g.ch.is_ascii_uppercase();
    }
}

/// Horizontal rules drawn as abutting/overlapping segments (stretched
/// overlines built from extender glyphs, table borders drawn per cell) are
/// one rule.
fn merge_collinear_rules(mut rules: Vec<Rule>) -> Vec<Rule> {
    rules.sort_by(|a, b| a.cy().partial_cmp(&b.cy()).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<Rule> = Vec::with_capacity(rules.len());
    let mut i = 0;
    while i < rules.len() {
        // One horizontal line: consecutive rules within 0.35pt of its centre.
        let mut j = i + 1;
        while j < rules.len() && (rules[j].cy() - rules[i].cy()).abs() <= 0.35 {
            j += 1;
        }
        let mut group: Vec<Rule> = rules[i..j].to_vec();
        group.sort_by(|a, b| a.x0.partial_cmp(&b.x0).unwrap_or(std::cmp::Ordering::Equal));
        let mut merged: Vec<Rule> = Vec::new();
        for r in group {
            if let Some(last) = merged.last_mut() {
                let same_weight = ((last.y1 - last.y0) - (r.y1 - r.y0)).abs() <= 0.5;
                if same_weight && r.x0 <= last.x1 + 0.3 {
                    last.x1 = last.x1.max(r.x1);
                    last.y0 = last.y0.min(r.y0);
                    last.y1 = last.y1.max(r.y1);
                    continue;
                }
            }
            merged.push(r);
        }
        out.extend(merged);
        i = j;
    }
    out
}

/// Mathematical alphanumeric symbols (U+1D400 block) are styled letters:
/// keep the base letter and carry the style in the glyph flags. Double-struck
/// letters keep their own code point (rendered with \mathbb).
fn normalize_math_alnum(g: &mut Glyph) {
    let c = g.ch as u32;
    if !(0x1D400..=0x1D7FF).contains(&c) {
        return;
    }
    // Letter blocks of 52 (A-Z, a-z) in style order.
    const STYLES: &[(u32, bool, bool)] = &[
        (0x1D400, true, false),  // bold
        (0x1D434, false, true),  // italic
        (0x1D468, true, true),   // bold italic
        (0x1D5A0, false, false), // sans-serif
        (0x1D5D4, true, false),  // sans-serif bold
        (0x1D608, false, true),  // sans-serif italic
        (0x1D63C, true, true),   // sans-serif bold italic
        (0x1D670, false, false), // monospace
    ];
    for &(start, bold, italic) in STYLES {
        if (start..start + 52).contains(&c) {
            let k = c - start;
            let base = if k < 26 { b'A' + k as u8 } else { b'a' + (k - 26) as u8 };
            g.ch = base as char;
            g.bold |= bold;
            g.italic = italic;
            return;
        }
    }
    // Bold / sans / monospace digits.
    if (0x1D7CE..=0x1D7FF).contains(&c) {
        let k = (c - 0x1D7CE) % 10;
        g.ch = (b'0' + k as u8) as char;
        g.bold |= c < 0x1D7D8 || (0x1D7EC..0x1D7F6).contains(&c);
    }
}

/// Grey-level page raster: whether a glyph draws anything (an unidentified
/// one), and whether a white one stands on anything but white paper.
struct InkMap {
    gray: Vec<u8>,
    w: usize,
    h: usize,
    scale: f32,
}

impl InkMap {
    /// The box's pixels, as column and row ranges within the raster.
    fn pixels(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let px0 = ((x0 * self.scale).floor().max(0.0) as usize).min(self.w);
        let px1 = ((x1 * self.scale).ceil().max(0.0) as usize).min(self.w);
        let py0 = ((y0 * self.scale).floor().max(0.0) as usize).min(self.h);
        let py1 = ((y1 * self.scale).ceil().max(0.0) as usize).min(self.h);
        (px0..px1, py0..py1)
    }

    fn has_ink(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> bool {
        let (xs, ys) = self.pixels(x0, y0, x1, y1);
        if xs.is_empty() || ys.is_empty() {
            // A zero-area box cannot be judged invisible from pixels.
            return true;
        }
        let mut dark = 0;
        for y in ys {
            for x in xs.clone() {
                if self.gray[y * self.w + x] < 170 {
                    dark += 1;
                    if dark >= 2 {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The box's pixels darker than white paper, and all its pixels.
    fn tinted(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> (usize, usize) {
        let (xs, ys) = self.pixels(x0, y0, x1, y1);
        let total = xs.len() * ys.len();
        let tinted = ys.flat_map(|y| xs.clone().map(move |x| (x, y))).filter(|&(x, y)| self.gray[y * self.w + x] < 240).count();
        (tinted, total)
    }
}

/// The white glyphs (of `white`, indices into `glyphs` in order) set on white
/// paper. Each run of them, a word or a code set in one line, is judged by
/// the quarter em round it, where the render holds none of its own strokes
/// (it shows them as paper): a fill or a tint behind white text runs on past
/// it, a light watermark crossing a hidden code does not, nor does white
/// paper. Over the corpus's white runs that margin is 98% darker than paper
/// behind the Edexcel Further CP1 mark scheme's header row and 79% or more
/// round the covers' paper codes, at most 62% round m3_centre_of_mass's
/// hidden codes ("FM2-Q"), and 0 round mp1_t's ratings. (Judged glyph by
/// glyph, one letter of a code can lie on a stroke of the watermark.)
fn white_on_paper(glyphs: &[Glyph], white: &[usize], ink: &InkMap) -> Vec<usize> {
    let mut out = Vec::new();
    let mut k = 0;
    while k < white.len() {
        let mut j = k + 1;
        while j < white.len() && white[j] == white[j - 1] + 1 && {
            let (a, b) = (&glyphs[white[j - 1]], &glyphs[white[j]]);
            let s = a.size.max(b.size).max(1.0);
            (a.oy - b.oy).abs() < 0.3 * s && b.x0 >= a.x0 - 0.5 * s && b.x0 - a.x1 < s
        } {
            j += 1;
        }
        let run = &white[k..j];
        let (x0, y0, x1, y1) = run.iter().map(|&i| &glyphs[i]).fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, g| (b.0.min(g.x0), b.1.min(g.y0), b.2.max(g.x1), b.3.max(g.y1)));
        let pad = 0.25 * run.iter().map(|&i| glyphs[i].size).fold(1.0, f32::max);
        let (inner, inner_total) = ink.tinted(x0, y0, x1, y1);
        let (outer, outer_total) = ink.tinted(x0 - pad, y0 - pad, x1 + pad, y1 + pad);
        // (A run whose margin no pixel can judge is kept.)
        let ring = outer_total.saturating_sub(inner_total);
        if ring > 0 && (outer.saturating_sub(inner) as f32) < 0.7 * ring as f32 {
            out.extend_from_slice(run);
        }
        k = j;
    }
    out
}

fn render_ink(page: &PdfPage) -> Option<InkMap> {
    let scale = 2.0;
    let bitmap = page.render_with_config(&PdfRenderConfig::new().scale_page_by_factor(scale)).ok()?;
    let w = bitmap.width() as usize;
    let h = bitmap.height() as usize;
    let rgba = bitmap.as_rgba_bytes();
    if rgba.len() < w * h * 4 {
        return None;
    }
    let gray: Vec<u8> = rgba.chunks_exact(4).map(|p| ((p[0] as u32 + p[1] as u32 + p[2] as u32) / 3) as u8).collect();
    Some(InkMap { gray, w, h, scale })
}

/// The gaps between the groups of a long number, thinner than any space
/// between words ("2 869 673", set 0.12 em apart): its digits stand edge to
/// edge but for one gap before each last three.
fn digit_group_spaces(glyphs: &[Glyph]) -> Vec<[f32; 3]> {
    let gap = |a: &Glyph, b: &Glyph| (b.lx0 - a.lx1) / a.size.max(1.0);
    let goes_on = |a: &Glyph, b: &Glyph| b.ch.is_ascii_digit() && (a.oy - b.oy).abs() < 0.5 && (a.size - b.size).abs() < 0.5 && (-0.1..0.4).contains(&gap(a, b));
    let mut out = Vec::new();
    let digits: Vec<&Glyph> = glyphs.iter().filter(|g| !is_space_char(g.ch)).collect();
    for number in digits.chunk_by(|a, b| a.ch.is_ascii_digit() && goes_on(a, b)).filter(|n| n.len() >= 4) {
        let cuts: Vec<usize> = (1..number.len()).filter(|&i| gap(number[i - 1], number[i]) >= 0.05).collect();
        let grouped = !cuts.is_empty() && cuts.iter().rev().enumerate().all(|(k, &i)| number.len() - i == 3 * (k + 1)) && cuts[0] <= 3;
        let abut = (1..number.len()).all(|i| cuts.contains(&i) || gap(number[i - 1], number[i]) <= 0.035);
        // (A point drawn after its digits stands in such a gap.)
        let empty = |i: usize| !glyphs.iter().any(|g| !is_space_char(g.ch) && (g.oy - number[i].oy).abs() < 0.5 * g.size.max(1.0) && g.cx() > number[i - 1].lx1 && g.cx() < number[i].lx0);
        if grouped && abut && cuts.iter().all(|&i| empty(i)) {
            out.extend(cuts.iter().map(|&i| [number[i].oy, number[i - 1].lx1, number[i].lx0]));
        }
    }
    out
}

/// A question's number inside a sentence, each of its two digits in a box of
/// its own ("Answer 1 1 and either 1 2 or 1 3 .", WJEC English Literature),
/// is one number: its digits are set side by side where the boxes meet.
/// (At the start of a line such a pair is a heading: `head_token` reads it.)
fn join_boxed_pairs(pg: &mut PageGlyphs) {
    // The upright sides of small boxes, as `[x, y0, y1]`.
    let mut sides: Vec<[f32; 3]> = Vec::new();
    for p in &pg.paths {
        if p.x1 - p.x0 <= 1.5 && (8.0..=26.0).contains(&(p.y1 - p.y0)) {
            sides.push([0.5 * (p.x0 + p.x1), p.y0, p.y1]);
        }
        for r in axis_rectangles(&p.pts).into_iter().filter(|r| p.stroked && (8.0..=60.0).contains(&(r[2] - r[0])) && (8.0..=26.0).contains(&(r[3] - r[1]))) {
            sides.extend([[r[0], r[1], r[3]], [r[2], r[1], r[3]]]);
        }
    }
    if sides.len() < 3 {
        return;
    }
    let digits: Vec<usize> = (0..pg.glyphs.len()).filter(|&i| pg.glyphs[i].ch.is_ascii_digit()).collect();
    let mut joined: Vec<(usize, usize, f32)> = Vec::new();
    for &a in &digits {
        let g = &pg.glyphs[a];
        let s = g.size.max(4.0);
        let level = |o: &Glyph| (o.oy - g.oy).abs() < 0.5 && (o.size - g.size).abs() < 0.5;
        let near = |o: &Glyph| !is_space_char(o.ch) && level(o);
        let Some(b) = (0..pg.glyphs.len()).filter(|&i| i != a && near(&pg.glyphs[i]) && pg.glyphs[i].x0 >= g.x1).min_by(|&i, &j| pg.glyphs[i].x0.total_cmp(&pg.glyphs[j].x0)) else { continue };
        let h = &pg.glyphs[b];
        if !h.ch.is_ascii_digit() || !(0.5 * s..=3.0 * s).contains(&(h.x0 - g.x1)) || !pg.glyphs.iter().any(|o| near(o) && o.x1 <= g.x0) {
            continue;
        }
        let round = |from: f32, to: f32| sides.iter().find(|v| v[0] > from && v[0] < to && v[1] <= g.y0 + 1.0 && v[2] >= g.y1 - 1.0 && v[2] - v[1] <= 2.4 * s).copied();
        let (Some(l), Some(m), Some(r)) = (round(g.x0 - 1.6 * s, g.x0), round(g.x1, h.x0), round(h.x1, h.x1 + 1.6 * s)) else { continue };
        // (A table has more cells beside these, or over and under them.)
        let same = |v: &[f32; 3]| (v[1] - m[1]).abs() <= 1.5 && (v[2] - m[2]).abs() <= 1.5;
        let more = sides.iter().any(|v| same(v) && (v[0] < l[0] - 1.5 && v[0] > l[0] - 2.2 * (m[0] - l[0]) || v[0] > r[0] + 1.5 && v[0] < r[0] + 2.2 * (r[0] - m[0])) || (v[0] - m[0]).abs() <= 1.5 && !same(v) && ((v[1] - m[2]).abs() <= 2.5 || (v[2] - m[1]).abs() <= 2.5));
        if same(&l) && same(&r) && !more {
            joined.push((a, b, m[0]));
        }
    }
    for (a, b, x) in joined {
        let (oy, from, to) = (pg.glyphs[a].oy, pg.glyphs[a].x1, pg.glyphs[b].x0);
        for (i, dx) in [(a, x - pg.glyphs[a].lx1), (b, x - pg.glyphs[b].lx0)] {
            let g = &mut pg.glyphs[i];
            (g.x0, g.x1, g.lx0, g.lx1, g.ox) = (g.x0 + dx, g.x1 + dx, g.lx0 + dx, g.lx1 + dx, g.ox + dx);
        }
        let between = |g: &Glyph| is_space_char(g.ch) && (g.oy - oy).abs() < 0.5 && g.cx() > from && g.cx() < to;
        for g in pg.glyphs.iter_mut().filter(|g| between(g)) {
            // (No glyph is taken away: other glyphs are known by their place.)
            (g.x0, g.x1, g.lx0, g.lx1, g.ox) = (x, x, x, x, x);
            g.ch = '\u{200b}';
        }
        let apart = |v: &[f32; 3]| (v[0] - oy).abs() >= 0.5 || v[2] <= from + 0.5 || v[1] >= to - 0.5;
        pg.spaces.retain(apart);
        pg.generated_spaces.retain(apart);
    }
}

/// Collect real space glyphs as word-break evidence (sorted by baseline).
pub fn finalize_spaces(pg: &mut PageGlyphs) {
    // Word spaces only: a hair, thin or zero-width space is a kern ("f′").
    pg.spaces = pg
        .glyphs
        .iter()
        .filter(|g| is_space_char(g.ch) && !matches!(g.ch, '\u{2009}' | '\u{200a}' | '\u{200b}'))
        .map(|g| [g.oy, g.lx0.min(g.x0), g.lx1.max(g.x1)])
        .collect();
    pg.spaces.extend(digit_group_spaces(&pg.glyphs));
    pg.thin_spaces = pg.glyphs.iter().filter(|g| g.ch == '\u{2009}').map(|g| [g.oy, g.lx0.min(g.x0), g.lx1.max(g.x1)]).collect();
    // A generated space spans from one glyph to the next in stream order:
    // with glyphs drawn inside that span ("(4 + 10e)" set as "(4", "10",
    // "+", "e"), it is no gap at all.
    let glyphs = &pg.glyphs;
    pg.generated_spaces.retain(|s| {
        !glyphs.iter().any(|g| !is_space_char(g.ch) && (g.oy - s[0]).abs() < 0.3 * g.size.max(1.0) && g.cx() > s[1] + 0.5 && g.cx() < s[2] - 0.5)
    });
    pg.generated_spaces.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    pg.spaces.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    pg.thin_spaces.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
}

/// True when a real space glyph sits between `x_left` and `x_right` on
/// (about) the given baseline.
fn space_glyph_between(pg: &PageGlyphs, x_left: f32, x_right: f32, base: f32, size: f32) -> bool {
    space_between(&pg.spaces, x_left, x_right, base, size)
}

/// True when the text layer generated a word break between `x_left` and
/// `x_right` on (about) the given baseline.
fn generated_space_between(pg: &PageGlyphs, x_left: f32, x_right: f32, base: f32, size: f32) -> bool {
    space_between(&pg.generated_spaces, x_left, x_right, base, size)
}

fn space_between(spaces: &[[f32; 3]], x_left: f32, x_right: f32, base: f32, size: f32) -> bool {
    let tol = 0.3 * size.max(1.0);
    let start = spaces.partition_point(|s| s[0] < base - tol);
    for s in &spaces[start..] {
        if s[0] > base + tol {
            break;
        }
        let mid = (s[1] + s[2]) * 0.5;
        if mid >= x_left - 0.5 && mid <= x_right + 0.5 {
            return true;
        }
    }
    false
}

// ── Font encoding catalog ───────────────────────────────────────────────────
//
// Simple fonts embedded without a ToUnicode map expose raw codes through the
// text layer (MathType's SymbolMT subsets use codes 0x16–0x1F). Their
// identity is recorded in the font dictionary itself: `/Encoding
// /Differences` names each code's glyph and `/Widths` its advance. The
// catalog is read once per import with lopdf (already a dependency through
// pdf-extract); no glyph identity is ever guessed from context.

/// Glyph names of control-range codes (0x00–0x1F) shown with simple fonts
/// that define them through `/Encoding /Differences`, per
/// (base font, code) in content-stream order, with the advance width the
/// resource's `/Widths` declares for that code.
#[derive(Debug, Clone, Default)]
pub struct PageFontCatalog {
    pub control_glyphs: std::collections::HashMap<(String, u32), Vec<(String, f32)>>,
    /// Glyph ids shown with CID TrueType fonts that neither the ToUnicode
    /// map nor the embedded `cmap` names, per base font: the text layer
    /// reports such a glyph's id as its Unicode value ("í" for Times New
    /// Roman's minus, glyph 237). With the width `/W` states for it, when
    /// that is evidence (subsets of one family share the base name in the
    /// text layer; two that state different widths give none).
    pub unnamed_glyph_ids: std::collections::HashMap<String, std::collections::HashMap<u32, Option<f32>>>,
    /// Values another font of the base family can give a glyph on the page
    /// (a simple font's codes, ToUnicode destinations), with that glyph's
    /// width (NaN when unknown): an id reported as one of them is only told
    /// apart by the advance it is set with.
    pub producible: std::collections::HashMap<String, std::collections::HashMap<u32, Vec<f32>>>,
    /// Base families with a font whose values cannot be known (a CID font
    /// with its own `cmap`, or not TrueType/Identity).
    pub uncertain: std::collections::HashSet<String>,
    /// Base names of the fonts whose private-use codes are Monotype Symbol's
    /// (true), whatever the font is called, or are not (false).
    pub symbol_order: std::collections::HashMap<String, bool>,
}

/// Read every page's control-glyph catalog by walking its content stream
/// (and nested form XObjects). Returns an empty vector when the document
/// cannot be parsed; resolution then simply does not apply.
pub fn font_catalog(path: &std::path::Path) -> Vec<PageFontCatalog> {
    // (An AES-encrypted paper is decrypted as it is read: see pdf_decrypt.)
    let Some(doc) = crate::pdf_decrypt::load(path) else { return Vec::new() };
    let mut out = Vec::new();
    // (A font is read once per document, not once per page.)
    let mut cid_fonts = std::collections::HashMap::new();
    for (_, page_id) in doc.get_pages() {
        let mut cat = PageFontCatalog::default();
        let res = page_resources(&doc, page_id);
        let content = doc.get_page_content(page_id).ok().and_then(|data| pdf_extract::content::Content::decode(&without_inline_images(&data)).ok());
        if let (Some(res), Some(content)) = (res, content) {
            let mut state = StreamState { cid_fonts: std::mem::take(&mut cid_fonts), ..Default::default() };
            walk_content(&doc, &content.operations, res, &mut state, &mut cat, 0);
            cid_fonts = state.cid_fonts;
        }
        out.push(cat);
    }
    out
}

/// A content stream without the images written into it ("BI … ID … EI"): the
/// parser stops at the first one's data, and every code after it went
/// unnamed (CIE's older papers draw each fraction bar as such an image).
fn without_inline_images(data: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    let white = |k: usize| data.get(k).is_none_or(|b| matches!(b, 0 | b'\t' | b'\n' | 0x0C | b'\r' | b' '));
    let token = |k: usize, t: &[u8]| data[k..].starts_with(t) && white(k + t.len()) && (k == 0 || white(k - 1));
    let mut out: Vec<u8> = Vec::new();
    let mut kept = 0;
    let mut k = 0;
    while k < data.len() {
        match data[k] {
            // (A string may spell anything.)
            b'(' => {
                let mut depth = 0usize;
                while k < data.len() {
                    match data[k] {
                        b'\\' => k += 1,
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    k += 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            b'B' if token(k, b"BI") => {
                let Some(start) = (k + 2..data.len()).find(|&j| data[j] == b'I' && token(j, b"ID")) else { break };
                // (Its end is a token of its own that readable operators follow:
                // the data can hold those two letters.)
                let readable = |j: usize| data[j..data.len().min(j + 12)].iter().all(|b| matches!(b, b'\t' | b'\n' | b'\r' | 0x20..=0x7E));
                let Some(end) = (start + 3..data.len()).find(|&j| data[j] == b'E' && token(j, b"EI") && readable(j)) else { break };
                out.extend_from_slice(&data[kept..k]);
                k = end + 2;
                kept = k;
            }
            _ => k += 1,
        }
    }
    if kept == 0 {
        return std::borrow::Cow::Borrowed(data);
    }
    out.extend_from_slice(&data[kept..]);
    std::borrow::Cow::Owned(out)
}

fn page_resources(doc: &pdf_extract::Document, page_id: pdf_extract::ObjectId) -> Option<&pdf_extract::Dictionary> {
    let mut node = doc.get_dictionary(page_id).ok();
    for _ in 0..16 {
        let d = node?;
        if let Ok(res) = d.get(b"Resources") {
            if let Ok((_, res)) = doc.dereference(res) {
                if let Ok(res) = res.as_dict() {
                    return Some(res);
                }
            }
        }
        node = d.get(b"Parent").ok().and_then(|p| p.as_reference().ok()).and_then(|id| doc.get_dictionary(id).ok());
    }
    None
}

/// Current simple font: base name, differences, first char, widths.
#[derive(Debug, Clone, Default)]
struct StreamFont {
    base: String,
    simple: bool,
    first_char: u32,
    widths: Vec<f32>,
    differences: std::collections::HashMap<u32, String>,
    /// A CID TrueType font with Identity encoding and glyph map.
    cid: Option<std::rc::Rc<CidFont>>,
}

#[derive(Debug, Default)]
struct CidFont {
    /// CIDs the ToUnicode map names, and the value it gives each.
    named: std::collections::HashSet<u32>,
    named_values: Vec<(u32, u32)>,
    widths: std::collections::HashMap<u32, f32>,
    /// The embedded font program carries a `cmap` table.
    has_cmap: bool,
    /// Every glyph the ToUnicode map names agrees with the original font's
    /// glyph order we know (see [`original_glyph`]): its ids are that order.
    order_confirmed: bool,
    default_width: f32,
    /// Whether the private-use codes the ToUnicode map gives its glyphs are
    /// Monotype Symbol's, glyph by glyph; none when it gives no such code.
    symbol_order: Option<bool>,
}

#[derive(Debug, Clone, Default)]
struct StreamState {
    font: Option<StreamFont>,
    stack: Vec<Option<StreamFont>>,
    cid_fonts: std::collections::HashMap<pdf_extract::ObjectId, std::rc::Rc<CidFont>>,
}

fn stream_bytes(doc: &pdf_extract::Document, o: &pdf_extract::Object) -> Option<Vec<u8>> {
    let (_, o) = doc.dereference(o).ok()?;
    let s = o.as_stream().ok()?;
    Some(s.decompressed_content().unwrap_or_else(|_| s.content.clone()))
}

/// Source codes and destination values of a ToUnicode CMap (bfchar and
/// bfrange entries).
fn to_unicode_entries(cmap: &[u8]) -> Vec<(u32, u32)> {
    // Hex strings may be written back to back ("<0044><0061>").
    static TOKEN_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"<[0-9A-Fa-f\s]*>|\[|\]|beginbfchar|endbfchar|beginbfrange|endbfrange").unwrap());
    let text = String::from_utf8_lossy(cmap);
    let toks: Vec<&str> = TOKEN_RE.find_iter(&text).map(|m| m.as_str()).collect();
    let digits = |s: &str| s.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>();
    let hex = |s: &str| Some(digits(s)).filter(|h| !h.is_empty() && h.len() <= 8).and_then(|h| u32::from_str_radix(&h, 16).ok());
    // The first character of a UTF-16BE destination, and whether it is the
    // whole destination (a range then counts up from it).
    let dest = |s: &str| {
        let h = digits(s);
        let units: Vec<u32> = (0..h.len() / 4).filter_map(|i| u32::from_str_radix(&h[i * 4..i * 4 + 4], 16).ok()).collect();
        match units.as_slice() {
            [hi, lo, rest @ ..] if (0xD800..0xDC00).contains(hi) && (0xDC00..0xE000).contains(lo) => Some((0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00), rest.is_empty())),
            [u, rest @ ..] if !(0xD800..0xE000).contains(u) => Some((*u, rest.is_empty())),
            _ => None,
        }
    };
    let is_hex = |t: &str| t.starts_with('<');
    let mut out = Vec::new();
    let mut mode = "";
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        if matches!(t, "beginbfchar" | "beginbfrange" | "endbfchar" | "endbfrange") {
            mode = t;
            i += 1;
            continue;
        }
        match mode {
            "beginbfchar" if i + 1 < toks.len() && is_hex(t) && is_hex(toks[i + 1]) => {
                if let (Some(s), Some((d, _))) = (hex(t), dest(toks[i + 1])) {
                    out.push((s, d));
                }
                i += 2;
            }
            "beginbfrange" if i + 2 < toks.len() && is_hex(t) && is_hex(toks[i + 1]) => {
                let (lo, hi) = (hex(t), hex(toks[i + 1]));
                if toks[i + 2] == "[" {
                    let mut k = i + 3;
                    let mut code = lo.unwrap_or(0);
                    while k < toks.len() && toks[k] != "]" {
                        if let (Some(_), Some((d, _))) = (lo, dest(toks[k])) {
                            out.push((code, d));
                        }
                        code += 1;
                        k += 1;
                    }
                    i = k + 1;
                } else {
                    if let (Some(lo), Some(hi), Some((d, single))) = (lo, hi, dest(toks[i + 2])) {
                        for (n, code) in (lo..=hi.min(lo + 0xFFFF)).enumerate() {
                            out.push((code, if single { d + n as u32 } else { d }));
                        }
                    }
                    i += 3;
                }
            }
            _ => i += 1,
        }
    }
    out
}

/// The CID side of a Type0 font when it is TrueType with Identity encoding
/// and glyph map (each CID is the original font's glyph id).
fn cid_font(doc: &pdf_extract::Document, font: &pdf_extract::Dictionary) -> Option<CidFont> {
    if font.get(b"Encoding").ok().and_then(|e| e.as_name().ok()) != Some(b"Identity-H".as_slice()) {
        return None;
    }
    let desc = font.get(b"DescendantFonts").ok().and_then(|d| doc.dereference(d).ok()).and_then(|(_, d)| d.as_array().ok())?.first()?;
    let (_, desc) = doc.dereference(desc).ok()?;
    let desc = desc.as_dict().ok()?;
    let subtype = desc.get(b"Subtype").ok().and_then(|s| s.as_name().ok());
    let compact = subtype == Some(b"CIDFontType0".as_slice());
    if !compact && subtype != Some(b"CIDFontType2".as_slice()) {
        return None;
    }
    if let Ok(map) = desc.get(b"CIDToGIDMap") {
        if map.as_name().ok() != Some(b"Identity".as_slice()) {
            return None;
        }
    }
    let base = font_name(font);
    let mut cf = CidFont { order_confirmed: true, ..Default::default() };
    let num = |o: &pdf_extract::Object| doc.dereference(o).ok().and_then(|(_, o)| o.as_float().ok().or_else(|| o.as_i64().ok().map(|v| v as f32)));
    // (A glyph the list leaves out has the default width, 1000 unless stated.)
    cf.default_width = desc.get(b"DW").ok().and_then(num).unwrap_or(1000.0);
    if let Some(w) = desc.get(b"W").ok().and_then(|w| doc.dereference(w).ok()).and_then(|(_, w)| w.as_array().ok()) {
        let mut i = 0;
        while i + 1 < w.len() {
            let Some(c0) = num(&w[i]) else { break };
            if let Ok((_, arr)) = doc.dereference(&w[i + 1]) {
                if let Ok(arr) = arr.as_array() {
                    for (k, v) in arr.iter().enumerate() {
                        if let Some(v) = num(v) {
                            cf.widths.insert(c0 as u32 + k as u32, v);
                        }
                    }
                    i += 2;
                    continue;
                }
            }
            let (Some(c1), Some(v)) = (num(&w[i + 1]), w.get(i + 2).and_then(num)) else { break };
            for c in c0 as u32..=(c1 as u32).min(c0 as u32 + 0xFFFF) {
                cf.widths.insert(c, v);
            }
            i += 3;
        }
    }
    // A known font converted to CFF keeps its glyph ids as its CIDs when
    // every width stated for them is that glyph's (Euclid Symbol's "<" and
    // ">", Edexcel C4 Jan 2011). Another one's ids say nothing, and are no
    // characters either: 754 of a Batang on that paper's last page read as
    // "˲".
    if compact && (cf.widths.is_empty() || !cf.widths.iter().all(|(cid, w)| original_glyph(&base, *cid, *w).is_some())) {
        let system = desc.get(b"CIDSystemInfo").ok().and_then(|s| doc.dereference(s).ok()).and_then(|(_, s)| s.as_dict().ok());
        if system.and_then(|s| s.get(b"Ordering").ok()).and_then(|o| o.as_str().ok()) != Some(b"Identity".as_slice()) {
            return None;
        }
        cf.order_confirmed = false;
    }
    // A TrueType table directory naming "cmap".
    let fd = desc.get(b"FontDescriptor").ok().and_then(|d| doc.dereference(d).ok()).and_then(|(_, d)| d.as_dict().ok());
    if let Some(prog) = fd.and_then(|fd| fd.get(b"FontFile2").ok()).and_then(|f| stream_bytes(doc, f)) {
        let n = prog.get(4..6).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize).unwrap_or(0);
        cf.has_cmap = (0..n).any(|i| prog.get(12 + 16 * i..16 + 16 * i) == Some(b"cmap".as_slice()));
    }
    if let Some(cmap) = font.get(b"ToUnicode").ok().and_then(|t| stream_bytes(doc, t)) {
        for (code, value) in to_unicode_entries(&cmap) {
            cf.named.insert(code);
            cf.named_values.push((code, value));
            if original_char(&base, code).is_some_and(|c| c as u32 != value) {
                cf.order_confirmed = false;
            }
        }
        let symbols: Vec<bool> = cf.named_values.iter().filter(|(_, v)| (0xF020..=0xF0FF).contains(v)).map(|(cid, v)| symbol_code(*cid) == Some(v - 0xF000)).collect();
        // (Two that agree are enough where the font says what family it is of.)
        let symbol = fd.and_then(|fd| fd.get(b"FontFamily").ok()).and_then(|f| doc.dereference(f).ok()).and_then(|(_, f)| f.as_str().ok()).is_some_and(|f| f.eq_ignore_ascii_case(b"Symbol"));
        cf.symbol_order = (!symbols.is_empty()).then(|| (symbols.len() >= 3 || symbol) && symbols.iter().all(|s| *s));
    }
    Some(cf)
}

/// A composite font's name: its CFF glyphs' with the encoding's after it
/// ("EuclidSymbol-Identity-H"), which the text layer leaves off.
fn font_name(font: &pdf_extract::Dictionary) -> String {
    let name = font.get(b"BaseFont").ok().and_then(|b| b.as_name().ok()).map(|b| strip_subset(&String::from_utf8_lossy(b))).unwrap_or_default();
    ["-Identity-H", "-Identity-V"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(&name).to_string()
}

fn font_from_resources(doc: &pdf_extract::Document, res: &pdf_extract::Dictionary, name: &[u8], cid_fonts: &mut std::collections::HashMap<pdf_extract::ObjectId, std::rc::Rc<CidFont>>) -> Option<StreamFont> {
    let fonts = res.get(b"Font").ok()?;
    let (_, fonts) = doc.dereference(fonts).ok()?;
    let fonts = fonts.as_dict().ok()?;
    let f = fonts.get(name).ok()?;
    let (font_id, f) = doc.dereference(f).ok()?;
    let font = f.as_dict().ok()?;
    let subtype = font.get(b"Subtype").ok().and_then(|s| s.as_name().ok()).unwrap_or(b"");
    let base = font_name(font);
    let simple = subtype != b"Type0";
    let cid = if simple {
        None
    } else if let Some(cf) = font_id.and_then(|id| cid_fonts.get(&id)) {
        Some(cf.clone())
    } else {
        let cf = cid_font(doc, font).map(std::rc::Rc::new);
        if let (Some(id), Some(cf)) = (font_id, cf.as_ref()) {
            cid_fonts.insert(id, cf.clone());
        }
        cf
    };
    let first_char = font.get(b"FirstChar").ok().and_then(|o| o.as_i64().ok()).unwrap_or(0).max(0) as u32;
    let mut widths = Vec::new();
    if let Ok(w) = font.get(b"Widths") {
        if let Ok((_, w)) = doc.dereference(w) {
            if let Ok(arr) = w.as_array() {
                for o in arr {
                    let o = doc.dereference(o).map(|(_, o)| o).unwrap_or(o);
                    widths.push(o.as_float().or_else(|_| o.as_i64().map(|v| v as f32)).unwrap_or(0.0));
                }
            }
        }
    }
    let mut differences = std::collections::HashMap::new();
    if let Ok(enc) = font.get(b"Encoding") {
        if let Ok((_, enc)) = doc.dereference(enc) {
            if let Ok(ed) = enc.as_dict() {
                if let Ok(diffs) = ed.get(b"Differences") {
                    if let Ok((_, diffs)) = doc.dereference(diffs) {
                        if let Ok(arr) = diffs.as_array() {
                            let mut code: u32 = 0;
                            for o in arr {
                                if let Ok(n) = o.as_i64() {
                                    code = n.max(0) as u32;
                                } else if let Ok(name) = o.as_name() {
                                    differences.insert(code, String::from_utf8_lossy(name).to_string());
                                    code += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Some(StreamFont { base, simple, first_char, widths, differences, cid })
}

fn record_codes(state: &StreamState, bytes: &[u8], cat: &mut PageFontCatalog) {
    let Some(f) = state.font.as_ref() else { return };
    if !f.simple {
        let Some(cf) = f.cid.as_ref().filter(|cf| !cf.has_cmap) else {
            cat.uncertain.insert(f.base.clone());
            return;
        };
        for pair in bytes.chunks_exact(2) {
            let cid = u16::from_be_bytes([pair[0], pair[1]]) as u32;
            if cf.named.contains(&cid) {
                continue;
            }
            // (A width the PDF does not state, or a glyph order the named
            // glyphs contradict, is no evidence.)
            let w = Some(cf.widths.get(&cid).copied().unwrap_or(cf.default_width)).filter(|_| cf.order_confirmed && !cf.widths.is_empty());
            let ids = cat.unnamed_glyph_ids.entry(f.base.clone()).or_default();
            match ids.get(&cid) {
                Some(seen) if *seen != w => {
                    ids.insert(cid, None);
                }
                Some(_) => {}
                None => {
                    ids.insert(cid, w);
                }
            }
        }
        return;
    }
    // A simple font gives its code (Latin-1 / WinAnsi) or a named glyph's value.
    let values = cat.producible.entry(f.base.clone()).or_default();
    for &b in bytes {
        let w = (b as u32).checked_sub(f.first_char).and_then(|i| f.widths.get(i as usize)).copied().unwrap_or(f32::NAN);
        let ws = values.entry(winansi(b)).or_default();
        if !ws.contains(&w) {
            ws.push(w);
        }
    }
    for &b in bytes {
        let code = b as u32;
        if code >= 0x20 {
            continue;
        }
        let name = f.differences.get(&code).cloned().unwrap_or_default();
        let w = code.checked_sub(f.first_char).and_then(|i| f.widths.get(i as usize)).copied().unwrap_or(-1.0);
        cat.control_glyphs.entry((f.base.clone(), code)).or_default().push((name, w));
    }
}

fn walk_content(
    doc: &pdf_extract::Document,
    ops: &[pdf_extract::content::Operation],
    res: &pdf_extract::Dictionary,
    state: &mut StreamState,
    cat: &mut PageFontCatalog,
    depth: usize,
) {
    if depth > 8 {
        return;
    }
    for op in ops {
        match op.operator.as_str() {
            "q" => state.stack.push(state.font.clone()),
            "Q" => {
                if let Some(f) = state.stack.pop() {
                    state.font = f;
                }
            }
            "Tf" => {
                if let Some(name) = op.operands.first().and_then(|o| o.as_name().ok()) {
                    state.font = font_from_resources(doc, res, name, &mut state.cid_fonts);
                    if let Some(f) = state.font.as_ref() {
                        if let Some(cf) = f.cid.as_ref() {
                            if let Some(ordered) = cf.symbol_order {
                                let all = cat.symbol_order.entry(f.base.clone()).or_insert(true);
                                *all = *all && ordered;
                            }
                            let values = cat.producible.entry(f.base.clone()).or_default();
                            for (cid, v) in &cf.named_values {
                                values.entry(*v).or_default().push(cf.widths.get(cid).copied().unwrap_or(f32::NAN));
                            }
                        }
                    }
                }
            }
            "Tj" | "'" => {
                if let Some(bytes) = op.operands.last().and_then(|o| o.as_str().ok()) {
                    record_codes(state, bytes, cat);
                }
            }
            "\"" => {
                if let Some(bytes) = op.operands.get(2).and_then(|o| o.as_str().ok()) {
                    record_codes(state, bytes, cat);
                }
            }
            "TJ" => {
                if let Some(arr) = op.operands.first().and_then(|o| o.as_array().ok()) {
                    for el in arr {
                        if let Ok(bytes) = el.as_str() {
                            record_codes(state, bytes, cat);
                        }
                    }
                }
            }
            "Do" => {
                let Some(name) = op.operands.first().and_then(|o| o.as_name().ok()) else { continue };
                let Some(xo) = res.get(b"XObject").ok().and_then(|x| doc.dereference(x).ok()).and_then(|(_, x)| x.as_dict().ok()) else { continue };
                let Some((_, obj)) = xo.get(name).ok().and_then(|o| doc.dereference(o).ok()) else { continue };
                let Ok(stream) = obj.as_stream() else { continue };
                if stream.dict.get(b"Subtype").ok().and_then(|s| s.as_name().ok()) != Some(b"Form".as_slice()) {
                    continue;
                }
                let form_res = stream
                    .dict
                    .get(b"Resources")
                    .ok()
                    .and_then(|r| doc.dereference(r).ok())
                    .and_then(|(_, r)| r.as_dict().ok())
                    .unwrap_or(res);
                let data = stream.decompressed_content().unwrap_or_else(|_| stream.content.clone());
                if let Ok(content) = pdf_extract::content::Content::decode(&without_inline_images(&data)) {
                    let saved = state.font.clone();
                    walk_content(doc, &content.operations, form_res, state, cat, depth + 1);
                    state.font = saved;
                }
            }
            _ => {}
        }
    }
}

/// Resolve control-range codes (MathType SymbolMT subsets use 0x16–0x1F)
/// by aligning each (font, code) occurrence in text-layer order with the
/// same occurrence in content-stream order; applied only when the counts
/// agree exactly, so a misalignment can never assign a wrong glyph.
fn resolve_control_codes(glyphs: &mut [Glyph], cat: &PageFontCatalog) {
    let mut totals: std::collections::HashMap<(String, u32), usize> = std::collections::HashMap::new();
    for g in glyphs.iter() {
        if g.raw < 0x20 {
            *totals.entry((g.font.clone(), g.raw)).or_default() += 1;
        }
    }
    let mut seen: std::collections::HashMap<(String, u32), usize> = std::collections::HashMap::new();
    for g in glyphs.iter_mut() {
        if g.raw >= 0x20 {
            continue;
        }
        let key = (g.font.clone(), g.raw);
        let k = {
            let e = seen.entry(key.clone()).or_default();
            *e += 1;
            *e - 1
        };
        if g.ch != UNKNOWN_GLYPH {
            continue;
        }
        let Some(list) = cat.control_glyphs.get(&key) else {
            // (The text layer's mark for a hyphen that breaks a word at the
            // end of its line: no font on the page shows such a code.)
            let (w, h) = ((g.x1 - g.x0) / g.size.max(0.1), (g.y1 - g.y0) / g.size.max(0.1));
            if g.raw == 0x02 && h <= 0.15 && (0.15..=0.45).contains(&w) && g.oy - g.y0 > 0.15 * g.size {
                g.ch = '-';
            }
            continue;
        };
        // One name for every occurrence: unambiguous regardless of order.
        // Otherwise the occurrence counts must agree for positional pairing.
        let uniform = list.iter().all(|(n, _)| *n == list[0].0);
        // (Or one of the names has the glyph's own advance: two subsets of a
        // face give the code to "ﬁ" and to a minus, Edexcel Chemistry Jun 2025.)
        let advance = (g.lx1 - g.lx0) / g.size.max(0.1) * 1000.0;
        let mut fits = list.iter().filter(|(_, w)| *w > 0.0 && (*w - advance).abs() <= 12.0);
        let fit = fits.next().filter(|f| fits.all(|o| o.0 == f.0));
        let (name, w) = if uniform {
            &list[0]
        } else if list.len() == totals.get(&key).copied().unwrap_or(0) {
            &list[k]
        } else if let Some(fit) = fit {
            fit
        } else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        if let Some(c) = glyph_name_to_char(name, &g.font, if *w >= 0.0 { *w } else { -1.0 }) {
            g.ch = c;
        }
    }
}

/// Glyphs of CID TrueType fonts that nothing names: the text layer reports
/// the glyph id, which is never the character ("í" is glyph 237, Times New
/// Roman's minus). Resolved through the original font's glyph order when
/// the width the PDF declares for it is that glyph's advance; otherwise the
/// glyph is unknown.
/// Glyphs the text layer reports by their id (a CID font nothing names
/// them in) are never the character the id spells: resolved through the
/// original font's glyph order when the source establishes it (a stated
/// width that is that glyph's advance, and no other font of the family on
/// the page that could give the value), otherwise unknown.
fn resolve_glyph_ids(glyphs: &mut [Glyph], cat: &PageFontCatalog) {
    for g in glyphs.iter_mut() {
        // (WJEC's "CIDFont+F1": Symbol under a name that does not say so. Its
        // brackets and θ are set stretched or aslant, their advance no help.)
        if g.ch == UNKNOWN_GLYPH && (0xF020..=0xF0FF).contains(&g.raw) && cat.symbol_order.get(&g.font) == Some(&true) {
            g.ch = adobe_symbol((g.raw - 0xF000) as u8).unwrap_or(UNKNOWN_GLYPH);
            continue;
        }
        let Some(&width) = cat.unnamed_glyph_ids.get(&g.font).and_then(|m| m.get(&g.raw)) else { continue };
        let resolved = width.and_then(|w| original_glyph(&g.font, g.raw, w)).unwrap_or(UNKNOWN_GLYPH);
        if cat.uncertain.contains(&g.font) {
            g.ch = UNKNOWN_GLYPH;
            continue;
        }
        let Some(others) = cat.producible.get(&g.font).and_then(|v| v.get(&g.raw)) else {
            g.ch = resolved;
            continue;
        };
        // Another font of the family gives this value too: the glyph's
        // advance tells which one set it, when it fits one only.
        let advance = (g.lx1 - g.lx0).abs() / g.size.max(0.1) * 1000.0;
        let fits = |w: f32| (advance - w).abs() <= 20.0;
        let as_id = width.is_some_and(fits);
        let as_other = others.iter().any(|w| w.is_nan() || fits(*w));
        g.ch = match (as_id, as_other) {
            (true, false) => resolved,
            (false, true) => g.ch,
            // The advance fits both or, set aslant, neither ("f" is glyph 73
            // and "I" code 73, each 333 units wide: Edexcel GCSE Jun 2018):
            // the letter whose extent is the drawn one.
            _ => match (drawn_as(g, resolved), drawn_as(g, g.ch)) {
                (Some(true), Some(false)) => resolved,
                (Some(false), Some(true)) => g.ch,
                _ => UNKNOWN_GLYPH,
            },
        };
    }
}

/// Whether a Times New Roman glyph's box is the extent `c` is drawn with;
/// none when that is not known.
fn drawn_as(g: &Glyph, c: char) -> Option<bool> {
    if !g.font.to_ascii_lowercase().starts_with("timesnewroman") {
        return None;
    }
    let face = match (font_is_bold(&g.font), font_is_italic_name(&g.font)) {
        (false, false) => 0,
        (false, true) => 1,
        (true, false) => 2,
        (true, true) => 3,
    };
    let ink = TIMES_NEW_ROMAN_INK.iter().find(|e| e.0 == c)?.1[face];
    let em = 1000.0 / g.size.max(0.1);
    let drawn = [(g.x1 - g.x0) * em, (g.oy - g.y0) * em, (g.oy - g.y1) * em];
    Some(drawn.iter().zip(ink).all(|(d, i)| (d - i as f32).abs() <= 22.0))
}

/// The Unicode value of a WinAnsi (Windows-1252) code.
fn winansi(b: u8) -> u32 {
    const HIGH: [u32; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F,
        0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    if (0x80..0xA0).contains(&b) { HIGH[(b - 0x80) as usize] } else { b as u32 }
}

/// Monotype Symbol (symbol.ttf) orders its glyphs by the Symbol encoding:
/// ids 3..=97 are codes 0x20..=0x7E and ids 98..=191 codes 0xA1..=0xFE (the
/// installed font's own cmap, every glyph).
fn symbol_code(gid: u32) -> Option<u32> {
    match gid {
        3..=97 => Some(gid + 29),
        98..=191 => Some(gid + 63),
        _ => None,
    }
}

/// A glyph id of a known font program → its character and advances.
fn original_entry(font: &str, gid: u32) -> Option<(char, f32)> {
    let lower = font.to_ascii_lowercase();
    if lower.starts_with("timesnewroman") {
        let style = match (font_is_bold(font), font_is_italic_name(font)) {
            (false, false) => 0,
            (false, true) => 1,
            (true, false) => 2,
            (true, true) => 3,
        };
        if gid == 3 {
            return Some((' ', 250.0));
        }
        return TIMES_NEW_ROMAN_GIDS.iter().find(|e| e.0 == gid).map(|e| (e.1, e.2[style]));
    }
    if lower.contains("euclidmathtwo") {
        // MathType's Euclid Math Two as a TrueType subset: established from
        // the rendered glyphs of Edexcel C4 Jan 2006 ("0 ⩽ t ⩽ 2π",
        // "t ⩾ 0"), with the advances its glyph program carries.
        return [(45, '⩽', 778.0), (46, '⩾', 778.0)].iter().find(|e| e.0 == gid).map(|e| (e.1, e.2));
    }
    if lower.starts_with("symbolmt") {
        // Monotype Symbol as a TrueType subset (Edexcel FP2 Jun 2014), with
        // the standard Symbol advances.
        let code = symbol_code(gid)?;
        let (_, _, advance) = SYMBOL_AFM.iter().find(|(c, _, _)| *c as u32 == code)?;
        return Some((adobe_symbol(u8::try_from(code).ok()?)?, *advance));
    }
    if lower.contains("batang-ksc") {
        // Batang, a Korean face: its outline 754 is a root sign, a short tick
        // and a long stroke up ("4 + √(x – 1)", Edexcel C4 Jan 2011 Q7), and
        // 71 is empty, with the advances that paper declares.
        return [(71, ' ', 333.0), (754, '√', 549.0)].iter().find(|e| e.0 == gid).map(|e| (e.1, e.2));
    }
    if lower.contains("euclidsymbol") {
        // MathType's Euclid Symbol: established from the rendered glyphs of
        // Edexcel physics 2018, with the advances that paper declares.
        // (× in Edexcel GCSE Jun 2018, ≠ in Edexcel IGCSE Jun 2018.)
        return [(29, '<', 778.0), (31, '>', 778.0), (113, '×', 778.0), (118, '≠', 780.0), (120, '≈', 778.0), (152, '⟨', 389.0), (167, '⟩', 389.0)].iter().find(|e| e.0 == gid).map(|e| (e.1, e.2));
    }
    if lower.contains("mt-extra") {
        // (Edexcel IGCSE Jun 2018's "f : x ↦ …", Further Jun 2019's "n ∈ ℤ".)
        return [(54, '↦', 987.0), (93, 'ℤ', 667.0)].iter().find(|e| e.0 == gid).map(|e| (e.1, e.2));
    }
    if lower.contains("mt-symbol") {
        // (The prime of "f ′(x)", Edexcel M2 Jan 2014.)
        return (gid == 132).then_some(('′', 247.0));
    }
    if lower.ends_with("casymbol") {
        // (Cambridge's own Symbol: "χ² = Σ (O – E)²/E", Biology Jun 2021.)
        return [(93, 'χ', 549.0), (129, '∑', 713.0)].iter().find(|e| e.0 == gid).map(|e| (e.1, e.2));
    }
    if lower.contains("symboltiger") {
        // (Edexcel Chemistry Jun 2017.)
        return (gid == 114).then_some(('→', 900.0));
    }
    None
}

/// The character a known font program draws at glyph id `gid`.
fn original_char(font: &str, gid: u32) -> Option<char> {
    original_entry(font, gid).map(|e| e.0)
}

/// A glyph id of a known font program → its character, accepted only when
/// `width` (/1000 em) is that glyph's advance.
fn original_glyph(font: &str, gid: u32, width: f32) -> Option<char> {
    let (c, advance) = original_entry(font, gid)?;
    ((advance - width).abs() <= 2.0).then_some(c)
}

/// Glyph name → character. `gNNN` names are glyph ids of the original
/// TrueType font: Times New Roman's own glyph order, and Monotype SymbolMT's
/// (`symbol_code`), each verified against the glyph's advance.
fn glyph_name_to_char(name: &str, font: &str, width: f32) -> Option<char> {
    // Advent 3B2 maths fonts name their control-range slots "C<n>"; the
    // identities were established from the rendered glyphs (see `advent`).
    let lower_font = font.to_ascii_lowercase();
    let advent_slot: &[(&str, char)] = if lower_font.starts_with("advp4c4e74") {
        &[("C0", '−'), ("C2", '×'), ("C17", '≡'), ("C20", '≤'), ("C21", '≥'), ("C25", '≈')]
    } else if lower_font.starts_with("advp4c4e46") {
        // (Tall brackets and braces: AQA Further Jun 2019, AQA Jun 2021; and
        // the radical's overbar piece, at a control code in AQA Jun 2021.)
        &[("C16", '('), ("C17", ')'), ("C18", '('), ("C19", ')'), ("C20", '['), ("C21", ']'), ("C26", '{'), ("C27", '}'), ("ffi", '\u{203E}')]
    } else {
        &[]
    };
    if lower_font.starts_with("advp4c4e") {
        return advent_slot.iter().find(|(n, _)| *n == name).map(|(_, c)| *c);
    }
    // (Advent's text-symbol font: a ring set high, "the nearest 0.1°", AQA
    // Further Jun 2019 Q5.)
    if lower_font.starts_with("advps0601") && name == "C176" {
        return Some('°');
    }
    // Maths glyph names that say what they draw (CIE NewMathSymb sets θ and
    // ° under control codes this way).
    if let Some(c) = match name {
        "thetaslant" => Some('θ'),
        "sigmaslant" => Some('σ'),
        "pi1" => Some('π'),
        // (TeX's extension fonts and CIE's cuts of them: brackets, bars,
        // integrals and radicals in steps of size.)
        "parenleftbig" | "parenleftBig" | "parenleftbigg" | "parenleftBigg" => Some('('),
        "parenrightbig" | "parenrightBig" | "parenrightbigg" | "parenrightBigg" => Some(')'),
        "bracketleftbig" | "bracketleftBig" | "bracketleftbigg" | "bracketleftBigg" => Some('['),
        "bracketrightbig" | "bracketrightBig" | "bracketrightbigg" | "bracketrightBigg" => Some(']'),
        "braceleftbig" | "braceleftBig" | "braceleftbigg" | "braceleftBigg" => Some('{'),
        "bracerightbig" | "bracerightBig" | "bracerightbigg" | "bracerightBigg" => Some('}'),
        "vextendsingle" => Some('⎪'),
        "radicalbig" | "radicalBig" | "radicalbigg" | "radicalBigg" => Some('√'),
        "textint" | "displayint" | "integraltext" | "integraldisplay" => Some('∫'),
        "measuredangle" => Some('∡'),
        "greaterthanorequalangled" => Some('⩾'),
        // (Ligatures, spelt out where the glyphs are read: `expand_ligatures`.)
        "f_f" => Some('\u{FB00}'),
        "f_i" => Some('\u{FB01}'),
        "f_l" => Some('\u{FB02}'),
        "f_f_i" => Some('\u{FB03}'),
        "f_f_l" => Some('\u{FB04}'),
        "f_j" => Some(LIGATURE_FJ),
        // (MathType's Euclid Math Two, Edexcel FP2 Jun 2014.)
        "lessthanorequalangled" => Some('⩽'),
        "degrees" | "degree" => Some('°'),
        // (As CIE's English papers of 2021 and 2022 spell it.)
        "elipsis" => Some('…'),
        "minus" => Some('−'),
        "equal" => Some('='),
        _ => None,
    } {
        return Some(c);
    }
    if let Some((code, _, w)) = SYMBOL_AFM.iter().find(|(_, n, _)| *n == name) {
        let _ = w;
        return adobe_symbol(*code);
    }
    // MathType double-struck glyph names ("Rbb", "Cbb", …).
    if name.len() == 3 && name.ends_with("bb") {
        let c = name.chars().next()?;
        if c.is_ascii_uppercase() {
            return Some(match c {
                'C' => 'ℂ',
                'H' => 'ℍ',
                'N' => 'ℕ',
                'P' => 'ℙ',
                'Q' => 'ℚ',
                'R' => 'ℝ',
                'Z' => 'ℤ',
                _ => char::from_u32(0x1D538 + (c as u32 - 'A' as u32))?,
            });
        }
    }
    if let Some(hex) = name.strip_prefix("uni") {
        if hex.len() == 4 {
            return u32::from_str_radix(hex, 16).ok().and_then(char::from_u32);
        }
    }
    let lower = font.to_ascii_lowercase();
    if let Some(num) = name.strip_prefix('g') {
        let id: u32 = num.parse().ok()?;
        // Times New Roman converted to CFF keeps its glyph ids as names
        // ("g153" is ∑, Edexcel S1 Jun 2012).
        if lower.starts_with("timesnewroman") || lower.contains("euclidmathtwo") {
            return original_glyph(font, id, width);
        }
        if lower.contains("symbol") {
            let code = symbol_code(id)?;
            let (_, _, afm) = SYMBOL_AFM.iter().find(|(c, _, _)| *c as u32 == code)?;
            if width < 0.0 || (*afm - width).abs() <= 25.0 {
                return adobe_symbol(code as u8);
            }
        }
        return None;
    }
    if name.chars().count() == 1 {
        return name.chars().next();
    }
    None
}

/// Symbol-encoded fonts with a generic subset name (Word's `TT…t00`) expose
/// codes U+F020..U+F0FF: accept the Symbol meaning only when the glyph's
/// measured advance matches the standard Symbol width for that code.
fn resolve_symbol_fingerprint(raw: u32, font: &str, advance: f32) -> Option<char> {
    if !(0xF020..=0xF0FF).contains(&raw) {
        return None;
    }
    let l = font.to_ascii_lowercase();
    if l.contains("wingding") || l.contains("dingbat") || l.contains("webding") || l.contains("zapf") {
        return None;
    }
    let code = (raw - 0xF000) as u8;
    let (_, _, afm) = SYMBOL_AFM.iter().find(|(c, _, _)| *c == code)?;
    if (*afm - advance).abs() <= 25.0 {
        adobe_symbol(code)
    } else {
        None
    }
}

/// Adobe Symbol encoding: (code, glyph name, advance width /1000 em).
const SYMBOL_AFM: &[(u8, &str, f32)] = &[
    (0x20, "space", 250.0), (0x21, "exclam", 333.0), (0x22, "universal", 713.0), (0x23, "numbersign", 500.0),
    (0x24, "existential", 549.0), (0x25, "percent", 833.0), (0x26, "ampersand", 778.0), (0x27, "suchthat", 439.0),
    (0x28, "parenleft", 333.0), (0x29, "parenright", 333.0), (0x2A, "asteriskmath", 500.0), (0x2B, "plus", 549.0),
    (0x2C, "comma", 250.0), (0x2D, "minus", 549.0), (0x2E, "period", 250.0), (0x2F, "slash", 278.0),
    (0x30, "zero", 500.0), (0x31, "one", 500.0), (0x32, "two", 500.0), (0x33, "three", 500.0), (0x34, "four", 500.0),
    (0x35, "five", 500.0), (0x36, "six", 500.0), (0x37, "seven", 500.0), (0x38, "eight", 500.0), (0x39, "nine", 500.0),
    (0x3A, "colon", 278.0), (0x3B, "semicolon", 278.0), (0x3C, "less", 549.0), (0x3D, "equal", 549.0),
    (0x3E, "greater", 549.0), (0x3F, "question", 444.0), (0x40, "congruent", 549.0), (0x41, "Alpha", 722.0),
    (0x42, "Beta", 667.0), (0x43, "Chi", 722.0), (0x44, "Delta", 612.0), (0x45, "Epsilon", 611.0), (0x46, "Phi", 763.0),
    (0x47, "Gamma", 603.0), (0x48, "Eta", 722.0), (0x49, "Iota", 333.0), (0x4A, "theta1", 631.0), (0x4B, "Kappa", 722.0),
    (0x4C, "Lambda", 686.0), (0x4D, "Mu", 889.0), (0x4E, "Nu", 722.0), (0x4F, "Omicron", 722.0), (0x50, "Pi", 768.0),
    (0x51, "Theta", 741.0), (0x52, "Rho", 556.0), (0x53, "Sigma", 592.0), (0x54, "Tau", 611.0), (0x55, "Upsilon", 690.0),
    (0x56, "sigma1", 439.0), (0x57, "Omega", 768.0), (0x58, "Xi", 645.0), (0x59, "Psi", 795.0), (0x5A, "Zeta", 611.0),
    (0x5B, "bracketleft", 333.0), (0x5C, "therefore", 863.0), (0x5D, "bracketright", 333.0), (0x5E, "perpendicular", 658.0),
    (0x5F, "underscore", 500.0), (0x60, "radicalex", 500.0), (0x61, "alpha", 631.0), (0x62, "beta", 549.0), (0x63, "chi", 549.0),
    (0x64, "delta", 494.0), (0x65, "epsilon", 439.0), (0x66, "phi", 521.0), (0x67, "gamma", 411.0), (0x68, "eta", 603.0),
    (0x69, "iota", 329.0), (0x6A, "phi1", 603.0), (0x6B, "kappa", 549.0), (0x6C, "lambda", 549.0), (0x6D, "mu", 576.0),
    (0x6E, "nu", 521.0), (0x6F, "omicron", 549.0), (0x70, "pi", 549.0), (0x71, "theta", 521.0), (0x72, "rho", 549.0),
    (0x73, "sigma", 603.0), (0x74, "tau", 439.0), (0x75, "upsilon", 576.0), (0x76, "omega1", 713.0), (0x77, "omega", 686.0),
    (0x78, "xi", 493.0), (0x79, "psi", 686.0), (0x7A, "zeta", 494.0), (0x7B, "braceleft", 480.0), (0x7C, "bar", 200.0),
    (0x7D, "braceright", 480.0), (0x7E, "similar", 549.0), (0xA1, "Upsilon1", 620.0), (0xA2, "minute", 247.0),
    (0xA3, "lessequal", 549.0), (0xA4, "fraction", 167.0), (0xA5, "infinity", 713.0), (0xA6, "florin", 500.0),
    (0xA7, "club", 753.0), (0xA8, "diamond", 753.0), (0xA9, "heart", 753.0), (0xAA, "spade", 753.0),
    (0xAB, "arrowboth", 1042.0), (0xAC, "arrowleft", 987.0), (0xAD, "arrowup", 603.0), (0xAE, "arrowright", 987.0),
    (0xAF, "arrowdown", 603.0), (0xB0, "degree", 400.0), (0xB1, "plusminus", 549.0), (0xB2, "second", 411.0),
    (0xB3, "greaterequal", 549.0), (0xB4, "multiply", 549.0), (0xB5, "proportional", 713.0), (0xB6, "partialdiff", 494.0),
    (0xB7, "bullet", 460.0), (0xB8, "divide", 549.0), (0xB9, "notequal", 549.0), (0xBA, "equivalence", 549.0),
    (0xBB, "approxequal", 549.0), (0xBC, "ellipsis", 1000.0), (0xBD, "arrowvertex", 603.0), (0xBE, "arrowhorizex", 1000.0),
    (0xBF, "carriagereturn", 658.0), (0xC0, "aleph", 823.0), (0xC1, "Ifraktur", 686.0), (0xC2, "Rfraktur", 795.0),
    (0xC3, "weierstrass", 987.0), (0xC4, "circlemultiply", 768.0), (0xC5, "circleplus", 768.0), (0xC6, "emptyset", 823.0),
    (0xC7, "intersection", 768.0), (0xC8, "union", 768.0), (0xC9, "propersuperset", 713.0), (0xCA, "reflexsuperset", 713.0),
    (0xCB, "notsubset", 713.0), (0xCC, "propersubset", 713.0), (0xCD, "reflexsubset", 713.0), (0xCE, "element", 713.0),
    (0xCF, "notelement", 713.0), (0xD0, "angle", 768.0), (0xD1, "gradient", 713.0), (0xD5, "product", 823.0),
    (0xD6, "radical", 549.0), (0xD7, "dotmath", 250.0), (0xD8, "logicalnot", 713.0), (0xD9, "logicaland", 603.0),
    (0xDA, "logicalor", 603.0), (0xDB, "arrowdblboth", 1042.0), (0xDC, "arrowdblleft", 987.0), (0xDD, "arrowdblup", 603.0),
    (0xDE, "arrowdblright", 987.0), (0xDF, "arrowdbldown", 603.0), (0xE0, "lozenge", 494.0), (0xE1, "angleleft", 329.0),
    (0xE5, "summation", 713.0), (0xE6, "parenlefttp", 384.0), (0xE7, "parenleftex", 384.0), (0xE8, "parenleftbt", 384.0),
    (0xE9, "bracketlefttp", 384.0), (0xEA, "bracketleftex", 384.0), (0xEB, "bracketleftbt", 384.0), (0xEC, "bracelefttp", 494.0),
    (0xED, "braceleftmid", 494.0), (0xEE, "braceleftbt", 494.0), (0xEF, "braceex", 494.0), (0xF1, "angleright", 329.0),
    (0xF2, "integral", 274.0), (0xF3, "integraltp", 686.0), (0xF4, "integralex", 686.0), (0xF5, "integralbt", 686.0),
    (0xF6, "parenrighttp", 384.0), (0xF7, "parenrightex", 384.0), (0xF8, "parenrightbt", 384.0), (0xF9, "bracketrighttp", 384.0),
    (0xFA, "bracketrightex", 384.0), (0xFB, "bracketrightbt", 384.0), (0xFC, "bracerighttp", 494.0), (0xFD, "bracerightmid", 494.0),
    (0xFE, "bracerightbt", 494.0),
];


/// The drawn extent of Times New Roman's printable ASCII glyphs (Monotype,
/// version 7.12) in the regular, italic, bold and bold italic faces: width,
/// top and bottom above the baseline, /1000 em.
#[rustfmt::skip]
const TIMES_NEW_ROMAN_INK: &[(char, [[i16; 3]; 4])] = &[
    ('!', [[110, 677, -14], [242, 677, -16], [163, 677, -13], [296, 677, -14]]),
    ('"', [[277, 677, 392], [309, 677, 392], [380, 677, 352], [395, 677, 352]]),
    ('#', [[464, 677, -14], [464, 677, -14], [460, 676, -14], [460, 676, -14]]),
    ('$', [[397, 718, -76], [447, 700, -66], [430, 680, -67], [461, 704, -76]]),
    ('%', [[763, 677, -27], [747, 677, -27], [861, 677, -28], [672, 677, -28]]),
    ('&', [[711, 677, -15], [685, 677, -15], [750, 677, -15], [661, 677, -15]]),
    ('\'', [[98, 677, 392], [130, 677, 392], [144, 677, 353], [159, 677, 353]]),
    ('(', [[270, 694, -214], [374, 694, -214], [281, 677, -200], [384, 677, -190]]),
    (')', [[270, 694, -214], [374, 694, -214], [281, 677, -200], [384, 677, -190]]),
    ('*', [[359, 694, 289], [359, 694, 289], [389, 677, 299], [389, 677, 299]]),
    ('+', [[526, 595, 69], [526, 595, 69], [534, 598, 66], [534, 598, 66]]),
    (',', [[146, 98, -167], [143, 88, -125], [185, 150, -175], [204, 149, -161]]),
    ('-', [[252, 261, 188], [273, 250, 185], [285, 280, 179], [316, 270, 168]]),
    ('.', [[108, 95, -14], [99, 87, -11], [163, 150, -12], [161, 146, -14]]),
    ('/', [[279, 694, -14], [415, 694, -15], [280, 677, -15], [496, 676, -15]]),
    ('0', [[428, 676, -12], [434, 676, -12], [427, 676, -14], [443, 676, -14]]),
    ('1', [[261, 676, 0], [356, 676, 0], [357, 676, 0], [421, 676, 0]]),
    ('2', [[437, 676, 0], [453, 676, 0], [427, 676, 0], [479, 676, 0]]),
    ('3', [[376, 676, -12], [420, 676, -12], [426, 676, -14], [458, 676, -14]]),
    ('4', [[450, 676, 0], [456, 662, -12], [435, 676, 0], [484, 676, -14]]),
    ('5', [[386, 662, -12], [443, 662, -12], [429, 662, -14], [466, 662, -14]]),
    ('6', [[418, 676, -12], [462, 676, -12], [433, 676, -14], [450, 681, -14]]),
    ('7', [[418, 662, -14], [410, 662, -12], [442, 662, -14], [436, 662, -14]]),
    ('8', [[382, 676, -12], [451, 676, -12], [430, 673, -14], [454, 676, -14]]),
    ('9', [[417, 676, -14], [462, 676, -12], [434, 676, -14], [450, 681, -14]]),
    (':', [[109, 461, -14], [203, 442, -9], [163, 470, -12], [249, 452, -14]]),
    (';', [[146, 461, -167], [246, 441, -125], [185, 470, -175], [292, 452, -161]]),
    ('<', [[525, 572, 91], [525, 572, 91], [533, 568, 90], [533, 568, 90]]),
    ('=', [[527, 431, 232], [527, 431, 232], [534, 441, 218], [534, 441, 218]]),
    ('>', [[525, 572, 91], [525, 572, 91], [533, 568, 90], [533, 568, 90]]),
    ('?', [[359, 677, -13], [362, 677, -15], [383, 677, -13], [388, 677, -14]]),
    ('@', [[849, 694, -216], [849, 694, -216], [863, 677, -216], [863, 677, -216]]),
    ('A', [[703, 677, 0], [596, 677, 0], [703, 676, 0], [656, 677, 0]]),
    ('B', [[596, 662, 0], [613, 662, 0], [611, 662, 0], [670, 662, 0]]),
    ('C', [[596, 677, -15], [636, 677, -15], [628, 677, -15], [655, 677, -15]]),
    ('D', [[667, 662, 0], [734, 662, 0], [667, 662, 0], [738, 662, 0]]),
    ('E', [[567, 662, 0], [655, 662, 0], [602, 662, 0], [715, 662, 0]]),
    ('F', [[499, 662, 0], [693, 662, 0], [559, 662, 0], [723, 662, 0]]),
    ('G', [[673, 677, -15], [655, 677, -16], [727, 678, -16], [678, 677, -15]]),
    ('H', [[685, 662, 0], [837, 662, 0], [739, 662, 0], [894, 662, 0]]),
    ('I', [[284, 662, 0], [441, 662, 0], [346, 662, 0], [502, 662, 0]]),
    ('J', [[363, 662, -15], [581, 662, -15], [483, 662, -15], [605, 662, -15]]),
    ('K', [[714, 662, 0], [755, 662, 0], [767, 662, 0], [779, 662, 0]]),
    ('L', [[569, 662, 0], [555, 662, 0], [613, 662, 0], [602, 662, 0]]),
    ('M', [[852, 662, 0], [957, 662, 0], [906, 662, 0], [1008, 662, 0]]),
    ('N', [[721, 662, -11], [790, 662, -15], [685, 662, -15], [843, 662, -7]]),
    ('O', [[648, 677, -15], [658, 677, -15], [703, 677, -15], [665, 678, -16]]),
    ('P', [[504, 662, 0], [645, 662, 0], [555, 662, 0], [673, 662, 0]]),
    ('Q', [[649, 677, -196], [670, 677, -211], [704, 677, -181], [665, 677, -208]]),
    ('R', [[659, 662, 0], [602, 662, 0], [712, 662, 0], [671, 662, 0]]),
    ('S', [[440, 677, -15], [535, 677, -15], [464, 677, -16], [605, 677, -15]]),
    ('T', [[556, 662, 0], [580, 662, 0], [595, 662, 0], [613, 662, 0]]),
    ('U', [[706, 662, -16], [708, 662, -15], [682, 662, -16], [715, 662, -15]]),
    ('V', [[701, 662, -15], [598, 662, -15], [704, 662, -15], [658, 662, -15]]),
    ('W', [[923, 662, -15], [822, 662, -15], [982, 662, -15], [879, 662, -15]]),
    ('X', [[703, 662, 0], [808, 662, 0], [708, 662, 0], [824, 662, 0]]),
    ('Y', [[698, 662, 0], [577, 662, 0], [702, 662, 0], [624, 662, 0]]),
    ('Z', [[570, 662, 0], [613, 662, 0], [633, 662, 0], [706, 662, 0]]),
    ('[', [[215, 677, -198], [465, 677, -199], [196, 662, -183], [458, 662, -184]]),
    ('\\', [[278, 694, -14], [125, 694, -15], [280, 677, -15], [125, 676, -15]]),
    (']', [[215, 677, -199], [465, 677, -199], [196, 662, -183], [458, 662, -184]]),
    ('^', [[433, 676, 326], [433, 677, 328], [438, 676, 325], [438, 676, 325]]),
    ('_', [[517, -175, -216], [517, -175, -216], [519, -152, -216], [519, -152, -216]]),
    ('`', [[161, 679, 510], [161, 685, 517], [204, 685, 515], [196, 677, 508]]),
    ('a', [[406, 460, -9], [446, 442, -12], [438, 470, -6], [459, 453, -14]]),
    ('b', [[468, 694, -14], [443, 694, -12], [492, 662, -14], [459, 677, -14]]),
    ('c', [[377, 460, -14], [398, 442, -12], [383, 470, -14], [409, 453, -14]]),
    ('d', [[469, 694, -14], [522, 694, -12], [495, 662, -14], [525, 677, -14]]),
    ('e', [[378, 461, -14], [399, 442, -12], [382, 470, -14], [418, 453, -14]]),
    ('f', [[396, 693, 0], [646, 694, -216], [375, 677, 0], [667, 677, -216]]),
    ('g', [[452, 460, -216], [548, 442, -216], [444, 470, -216], [568, 453, -216]]),
    ('h', [[487, 694, 0], [439, 694, -12], [493, 662, 0], [491, 677, -6]]),
    ('i', [[224, 694, 0], [229, 636, -12], [247, 678, 0], [276, 677, -14]]),
    ('j', [[271, 695, -216], [450, 635, -216], [276, 677, -216], [458, 677, -216]]),
    ('k', [[498, 694, 0], [478, 694, -12], [532, 662, 0], [507, 677, -7]]),
    ('l', [[228, 694, 0], [259, 694, -12], [247, 662, 0], [302, 677, -14]]),
    ('m', [[765, 460, 0], [662, 442, -12], [770, 470, 0], [714, 453, -5]]),
    ('n', [[490, 460, 0], [440, 442, -12], [493, 470, 0], [491, 453, -6]]),
    ('o', [[432, 460, -14], [433, 442, -12], [428, 470, -14], [445, 453, -14]]),
    ('p', [[469, 460, -214], [583, 442, -214], [494, 470, -214], [596, 453, -214]]),
    ('q', [[467, 460, -214], [452, 442, -214], [498, 470, -214], [464, 453, -214]]),
    ('r', [[333, 460, 0], [384, 442, 0], [392, 470, 0], [385, 453, 0]]),
    ('s', [[305, 460, -14], [372, 442, -12], [314, 470, -14], [373, 453, -14]]),
    ('t', [[270, 594, -7], [257, 563, -12], [305, 624, -6], [292, 572, -14]]),
    ('u', [[498, 447, -14], [441, 442, -12], [493, 457, -14], [483, 453, -14]]),
    ('v', [[482, 447, -14], [421, 442, -12], [482, 457, -14], [415, 453, -14]]),
    ('w', [[707, 447, -14], [645, 442, -12], [704, 457, -14], [635, 453, -14]]),
    ('x', [[475, 447, 0], [473, 442, -12], [461, 457, 0], [554, 453, -14]]),
    ('y', [[488, 447, -216], [519, 442, -216], [482, 457, -216], [536, 453, -216]]),
    ('z', [[408, 447, 0], [422, 430, 0], [417, 457, 0], [407, 439, -85]]),
    ('{', [[272, 694, -216], [406, 694, -216], [271, 677, -203], [414, 677, -203]]),
    ('|', [[41, 694, -216], [41, 694, -216], [63, 677, -216], [63, 677, -216]]),
    ('}', [[272, 694, -216], [406, 694, -216], [271, 678, -202], [414, 678, -202]]),
    ('~', [[521, 331, 194], [521, 331, 194], [532, 347, 188], [532, 347, 188]]),
];

/// Times New Roman (Monotype, version 7.12) glyph ids with the character each
/// draws and its advance (/1000 em) in the regular, italic, bold and bold
/// italic faces: only glyphs whose id and character agree in all four.
const TIMES_NEW_ROMAN_GIDS: &[(u32, char, [f32; 4])] = &[
    (155, 'π', [549.0, 549.0, 549.0, 549.0]),
    (191, '\u{FB01}', [556.0, 500.0, 556.0, 556.0]),
    (192, '\u{FB02}', [556.0, 500.0, 556.0, 556.0]),
    (321, '≡', [564.0, 675.0, 570.0, 570.0]),
    (4, '!', [333.0, 333.0, 333.0, 389.0]),
    (5, '"', [408.0, 420.0, 555.0, 555.0]),
    (6, '#', [500.0, 500.0, 500.0, 500.0]),
    (7, '$', [500.0, 500.0, 500.0, 500.0]),
    (8, '%', [833.0, 833.0, 1000.0, 833.0]),
    (9, '&', [778.0, 778.0, 833.0, 778.0]),
    (10, '\'', [180.0, 214.0, 278.0, 278.0]),
    (11, '(', [333.0, 333.0, 333.0, 333.0]),
    (12, ')', [333.0, 333.0, 333.0, 333.0]),
    (13, '*', [500.0, 500.0, 500.0, 500.0]),
    (14, '+', [564.0, 675.0, 570.0, 570.0]),
    (15, ',', [250.0, 250.0, 250.0, 250.0]),
    (16, '-', [333.0, 333.0, 333.0, 333.0]),
    (17, '.', [250.0, 250.0, 250.0, 250.0]),
    (18, '/', [278.0, 278.0, 278.0, 278.0]),
    (19, '0', [500.0, 500.0, 500.0, 500.0]),
    (20, '1', [500.0, 500.0, 500.0, 500.0]),
    (21, '2', [500.0, 500.0, 500.0, 500.0]),
    (22, '3', [500.0, 500.0, 500.0, 500.0]),
    (23, '4', [500.0, 500.0, 500.0, 500.0]),
    (24, '5', [500.0, 500.0, 500.0, 500.0]),
    (25, '6', [500.0, 500.0, 500.0, 500.0]),
    (26, '7', [500.0, 500.0, 500.0, 500.0]),
    (27, '8', [500.0, 500.0, 500.0, 500.0]),
    (28, '9', [500.0, 500.0, 500.0, 500.0]),
    (29, ':', [278.0, 333.0, 333.0, 333.0]),
    (30, ';', [278.0, 333.0, 333.0, 333.0]),
    (31, '<', [564.0, 675.0, 570.0, 570.0]),
    (32, '=', [564.0, 675.0, 570.0, 570.0]),
    (33, '>', [564.0, 675.0, 570.0, 570.0]),
    (34, '?', [444.0, 500.0, 500.0, 500.0]),
    (35, '@', [921.0, 920.0, 930.0, 832.0]),
    (36, 'A', [722.0, 611.0, 722.0, 667.0]),
    (37, 'B', [667.0, 611.0, 667.0, 667.0]),
    (38, 'C', [667.0, 667.0, 722.0, 667.0]),
    (39, 'D', [722.0, 722.0, 722.0, 722.0]),
    (40, 'E', [611.0, 611.0, 667.0, 667.0]),
    (41, 'F', [556.0, 611.0, 611.0, 667.0]),
    (42, 'G', [722.0, 722.0, 778.0, 722.0]),
    (43, 'H', [722.0, 722.0, 778.0, 778.0]),
    (44, 'I', [333.0, 333.0, 389.0, 389.0]),
    (45, 'J', [389.0, 444.0, 500.0, 500.0]),
    (46, 'K', [722.0, 667.0, 778.0, 667.0]),
    (47, 'L', [611.0, 556.0, 667.0, 611.0]),
    (48, 'M', [889.0, 833.0, 944.0, 889.0]),
    (49, 'N', [722.0, 667.0, 722.0, 722.0]),
    (50, 'O', [722.0, 722.0, 778.0, 722.0]),
    (51, 'P', [556.0, 611.0, 611.0, 611.0]),
    (52, 'Q', [722.0, 722.0, 778.0, 722.0]),
    (53, 'R', [667.0, 611.0, 722.0, 667.0]),
    (54, 'S', [556.0, 500.0, 556.0, 556.0]),
    (55, 'T', [611.0, 556.0, 667.0, 611.0]),
    (56, 'U', [722.0, 722.0, 722.0, 722.0]),
    (57, 'V', [722.0, 611.0, 722.0, 667.0]),
    (58, 'W', [944.0, 833.0, 1000.0, 889.0]),
    (59, 'X', [722.0, 611.0, 722.0, 667.0]),
    (60, 'Y', [722.0, 556.0, 722.0, 611.0]),
    (61, 'Z', [611.0, 556.0, 667.0, 611.0]),
    (62, '[', [333.0, 389.0, 333.0, 333.0]),
    (63, '\\', [278.0, 278.0, 278.0, 278.0]),
    (64, ']', [333.0, 389.0, 333.0, 333.0]),
    (65, '^', [469.0, 422.0, 581.0, 570.0]),
    (66, '_', [500.0, 500.0, 500.0, 500.0]),
    (67, '`', [333.0, 333.0, 333.0, 333.0]),
    (68, 'a', [444.0, 500.0, 500.0, 500.0]),
    (69, 'b', [500.0, 500.0, 556.0, 500.0]),
    (70, 'c', [444.0, 444.0, 444.0, 444.0]),
    (71, 'd', [500.0, 500.0, 556.0, 500.0]),
    (72, 'e', [444.0, 444.0, 444.0, 444.0]),
    (73, 'f', [333.0, 278.0, 333.0, 333.0]),
    (74, 'g', [500.0, 500.0, 500.0, 500.0]),
    (75, 'h', [500.0, 500.0, 556.0, 556.0]),
    (76, 'i', [278.0, 278.0, 278.0, 278.0]),
    (77, 'j', [278.0, 278.0, 333.0, 278.0]),
    (78, 'k', [500.0, 444.0, 556.0, 500.0]),
    (79, 'l', [278.0, 278.0, 278.0, 278.0]),
    (80, 'm', [778.0, 722.0, 833.0, 778.0]),
    (81, 'n', [500.0, 500.0, 556.0, 556.0]),
    (82, 'o', [500.0, 500.0, 500.0, 500.0]),
    (83, 'p', [500.0, 500.0, 556.0, 500.0]),
    (84, 'q', [500.0, 500.0, 556.0, 500.0]),
    (85, 'r', [333.0, 389.0, 444.0, 389.0]),
    (86, 's', [389.0, 389.0, 389.0, 389.0]),
    (87, 't', [278.0, 278.0, 333.0, 278.0]),
    (88, 'u', [500.0, 500.0, 556.0, 556.0]),
    (89, 'v', [500.0, 444.0, 500.0, 444.0]),
    (90, 'w', [722.0, 667.0, 722.0, 667.0]),
    (91, 'x', [500.0, 444.0, 500.0, 500.0]),
    (92, 'y', [500.0, 444.0, 500.0, 444.0]),
    (93, 'z', [444.0, 389.0, 444.0, 389.0]),
    (94, '{', [480.0, 400.0, 394.0, 348.0]),
    (95, '|', [200.0, 275.0, 220.0, 220.0]),
    (96, '}', [480.0, 400.0, 394.0, 348.0]),
    (97, '~', [541.0, 541.0, 520.0, 570.0]),
    (98, 'Ä', [722.0, 611.0, 722.0, 667.0]),
    (99, 'Å', [722.0, 611.0, 722.0, 667.0]),
    (100, 'Ç', [667.0, 667.0, 722.0, 667.0]),
    (101, 'É', [611.0, 611.0, 667.0, 667.0]),
    (102, 'Ñ', [722.0, 667.0, 722.0, 722.0]),
    (103, 'Ö', [722.0, 722.0, 778.0, 722.0]),
    (104, 'Ü', [722.0, 722.0, 722.0, 722.0]),
    (105, 'á', [444.0, 500.0, 500.0, 500.0]),
    (106, 'à', [444.0, 500.0, 500.0, 500.0]),
    (107, 'â', [444.0, 500.0, 500.0, 500.0]),
    (108, 'ä', [444.0, 500.0, 500.0, 500.0]),
    (109, 'ã', [444.0, 500.0, 500.0, 500.0]),
    (110, 'å', [444.0, 500.0, 500.0, 500.0]),
    (111, 'ç', [444.0, 444.0, 444.0, 444.0]),
    (112, 'é', [444.0, 444.0, 444.0, 444.0]),
    (113, 'è', [444.0, 444.0, 444.0, 444.0]),
    (114, 'ê', [444.0, 444.0, 444.0, 444.0]),
    (115, 'ë', [444.0, 444.0, 444.0, 444.0]),
    (116, 'í', [278.0, 278.0, 278.0, 278.0]),
    (117, 'ì', [278.0, 278.0, 278.0, 278.0]),
    (118, 'î', [278.0, 278.0, 278.0, 278.0]),
    (119, 'ï', [278.0, 278.0, 278.0, 278.0]),
    (120, 'ñ', [500.0, 500.0, 556.0, 556.0]),
    (121, 'ó', [500.0, 500.0, 500.0, 500.0]),
    (122, 'ò', [500.0, 500.0, 500.0, 500.0]),
    (123, 'ô', [500.0, 500.0, 500.0, 500.0]),
    (124, 'ö', [500.0, 500.0, 500.0, 500.0]),
    (125, 'õ', [500.0, 500.0, 500.0, 500.0]),
    (126, 'ú', [500.0, 500.0, 556.0, 556.0]),
    (127, 'ù', [500.0, 500.0, 556.0, 556.0]),
    (128, 'û', [500.0, 500.0, 556.0, 556.0]),
    (129, 'ü', [500.0, 500.0, 556.0, 556.0]),
    (131, '°', [400.0, 400.0, 400.0, 400.0]),
    (132, '¢', [500.0, 500.0, 500.0, 500.0]),
    (133, '£', [500.0, 500.0, 500.0, 500.0]),
    (134, '§', [500.0, 500.0, 500.0, 500.0]),
    (135, '•', [350.0, 350.0, 350.0, 350.0]),
    (136, '¶', [453.0, 523.0, 540.0, 500.0]),
    (137, 'ß', [500.0, 500.0, 556.0, 500.0]),
    (138, '®', [760.0, 760.0, 747.0, 747.0]),
    (139, '©', [760.0, 760.0, 747.0, 747.0]),
    (140, '™', [980.0, 980.0, 1000.0, 1000.0]),
    (141, '´', [333.0, 333.0, 333.0, 333.0]),
    (142, '¨', [333.0, 333.0, 333.0, 333.0]),
    (143, '≠', [549.0, 549.0, 549.0, 549.0]),
    (144, 'Æ', [889.0, 889.0, 1000.0, 944.0]),
    (145, 'Ø', [722.0, 722.0, 778.0, 722.0]),
    (146, '∞', [713.0, 713.0, 713.0, 713.0]),
    (147, '±', [549.0, 549.0, 549.0, 549.0]),
    (148, '≤', [549.0, 549.0, 549.0, 549.0]),
    (149, '≥', [549.0, 549.0, 549.0, 549.0]),
    (150, '¥', [500.0, 500.0, 500.0, 500.0]),
    (151, 'µ', [576.0, 576.0, 576.0, 576.0]),
    (152, '∂', [494.0, 494.0, 494.0, 494.0]),
    (153, '∑', [713.0, 713.0, 713.0, 713.0]),
    (154, '∏', [823.0, 823.0, 823.0, 823.0]),
    (156, '∫', [274.0, 274.0, 274.0, 274.0]),
    (157, 'ª', [276.0, 276.0, 300.0, 266.0]),
    (158, 'º', [310.0, 310.0, 330.0, 300.0]),
    (159, 'Ω', [768.0, 768.0, 768.0, 768.0]),
    (160, 'æ', [667.0, 667.0, 722.0, 722.0]),
    (161, 'ø', [500.0, 500.0, 500.0, 500.0]),
    (162, '¿', [444.0, 500.0, 500.0, 500.0]),
    (163, '¡', [333.0, 389.0, 333.0, 389.0]),
    (164, '¬', [564.0, 675.0, 570.0, 606.0]),
    (165, '√', [549.0, 549.0, 549.0, 549.0]),
    (167, '≈', [549.0, 549.0, 549.0, 549.0]),
    (168, '∆', [612.0, 612.0, 612.0, 612.0]),
    (169, '«', [500.0, 500.0, 500.0, 500.0]),
    (170, '»', [500.0, 500.0, 500.0, 500.0]),
    (171, '…', [1000.0, 889.0, 1000.0, 1000.0]),
    (172, 'À', [722.0, 611.0, 722.0, 667.0]),
    (173, 'Ã', [722.0, 611.0, 722.0, 667.0]),
    (174, 'Õ', [722.0, 722.0, 778.0, 722.0]),
    (177, '–', [500.0, 500.0, 500.0, 500.0]),
    (178, '—', [1000.0, 889.0, 1000.0, 1000.0]),
    (179, '“', [444.0, 556.0, 500.0, 500.0]),
    (180, '”', [444.0, 556.0, 500.0, 500.0]),
    (181, '‘', [333.0, 333.0, 333.0, 333.0]),
    (182, '’', [333.0, 333.0, 333.0, 333.0]),
    (183, '÷', [549.0, 549.0, 549.0, 549.0]),
    (185, 'ÿ', [500.0, 444.0, 500.0, 444.0]),
    (197, '‰', [1000.0, 1000.0, 1000.0, 1000.0]),
    (198, 'Â', [722.0, 611.0, 722.0, 667.0]),
    (199, 'Ê', [611.0, 611.0, 667.0, 667.0]),
    (200, 'Á', [722.0, 611.0, 722.0, 667.0]),
    (201, 'Ë', [611.0, 611.0, 667.0, 667.0]),
    (202, 'È', [611.0, 611.0, 667.0, 667.0]),
    (203, 'Í', [333.0, 333.0, 389.0, 389.0]),
    (204, 'Î', [333.0, 333.0, 389.0, 389.0]),
    (205, 'Ï', [333.0, 333.0, 389.0, 389.0]),
    (206, 'Ì', [333.0, 333.0, 389.0, 389.0]),
    (207, 'Ó', [722.0, 722.0, 778.0, 722.0]),
    (208, 'Ô', [722.0, 722.0, 778.0, 722.0]),
    (209, 'Ò', [722.0, 722.0, 778.0, 722.0]),
    (210, 'Ú', [722.0, 722.0, 722.0, 722.0]),
    (211, 'Û', [722.0, 722.0, 722.0, 722.0]),
    (212, 'Ù', [722.0, 722.0, 722.0, 722.0]),
    (220, '¸', [333.0, 333.0, 333.0, 333.0]),
    (230, '¦', [200.0, 275.0, 220.0, 220.0]),
    (231, 'Ð', [722.0, 722.0, 722.0, 722.0]),
    (232, 'ð', [500.0, 500.0, 500.0, 500.0]),
    (233, 'Ý', [722.0, 556.0, 722.0, 611.0]),
    (234, 'ý', [500.0, 444.0, 500.0, 444.0]),
    (235, 'Þ', [556.0, 611.0, 611.0, 611.0]),
    (236, 'þ', [500.0, 500.0, 556.0, 500.0]),
    (237, '−', [564.0, 675.0, 570.0, 606.0]),
    (238, '×', [564.0, 675.0, 570.0, 570.0]),
    (239, '¹', [300.0, 300.0, 300.0, 300.0]),
    (240, '²', [300.0, 300.0, 300.0, 300.0]),
    (241, '³', [300.0, 300.0, 300.0, 300.0]),
    (242, '½', [750.0, 750.0, 750.0, 750.0]),
    (243, '¼', [750.0, 750.0, 750.0, 750.0]),
    (244, '¾', [750.0, 750.0, 750.0, 750.0]),
    (256, '¯', [500.0, 500.0, 500.0, 500.0]),
    (299, 'Γ', [578.0, 569.0, 636.0, 604.0]),
    (300, 'Θ', [722.0, 722.0, 778.0, 763.0]),
    (301, 'Φ', [731.0, 761.0, 829.0, 789.0]),
    (302, 'α', [524.0, 525.0, 558.0, 553.0]),
    (303, 'δ', [471.0, 465.0, 519.0, 512.0]),
    (304, 'ε', [420.0, 394.0, 427.0, 410.0]),
    (305, 'σ', [539.0, 493.0, 544.0, 539.0]),
    (306, 'τ', [402.0, 358.0, 461.0, 444.0]),
    (307, 'φ', [577.0, 553.0, 624.0, 585.0]),
    (312, '←', [1000.0, 1000.0, 1000.0, 1000.0]),
    (313, '↑', [500.0, 500.0, 500.0, 500.0]),
    (314, '→', [1000.0, 1000.0, 1000.0, 1000.0]),
    (315, '↓', [500.0, 500.0, 500.0, 500.0]),
    (397, '′', [219.0, 219.0, 281.0, 281.0]),
    (398, '″', [417.0, 417.0, 552.0, 552.0]),
    (505, 'Α', [722.0, 611.0, 722.0, 667.0]),
    (506, 'Β', [667.0, 611.0, 667.0, 667.0]),
    (507, 'Δ', [643.0, 587.0, 627.0, 627.0]),
    (508, 'Ε', [611.0, 611.0, 667.0, 667.0]),
    (509, 'Ζ', [611.0, 556.0, 667.0, 611.0]),
    (510, 'Η', [722.0, 722.0, 778.0, 778.0]),
    (511, 'Ι', [333.0, 333.0, 389.0, 389.0]),
    (512, 'Κ', [722.0, 667.0, 778.0, 667.0]),
    (513, 'Λ', [725.0, 604.0, 717.0, 667.0]),
    (514, 'Μ', [889.0, 833.0, 944.0, 889.0]),
    (515, 'Ν', [722.0, 667.0, 722.0, 722.0]),
    (516, 'Ξ', [643.0, 639.0, 677.0, 659.0]),
    (517, 'Ο', [722.0, 722.0, 778.0, 722.0]),
    (518, 'Π', [722.0, 722.0, 778.0, 778.0]),
    (519, 'Ρ', [556.0, 611.0, 611.0, 611.0]),
    (520, 'Σ', [582.0, 594.0, 654.0, 619.0]),
    (521, 'Τ', [611.0, 556.0, 667.0, 611.0]),
    (522, 'Υ', [722.0, 556.0, 722.0, 611.0]),
    (523, 'Χ', [722.0, 611.0, 722.0, 667.0]),
    (524, 'Ψ', [738.0, 703.0, 780.0, 800.0]),
    (525, 'Ω', [743.0, 723.0, 801.0, 746.0]),
    (526, 'Ϊ', [333.0, 333.0, 389.0, 389.0]),
    (527, 'Ϋ', [722.0, 556.0, 722.0, 611.0]),
    (528, 'ά', [524.0, 525.0, 558.0, 553.0]),
    (529, 'έ', [420.0, 394.0, 427.0, 410.0]),
    (530, 'ή', [523.0, 496.0, 568.0, 549.0]),
    (531, 'ί', [269.0, 278.0, 310.0, 278.0]),
    (532, 'ΰ', [495.0, 459.0, 519.0, 490.0]),
    (533, 'β', [509.0, 498.0, 527.0, 512.0]),
    (534, 'γ', [442.0, 394.0, 468.0, 416.0]),
    (535, 'ζ', [414.0, 405.0, 413.0, 441.0]),
    (536, 'η', [523.0, 496.0, 568.0, 549.0]),
    (537, 'θ', [479.0, 491.0, 522.0, 519.0]),
    (538, 'ι', [269.0, 278.0, 310.0, 278.0]),
    (539, 'κ', [504.0, 480.0, 555.0, 530.0]),
    (540, 'λ', [485.0, 433.0, 491.0, 444.0]),
    (541, 'μ', [536.0, 502.0, 567.0, 556.0]),
    (542, 'ν', [452.0, 444.0, 447.0, 444.0]),
    (543, 'ξ', [446.0, 428.0, 446.0, 449.0]),
    (544, 'ο', [500.0, 500.0, 500.0, 500.0]),
    (545, 'ρ', [499.0, 480.0, 535.0, 515.0]),
    (546, 'ς', [396.0, 406.0, 422.0, 446.0]),
    (547, 'υ', [495.0, 459.0, 519.0, 490.0]),
    (548, 'χ', [444.0, 440.0, 462.0, 465.0]),
    (549, 'ψ', [626.0, 621.0, 688.0, 668.0]),
    (550, 'ω', [658.0, 706.0, 731.0, 723.0]),
    (651, '№', [954.0, 943.0, 1005.0, 915.0]),
    (652, 'π', [505.0, 501.0, 548.0, 546.0]),
];

// ── Glyph identity ──────────────────────────────────────────────────────────

/// Cambridge (CIE) `NewMathSymb` / `NewMathExtn` fonts carry a ToUnicode map
/// that is wrong for most maths glyphs (θ arrives as "1", π as "0", the big
/// parentheses as "P"/"Q"). Each entry below was established from the
/// rendered glyph shape in the source papers (glyph inventory of CIE 9709
/// June 2022 and the legacy CIE paper); codes not listed stay unknown.
fn cie_newmath(raw: u32, lower: &str) -> Option<char> {
    if lower.contains("newmathsymb") {
        return Some(match raw {
            0x21 => 'α',
            0x30 => 'π',
            0x31 => 'θ',
            0x33 => 'σ',
            0x3C => '<',
            0x3E => '>',
            0x8F => '≡',
            0xBF => '→',
            0xD3 => '∫',
            0xEF => '√',
            0x03A3 => 'Σ',
            0x2265 => '⩾',
            0xB3 => '•',
            0xC5 => '°',
            0x2264 => '⩽',
            0x2B | 0x3D | 0x2212 | 0x03C0 | 0x2192 => char::from_u32(raw)?,
            _ => UNKNOWN_GLYPH,
        });
    }
    if lower.contains("newmathextn") {
        return Some(match raw {
            0x00 | 0x10 | 0x20 | 0x40 | 0x50 | 0x60 => '(',
            0x01 | 0x11 | 0x21 | 0x41 | 0x51 | 0x61 => ')',
            0x0E => '|',
            0x0F | 0x2F => '√',
            0x74 => '{',
            _ => UNKNOWN_GLYPH,
        });
    }
    None
}

/// MathType's companion fonts (Euclid Math Two, Euclid Extra, MT Extra)
/// expose private-use codes through their ToUnicode maps. The codes are the
/// fonts' own fixed character assignments; each entry was established from
/// the rendered glyph in the Edexcel papers (glyph inventory).
fn mathtype_private(raw: u32, lower: &str) -> Option<char> {
    if lower.contains("euclidmathtwo") {
        return match raw {
            0xF052 => Some('ℝ'),
            0xF05A => Some('ℤ'),
            0xF084 => Some('⩽'),
            0xF085 => Some('⩾'),
            _ => None,
        };
    }
    if lower.contains("euclidextra") {
        // (Edexcel chemistry: the equilibrium arrow and the standard-state
        // sign of "E⦵", which arrives as "d".)
        return match raw {
            0xF0A1 => Some('ℝ'),
            0xF0A5 => Some('ℕ'),
            0xF083 => Some('⇌'),
            0x64 => Some('⦵'),
            _ => None,
        };
    }
    if lower.contains("mt-extra") || lower.contains("mtextra") {
        // (Not code 0x1F: a subset gives it to the first glyph it uses, ℝ in
        // Edexcel Jun 2024, ℂ in FP2 Jun 2024; the glyph's name says which.
        // U+F061 is the font's own: an arrow from a bar, Edexcel IGCSE Jun
        // 2022's "f : x ↦ …".)
        // (The Sun's sign of "M⊙", Edexcel Physics Jun 2017; a ring set high,
        // "(180n)°", Edexcel Oct 2021.)
        return match raw {
            0xF0A3 => Some('ℂ'),
            0xF061 => Some('↦'),
            0xF065 => Some('⊙'),
            0xF06F => Some('°'),
            _ => None,
        };
    }
    None
}

/// Monotype's MathTechnical P01 is a pi font: its symbols sit at letter and
/// punctuation codes, and a subset's glyph names and ToUnicode map name the
/// slot ("dollar", "X"), not the symbol. Established from the glyphs'
/// outlines in the font programs: at "$" a caret 556 units wide, the font's
/// advance, set over the B of "cos AB̂C" (WJEC Maths Unit 1 Jun 2023); at
/// "X" a less-than over a slanted bar, ⩽, and at "~" a less-than ("0 ⩽ x <
/// 1", "1 ⩽ x ⩽ 2": WJEC Further Unit 2 Jun 2019 and Jun 2024); at "!" a
/// less-than too ("200 < h ⩽ 250", WJEC GCSE Jun 2022). Its other codes stay
/// unknown.
fn math_technical(raw: u32, lower: &str) -> Option<char> {
    if !lower.contains("mathtechnicalp01") {
        return None;
    }
    Some(match raw {
        0x24 => 'ˆ',
        0x58 => '⩽',
        0x21 | 0x7E => '<',
        _ => UNKNOWN_GLYPH,
    })
}

/// MathMagic's equation fonts (OCR and CIE papers) draw maths symbols at
/// ASCII codes with no ToUnicode map, so the text layer reads "÷" as "'",
/// "<" as "1" and a bracket piece as "K". Each entry was established from
/// the rendered glyph in the source papers (glyph inventories of OCR J560
/// June 2024, OCR MEI June 2025 and CIE 0580 November 2022; MMRelation's ≡
/// and ⩾ and MMGreekItalic from OCR Further November 2021); other codes of
/// these symbol fonts stay unknown. The MMTimes fonts are ordinary text.
fn mathmagic(raw: u32, lower: &str) -> Option<char> {
    // "MMBinary", "MMaExtra-Regular", "MMaVariable2-Regular" …
    let name = lower.strip_suffix("-regular").unwrap_or(lower);
    // (A bold face has its family's order: MMExtraBold's "<", MMRelationBold's
    // "⩾", OCR A Biology Nov 2021.)
    let name = name.strip_suffix("bold").unwrap_or(name);
    let family = ["mma", "mm"].iter().find_map(|p| name.strip_prefix(p).filter(|f| MATHMAGIC_FAMILIES.iter().any(|(n, _)| n == f)));
    let table: &[(u32, char)] = match family {
        Some(f) => MATHMAGIC_FAMILIES.iter().find(|(n, _)| *n == f)?.1,
        // The MMTimes faces are text; any other MathMagic font is a symbol
        // font whose codes are not established.
        None if name.starts_with("mm") && !name.trim_start_matches("mma").trim_start_matches("mm").starts_with("times") => &[],
        None => return None,
    };
    Some(table.iter().find(|(r, _)| *r == raw).map(|(_, c)| *c).unwrap_or(if raw == 0x20 { ' ' } else { UNKNOWN_GLYPH }))
}

/// MathMagic symbol fonts and the characters established at their codes.
const MATHMAGIC_FAMILIES: &[(&str, &[(u32, char)])] = &[
    ("binary", &[(0x21, '±'), (0x23, '×'), (0x27, '÷')]),
    ("extra", &[(0x31, '<'), (0x32, '>')]),
    // Parentheses in steps of size: opening at "^ _ ` a c d e f", closing at
    // "h i j k m n o p" ("`", "d", "j" and "n": CIE Further Jun 2023, OCR
    // GCSE Nov 2021). At "'" the brace of a function in pieces (OCR Further
    // Jun 2019).
    ("variablea", &[(0x27, '{'), (0x60, '('), (0x64, '('), (0x6A, ')'), (0x6E, ')'), (0x5E, '('), (0x5F, '('), (0x61, '('), (0x63, '('), (0x65, '('), (0x66, '('), (0x68, ')'), (0x69, ')'), (0x6B, ')'), (0x6D, ')'), (0x6F, ')'), (0x70, ')')]),
    ("variable", &[(0x79, '∫'), (0x2F, '∑'), (0x4A, '⎛'), (0x4B, '⎜'), (0x4C, '⎝'), (0x4E, '⎞'), (0x4F, '⎟'), (0x50, '⎠')]),
    ("variable2", &[(0x4A, '⎛'), (0x4B, '⎜'), (0x4C, '⎝'), (0x4E, '⎞'), (0x4F, '⎟'), (0x50, '⎠')]),
    ("greek", &[(0x52, 'Σ'), (0x72, 'π')]),
    ("relation", &[(0x25, '≪'), (0x26, '≫'), (0x21, '∈'), (0x2B, '∼'), (0x2F, '≡'), (0x47, '⩽'), (0x48, '⩾')]),
    // (OCR Further Nov 2021: its own order, not the Symbol font's.)
    ("greekitalic", &[(0x61, 'α'), (0x62, 'β'), (0x63, 'γ'), (0x66, 'ε'), (0x69, 'θ'), (0x6D, 'λ'), (0x72, 'π'), (0x74, 'ρ')]),
    ("arrow", &[(0x22, '→')]),
    ("etc", &[(0x6C, '′')]),
    ("fermat", &[(0x4E, 'ℕ'), (0x52, 'ℝ')]),
];

/// Advent 3B2's maths fonts (AQA papers) carry ToUnicode maps that name the
/// glyph slot, not the symbol ("¼" for "=", "þ" for "+"). Each entry was
/// established from the rendered glyph in the source paper (glyph inventory
/// of AQA 7357/1 June 2019), or from the glyph's outline in the embedded
/// font program (AQA Further Jun 2019 and AQA Jun 2021, whose subsets give
/// the same glyph at the same code); other codes of these fonts stay
/// unknown. Control-range codes are resolved by glyph name in
/// [`glyph_name_to_char`].
fn advent(raw: u32, lower: &str) -> Option<char> {
    let table: &[(u32, char)] = match lower {
        // (At "6" the stroke set over "=": AQA Further Jun 2021's "μ ≠ 10.7".)
        "advp4c4e74" => &[(0x21, '→'), (0x36, '\u{338}'), (0x31, '∞'), (0x66, '{'), (0x67, '}'), (0x6A, '|'), (0x70, '√'), (0xBC, '='), (0xF0, '('), (0xFE, '+')],
        // Bracket pieces at "2"–"7"; radical signs at "p" and "s" (1200 and
        // 3000 units deep); at "ffi" a bar 233 units long, level with a
        // sign's top and set in a run after it: the radical's overbar in
        // pieces, read as the extender of Symbol's radicals.
        "advp4c4e46" => &[
            (0x32, '⎡'),
            (0x33, '⎤'),
            (0x34, '⎣'),
            (0x35, '⎦'),
            (0x36, '⎢'),
            (0x37, '⎥'),
            (0x38, '⎧'),
            (0x3A, '⎩'),
            (0x3C, '⎨'),
            (0x58, '∑'),
            (0x70, '√'),
            (0x73, '√'),
            (0xF0, '∫'),
            (0xFB03, '\u{203E}'),
        ],
        "advp4c4e51" => &[(0x3A, '.'), (0x3C, '<'), (0x3E, '>')],
        // (Its "colon" is two dots 431 units tall: the ratio colon of
        // "{x : |x| < 1}", AQA Further Jun 2019 Q1.)
        "advp4c4e59" => &[(0x3A, ':')],
        "advpi1" => &[(0x70, 'π')],
        "advpi2" => &[(0x61, 'α'), (0x62, 'β'), (0x65, 'ε'), (0x67, 'γ'), (0x6D, 'μ'), (0x79, 'θ')],
        "advps0601" => &[(0xAA, '©')],
        // The black pointer of "Turn over ►", and the tick of "Tick (✓) one
        // box" (AQA Jun 2021).
        "advps0501" => &[(0x33, '✓'), (0x73, '►')],
        "advpi3" => &[(0x2A, '•')],
        // Other Advent maths and Greek fonts: codes not established.
        _ if lower.starts_with("advp4c4e") || lower.starts_with("advpi") => &[],
        _ => return None,
    };
    Some(table.iter().find(|(r, _)| *r == raw).map(|(_, c)| *c).unwrap_or(if raw == 0x20 { ' ' } else { UNKNOWN_GLYPH }))
}

/// Decorative dingbat fonts (page-corner markers, tier shapes, answer tick
/// boxes): never question text.
pub fn is_decoration_font(font: &str) -> bool {
    let l = font.to_ascii_lowercase();
    l.contains("wingding") || l.contains("webding") || l.contains("zapfdingbat") || l.contains("dingbats")
}

/// The dingbats a question prints for their meaning, by font and code: the
/// tick of "Tick (✓) one box", the cross beside an answer that is wrong,
/// arrows (Word's "-->" and "<--" too; four options of AQA Physics 2018 are
/// arrows alone), and the dot of a bullet or a radical ("H•"). Every other
/// one is decoration: answer boxes, page corners, the covers' pencil.
fn dingbat(raw: u32, lower: &str) -> Option<char> {
    // (A text layer may name the character itself.)
    match raw {
        0x2713 => return Some('✓'),
        0x2714 => return Some('✔'),
        0x2715..=0x2718 => return Some('✗'),
        0x2794 | 0x2799 | 0x279B..=0x27AF | 0x27B1..=0x27BE => return Some('→'),
        _ => {}
    }
    let code = if (0xF000..=0xF0FF).contains(&raw) { raw - 0xF000 } else { raw };
    if lower.contains("wingdings3") {
        return match code {
            0x21 | 0x66 => Some('←'),
            0x22 | 0x67 | 0x8E => Some('→'),
            0x23 | 0x68 => Some('↑'),
            0x24 | 0x69 => Some('↓'),
            _ => None,
        };
    }
    if lower.contains("wingdings2") {
        return match code {
            0x4F => Some('✗'),
            0x50 => Some('✓'),
            _ => None,
        };
    }
    if lower.contains("wingdings") {
        return match code {
            0x6C | 0x9F | 0xA7 | 0xD8 => Some('•'),
            0xDF => Some('←'),
            0xE0 => Some('→'),
            0xE1 => Some('↑'),
            0xE2 => Some('↓'),
            0xFB => Some('✗'),
            0xFC => Some('✓'),
            _ => None,
        };
    }
    if lower.contains("dingbats") {
        return match code {
            0x33 => Some('✓'),
            0x34 => Some('✔'),
            0x35..=0x38 => Some('✗'),
            0x6C => Some('•'),
            _ => None,
        };
    }
    None
}

/// Resolve a glyph's identity from its raw text-layer value and font. Adobe
/// Symbol-encoding private-use code points (bracket pieces, extenders) map to
/// their standard Unicode equivalents; codes with no established identity
/// become `UNKNOWN_GLYPH`.
pub fn resolve_identity(raw: u32, font: &str) -> char {
    let lower = font.to_ascii_lowercase();
    if let Some(c) = cie_newmath(raw, &lower) {
        return c;
    }
    if let Some(c) = mathtype_private(raw, &lower).or_else(|| math_technical(raw, &lower)) {
        return c;
    }
    if let Some(c) = mathmagic(raw, &lower).or_else(|| advent(raw, &lower)) {
        return c;
    }
    // The black pointer of AQA's "Turn over ►" is "U" in its Arrows1 font
    // (the rendered outline; AQA Further Jun 2023 and Jun 2025).
    if lower.starts_with("arrows1") && (raw == 0x55 || raw == 0xF055) {
        return '►';
    }
    if is_decoration_font(font) {
        return dingbat(raw, &lower).unwrap_or('■');
    }
    // Adobe Symbol encoding private-use assignments (Symbol, SymbolMT, …).
    if (0xF8E5..=0xF8FE).contains(&raw) {
        return match raw {
            0xF8E5 => '\u{203E}', // radical extender (overline)
            0xF8E6 => '\u{23D0}', // vertical arrow extender
            0xF8E7 => '\u{23AF}', // horizontal arrow extender
            0xF8EB => '\u{239B}', // left paren top
            0xF8EC => '\u{239C}', // left paren extension
            0xF8ED => '\u{239D}', // left paren bottom
            0xF8EE => '\u{23A1}', // left bracket top
            0xF8EF => '\u{23A2}', // left bracket extension
            0xF8F0 => '\u{23A3}', // left bracket bottom
            0xF8F1 => '\u{23A7}', // left brace top
            0xF8F2 => '\u{23A8}', // left brace middle
            0xF8F3 => '\u{23A9}', // left brace bottom
            0xF8F4 => '\u{23AA}', // brace extension
            0xF8F5 => '\u{23AE}', // integral extension
            0xF8F6 => '\u{239E}', // right paren top
            0xF8F7 => '\u{239F}', // right paren extension
            0xF8F8 => '\u{23A0}', // right paren bottom
            0xF8F9 => '\u{23A4}', // right bracket top
            0xF8FA => '\u{23A5}', // right bracket extension
            0xF8FB => '\u{23A6}', // right bracket bottom
            0xF8FC => '\u{23AB}', // right brace top
            0xF8FD => '\u{23AC}', // right brace middle
            0xF8FE => '\u{23AD}', // right brace bottom
            _ => UNKNOWN_GLYPH,
        };
    }
    // MathType's Euclid Symbol is Symbol-encoded: without a ToUnicode map
    // its upper codes surface as Latin-1 letters ("Ä" for ⊗, code 0xC4).
    // (A subset that gives its glyphs' ids: the font's order is ASCII's, 31
    // before it. Edexcel C4 Jan 2011 prints "x > 1" and "|x| < ⅔" so.)
    if lower.contains("euclidsymbol") && (0x1D..=0x1F).contains(&raw) {
        return ['<', '=', '>'][(raw - 0x1D) as usize];
    }
    if lower.contains("euclidsymbol") && (0xA0..=0xFF).contains(&raw) {
        return adobe_symbol(raw as u8).unwrap_or(UNKNOWN_GLYPH);
    }
    // Symbol-font codes surfaced as U+F0xx (no ToUnicode map): the low byte
    // is the Adobe Symbol encoding code.
    if (0xF020..=0xF0FF).contains(&raw) && lower.contains("symbol") {
        if let Some(c) = adobe_symbol((raw - 0xF000) as u8) {
            return c;
        }
        return UNKNOWN_GLYPH;
    }
    let Some(c) = char::from_u32(raw) else {
        return UNKNOWN_GLYPH;
    };
    if c == '\u{FFFD}' || (c as u32) < 0x20 || (0x7F..0xA0).contains(&(c as u32)) {
        return UNKNOWN_GLYPH;
    }
    if ('\u{E000}'..='\u{F8FF}').contains(&c) {
        return UNKNOWN_GLYPH;
    }
    c
}

/// Adobe Symbol font encoding (subset relevant to mathematics).
fn adobe_symbol(code: u8) -> Option<char> {
    Some(match code {
        0x20 => ' ',
        0x21 => '!',
        0x22 => '∀',
        0x23 => '#',
        0x24 => '∃',
        0x25 => '%',
        0x26 => '&',
        0x27 => '∋',
        0x28 => '(',
        0x29 => ')',
        0x2A => '∗',
        0x2B => '+',
        0x2C => ',',
        0x2D => '−',
        0x2E => '.',
        0x2F => '/',
        0x30..=0x39 => (b'0' + (code - 0x30)) as char,
        0x3A => ':',
        0x3B => ';',
        0x3C => '<',
        0x3D => '=',
        0x3E => '>',
        0x3F => '?',
        0x40 => '≅',
        0x41 => 'Α',
        0x42 => 'Β',
        0x43 => 'Χ',
        0x44 => 'Δ',
        0x45 => 'Ε',
        0x46 => 'Φ',
        0x47 => 'Γ',
        0x48 => 'Η',
        0x49 => 'Ι',
        0x4A => 'ϑ',
        0x4B => 'Κ',
        0x4C => 'Λ',
        0x4D => 'Μ',
        0x4E => 'Ν',
        0x4F => 'Ο',
        0x50 => 'Π',
        0x51 => 'Θ',
        0x52 => 'Ρ',
        0x53 => 'Σ',
        0x54 => 'Τ',
        0x55 => 'Υ',
        0x56 => 'ς',
        0x57 => 'Ω',
        0x58 => 'Ξ',
        0x59 => 'Ψ',
        0x5A => 'Ζ',
        0x5B => '[',
        0x5C => '∴',
        0x5D => ']',
        0x5E => '⊥',
        0x5F => '_',
        0x61 => 'α',
        0x62 => 'β',
        0x63 => 'χ',
        0x64 => 'δ',
        0x65 => 'ε',
        0x66 => 'φ',
        0x67 => 'γ',
        0x68 => 'η',
        0x69 => 'ι',
        0x6A => 'ϕ',
        0x6B => 'κ',
        0x6C => 'λ',
        0x6D => 'μ',
        0x6E => 'ν',
        0x6F => 'ο',
        0x70 => 'π',
        0x71 => 'θ',
        0x72 => 'ρ',
        0x73 => 'σ',
        0x74 => 'τ',
        0x75 => 'υ',
        0x76 => 'ϖ',
        0x77 => 'ω',
        0x78 => 'ξ',
        0x79 => 'ψ',
        0x7A => 'ζ',
        0x7B => '{',
        0x7C => '|',
        0x7D => '}',
        0x7E => '∼',
        0xA1 => 'ϒ',
        0xA2 => '′',
        0xA3 => '≤',
        0xA4 => '⁄',
        0xA5 => '∞',
        0xA6 => 'ƒ',
        0xA7 => '♣',
        0xA8 => '♦',
        0xA9 => '♥',
        0xAA => '♠',
        0xAB => '↔',
        0xAC => '←',
        0xAD => '↑',
        0xAE => '→',
        0xAF => '↓',
        0xB0 => '°',
        0xB1 => '±',
        0xB2 => '″',
        0xB3 => '≥',
        0xB4 => '×',
        0xB5 => '∝',
        0xB6 => '∂',
        0xB7 => '•',
        0xB8 => '÷',
        0xB9 => '≠',
        0xBA => '≡',
        0xBB => '≈',
        0xBC => '…',
        0xBD => '⏐',
        0xBE => '⎯',
        0xBF => '↵',
        0xC0 => 'ℵ',
        0xC1 => 'ℑ',
        0xC2 => 'ℜ',
        0xC3 => '℘',
        0xC4 => '⊗',
        0xC5 => '⊕',
        0xC6 => '∅',
        0xC7 => '∩',
        0xC8 => '∪',
        0xC9 => '⊃',
        0xCA => '⊇',
        0xCB => '⊄',
        0xCC => '⊂',
        0xCD => '⊆',
        0xCE => '∈',
        0xCF => '∉',
        0xD0 => '∠',
        0xD1 => '∇',
        0xD5 => '∏',
        0xD6 => '√',
        0xD7 => '⋅',
        0xD8 => '¬',
        0xD9 => '∧',
        0xDA => '∨',
        0xDB => '⇔',
        0xDC => '⇐',
        0xDD => '⇑',
        0xDE => '⇒',
        0xDF => '⇓',
        0xE0 => '◊',
        0xE1 => '〈',
        0xE5 => '∑',
        0xE6 => '⎛',
        0xE7 => '⎜',
        0xE8 => '⎝',
        0xE9 => '⎡',
        0xEA => '⎢',
        0xEB => '⎣',
        0xEC => '⎧',
        0xED => '⎨',
        0xEE => '⎩',
        0xEF => '⎪',
        0xF1 => '〉',
        0xF2 => '∫',
        0xF3 => '⌠',
        0xF4 => '⎮',
        0xF5 => '⌡',
        0xF6 => '⎞',
        0xF7 => '⎟',
        0xF8 => '⎠',
        0xF9 => '⎤',
        0xFA => '⎥',
        0xFB => '⎦',
        0xFC => '⎫',
        0xFD => '⎬',
        0xFE => '⎭',
        _ => return None,
    })
}

// ── Debug dump ──────────────────────────────────────────────────────────────

/// One-line-per-glyph diagnostic dump (development aid).
pub fn debug_glyphs(pg: &PageGlyphs) -> String {
    let mut s = String::new();
    for g in &pg.glyphs {
        s.push_str(&format!(
            "{:5} {:?} U+{:04X} o=({:.1},{:.1}) box=({:.1}-{:.1},{:.1}-{:.1}) lx=({:.1}-{:.1}) sz={:.1} {}{}{} {}\n",
            g.idx, g.ch, g.raw, g.ox, g.oy, g.x0, g.x1, g.y0, g.y1, g.lx0, g.lx1, g.size,
            if g.italic { "I" } else { "" }, if g.bold { "B" } else { "" }, if g.mono { "M" } else { "" },
            if g.angle.abs() > 0.01 { format!("{} ang={:.1}", g.font, g.angle) } else { g.font.clone() }
        ));
    }
    for r in &pg.rules {
        s.push_str(&format!("RULE x={:.1}-{:.1} y={:.1}-{:.1}\n", r.x0, r.x1, r.y0, r.y1));
    }
    for p in &pg.paths {
        if p.x1 - p.x0 > 0.5 * pg.width && p.y1 - p.y0 > 0.5 * pg.height {
            continue;
        }
        let pts: Vec<String> = p.pts.iter().take(12).map(|(m, q)| format!("{}{:.1},{:.1}", if *m { "M" } else { "" }, q[0], q[1])).collect();
        s.push_str(&format!(
            "PATH x={:.1}-{:.1} y={:.1}-{:.1} n={} fill={} stroke={} [{}]\n",
            p.x0, p.x1, p.y0, p.y1, p.pts.len(), p.filled, p.stroked, pts.join(" ")
        ));
    }
    for im in &pg.images {
        s.push_str(&format!("IMAGE x={:.1}-{:.1} y={:.1}-{:.1}\n", im[0], im[2], im[1], im[3]));
    }
    s
}

// ── Layout model ────────────────────────────────────────────────────────────

/// Why a line was withheld from the question text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FurnitureKind {
    Rotated,
    Barcode,
    Header,
    Footer,
    Margin,
    Watermark,
    AnswerLine,
    Continued,
    /// "Turn over for the next question" and similar navigation.
    Navigation,
    /// Answer prompt ("Answer", "x =") followed by an answer rule.
    AnswerPrompt,
    /// Text drawn inside a diagram (labels, axis values): part of the figure.
    Figure,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutLine {
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
    pub baseline: f32,
    pub size: f32,
    pub text: String,
    /// Glyph indices (into `PageGlyphs::glyphs`) consumed by this line.
    pub glyphs: Vec<usize>,
    pub furniture: Option<FurnitureKind>,
    /// First glyph of the line is bold (question/part heading evidence).
    pub bold_lead: bool,
    /// Glyphs the structure parser could not place confidently.
    pub unplaced: usize,
    /// A line of code set in a monospace font: `text` is verbatim and
    /// `char_width` is the font's advance (for indentation).
    pub code: bool,
    pub char_width: f32,
}

/// What a connected group of a page's strokes is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    /// Something is drawn: a chart, a circuit, a network.
    Drawing,
    /// An outline with nothing drawn in it: the frame of a text, an answer
    /// box, a card, a rectangle.
    Frame,
    /// A rule, or a run of them one way.
    Rule,
}

/// A connected group of a page's strokes and pictures.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnPart {
    pub rect: [f32; 4],
    pub kind: PartKind,
}

/// A stretch of a line's print with no wide gap in it.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    pub rect: [f32; 4],
    /// Characters printed.
    pub chars: usize,
    pub furniture: Option<FurnitureKind>,
    /// The body line it is part of (index into `lines`).
    pub line: Option<usize>,
    /// It is the question's text: a sentence, a heading, an allocation; else
    /// it may be a drawing's label.
    pub prose: bool,
    /// The one letter it is ("A" beside a drawing).
    pub letter: Option<char>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayoutPage {
    pub page: usize,
    pub width: f32,
    pub height: f32,
    pub lines: Vec<LayoutLine>,
    pub furniture: Vec<LayoutLine>,
    /// Diagram regions `[x0, y0, x1, y1]` whose text was withheld as labels.
    pub figures: Vec<[f32; 4]>,
    /// Ruled tables `[x0, y0, x1, y1]` transcribed as Markdown tables.
    pub tables: Vec<[f32; 4]>,
    /// Pictures inside lines of text, in their lines as [`INLINE_IMAGE`].
    pub inline_images: Vec<[f32; 4]>,
    /// Ruled boxes whose text was transcribed as lines rather than a table
    /// (a row of bit cells): text, not a figure.
    pub text_grids: Vec<[f32; 4]>,
    /// The lines printed sideways, read along their own direction ("Figure 5a"
    /// up the side of a chart).
    pub turned_lines: Vec<String>,
    /// Characters printed sideways: the centre of each, and the quarter turns
    /// (clockwise) that set it upright.
    pub sideways: Vec<([f32; 2], u32)>,
    /// The centre of each figure (0–9) printed upright.
    pub upright_digits: Vec<[f32; 2]>,
    /// The differences the page prints with a true minus sign, "4−9": a dash
    /// between two numbers can be a range's, a minus cannot.
    pub differences: Vec<String>,
    /// The numbers a source text counts its lines with, set in its margin
    /// (index into `lines`).
    pub line_numbers: std::collections::BTreeMap<usize, u32>,
    /// The lines that run on from the one above them, with it (indices into
    /// `lines`; see `flow`).
    pub flow: std::collections::BTreeMap<usize, usize>,
    /// The letters of the page's lines with their type (indices into `lines`;
    /// see `emphasis`).
    pub typed: std::collections::BTreeMap<usize, Vec<crate::emphasis::Letter>>,
    /// Drawings no region holds (see `stray_drawings`).
    pub strays: Vec<[f32; 4]>,
    /// The ones with nothing in them to read: boxes to draw in.
    pub blank_strays: Vec<[f32; 4]>,
    /// The ones too small to be told from symbols: a picture only where the
    /// question speaks of one.
    pub small_strays: Vec<[f32; 4]>,
    /// Boxes of the page's drawn strokes and pictures outside any ruled
    /// grid: where something other than text and tables is drawn.
    pub drawings: Vec<[f32; 4]>,
    /// The empty boxes to tick beside the page's statements (also among
    /// `drawings`): answer space, never a picture.
    pub tick_boxes: Vec<[f32; 4]>,
    /// Graph paper, axes and charts printed blank for the candidate to draw
    /// on, with their scales and titles: a picture on the card of a question
    /// that asks for a drawing, answer space otherwise.
    pub blank_grids: Vec<[f32; 4]>,
    /// Pictures that are page furniture (printed at one place on many
    /// pages: a QR code, the margin strips), withheld from figures.
    pub furniture_images: Vec<[f32; 4]>,
    /// The connected groups of the page's strokes and pictures, tables left
    /// out: what is drawn there, and how far it reaches.
    pub parts: Vec<DrawnPart>,
    /// The page's raster pictures `[x0, y0, x1, y1]`.
    pub pictures: Vec<[f32; 4]>,
    /// The page's print in runs, each line split where it is set in columns:
    /// one line may carry the labels of several drawings.
    pub runs: Vec<TextRun>,
    /// The page is a scan (one page-sized picture, no text but furniture)
    /// and its lines come from local OCR.
    pub ocr: bool,
    /// The page is a scan and no local OCR could read it.
    pub scan_unread: bool,
    /// The file does not say what the page's letters are: its questions are
    /// shown as pictures (see `picture_unread_text`).
    pub pictured: bool,
}

impl LayoutPage {
    /// Body text: one line per visual line, furniture withheld.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (i, l) in self.lines.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&l.text);
        }
        out
    }

    pub fn debug(&self) -> String {
        let mut s = String::new();
        let mut all: Vec<&LayoutLine> = self.lines.iter().chain(self.furniture.iter()).collect();
        all.sort_by(|a, b| a.baseline.partial_cmp(&b.baseline).unwrap_or(std::cmp::Ordering::Equal));
        for l in all {
            s.push_str(&format!(
                "{:6.1} [{:5.1}-{:5.1}] sz={:4.1}{}{}{} | {}\n",
                l.baseline,
                l.x0,
                l.x1,
                l.size,
                if l.bold_lead { " B" } else { "" },
                match l.furniture {
                    Some(k) => format!(" F:{:?}", k),
                    None => String::new(),
                },
                if l.unplaced > 0 { format!(" U{}", l.unplaced) } else { String::new() },
                l.text
            ));
        }
        s
    }
}

// ── Structure nodes ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AccentKind {
    Bar,
    Overline,
    /// Text underlined in the source (a relation's key field).
    Underline,
    Hat,
    Tilde,
    Dot,
    DDot,
    Vec,
    OverArrow,
}

#[derive(Debug, Clone)]
enum Node {
    G(usize),
    Frac(Vec<Node>, Vec<Node>),
    Sqrt(Option<Vec<Node>>, Vec<Node>),
    Delim(char, char, Vec<Node>),
    Matrix(char, char, Vec<Vec<Vec<Node>>>),
    Cases(Vec<Vec<Node>>),
    Scripted {
        base: Box<Node>,
        sub: Option<Vec<Node>>,
        sup: Option<Vec<Node>>,
    },
    Pre {
        sub: Option<Vec<Node>>,
        sup: Option<Vec<Node>>,
    },
    BigOp {
        op: usize,
        lower: Option<Vec<Node>>,
        upper: Option<Vec<Node>>,
    },
    Accent(AccentKind, Vec<Node>),
    Space,
    /// A visibly wide gap (boxed terms, separated values) that must not
    /// collapse inside maths.
    WideSpace,
    Gap,
}

impl Node {
    fn is_struct(&self) -> bool {
        !matches!(self, Node::G(_) | Node::Space | Node::WideSpace | Node::Gap)
    }
}

/// A placed item during structure recognition: a glyph or a composite.
#[derive(Debug, Clone)]
struct Item {
    node: Node,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    /// Baseline (y down).
    base: f32,
    size: f32,
    glyphs: Vec<usize>,
    /// Must stay on the base line of whatever box holds it (big operators,
    /// tall delimiters).
    force_base: bool,
    /// Loose (advance) x-extent, for word-gap decisions.
    lx0: f32,
    lx1: f32,
    /// A single digit glyph (stacked nuclide numbers are full-size digits
    /// set off the baseline, so they cannot define it).
    numeral: bool,
    /// A single ordinary bracket glyph: an enlarged one (round a fraction)
    /// says nothing about the size of its line's text.
    bracket: bool,
}

impl Item {
    fn cx(&self) -> f32 {
        (self.x0 + self.x1) * 0.5
    }
    fn cy(&self) -> f32 {
        (self.y0 + self.y1) * 0.5
    }
    fn from_glyph(i: usize, g: &Glyph) -> Item {
        // A glyph whose bounds could not be measured still has an origin;
        // give it a nominal box so it keeps its reading position.
        let (x0, x1, y0, y1) = if g.x1 > g.x0 || g.y1 > g.y0 {
            (g.x0, g.x1.max(g.x0), g.y0, g.y1.max(g.y0))
        } else {
            (g.ox, g.ox + 0.5 * g.size, g.oy - 0.7 * g.size, g.oy)
        };
        let (lx0, lx1) = if g.lx1 > g.lx0 && g.lx0 <= x0 + 0.5 * g.size && g.lx1 >= x1 - 0.5 * g.size { (g.lx0, g.lx1) } else { (x0, x1) };
        // Enlarged delimiters are positioned by their extent, not their
        // origin (TeX/MathType big delimiters hang from the math axis): the
        // baseline they belong to sits ~0.25 em below their centre.
        let h = y1 - y0;
        let delim = matches!(g.ch, '(' | ')' | '[' | ']' | '{' | '}' | '|' | '‖' | '√');
        let origin_off = g.oy < y0 + 0.5 * h || g.oy > y1 + 0.5 * h;
        let base = if delim && (h > 1.3 * g.size.max(1.0) || origin_off) {
            (y0 + y1) * 0.5 + 0.25 * g.size
        } else {
            g.oy
        };
        // A list bullet is often set in a much larger font than its line (a
        // 28 pt bullet on 12 pt text, its origin lowered to centre it); its
        // nominal size and origin say nothing about the line, so it is placed
        // by its ink: about half an em tall, resting just above the baseline.
        // (A dot drawn as a path already carries its line's baseline.)
        let bullet = matches!(g.ch, '•' | '●' | '▪' | '■' | '◦') && h > 0.0 && g.font != "VectorDot";
        let size = if bullet { g.size.min((2.0 * h).max(4.0)) } else { g.size };
        let base = if bullet { y1 + 0.2 * h } else { base };
        Item { node: Node::G(i), x0, x1, y0, y1, base, size, glyphs: vec![i], force_base: bullet, lx0, lx1, numeral: g.ch.is_ascii_digit(), bracket: matches!(g.ch, '(' | ')' | '[' | ']' | '{' | '}') }
    }
}

fn union_box(items: &[Item]) -> (f32, f32, f32, f32) {
    let mut b = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for it in items {
        b.0 = b.0.min(it.x0);
        b.1 = b.1.max(it.x1);
        b.2 = b.2.min(it.y0);
        b.3 = b.3.max(it.y1);
    }
    b
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v[v.len() / 2]
}

fn hgap(a: &Item, b: &Item) -> f32 {
    if b.x0 >= a.x1 {
        b.x0 - a.x1
    } else if a.x0 >= b.x1 {
        a.x0 - b.x1
    } else {
        0.0
    }
}

// ── Furniture ───────────────────────────────────────────────────────────────

fn is_barcode_font(font: &str) -> bool {
    let l = font.to_ascii_lowercase();
    l.contains("barcode") || l.contains("bc39") || l.contains("precisionid") || l.contains("c39") || l.contains("code39") || l.contains("idautomation")
}

pub(crate) fn is_space_char(c: char) -> bool {
    c == ' ' || c == '\u{a0}' || c == '\t' || ('\u{2000}'..='\u{200b}').contains(&c) || c == '\u{3000}'
}

static WATERMARK_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^(?:pmt|www\.[a-z0-9.\-]+|[a-z0-9\-]+\.(?:com|co\.uk|org|net)(?:/\S*)?)$").unwrap()
});

static HEADER_FOOTER_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(concat!(
        r"(?i)^(?:",
        r"\d{1,3}",
        r"|(?:\d{1,3}\s+)?\*[^*]{1,30}\*(?:\s*\[?turn over\]?\s*[►>]*)?(?:\s*\d{1,3})?",
        r"|\[?\s*turn over\s*\]?\s*[►>]*(?:\s*\d{1,3})?",
        r"|©.*|\(c\)\s*ucles.*|ucles\s+\d{4}.*",
        r"|[a-z0-9]{1,8}(?:/[a-z0-9]{1,8}){2,}(?:\s*\[?turn over\]?)?",
        // A paper reference, alone or beside the page number ("2  P76012A").
        r"|(?:\d{1,3}\s+)?[a-z]{1,3}\d{4,6}[a-z]\d{0,4}(?:\s+\d{1,3})?",
        r"|pmt|leave\s+blank|(?:january|june|november)\s+(?:19|20)\d{2}",
        r"|do not write (?:in|outside) (?:this area|the box)",
        r"|typesetter code",
        r")$"
    ))
    .unwrap()
});

static MARGIN_TEXT_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^(?:leave|blank|do not write|outside the|box|do not write outside the box|do not write outside|the box|outside|leave blank|for examiner.?s use|examiner(?:.?s|\s+only)?|only)\s*$").unwrap()
});

static NAVIGATION_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    // (WJEC's blank pages: "BLANK PAGE / PLEASE DO NOT WRITE / ON THIS PAGE".)
    regex::Regex::new(concat!(
        r"(?i)^(?:do not write on this page|blank page|section [a-z0-9]{1,2} (?:starts|begins) on the next page\.?|answer in the spaces provided|turn over for the next question|turn over for question \d+(?:\s*\([a-z]{1,4}\))?|turn over for section [a-z0-9]{1,2}\.?|question \d+ continues on the next page\.?|turn over\s*[►>]*|\(?\s*question \d+ continues? (?:on|over)(?: the)? (?:next|following) page\s*\)?\.?",
        // The paper's reference and the page number before "Turn over",
        // wherever the page sets them ("N16611A 3 Turn over", Edexcel S1 Nov 2003)
        r"|[a-z]{1,3}\d{4,6}[a-z]\d{0,4}\s+\d{1,3}\s+turn over\s*[►>]*",
        // ("N6993 2": an old Edexcel paper's reference and page.)
        r"|n\d{4,5}[a-z]?\s+\d{1,2}",
        // (The arrow after it may be a character no font names.)
        r"|(?:please )?turn over\s*[^a-z0-9\s]{0,4}|\[?turn to page \d+ for section [a-z0-9]{1,2}\.?\]?|questions? continues? on page \d+\.?|question continues on the next page\.?",
        // (A listening paper's ruled space for notes, and the end of its section.)
        r"|(?-i:Notes space|NOTES PAGE|END OF [A-Z]+(?: AND [A-Z]+)? SECTION)",
        r"|do not write (?:in|on) this (?:space|page)\.?|question \d+ continues on page \d+\.?|please turn over for (?:the next question|question \d+)\.?",
        // Section totals and the candidate's instructions printed around
        // the questions ("TOTAL FOR SECTION A = 20 MARKS", "Your answer").
        r"|total for (?:section [a-z]|statistics|mechanics)\s*(?:is|=|:)?\s*\d+\s*marks?|turn over for the next section\.?",
        // (Matched in their printed capitals: the tail of a sentence
        // wrapped onto a line of its own, "… for / your answer", stays.)
        r"|(?-i:Your answer|Start your answer here)\.?|extra space is available on the next page if needed\.?",
        // (What a space in the answer booklet is for.)
        r"|(?:you may |please )?use this space to plan your (?:answer|work|essay|response|investigation)\.?|the space below can be used to plan your (?:answer|work)\b.*",
        r"|space for (?:calculations?|rough work|working)[.:]?|(?-i:\[PAUSE\])|you should continue your answer on the next page if you need more space\.?",
        r"|there is space for you to write notes on page \d+ of this answer book\.?",
        r"|save your work for question \d+ (?:as|in) (?:a|the) word[- ]processed document named \S+",
        r"|(?-i:QUESTION \d+ IS THE|LAST QUESTION IN SECTION [A-Z])",
        // (A notice on a page before the question it names.)
        r"|question \d+ (?:begins|starts) on (?:the next page|page \d+)\.?",
        // (The form at the top of an essay's answer pages, Economics Edexcel
        // IAL Unit 3.)
        r"|put a cross in the box\s*\S?\s*indicating the question from section [a-z] that you have chosen",
        r"|for your (?:first|second|third) essay\. if you change your mind, put a line through the box",
        r"|and then indicate your new question with a cross\b.*|please start your (?:first|second|third) essay response on page \d+\.?",
        r"|you must answer (?:two|three) essays in this section\.?|essay choice \d\s*:.*|(?:question \d+\s*☐\s*){2,}",
        // (Edexcel's answer-form box for the alternative answered.)
        r"|chosen question number:.*",
        r"|(?:please )?write (?:your|the) chosen question number (?:here|in the box)\b.*",
        r"|escribe el n[úu]mero de la (?:tarea|pregunta) (?:que has )?elegid[oa] aqu[íi]\b.*",
        r"|(?:if you answer|indicate (?:which|the (?:first|second|third))) question (?:\d+ |you are answering )(?:put|by marking) a cross in the box\b.*",
        r"|(?:your )?mind, put a line through the box and then indicate your new (?:question|answer) with a cross\b.*",
        // The board's copyright line, which OCR and WJEC also print above
        // the footer zone ("© OCR 2018" under a question's last answer
        // line), and an extract's source attribution.
        // (WJEC sets the page number before it, "05  © WJEC CBAC Ltd.  (3410U10-1)
        // Turn over.", and CIE the paper's reference after it.)
        r"|(?:\d{1,2}\s+)?©\s*(?:ocr|wjec|ucles)\b.*|\(\d{4}[a-z]\d{2}-\d\)(?:\s+turn over\.?)?|dc \([a-z/]+\)\s*\d{5,6}(?:/\d+)?(?:\s+turn over)?|source:\s+[^,]{1,60},\s*(?:19|20)\d{2}\.?",
        r")$"
    ))
    .unwrap()
});

static BLANK_NOTICE_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^(?:please )?do not write(?: on this page)?$|^on this page$").unwrap());

static QUESTION_NO_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^question\s+no\.?\s*[.…_]{5,}$").unwrap());

/// "[Questions 10, 11 and 12 are printed on the next page.]"
static PRINTED_ON_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^\[?\s*questions?\s+[\d,\sand]+\s+(?:is|are)\s+(?:printed\s+)?on\s+the\s+(?:next|following)\s+pages?\.?\s*\]?$").unwrap()
});

/// The first line of the publisher's notice closing a CIE paper.
static NOTICE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^(?:permission to reproduce items where third.party|the boundaries and names shown, the designations used|ocr is committed to seeking permission|to avoid the issue of disclosure of answer.related)").unwrap()
});

/// Copyright and acknowledgement small print.
static BOILERPLATE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)permission to reproduce|copyright|\bucles\b|cambridge assessment|acknowledg").unwrap()
});

static CONTINUED_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^\(?\s*question\s+\d{1,3}(?:\s*\([a-z]\))?\s+continued\.?\s*\)?\s*$").unwrap()
});

static ANSWER_RUN_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"[.…]{5,}|_{3,}").unwrap());
/// The allocation printed at the end of a line ("[2]", "[2 marks]", "(2)").
static ANSWER_MARK_END_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"\s*(\[\s*\d{1,2}\s*(?:marks?)?\s*\]|\(\d{1,2}\))\s*$").unwrap());
static LATEX_WORD_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"\\[A-Za-z]+|[${}]").unwrap());

fn is_answer_line_text(t: &str) -> bool {
    let t = t.trim();
    // A bracket to write a vector in: "Answer (   )".
    static BRACKET_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:Answer\s*)?\$(?:\\left|\\right|\\text|[\s()\[\]{}|⎛⎜⎝⎞⎟⎠⎡⎢⎣⎤⎥⎦])+\$$").unwrap());
    if BRACKET_RE.is_match(t) {
        return true;
    }
    // Dotted or ruled answer space, including a coordinate template
    // "( ………… , ………… )".
    if t.chars().count() >= 3
        && t.chars().all(|c| matches!(c, '_' | '.' | '…' | ' ' | '\t' | '-' | '‒' | '–' | '(' | ')' | ','))
        && t.chars().filter(|c| matches!(c, '_' | '.' | '…')).count() >= 3
    {
        return true;
    }
    // An answer template: dotted space around a short prompt or unit
    // ("……%", "£……", "$x =$ ……", "…… $\leqslant t <$ ……").
    let runs: usize = ANSWER_RUN_RE.find_iter(t).map(|m| m.as_str().chars().count()).sum();
    if runs == 0 {
        return false;
    }
    let rest = ANSWER_RUN_RE.replace_all(t, " ");
    let rest = LATEX_WORD_RE.replace_all(&rest, " ");
    let visible: String = rest.chars().filter(|c| !c.is_whitespace()).collect();
    runs >= 10 && visible.chars().count() <= 6 && rest.split_whitespace().count() <= 4
}

/// A line of answer space that opens with a word and closes with a full stop
/// ("the ……… .").
fn ends_gapped_sentence(t: &str) -> bool {
    static GAPPED_END_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:([a-z]{2,})(?: [a-z]+)* )?(?:[.…]{5,} |_{3,} ?)\.(?:\s*[\[(]\d{1,2}(?: marks?)?[\])])?$").unwrap());
    GAPPED_END_RE.captures(t).is_some_and(|c| c.get(1).is_none_or(|w| !UNIT_ONLY_RE.is_match(w.as_str())))
}

/// A unit and nothing else.
static UNIT_ONLY_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(&format!(r"^(?:{ANSWER_UNITS})$")).unwrap());

/// Words that open an instruction, never an answer label ("Name the gas
/// ………", "Explain why …").
const COMMAND_VERBS: [&str; 25] = [
    "name", "state", "give", "write", "calculate", "suggest", "identify", "explain", "describe", "complete", "draw", "find", "show",
    "determine", "estimate", "deduce", "use", "plot", "label", "measure", "predict", "evaluate", "compare", "outline", "tick",
];

/// The units printed beside answer space ("……… cm", "……… kJ mol⁻¹",
/// "……… kilometres per hour"): one closed vocabulary for every
/// answer-space recogniser.
const ANSWER_UNITS: &str = concat!(
    r"£|€|¤|%|°|°C|Ω|per|seconds?|minutes?|mins|hours?|days|weeks|months|years",
    r"|(?:kilo|centi|milli)?(?:metres?|grams?|litres?)|newtons?|joules?|watts?|volts?|ohms?|degrees?|lux|Bq|[kMG]?eV|kWh|Gy|Sv|Wb|rad|dB",
    r"|(?:(?:[mckµn]|k)?m|g|kg|mg|s|ms|min|h|l|ml|cl|cents|p|N|kN|J|kJ|W|kW|V|A|mA|Hz|Pa|kPa|K|mol|dm|cm)-?[123]?",
    r"(?:/(?:s|h|min|kg|m|l|mol)-?[123]?)?"
);

/// A part label's letter or numeral: "(a)" … "(h)", "(i)" … "(x)".
const PART_LABEL: &str = r"(?:[a-h]|i{1,3}|iv|vi{0,3}|ix|x)";

/// A part's answer label before its answer space ("(a)(ii) ………").
static PART_LABELS_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(&format!(r"^\s*(?:\({PART_LABEL}\)\s*)*")).unwrap());

/// The words printed beside a line's answer space, maths unwrapped
/// ("$\mathrm{B} =$" reads "B =", "\mathrm{cm}^{2}" reads "cm2",
/// "$\sigma =$" reads "σ ="); `None` when other maths is printed there: a
/// radical or a fraction makes the line question text ("√x = ……… [1]"). A
/// Greek letter naming the quantity ("\sigma", "\lambda_1") is a word, and a
/// sign spelt in LaTeX ("\leqslant", the "\ominus" of ΔH⦵) is the sign.
fn answer_space_words(s: &str) -> Option<Vec<String>> {
    static LATEX_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\\(?:mathrm|text|mathbf|operatorname|circ)\b|\\").unwrap());
    static NAME_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\\[A-Za-z]+").unwrap());
    const SIGNS: [(&str, char); 5] = [("\\leqslant", '⩽'), ("\\geqslant", '⩾'), ("\\leq", '≤'), ("\\geq", '≥'), ("\\ominus", '⦵')];
    let s = NAME_RE.replace_all(s, |c: &regex::Captures| {
        let symbol = GREEK_LATEX.iter().find(|&&(_, l)| l == &c[0]).map(|&(g, _)| g);
        symbol.or_else(|| SIGNS.iter().find(|&&(l, _)| l == &c[0]).map(|&(_, r)| r)).map_or(c[0].to_string(), String::from)
    });
    if LATEX_RE.find_iter(&s).any(|w| w.as_str() == "\\") {
        return None;
    }
    let s = s.replace("\\circ", "°");
    let s = LATEX_RE.replace_all(&s, " ");
    Some(s.replace(['{', '}', '^', '$', '_'], "").split_whitespace().map(str::to_string).collect())
}

/// A dotted answer line under a short label: "Total resistance = ………",
/// "C–H bond enthalpy = ……… kJ mol⁻¹", "Mistake 1: ………", "Explanation ………",
/// "……… kilometres per hour". It is answer space, like the drawn-rule
/// prompt "temperature = ____ K" (`is_answer_prompt`). The label is at most
/// eight words ending in "=" or ":", or at most four words each with a
/// letter; it opens with no command ("Name the gas ………", "Calculate 15% of
/// 80 = ………"), and an unlabelled one reads as a name, not a sentence (the
/// cloze "The nucleus contains protons and ………", "Energy is transferred
/// ………" and the terms "1 3 6 10 ………" are question text). Beside the dots
/// there are only units (`ANSWER_UNITS`); a blank in a script
/// ("${}^{……}_{……}\mathrm{K}$", a nuclide to complete) is no answer space.
/// Returns the allocation printed at the end of the line, if any
/// (`Some(None)` when there is none).
fn dotted_answer_prompt(t: &str) -> Option<Option<String>> {
    // OCR's label on the box for an option's letter, with the allocation
    // set at the right of the same line: "Your answer  [1]".
    static BOX_LABEL_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^Your answer\s+(\[\d{1,2}\])$").unwrap());
    if let Some(c) = BOX_LABEL_RE.captures(t.trim()) {
        return Some(Some(c[1].to_string()));
    }
    static UNIT_WORD_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(&format!(r"^(?:/|{ANSWER_UNITS})$")).unwrap());
    static SCRIPT_BLANK_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"[\^_]\{\s*(?:\.{3,}|…)").unwrap());
    const RUN_ON: [&str; 22] = [
        "a", "an", "the", "and", "or", "of", "is", "are", "was", "were", "by", "to", "in", "on", "at", "for", "with", "from", "as",
        "be", "has", "have",
    ];
    const LINKING: [&str; 11] = ["is", "are", "was", "were", "be", "been", "has", "have", "had", "called", "known"];
    let plain = t.replace("\\$", "¤");
    let (body, mark) = match ANSWER_MARK_END_RE.captures(&plain) {
        Some(m) => (plain[..m.get(0)?.start()].to_string(), Some(m[1].to_string())),
        None => (plain.clone(), None),
    };
    if SCRIPT_BLANK_RE.is_match(&body) {
        return None;
    }
    let runs: Vec<regex::Match> = ANSWER_RUN_RE.find_iter(&body).collect();
    if runs.iter().map(|r| r.as_str().chars().count()).sum::<usize>() < 10 {
        return None;
    }
    let (first, last) = (runs.first()?, runs.last()?);
    let head = PART_LABELS_RE.replace(&body[..first.start()], "").to_string();
    let tail = &body[last.end()..];
    if head.chars().count() > 60 {
        return None;
    }
    let mut head_words = answer_space_words(&head)?;
    let tail_words = answer_space_words(tail)?;
    // Between two blanks, only what joins them ("x = ……… or x = ………").
    for gap in runs.windows(2) {
        let between = answer_space_words(&body[gap[0].end()..gap[1].start()])?;
        if !between.iter().all(|w| matches!(w.as_str(), "or" | "and" | "=" | "," | ":") || w.chars().count() == 1 && w.chars().all(char::is_alphabetic)) {
            return None;
        }
    }
    if head_words.is_empty() && tail_words.is_empty() {
        return None;
    }
    // Sentence punctuation means prose: a cloze or a question.
    let only_decimal_points = |s: &str| {
        s.char_indices().filter(|&(_, c)| c == '.').all(|(i, _)| {
            let b = s.as_bytes();
            i > 0 && i + 1 < b.len() && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit()
        })
    };
    if head.contains(['?', '!', ';']) || !only_decimal_points(&head) || tail.contains(['?', '!', ';', '.']) {
        return None;
    }
    if !tail_words.iter().all(|w| UNIT_WORD_RE.is_match(w)) {
        return None;
    }
    // A currency sign before the blank is its unit ("Bills = $ ………").
    while head_words.last().is_some_and(|w| matches!(w.as_str(), "£" | "€" | "¤")) {
        head_words.pop();
    }
    // Ends in "=" or ":" outside the maths.
    let labelled = head_words.last().is_some_and(|w| w.ends_with(['=', ':']));
    let label: Vec<String> = head_words.iter().filter(|w| !matches!(w.as_str(), "=" | ":")).map(|w| w.to_lowercase()).collect();
    let word = |i: usize| label.get(i).map(|w| w.trim_end_matches(':'));
    // ("Name of compound" is a label; "Name the gas", "Work out" commands.)
    let command = word(0).is_some_and(|w| COMMAND_VERBS.contains(&w)) && word(1) != Some("of") || word(0) == Some("work") && word(1) == Some("out");
    let short_noun_phrase = label.len() <= 4
        && label.iter().all(|w| w.chars().any(char::is_alphabetic))
        && !label.iter().any(|w| COMMAND_VERBS.contains(&w.trim_end_matches(':')) || LINKING.contains(&w.as_str()))
        && !word(0).is_some_and(|w| RUN_ON.contains(&w))
        && !label.last().is_some_and(|w| RUN_ON.contains(&w.as_str()));
    if label.len() > 8 || command || !(labelled || short_noun_phrase) {
        return None;
    }
    Some(mark)
}

/// The allocation closing a line of answer space, as printed ("[5]"), for
/// OCR/CIE answer lines that end in the mark: "(a) ………… [1]",
/// "………… cm [1]", "(b)(i) x = ……… or x = ……… [3]". Before the dots there
/// may be the part's answer label; besides the dots only units and the
/// words of an answer prompt (a variable, "=", "or"). Anything else
/// ("1 3 6 10 ……… [1]", "Find k ……… [2]", "√x = ……… [1]") is question text.
fn answer_space_mark(t: &str) -> Option<String> {
    static PROMPT_WORD_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(&format!(
            // (A variable or a length named by its end points: "x =", "AB =".)
            r"^(?:[A-Za-z]|\p{{Greek}}|[A-Z]{{2,3}}|or|and|to|Answer|{ANSWER_UNITS})$|^[=:,()–—<>≤≥⩽⩾-]$"
        ))
        .unwrap()
    });
    // (A dollar sign in prose is escaped: "\$ ………… [2]".)
    let plain = plain_line(&t.replace("\\$", "¤"));
    let m = ANSWER_MARK_END_RE.captures(&plain)?;
    let head = &plain[..m.get(0)?.start()];
    let head = PART_LABELS_RE.replace(head, "");
    let runs: usize = ANSWER_RUN_RE.find_iter(&head).map(|r| r.as_str().chars().count()).sum();
    if runs < 10 {
        return None;
    }
    let rest = ANSWER_RUN_RE.replace_all(&head, " ");
    let words = answer_space_words(&rest)?;
    if words.len() > 6 || !words.iter().all(|w| PROMPT_WORD_RE.is_match(w)) {
        return None;
    }
    // The allocation as printed.
    Some(m[1].to_string())
}

/// The allocation printed at the end of a line of answer space, by either
/// recogniser.
fn answer_space_tag(t: &str) -> Option<String> {
    answer_space_mark(t).or_else(|| dotted_answer_prompt(t).flatten()).or_else(|| {
        // (A numbered answer line, "1 ……… [1]", or an equation's blanks,
        // "……… + ……… → ……… [2]".)
        is_answer_line_text(t).then(|| ANSWER_MARK_END_RE.captures(t)).flatten().map(|c| c[1].to_string())
    })
}

// ── Glyph classes used by structure recognition and emission ────────────────

fn is_math_font(font: &str) -> bool {
    let l = font.to_ascii_lowercase();
    l.contains("symbol") || l.contains("math") || l.contains("euclid") || l.contains("mt extra") || l.contains("mtextra") || l.starts_with("cmsy") || l.starts_with("cmmi") || l.starts_with("cmex") || l.starts_with("msam") || l.starts_with("msbm")
}

fn is_sans_font(font: &str) -> bool {
    let l = font.to_ascii_lowercase();
    l.contains("arial") || l.contains("helvetica") || l.contains("myriad") || l.contains("sans") || l.contains("verdana") || l.contains("calibri") || l.contains("chevin") || l.contains("frutiger") || l.contains("univers") || l.contains("gill")
}

fn is_operator_char(c: char) -> bool {
    matches!(
        c,
        '=' | '+' | '−' | '×' | '÷' | '<' | '>' | '≤' | '≥' | '⩽' | '⩾' | '±' | '∓' | '≠' | '≈' | '≡' | '∝' | '→' | '←' | '↔' | '⇌' | '∙'
            | '⇒' | '⇐' | '⇔' | '∞' | '∑' | '∏' | '∫' | '∂' | '∇' | '∡' | '⊙' | '≢' | '∈' | '∉' | '⊄' | '⊂' | '⊆' | '∪' | '∩' | '∠' | '√' | '∴' | '∵'
            | '⋅' | '·' | '∘' | '′' | '″' | '≅' | '∼' | '≃' | '⊥' | '∥' | '∅' | '∀' | '∃' | '⟹' | '⟺' | '↦' | '⊗' | '⊕' | '≪' | '≫'
    )
}

fn is_greek(c: char) -> bool {
    ('\u{0391}'..='\u{03A9}').contains(&c) || ('\u{03B1}'..='\u{03C9}').contains(&c) || matches!(c, 'ϑ' | 'ϕ' | 'ϖ' | 'ς' | 'ϵ')
}

fn is_open_delim(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '〈' | '⟨')
}

fn piece_kind(c: char) -> Option<(char, u8)> {
    // (delimiter, 0=top 1=extension 2=bottom 3=middle)
    Some(match c {
        '⎛' => ('(', 0),
        '⎜' => ('(', 1),
        '⎝' => ('(', 2),
        '⎞' => (')', 0),
        '⎟' => (')', 1),
        '⎠' => (')', 2),
        '⎡' => ('[', 0),
        '⎢' => ('[', 1),
        '⎣' => ('[', 2),
        '⎤' => (']', 0),
        '⎥' => (']', 1),
        '⎦' => (']', 2),
        '⎧' => ('{', 0),
        '⎨' => ('{', 3),
        '⎩' => ('{', 2),
        '⎪' => ('|', 1),
        '⎫' => ('}', 0),
        '⎬' => ('}', 3),
        '⎭' => ('}', 2),
        // A tall integral sign built from Symbol pieces.
        '⌠' => ('∫', 0),
        '⎮' => ('∫', 1),
        '⌡' => ('∫', 2),
        _ => return None,
    })
}

const FUNCTION_NAMES: &[&str] = &[
    "arcsin", "arccos", "arctan", "arsinh", "arcosh", "artanh", "sinh", "cosh", "tanh", "sech", "cosech", "coth", "cosec", "sin", "cos", "tan",
    "sec", "cot", "ln", "log", "exp", "lim", "max", "min", "det", "arg",
];

// ── Page layout ─────────────────────────────────────────────────────────────

/// Build the page layout: furniture separation, structure recognition, line
/// assembly and emission.
pub fn layout_page(pg: &PageGlyphs) -> LayoutPage {
    let mut lp = LayoutPage { page: pg.page, width: pg.width, height: pg.height, ..Default::default() };
    let n = pg.glyphs.len();
    let mut furniture: Vec<Option<FurnitureKind>> = vec![None; n];
    let mut is_space = vec![false; n];
    for i in font_barcodes(pg) {
        furniture[i] = Some(FurnitureKind::Barcode);
    }
    for (i, g) in pg.glyphs.iter().enumerate() {
        // The text layer reports a sheared (simulated-italic) glyph's slant
        // as an angle (a Symbol α at 18.9°); rotated margin text is at 90°.
        let a = g.angle.rem_euclid(360.0);
        if a > 25.0 && a < 335.0 {
            furniture[i] = Some(FurnitureKind::Rotated);
        } else if is_barcode_font(&g.font) {
            furniture[i] = Some(FurnitureKind::Barcode);
        } else if is_decoration_font(&g.font) && g.ch == '■' {
            furniture[i] = Some(FurnitureKind::Margin);
        }
        if is_space_char(g.ch) {
            is_space[i] = true;
        }
    }
    // Stream-order runs catch margin boilerplate and watermarks before they
    // can join a body line that happens to share their baseline.
    mark_stream_run_furniture(pg, &mut furniture);
    // A number in the right margin, standing clear of the line it shares a
    // baseline with, is an examiner's page-total box ("… TCP/IP stack.  15").
    for i in 0..n {
        let g = &pg.glyphs[i];
        if furniture[i].is_some() || !g.ch.is_ascii_digit() || g.x0 <= 0.92 * pg.width {
            continue;
        }
        let s = g.size.max(4.0);
        let same_row = |o: &Glyph| (o.oy - g.oy).abs() < 2.0 && !is_space_char(o.ch);
        let run: Vec<usize> = (0..n).filter(|&j| same_row(&pg.glyphs[j]) && pg.glyphs[j].x0 > 0.92 * pg.width).collect();
        if run.len() > 3 || !run.iter().all(|&j| pg.glyphs[j].ch.is_ascii_digit()) {
            continue;
        }
        let x0 = run.iter().map(|&j| pg.glyphs[j].x0).fold(f32::MAX, f32::min);
        let crowded = (0..n).any(|j| !run.contains(&j) && furniture[j].is_none() && same_row(&pg.glyphs[j]) && pg.glyphs[j].x1 > x0 - 3.0 * s && pg.glyphs[j].x1 <= x0);
        if !crowded {
            for j in run {
                furniture[j] = Some(FurnitureKind::Margin);
            }
        }
    }
    let shapes = radical_shapes(pg);
    let grids = table_grids(pg);
    // (Tables drawn cell by cell give no rules.)
    let cell_grids = cell_rectangle_grids(pg);
    let tables: Vec<[f32; 4]> = grids.iter().chain(&cell_grids).filter_map(|g| Some([*g.xs.first()?, *g.ys.first()?, *g.xs.last()?, *g.ys.last()?])).collect();
    let mut regions = figure_regions(pg, &shapes, &tables);
    // A picture with text set over it (three long lines or more) lies under
    // that text: a panel, a sheet of paper.
    // So does a border or a tint round a text, with nothing else drawn in it.
    let backdrop = |r: &[f32; 4]| {
        // (Each piece of a line by itself: the columns of a menu are no
        // sentences.)
        let mut rows: Vec<(f32, usize, f32)> = Vec::new();
        let mut inside: Vec<&Glyph> = pg.glyphs.iter().filter(|g| !is_space_char(g.ch) && g.angle.abs() < 1.0 && g.cx() > r[0] && g.cx() < r[2] && g.cy() > r[1] && g.cy() < r[3]).collect();
        inside.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        for g in inside {
            match rows.iter_mut().find(|o| (o.0 - g.oy).abs() < 1.5 && g.x0 - o.2 <= 1.5 * g.size.max(4.0)) {
                Some(o) => (o.1, o.2) = (o.1 + 1, o.2.max(g.x1)),
                None => rows.push((g.oy, 1, g.x1)),
            }
        }
        // (With the little drawn round it: the edges of a pile of paper.)
        let area = |b: &[f32; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
        let under = |b: &[f32; 4]| area(&common_box(b, r)) >= 0.85 * area(r).max(area(b));
        let bx = |p: &VPath| [p.x0, p.y0, p.x1, p.y1];
        let drawn = |b: &[f32; 4]| b[2] - b[0] >= 12.0 && b[3] - b[1] >= 12.0 && area(&common_box(b, r)) >= 0.5 * area(b);
        let framed = pg.paths.iter().any(|p| (p.filled || p.stroked) && under(&bx(p)));
        let plain = framed && !pg.images.iter().any(drawn);
        let panel = plain && !pg.paths.iter().any(|p| !under(&bx(p)) && drawn(&bx(p)) && has_oblique(p));
        // (A sentence or two in a box with not a stroke more. The border of
        // the page runs round it, not through it.)
        let round = |p: &VPath| p.x0 < r[0] - 3.0 && p.y0 < r[1] - 3.0 && p.x1 > r[2] + 3.0 && p.y1 > r[3] + 3.0 && !p.pts.iter().any(|(_, q)| q[0] > r[0] && q[0] < r[2] && q[1] > r[1] && q[1] < r[3]);
        let boxed = || plain && !pg.paths.iter().any(|p| !under(&bx(p)) && !round(p) && (p.x1 - p.x0).max(p.y1 - p.y0) >= 6.0 && area(&common_box(&[p.x0, p.y0 - 0.5, p.x1 + 0.5, p.y1 + 0.5], r)) > 0.0);
        let long = rows.iter().filter(|o| o.1 >= 30).count();
        // (Or a box to write in: a dotted line and its unit, "£ ………
        // million".)
        let (mut dots, mut print) = (0, 0);
        for g in pg.glyphs.iter().filter(|g| !is_space_char(g.ch) && g.cx() > r[0] && g.cx() < r[2] && g.cy() > r[1] && g.cy() < r[3]) {
            if matches!(g.ch, '.' | '…' | '_') { dots += 1 } else { print += 1 }
        }
        if plain && dots >= 10 && print <= 14 && !pg.paths.iter().any(|p| !under(&bx(p)) && !round(p) && p.y1 - p.y0 >= 3.0 && area(&common_box(&bx(p), r)) > 0.0) {
            return true;
        }
        long >= 3 && (pg.images.iter().any(under) || panel) || long >= 1 && boxed()
    };
    regions.retain(|r| !backdrop(r));
    // A ruled table with a drawing in two cells or more is a set of drawings
    // (the stages of a method, structures to choose from): one picture, its
    // letters and captions included.
    let mut picture_grids: Vec<[f32; 4]> = Vec::new();
    for g in grids.iter().chain(&cell_grids) {
        let (Some(&x0), Some(&y0), Some(&x1), Some(&y1)) = (g.xs.first(), g.ys.first(), g.xs.last(), g.ys.last()) else { continue };
        let cell = |r: &[f32; 4]| (g.xs.partition_point(|&x| x < (r[0] + r[2]) * 0.5), g.ys.partition_point(|&y| y < (r[1] + r[3]) * 0.5));
        let inside = |r: &[f32; 4]| r[0] >= x0 - 2.0 && r[1] >= y0 - 2.0 && r[2] <= x1 + 2.0 && r[3] <= y1 + 2.0;
        // (So is a small picture that is all a cell holds: the bonds at the
        // head of a table of their energies, AQA Chemistry Jun 2019 Q5.)
        let alone = |r: &&[f32; 4]| {
            let (c, k) = cell(r);
            let held = |g: &Glyph| !is_space_char(g.ch) && cell(&[g.x0, g.y0, g.x1, g.y1]) == (c, k) && inside(&[g.x0, g.y0, g.x1, g.y1]);
            r[2] - r[0] >= 14.0 && r[3] - r[1] >= 8.0 && r[2] - r[0] >= 1.5 * (r[3] - r[1]) && inside(r) && !pg.glyphs.iter().any(held)
        };
        let cells: std::collections::BTreeSet<(usize, usize)> = regions.iter().filter(|r| inside(r)).chain(pg.images.iter().filter(alone)).map(cell).collect();
        let print = pg.glyphs.iter().filter(|g| !is_space_char(g.ch) && !matches!(g.ch, '.' | '_' | '…') && g.cx() > x0 && g.cx() < x1 && g.cy() > y0 && g.cy() < y1).count();
        if cells.len() >= 2 && print <= 260 && x1 - x0 <= 0.95 * pg.width {
            regions.retain(|r| !inside(r));
            regions.push([x0, y0, x1, y1]);
            picture_grids.push([x0, y0, x1, y1]);
        }
    }
    // Boxes an arrow outside them points at are a drawing too (the two sets of
    // gametes of a Punnett square, OCR B Biology Jun 2023 P4H Q7), with the
    // boxes set close by.
    let mut pointed: Vec<[f32; 4]> = Vec::new();
    for g in grids.iter().chain(&cell_grids).filter(|g| g.xs.len() <= 7 && g.ys.len() <= 7) {
        let (Some(&x0), Some(&y0), Some(&x1), Some(&y1)) = (g.xs.first(), g.ys.first(), g.xs.last(), g.ys.last()) else { continue };
        let t = [x0, y0, x1, y1];
        if regions.iter().any(|r| box_gap(r, &t) <= 0.0) {
            continue;
        }
        for p in pg.paths.iter().filter(|p| p.stroked) {
            let b = [p.x0, p.y0, p.x1, p.y1];
            let (level, upright) = (b[2] - b[0] >= 5.0 && b[3] - b[1] <= 2.0, b[3] - b[1] >= 5.0 && b[2] - b[0] <= 2.0);
            let (mx, my) = (0.5 * (b[0] + b[2]), 0.5 * (b[1] + b[3]));
            // (Its end at the boxes, with the head on it.)
            let tip = if level && my > y0 && my < y1 {
                if mx < x0 { Some([b[2], my, x0 - b[2]]) } else if mx > x1 { Some([b[0], my, b[0] - x1]) } else { None }
            } else if upright && mx > x0 && mx < x1 {
                if my < y0 { Some([mx, b[3], y0 - b[3]]) } else if my > y1 { Some([mx, b[1], b[1] - y1]) } else { None }
            } else {
                None
            };
            let headed = |q: &[f32; 3]| pg.paths.iter().any(|h| h.x1 - h.x0 <= 12.0 && h.y1 - h.y0 <= 12.0 && has_oblique_edge(h) && h.x0 <= q[0] + 5.0 && h.x1 >= q[0] - 5.0 && h.y0 <= q[1] + 5.0 && h.y1 >= q[1] - 5.0);
            if tip.is_some_and(|q| (-2.0..=12.0).contains(&q[2]) && headed(&q)) && arrow_tipped(pg, b) {
                pointed.push(both_boxes(t, b));
                picture_grids.push(t);
            }
        }
    }
    if !pointed.is_empty() {
        for g in grids.iter().chain(&cell_grids) {
            let (Some(&x0), Some(&y0), Some(&x1), Some(&y1)) = (g.xs.first(), g.ys.first(), g.xs.last(), g.ys.last()) else { continue };
            if pointed.iter().any(|r| box_gap(r, &[x0, y0, x1, y1]) <= 14.0) && !picture_grids.contains(&[x0, y0, x1, y1]) {
                pointed.push([x0, y0, x1, y1]);
                picture_grids.push([x0, y0, x1, y1]);
            }
        }
        // (And the lone boxes and arrows beside them.)
        let beside: Vec<[f32; 4]> = pg.paths.iter().filter(|p| p.stroked && (p.x1 - p.x0 >= 10.0 && p.y1 - p.y0 >= 10.0 || arrow_tipped(pg, [p.x0, p.y0, p.x1, p.y1])) && p.x1 - p.x0 <= 0.4 * pg.width && p.y1 - p.y0 <= 0.2 * pg.height).map(|p| [p.x0, p.y0, p.x1, p.y1]).collect();
        // (Not across a line of the text.)
        let print_in = |r: &[f32; 4]| pg.glyphs.iter().filter(|g| !is_space_char(g.ch) && g.cx() > r[0] && g.cx() < r[2] && g.cy() > r[1] && g.cy() < r[3]).count();
        let joins = |r: &[f32; 4], b: &[f32; 4]| box_gap(r, b) <= 14.0 && both_boxes(*r, *b) != *r && print_in(&both_boxes(*r, *b)) <= print_in(r) + print_in(b) + 20;
        while let Some((r, b)) = pointed.iter_mut().find_map(|r| beside.iter().find(|b| joins(r, b)).map(|b| (r, b))) {
            *r = both_boxes(*r, b);
        }
        while let Some((i, j)) = (0..pointed.len()).flat_map(|i| (i + 1..pointed.len()).map(move |j| (i, j))).find(|&(i, j)| box_gap(&pointed[i], &pointed[j]) <= 14.0) {
            pointed[i] = both_boxes(pointed[i], pointed[j]);
            pointed.remove(j);
        }
        // (A table the drawing now reaches into is in it whole.)
        for g in grids.iter().chain(&cell_grids) {
            let (Some(&x0), Some(&y0), Some(&x1), Some(&y1)) = (g.xs.first(), g.ys.first(), g.xs.last(), g.ys.last()) else { continue };
            let t = [x0, y0, x1, y1];
            if let Some(r) = pointed.iter_mut().find(|r| box_gap(r, &t) <= 0.0).filter(|_| !picture_grids.contains(&t)) {
                *r = both_boxes(*r, t);
                picture_grids.push(t);
            }
        }
        regions.extend(pointed);
    }
    let pictured = |g: &TableGrid| g.xs.first().zip(g.ys.first()).is_some_and(|(x, y)| picture_grids.iter().any(|p| (p[0] - x).abs() < 0.5 && (p[1] - y).abs() < 0.5));
    // A line of the text that a drawing just runs into (the foot of a curve
    // through the sentence under it) stays whole.
    let mut run_into = vec![false; pg.glyphs.len()];
    {
        let mut rows: Vec<Vec<usize>> = Vec::new();
        let mut order: Vec<usize> = (0..pg.glyphs.len()).filter(|&i| furniture[i].is_none() && !is_space[i] && pg.glyphs[i].angle.abs() < 1.0).collect();
        order.sort_by(|&a, &b| pg.glyphs[a].x0.total_cmp(&pg.glyphs[b].x0));
        for i in order {
            let g = &pg.glyphs[i];
            let row = rows.iter_mut().find(|row| {
                let l = &pg.glyphs[*row.last().unwrap()];
                (l.oy - g.oy).abs() < 1.5 && g.x0 - l.x1 <= 1.2 * g.size.max(4.0)
            });
            match row {
                Some(row) => row.push(i),
                None => rows.push(vec![i]),
            }
        }
        for row in rows.iter().filter(|row| row.len() >= 20) {
            let (x0, x1) = (pg.glyphs[row[0]].x0, pg.glyphs[*row.last().unwrap()].x1);
            let (y, s) = (pg.glyphs[row[0]].oy, pg.glyphs[row[0]].size.max(4.0));
            for r in regions.iter().filter(|r| x0 < r[0] - 2.0 && x1 > r[0] || x1 > r[2] + 2.0 && x0 < r[2]) {
                if y >= r[3] - 0.6 * s && y - 0.7 * s <= r[3] + 2.0 || y - 0.7 * s <= r[1] + 0.6 * s && y >= r[1] - 2.0 {
                    row.iter().for_each(|&i| run_into[i] = true);
                }
            }
        }
    }
    for (i, g) in pg.glyphs.iter().enumerate() {
        if furniture[i].is_none() && !is_space[i] && !run_into[i] && regions.iter().any(|r| g.cx() >= r[0] - 2.0 && g.cx() <= r[2] + 2.0 && g.cy() >= r[1] - 2.0 && g.cy() <= r[3] + 2.0) {
            furniture[i] = Some(FurnitureKind::Figure);
        }
    }
    lp.figures = regions.clone();
    lp.inline_images = pg.inline_images.clone();
    lp.pictures = pg.images.clone();

    let active: Vec<usize> = (0..n).filter(|&i| furniture[i].is_none() && !is_space[i]).collect();
    let mut items: Vec<Item> = active.iter().map(|&i| Item::from_glyph(i, &pg.glyphs[i])).collect();

    // ── Structure recognition (innermost first) ─────────────────────────
    let mut rule_used = vec![false; pg.rules.len()];
    mark_box_edges(pg, &items, &mut rule_used);
    // Table borders are never fraction bars, overlines or radical bars.
    for g in &grids {
        for &ri in &g.rules {
            rule_used[ri] = true;
        }
    }
    // Nor is the stroke through a sign's circle: the standard state's ⦵.
    for (ri, r) in pg.rules.iter().enumerate() {
        rule_used[ri] |= pg.glyphs.iter().any(|g| matches!(g.ch, '⦵' | '⊖' | '○' | '◦' | '∅' | 'θ' | 'Θ') && (g.cy() - r.cy()).abs() <= 0.25 * (g.y1 - g.y0) && (g.cx() - 0.5 * (r.x0 + r.x1)).abs() <= 0.25 * r.w() && r.w() <= 2.5 * (g.x1 - g.x0).max(1.0));
    }
    let mut shape_used = vec![false; shapes.len()];
    items = build_bracket_pieces(pg, items);
    items = build_inner_means(pg, items, &mut rule_used, &shapes);
    loop {
        let before = items.len();
        let used_before = shape_used.iter().filter(|u| **u).count();
        items = build_vector_radicals(pg, items, &mut rule_used, &shapes, &mut shape_used);
        items = build_radicals(pg, items, &mut rule_used);
        items = build_fractions(pg, items, &mut rule_used);
        if items.len() == before && shape_used.iter().filter(|u| **u).count() == used_before {
            break;
        }
    }
    items = build_accents(pg, items, &mut rule_used);
    items = build_delimited(pg, items);
    items = build_big_op_limits(pg, items);

    // ── Tables ───────────────────────────────────────────────────────────
    // A ruled grid's cells are laid out one by one and the grid becomes a
    // single Markdown table block; rows of a table never interleave with
    // text beside it.
    let mut table_lines: Vec<LayoutLine> = Vec::new();
    // (The grid of each.)
    let mut titled: Vec<TableGrid> = Vec::new();
    // Blank axes to sketch on are answer space, like graph paper.
    let mut answer_grids: Vec<[f32; 4]> = blank_answer_axes(pg, &regions);
    answer_grids.extend(blank_corner_axes(pg, &regions));
    // Bars, points or a line plotted on them make them a chart to read: a
    // figure like any other.
    let mut charts: Vec<[f32; 4]> = Vec::new();
    answer_grids.retain(|b| {
        let chart = plotted(pg, *b, &[], &[]);
        if chart {
            charts.push(*b);
        }
        !chart
    });
    // A grid drawn cell by cell is a table only when it holds one; otherwise
    // its rectangles stay drawings, as before (a bitmap to read, a box).
    let mut cell_tables: Vec<[f32; 4]> = Vec::new();
    // The rules of a drawing (its edges, the pointers of its labels) may
    // cross like a table's: a small grid with empty cells that a drawing
    // runs into and out of is part of it.
    let of_drawing = |g: &TableGrid| {
        let (Some(&x0), Some(&y0), Some(&x1), Some(&y1)) = (g.xs.first(), g.ys.first(), g.xs.last(), g.ys.last()) else { return false };
        let b = [x0, y0, x1, y1];
        let cells = (g.xs.len() - 1) * (g.ys.len() - 1);
        let filled = g.ys.windows(2).flat_map(|y| g.xs.windows(2).map(move |x| [x[0], y[0], x[1], y[1]])).filter(|c| pg.glyphs.iter().any(|g| !is_space_char(g.ch) && g.cx() > c[0] && g.cx() < c[2] && g.cy() > c[1] && g.cy() < c[3])).count();
        cells <= 9
            && 3 * filled <= 2 * cells
            && regions.iter().any(|r| {
                let out = (b[0] - r[0]).max(b[1] - r[1]).max(r[2] - b[2]).max(r[3] - b[3]);
                let back = (r[0] - b[0]).max(r[1] - b[1]).max(b[2] - r[2]).max(b[3] - r[3]);
                box_gap(r, &b) <= 0.0 && out > 20.0 && back > 3.0
            })
    };
    for (grid, drawn_as_cells) in grids.iter().map(|g| (g, false)).chain(cell_grids.iter().map(|g| (g, true))).filter(|(g, _)| !pictured(g) && !of_drawing(g)) {
        // Row labels set just left of the grid, one per row ("R1", "15",
        // "R0" beside three rows of bit cells), are the table's first column.
        let labelled = with_row_labels(pg, grid, &items);
        let grid = labelled.as_ref().unwrap_or(grid);
        let (inside, rest): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|it| grid.contains(it.cx(), it.cy()));
        items = rest;
        let empty = inside.is_empty();
        match table_line(pg, grid, inside) {
            Ok(line) => {
                if drawn_as_cells {
                    cell_tables.push([line.x0, line.y0, line.x1, line.y1]);
                }
                lp.tables.push([line.x0, line.y0, line.x1, line.y1]);
                table_lines.push(line);
                titled.push(grid.clone());
            }
            Err(back) if drawn_as_cells => items.extend(back),
            Err(back) => {
                let rect = [grid.xs[0], grid.ys[0], grid.xs[grid.xs.len() - 1], grid.ys[grid.ys.len() - 1]];
                // An empty fine grid is graph paper to draw on; a grid with
                // text in it is that text.
                // (A curve drawn on it makes it a graph: a figure.)
                let drawn_on = regions.iter().any(|r| r[0] < rect[2] && r[2] > rect[0] && r[1] < rect[3] && r[3] > rect[1]);
                let ruled = grid.xs.len() >= 7 && grid.ys.len() >= 7 || grid.xs.len() + grid.ys.len() >= 12;
                let printed = pg.glyphs.iter().any(|g| !is_space_char(g.ch) && g.cx() > rect[0] && g.cx() < rect[2] && g.cy() > rect[1] && g.cy() < rect[3]);
                // (Shapes drawn on squared paper, each with its letter:
                // Edexcel GCSE Jun 2016 P1F Q3.)
                let lettered = || {
                    let within: Vec<&Glyph> = pg.glyphs.iter().filter(|g| !is_space_char(g.ch) && g.cx() > rect[0] && g.cx() < rect[2] && g.cy() > rect[1] && g.cy() < rect[3]).collect();
                    let cells = (grid.xs.len() - 1) * (grid.ys.len() - 1);
                    let alone = |g: &&Glyph| within.iter().filter(|o| (o.oy - g.oy).abs() < 1.0 && (o.x0 - g.x1).max(g.x0 - o.x1) < g.size).count() <= 3;
                    grid.xs.len() >= 7 && grid.ys.len() >= 7 && within.len() * 8 <= cells && within.iter().all(alone)
                };
                if !drawn_on && (ruled && (!printed || lettered()) && plotted(pg, rect, &grid.xs, &grid.ys) || holds_bars(pg, rect)) {
                    charts.push(rect);
                } else if grid.xs.len() >= 7 && grid.ys.len() >= 7 && !drawn_on && (empty || only_scales(grid, &back)) {
                    answer_grids.push(rect);
                } else if back.len() >= 2 {
                    lp.text_grids.push(rect);
                }
                items.extend(back)
            }
        }
    }
    let in_grid = |b: [f32; 4]| {
        grids
            .iter()
            .map(|g| [g.xs[0], g.ys[0], g.xs[g.xs.len() - 1], g.ys[g.ys.len() - 1]])
            .chain(cell_tables.iter().copied())
            .any(|g| b[0] >= g[0] - 2.0 && b[2] <= g[2] + 2.0 && b[1] >= g[1] - 2.0 && b[3] <= g[3] + 2.0)
    };
    lp.tick_boxes = tick_boxes(pg);
    // (A frame around the whole page is no drawing.)
    lp.drawings = pg
        .paths
        .iter()
        .map(|p| [p.x0, p.y0, p.x1, p.y1])
        .filter(|b| (b[2] - b[0]).max(b[3] - b[1]) >= 3.0 && !in_grid(*b) && (b[2] - b[0]) * (b[3] - b[1]) < 0.55 * pg.width * pg.height)
        .chain(pg.images.iter().copied())
        .collect();

    let set_as_text: Vec<[f32; 4]> = lp.tables.iter().chain(&lp.text_grids).copied().collect();
    lp.parts = drawn_parts(pg, &set_as_text, &lp.tick_boxes);

    // (A region can reach past what is drawn in it, over a white panel; its
    // labels, which are no text any more, stay in it.)
    for r in regions.iter_mut() {
        if set_as_text.iter().any(|t| box_gap(t, r) <= 0.0) {
            continue;
        }
        let clipped = |p: &DrawnPart| [p.rect[0].max(r[0]), p.rect[1].max(r[1]), p.rect[2].min(r[2]), p.rect[3].min(r[3])];
        let labels = pg.glyphs.iter().zip(&furniture).filter(|(g, f)| **f == Some(FurnitureKind::Figure) && g.cx() > r[0] && g.cx() < r[2] && g.cy() > r[1] && g.cy() < r[3]).map(|(g, _)| [g.x0.max(r[0]), g.y0.max(r[1]), g.x1.min(r[2]), g.y1.min(r[3])]);
        let ink = lp.parts.iter().map(clipped).filter(|c| c[2] > c[0] && c[3] > c[1]).chain(labels).reduce(|a, b| both_boxes(a, b));
        if let Some(ink) = ink.filter(|k| k[2] - k[0] >= 0.5 * (r[2] - r[0]) && k[3] - k[1] >= 0.5 * (r[3] - r[1])) {
            *r = ink;
        }
    }

    // ── Lines ────────────────────────────────────────────────────────────
    let lines = group_lines(pg, items);
    let mut built: Vec<LayoutLine> = Vec::new();
    for line_items in lines.into_iter().flat_map(|l| part_program_tag(pg, l)) {
        let glyphs: Vec<usize> = line_items.iter().flat_map(|it| it.glyphs.iter().copied()).collect();
        let (x0, x1, y0, y1) = union_box(&line_items);
        let first_glyph = line_items
            .iter()
            .min_by(|a, b| a.x0.partial_cmp(&b.x0).unwrap_or(std::cmp::Ordering::Equal))
            .and_then(|it| it.glyphs.first().copied());
        // (A star before a question number, "*9", may be set in the text
        // weight: the number's weight is the heading's.)
        let mut lead: Vec<usize> = glyphs.iter().copied().filter(|&g| !is_space_char(pg.glyphs[g].ch)).collect();
        lead.sort_by(|&a, &b| pg.glyphs[a].x0.total_cmp(&pg.glyphs[b].x0));
        let bold_lead = match lead.as_slice() {
            [star, digit, ..] if pg.glyphs[*star].ch == '*' && pg.glyphs[*digit].ch.is_ascii_digit() => pg.glyphs[*digit].bold,
            _ => first_glyph.map(|g| pg.glyphs[g].bold).unwrap_or(false),
        };
        // Code (a monospace line: a program, an SQL statement) is copied
        // verbatim: no maths, no Markdown interpretation.
        if let Some((text, char_width)) = code_line_text(pg, &glyphs) {
            let base = median(glyphs.iter().map(|&g| pg.glyphs[g].oy).collect());
            let size = median(glyphs.iter().map(|&g| pg.glyphs[g].size).collect());
            built.push(LayoutLine { x0, x1, y0, y1, baseline: base, size, text, glyphs, furniture: None, bold_lead, unplaced: 0, code: true, char_width });
            continue;
        }
        let (nodes, base, size, unplaced) = parse_box(pg, line_items);
        let text = printed_ticks(emit_nodes(pg, &nodes, false).trim());
        if text.is_empty() {
            continue;
        }
        built.push(LayoutLine { x0, x1, y0, y1, baseline: base, size, text, glyphs, furniture: None, bold_lead, unplaced, code: false, char_width: 0.0 });
    }
    attach_option_letters(pg, &mut built);
    letters_before_entries(pg, &mut built);
    raise_centred_numbers(pg, &mut built);
    join_wrapped_cells(pg, &mut built);
    join_two_line_sides(&mut built);
    seat_loose_stops(&mut built);
    label_arrows(pg, &mut built);
    title_tables(pg, &mut built, &mut table_lines, &titled);
    head_tables(&mut built, &lp.tables);
    seat_low_labels(pg, &mut built);
    table_of_signs(pg, &mut built);
    show_choice_boxes(pg, &mut built, &lp.tick_boxes);
    regions.extend(charts.iter().copied());
    // A drawing with a scale along it is a chart, whatever it is drawn with
    // (the lines of a spectrum are all upright: Chemistry OCR-B Jun 2022).
    let meets = |a: &[f32; 4], b: &[f32; 4]| box_gap(a, b) <= 0.0;
    for part in lp.parts.iter().filter(|p| p.kind == PartKind::Drawing && p.rect[2] - p.rect[0] >= 60.0 && p.rect[3] - p.rect[1] >= 40.0) {
        // (Its scale lines and its axis may cross like a table's: only the
        // values of the scales are printed on them.)
        let scaled = |t: &[f32; 4]| {
            let on = |g: &&Glyph| g.ch.is_alphabetic() && g.cx() > t[0] && g.cx() < t[2] && g.cy() > t[1] && g.cy() < t[3];
            let area = |b: &[f32; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
            area(&common_box(t, &part.rect)) >= 0.8 * area(t) && pg.glyphs.iter().filter(on).count() <= 8
        };
        let known = regions.iter().chain(&answer_grids).chain(&lp.tables).any(|r| meets(r, &part.rect)) || lp.text_grids.iter().any(|t| meets(t, &part.rect) && !scaled(t));
        if !known && axis_labels(pg, &built, &[part.rect]).contains(&true) && plotted(pg, part.rect, &[], &[]) {
            regions.push(part.rect);
            lp.text_grids.retain(|t| !meets(t, &part.rect));
        }
    }
    // Arrows that lead from box to box, or along a scale in its frame, make a
    // drawing of what would be a table or a boxed text (a linked list, "1 to
    // 10, very poor to very good").
    let frames = lp.parts.iter().filter(|p| p.kind == PartKind::Frame).map(|p| p.rect).chain(lp.text_grids.iter().copied());
    let arrowed: Vec<[f32; 4]> = frames.filter(|r| r[2] - r[0] >= 60.0 && r[3] - r[1] >= 20.0 && !regions.iter().any(|o| meets(o, r)) && leads_across(pg, r)).collect();
    lp.text_grids.retain(|t| !arrowed.contains(t));
    regions.extend(arrowed);
    // (So is one whose bars and scale lines cross like a table's.)
    lp.text_grids.retain(|t| {
        let printed: Vec<&Glyph> = pg.glyphs.iter().filter(|g| !is_space_char(g.ch) && g.angle.abs() < 1.0 && g.cx() > t[0] && g.cx() < t[2] && g.cy() > t[1] && g.cy() < t[3]).collect();
        let mut rows: Vec<(f32, usize)> = Vec::new();
        for g in &printed {
            match rows.iter_mut().find(|o| (o.0 - g.oy).abs() < 1.5) {
                Some(o) => o.1 += 1,
                None => rows.push((g.oy, 1)),
            }
        }
        let chart = t[2] - t[0] >= 100.0
            && t[3] - t[1] >= 60.0
            && rows.iter().all(|o| o.1 <= 24)
            && !regions.iter().chain(&answer_grids).chain(&lp.tables).any(|r| meets(r, t))
            && axis_labels(pg, &built, &[*t]).contains(&true)
            && plotted(pg, *t, &[], &[]);
        if chart {
            regions.push(*t);
        }
        !chart
    });
    for part in lp.parts.iter_mut().filter(|p| p.kind == PartKind::Frame) {
        if measured_rectangle(pg, &built, &part.rect) {
            part.kind = PartKind::Drawing;
        }
    }
    // A sign, a card or a panel in one row with a drawing, as tall as it and
    // close by, is of its set.
    loop {
        let joined = (0..regions.len()).find_map(|i| {
            let r = regions[i];
            lp.parts
                .iter()
                .map(|p| p.rect)
                .filter(|p| p[3] - p[1] >= 15.0 && (p[1] - r[1]).abs() <= 3.5 && (p[3] - r[3]).abs() <= 3.5)
                .find(|p| (p[0] - r[2]).max(r[0] - p[2]) > -1.0 && (p[0] - r[2]).max(r[0] - p[2]) <= 15.0)
                .map(|p| (i, both_boxes(r, p)))
        });
        let Some((i, r)) = joined else { break };
        regions[i] = r;
        let mut k = 0;
        regions.retain(|o| {
            k += 1;
            k - 1 == i || !(o[0] >= r[0] - 1.0 && o[1] >= r[1] - 1.0 && o[2] <= r[2] + 1.0 && o[3] <= r[3] + 1.0)
        });
    }
    let points: Vec<[f32; 4]> = built.iter().filter_map(|l| labelled_points(pg, l)).filter(|r| !regions.iter().chain(&answer_grids).chain(&lp.tables).any(|o| meets(o, r))).collect();
    regions.extend(points);
    // A matching task ("Draw one line from each …") is one picture: its
    // boxes, their words and its column headings. So is a sum or a drawing
    // to complete.
    let mut tasks = matching_tasks(pg, &built);
    tasks.extend(completion_tasks(pg, &built, &regions, &lp.tables, &grids, &lp.parts));
    tasks.extend(captioned_schemes(pg, &built, &regions, &lp.parts));
    for m in &tasks {
        regions.retain(|r| !(r[0] < m[2] && r[2] > m[0] && r[1] < m[3] && r[3] > m[1]));
    }
    regions.extend(tasks.iter().copied());
    let taken: Vec<[f32; 4]> = lp.tables.iter().chain(&lp.text_grids).chain(&answer_grids).chain(&tasks).chain(&lp.inline_images).copied().collect();
    whole_drawings(pg, &built, &mut regions, &lp.parts, &taken, &shapes);
    // Labels in a row under drawings side by side, one to each ("ethene" and
    // "ethane", "A B C D"), are printed with their drawings: in the text
    // after the picture nothing says which is whose.
    let mut captions: Vec<usize> = Vec::new();
    for (k, r, i) in chart_keys(pg, &built, &regions, &lp.parts) {
        regions[k] = both_boxes(regions[k], r);
        captions.push(i);
    }
    let rows: Vec<(usize, Vec<(usize, [f32; 4])>, Vec<(usize, [f32; 4])>)> =
        (0..built.len()).filter(|i| !captions.contains(i)).map(|i| (i, drawing_labels(pg, &built, i, &regions, false), drawing_labels(pg, &built, i, &regions, true))).filter(|r| !r.1.is_empty() || !r.2.is_empty()).collect();
    // (Between two rows of drawings, a row of labels goes with the side the
    // page's other rows are on: "A B" over the first drawings puts "C D" over
    // the next, AQA Physics Jun 2018 P2 Q20.)
    let (under, over) = (rows.iter().filter(|r| r.2.is_empty()).count(), rows.iter().filter(|r| r.1.is_empty()).count());
    for (i, up, down) in &rows {
        let gap = |set: &[(usize, [f32; 4])], below: bool| set.iter().map(|(k, b)| if below { regions[*k][1] - b[3] } else { b[1] - regions[*k][3] }).fold(0.0, f32::max);
        let below = up.is_empty() || !down.is_empty() && (over > under || over == under && gap(down, true) < gap(up, false));
        // (With another drawing as near on its other side, a row is not told
        // whose it is.)
        let set = if below { down } else { up };
        let l = &built[*i];
        let other = regions.iter().enumerate().any(|(k, r)| {
            let gap = if below { l.y0 - r[3] } else { r[1] - l.y1 };
            !set.iter().any(|(n, _)| *n == k) && r[0] < l.x1 && r[2] > l.x0 && (-0.5 * l.size..=4.0 * l.size).contains(&gap)
        });
        if other && (up.is_empty() || down.is_empty()) && (if below { over <= 1 } else { under <= 1 }) {
            continue;
        }
        for (k, b) in set {
            regions[*k] = both_boxes(regions[*k], b);
            captions.push(*i);
        }
        // (A label of two lines goes whole: "Solution of compound" over
        // "dissolved in dilute hydrochloric acid", OCR A Chemistry Jun 2024
        // P2 Q21.)
        let next = (*i + 1..built.len()).find(|&n| built[n].x0 < l.x1 && built[n].x1 > l.x0).filter(|n| !below && !captions.contains(n));
        if let Some((n, rest)) = next.and_then(|n| Some((n, second_lines(pg, &built[n], up)?))) {
            for (k, b) in rest {
                regions[k] = both_boxes(regions[k], &b);
            }
            captions.push(n);
        }
    }
    for (r, letters) in lettered_drawings(&built, &regions, &lp.parts) {
        regions[r.0] = r.1;
        captions.extend(letters);
    }
    lp.figures = regions.clone();
    // (A periodic table set sideways is ruled like graph paper, and printed
    // on.)
    let blank = |b: &[f32; 4]| {
        let print = pg.glyphs.iter().filter(|g| !is_space_char(g.ch) && g.cx() > b[0] && g.cx() < b[2] && g.cy() > b[1] && g.cy() < b[3]);
        print.clone().count() == 0 || print.filter(|g| g.angle.abs() > 1.0).count() == 0
    };
    lp.blank_grids = answer_grids.iter().copied().filter(blank).collect();
    // ("© OCR 2018" at the foot of the page, level with its last answer line.)
    static CREDIT_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\$\{\}_\{\\text\{©\}[^$]*\$\s*").unwrap());
    for l in built.iter_mut().filter(|l| !l.code) {
        if let Some(m) = CREDIT_RE.find(&l.text).filter(|m| m.end() < l.text.len()) {
            l.text = l.text[m.end()..].to_string();
        }
        if let Some(text) = even_dots(&l.text) {
            l.text = text;
        }
    }
    let mut added = part_axis_names(pg, &mut built, &[regions.as_slice(), answer_grids.as_slice()].concat());
    added.extend(part_columns(pg, &mut built, &regions));
    for at in added {
        captions.iter_mut().filter(|c| **c >= at).for_each(|c| *c += 1);
    }
    let mut kinds: Vec<Option<FurnitureKind>> = (0..built.len()).map(|i| classify_line_furniture(pg, &built, i, &rule_used, &regions, &answer_grids, &charts)).collect();
    for (kind, l) in kinds.iter_mut().zip(&built) {
        let (cx, cy) = ((l.x0 + l.x1) * 0.5, (l.y0 + l.y1) * 0.5);
        if tasks.iter().any(|m| cx > m[0] && cx < m[2] && cy > m[1] && cy < m[3]) {
            *kind = Some(FurnitureKind::Figure);
        }
    }
    // ("Figure 1  Figure 2" stays in the text too, which refers to them.)
    for &i in &captions {
        if !kept_beside_figure(pg.width, &built[i]) {
            kinds[i] = Some(FurnitureKind::Figure);
        }
    }
    for (i, label) in axis_labels(pg, &built, &regions).into_iter().enumerate() {
        if label && !matches!(kinds[i], Some(k) if k != FurnitureKind::AnswerLine) {
            kinds[i] = Some(FurnitureKind::Figure);
        }
    }
    for (i, label) in axis_labels(pg, &built, &answer_grids).into_iter().enumerate() {
        if label && kinds[i].is_none() {
            kinds[i] = Some(FurnitureKind::AnswerLine);
        }
    }
    // A short line set against a figure's labels belongs to the figure too
    // (an axis title beyond its tick values, "Velocity (m/s)" left of the
    // scale).
    let lettering: Vec<[f32; 4]> = pg.glyphs.iter().zip(&furniture).filter(|(g, k)| **k == Some(FurnitureKind::Figure) && !is_space_char(g.ch)).map(|(g, _)| [g.x0, g.y0, g.x1, g.y1]).collect();
    for _ in 0..2 {
        let labels: Vec<[f32; 4]> = (0..built.len()).filter(|&i| kinds[i] == Some(FurnitureKind::Figure)).map(|i| [built[i].x0, built[i].y0, built[i].x1, built[i].y1]).collect();
        for i in 0..built.len() {
            let l = &built[i];
            let printed = l.glyphs.iter().filter(|&&g| !is_space_char(pg.glyphs[g].ch)).count();
            // (A bold number tight over or under one is an atom's: "1" to "4"
            // on the molecule of OCR A Chemistry Jun 2017 Q6.)
            let s = l.size.max(4.0);
            let atom = printed <= 2 && plain_line(&l.text).bytes().all(|c| c.is_ascii_digit()) && lettering.iter().any(|b| l.x0 <= b[2] && l.x1 >= b[0] && (b[1] - l.y1).max(l.y0 - b[3]) <= 0.4 * s);
            if kinds[i].is_some() || l.code || printed > 24 || l.bold_lead && !atom && !points_into(pg, &furniture, l, &regions) || kept_beside_figure(pg.width, l) || reads_as_sentence(pg, &built, l) {
                continue;
            }
            let near = labels.iter().any(|b| l.x0 <= b[2] + 1.5 * s && l.x1 >= b[0] - 1.5 * s && l.y0 <= b[3] + 1.5 * s && l.y1 >= b[1] - 1.5 * s);
            if near || atom || printed == 1 && points_into(pg, &furniture, l, &regions) {
                kinds[i] = Some(FurnitureKind::Figure);
            }
        }
    }
    for i in asked_letters(&built, &kinds) {
        let letter = built[i].glyphs[0];
        // (With the marks printed at the end of its line.)
        let tag = plain_line(&built[i].text).trim_end().rfind('[').map(|at| plain_line(&built[i].text).trim_end()[at..].to_string()).filter(|t| t.ends_with(']'));
        built[i].text = match &tag {
            Some(tag) => format!("{} {tag}", pg.glyphs[letter].ch),
            None => pg.glyphs[letter].ch.to_string(),
        };
        let from = built[i].glyphs.iter().rposition(|&g| pg.glyphs[g].ch == '[').filter(|_| tag.is_some()).unwrap_or(built[i].glyphs.len());
        let kept: Vec<usize> = std::iter::once(letter).chain(built[i].glyphs[from..].iter().copied()).collect();
        built[i].x1 = kept.iter().map(|&g| pg.glyphs[g].x1).fold(f32::MIN, f32::max);
        built[i].glyphs = kept;
        kinds[i] = None;
    }
    let ruled: Vec<Option<String>> = (0..built.len()).map(|i| kinds[i].is_none().then(|| ruled_gaps(pg, &built, i, &rule_used)).flatten()).collect();
    // A sentence whose gap has the next line to itself, but for its full stop.
    let below: Vec<Option<usize>> = (0..built.len()).map(|i| (kinds[i].is_none() && ruled[i].is_none()).then(|| gap_on_next_line(pg, &built, i, &rule_used)).flatten()).collect();
    for (i, stop) in below.iter().enumerate() {
        if let Some(stop) = *stop {
            built[i].text = format!("{} {DRAWN_GAP} .", built[i].text.trim_end());
            kinds[stop] = Some(FurnitureKind::AnswerLine);
        }
    }
    for ((mut line, mut kind), ruled) in built.into_iter().zip(kinds).zip(ruled) {
        let plain = line.text.replace('$', "");
        if let Some(bounds) = kind.is_none().then(|| BOUNDS_RE.captures(&plain)).flatten() {
            line.text = format!("{DRAWN_GAP} ${}$ {DRAWN_GAP} {}", bounds[1].trim(), &bounds[2]).trim_end().to_string();
        }
        if let Some(text) = ruled {
            // (A quantity to write down, "Volume = ______ cm³", is answer
            // space like one set in dots.)
            if dotted_answer_prompt(&text).is_some() && !text.starts_with(COMPLETED) {
                kind = Some(FurnitureKind::AnswerPrompt);
            } else {
                line.text = text.trim_start_matches(COMPLETED).to_string();
            }
        }
        line.furniture = kind;
        // The allocation that closes a line of answer space is the
        // question's: it stays a body line of its own.
        if let Some(tag) = matches!(kind, Some(FurnitureKind::AnswerLine | FurnitureKind::AnswerPrompt))
            .then(|| answer_space_tag(&line.text).or_else(|| ANSWER_LABEL_RE.captures(plain_line(&line.text).replace('$', "").trim())?.get(1).map(|m| m.as_str().to_string())))
            .flatten()
        {
            let open = if tag.starts_with('(') { '(' } else { '[' };
            // (Its glyphs are the last opening bracket's and those after it.)
            let from = line.glyphs.iter().copied().filter(|&g| pg.glyphs[g].ch == open).map(|g| pg.glyphs[g].x0).reduce(f32::max);
            if let Some(from) = from {
                let (glyphs, rest): (Vec<usize>, Vec<usize>) = line.glyphs.iter().copied().partition(|&g| pg.glyphs[g].x0 >= from - 0.5);
                let x0 = glyphs.iter().map(|&g| pg.glyphs[g].x0).fold(f32::MAX, f32::min);
                let x1 = glyphs.iter().map(|&g| pg.glyphs[g].x1).fold(f32::MIN, f32::max);
                lp.lines.push(LayoutLine { x0, x1, text: tag, glyphs, furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0, ..line.clone() });
                line.glyphs = rest;
            }
        }
        if line.furniture.is_some() {
            lp.furniture.push(line);
        } else {
            lp.lines.push(line);
        }
    }
    // Glyph-level furniture, grouped per baseline for the debug view.
    let mut f_items: Vec<usize> = (0..n).filter(|&i| furniture[i].is_some() && !is_space[i]).collect();
    f_items.sort_by(|&a, &b| {
        (pg.glyphs[a].oy, pg.glyphs[a].x0).partial_cmp(&(pg.glyphs[b].oy, pg.glyphs[b].x0)).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut k = 0;
    while k < f_items.len() {
        let kind = furniture[f_items[k]];
        let mut j = k;
        let mut text = String::new();
        while j < f_items.len() && furniture[f_items[j]] == kind && (pg.glyphs[f_items[j]].oy - pg.glyphs[f_items[k]].oy).abs() < 2.0 {
            text.push(pg.glyphs[f_items[j]].ch);
            j += 1;
        }
        let g = &pg.glyphs[f_items[k]];
        lp.furniture.push(LayoutLine {
            x0: g.x0,
            x1: g.x1,
            y0: g.y0,
            y1: g.y1,
            baseline: g.oy,
            size: g.size,
            text,
            glyphs: f_items[k..j].to_vec(),
            furniture: kind,
            bold_lead: false,
            unplaced: 0,
            code: false,
            char_width: 0.0,
        });
        k = j.max(k + 1);
    }
    lp.lines.extend(table_lines);
    lp.lines.sort_by(|a, b| a.baseline.partial_cmp(&b.baseline).unwrap_or(std::cmp::Ordering::Equal));
    join_lone_bullets(&mut lp.lines);
    show_example_answers(pg, &mut lp.lines);
    name_paragraphs(pg, &mut lp.lines);
    lp.line_numbers = take_line_numbers(pg, &mut lp.lines);
    lp.flow = crate::flow::flowing_lines(pg, &lp.lines, &lp.line_numbers);
    lp.typed = crate::emphasis::typed_letters(pg, &lp.lines);
    lp.runs = text_runs(pg, &lp);
    lp.turned_lines = turned_lines(pg);
    lp.differences = lp.lines.iter().flat_map(|l| printed_differences(pg, l)).collect();
    lp.upright_digits = pg.glyphs.iter().filter(|g| g.ch.is_ascii_digit() && g.angle.abs() < 5.0).map(|g| [g.cx(), g.cy()]).collect();
    lp.sideways = pg.glyphs.iter().filter(|g| !is_space_char(g.ch)).filter_map(|g| Some(([g.cx(), g.cy()], quarter_turns(g.angle)?))).collect();
    let ladders = level_ladders(&lp);
    lp.parts.extend(ladders);
    let (blank, strays, small) = stray_drawings(pg, &lp, &shapes, &answer_grids);
    lp.blank_strays = blank;
    lp.strays = strays;
    lp.small_strays = small;
    if names_unsure(pg) {
        let bar_code = pg.glyphs.iter().zip(&furniture).filter(|(g, f)| **f == Some(FurnitureKind::Barcode) && g.y1 < 0.5 * pg.height).map(|(g, _)| g.y1).fold(0.0, f32::max);
        picture_unread_text(&mut lp, bar_code);
    }
    lp
}

/// The bars of a bar code set as letters of a font of their own (no name for
/// any of them), and the number printed with it ("* 0000800000002 *", CIE
/// from 2025).
fn font_barcodes(pg: &PageGlyphs) -> Vec<usize> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for (i, g) in pg.glyphs.iter().enumerate().filter(|(_, g)| !is_space_char(g.ch) && g.angle.abs() < 1.0) {
        match rows.iter_mut().find(|r| (pg.glyphs[r[0]].oy - g.oy).abs() < 0.5 && pg.glyphs[r[0]].font == g.font) {
            Some(r) => r.push(i),
            None => rows.push(vec![i]),
        }
    }
    let edge = |g: &Glyph| g.y1 < 0.09 * pg.height || g.y0 > 0.91 * pg.height;
    let mut out = Vec::new();
    for row in rows.iter().filter(|r| r.len() >= 10 && edge(&pg.glyphs[r[0]])) {
        let bars = row.iter().all(|&i| pg.glyphs[i].ch == UNKNOWN_GLYPH);
        let numbers: String = row.iter().map(|&i| pg.glyphs[i].ch).collect();
        let inner = numbers.trim_matches('*');
        let number = numbers.starts_with('*') && numbers.ends_with('*') && inner.len() >= 8 && inner.chars().all(|c| c.is_ascii_digit());
        if bars || number {
            out.extend(row);
        }
    }
    out
}

/// Most of the page is set in a font that the program joining the paper's
/// pages made of all its fonts ("AllAndNone", CIE from 2025), whose names
/// for its signs were guessed from their looks: "r > 0" reads "r 2 0", and
/// "−π ≤ θ" reads "-r G i". (Its digits and capitals read right.)
fn names_unsure(pg: &PageGlyphs) -> bool {
    let (mut unsure, mut all) = (0, 0);
    for g in pg.glyphs.iter().filter(|g| !is_space_char(g.ch)) {
        all += 1;
        unsure += usize::from(joined_font(g));
    }
    unsure >= 20 && 2 * unsure >= all
}

fn joined_font(g: &Glyph) -> bool {
    g.font.starts_with("AllAndNone")
}

/// What little of a page is set in that font, where the rest is not, cannot
/// be read either: its signs and small letters are unknown.
fn doubt_joined_font(out: &mut PageGlyphs) {
    if names_unsure(out) {
        return;
    }
    for g in out.glyphs.iter_mut().filter(|g| joined_font(g) && !is_space_char(g.ch) && !g.ch.is_ascii_digit() && !g.ch.is_uppercase()) {
        g.ch = UNKNOWN_GLYPH;
    }
}

/// Turns the text of a page that cannot be read reliably into pictures of
/// it, one for each question or part, with the question's number and the
/// marks as text: the map of the paper needs them, and they are digits. (A
/// part's label is in its picture.)
/// `top`: where the page's bar code ends.
fn picture_unread_text(lp: &mut LayoutPage, top: f32) {
    static LABEL_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(\d{1,2}\b)?\s*(\((?:[a-h]|[ivx]{1,4})\))?\s*(\((?:[ivx]{1,4})\))?").unwrap());
    static MARKS_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\[\d{1,2}\]$").unwrap());
    let mut blocks: Vec<(Vec<String>, Vec<String>, [f32; 4], f32)> = Vec::new();
    let lines = std::mem::take(&mut lp.lines);
    let column = lines.iter().map(|l| l.x0).fold(f32::MAX, f32::min);
    for l in &lines {
        let t = plain_line(&l.text);
        let c = LABEL_RE.captures(&t);
        let label = |i: usize| c.as_ref().and_then(|c| c.get(i)).map(|m| m.as_str().to_string());
        let number = label(1).filter(|_| l.x0 <= column + 12.0);
        let labels: Vec<String> = if number.is_some() || label(1).is_none() { number.into_iter().chain(label(2)).chain(label(3)).collect() } else { Vec::new() };
        let marks = MARKS_RE.find(t.trim_end()).map(|m| m.as_str().to_string());
        let b = [l.x0, l.y0, l.x1, l.y1];
        // (Tall brackets and integrals reach over the lines about them.)
        match blocks.last_mut() {
            Some(o) if labels.is_empty() && o.1.is_empty() && l.y0 - o.2[3] <= 3.0 * l.size.min(12.0) => {
                o.2 = both_boxes(o.2, b);
                o.1.extend(marks);
            }
            _ => blocks.push((labels, marks.into_iter().collect(), b, l.size)),
        }
    }
    // A drawing goes with the text over it.
    for f in std::mem::take(&mut lp.figures) {
        match blocks.iter_mut().filter(|o| o.2[1] <= f[1]).next_back() {
            Some(o) => o.2 = both_boxes(o.2, f),
            None => lp.figures.push(f),
        }
    }
    let line = |text: String, x0: f32, y: f32, size: f32| LayoutLine { x0, x1: x0 + 1.0, y0: y - 0.2, y1: y, baseline: y, size, text, glyphs: Vec::new(), furniture: None, bold_lead: true, unplaced: 0, code: false, char_width: 0.0 };
    for (labels, marks, b, size) in blocks {
        let r = [b[0] - 3.0, (b[1] - 3.0).max(top + 0.5), b[2] + 3.0, b[3] + 3.0];
        if let Some(number) = labels.into_iter().next().filter(|n| n.starts_with(|c: char| c.is_ascii_digit())) {
            lp.lines.push(line(number, b[0], r[1] - 0.3, size));
        }
        lp.figures.push(r);
        lp.lines.extend(marks.into_iter().map(|m| line(m, b[2] - 20.0, r[3] + 0.5, size)));
    }
    lp.runs.clear();
    lp.parts.clear();
    lp.strays.clear();
    lp.blank_strays.clear();
    lp.small_strays.clear();
    lp.turned_lines.clear();
    lp.flow.clear();
    lp.typed.clear();
    (lp.ocr, lp.pictured) = (true, true);
}

/// A bullet of a smaller size, set a little above the line it opens, stands
/// on that line.
fn join_lone_bullets(lines: &mut Vec<LayoutLine>) {
    let mut i = 0;
    while i < lines.len() {
        let b = &lines[i];
        let mid = 0.5 * (b.y0 + b.y1);
        let host = if b.furniture.is_none() && !b.glyphs.is_empty() && matches!(b.text.trim(), "•" | "●" | "▪" | "■" | "◦" | "○") {
            lines.iter().enumerate().filter(|(j, l)| *j != i && l.furniture.is_none() && !l.code && l.y0 - 1.0 <= mid && l.y1 + 1.0 >= mid && l.x0 > b.x1 && l.x0 - b.x1 <= 4.0 * l.size && !l.text.trim_start().starts_with(['•', '|'])).min_by(|p, q| p.1.x0.total_cmp(&q.1.x0)).map(|(j, _)| j)
        } else {
            None
        };
        let Some(j) = host else {
            i += 1;
            continue;
        };
        let b = lines.remove(i);
        let l = &mut lines[j - usize::from(j > i)];
        l.text = format!("• {}", l.text.trim_start());
        l.glyphs.splice(0..0, b.glyphs);
        l.x0 = b.x0;
    }
}

/// An article whose paragraphs are numbered down its margin, under the
/// heading "Paragraph" (WJEC Physics Unit 3): each number stands level with
/// the middle of its paragraph, inside a sentence of the text. It becomes the
/// paragraph's title, as the questions name it ("see paragraph 4").
fn name_paragraphs(pg: &PageGlyphs, lines: &mut Vec<LayoutLine>) {
    let mut heads: Vec<(f32, f32, f32)> = lines.iter().filter(|l| l.furniture.is_none() && plain_line(&l.text).trim() == "Paragraph" && l.x0 > 0.6 * pg.width).map(|l| (l.y1, l.x0, l.x1)).collect();
    heads.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (h, &(top, x0, x1)) in heads.iter().enumerate() {
        let foot = heads.get(h + 1).map_or(f32::MAX, |n| n.0);
        // The line, number and digits of each, and whether it stands alone.
        let mut found: Vec<(usize, u32, Vec<usize>, bool)> = Vec::new();
        for (i, l) in lines.iter().enumerate().filter(|(_, l)| l.y0 > top - 1.0 && l.y1 < foot && !l.code && !l.text.starts_with('|')) {
            let mut inside: Vec<usize> = l.glyphs.iter().copied().filter(|&g| !is_space_char(pg.glyphs[g].ch) && pg.glyphs[g].x0 >= x0 - 1.0 && pg.glyphs[g].x1 <= x1 + 2.0).collect();
            inside.sort_by(|&a, &b| pg.glyphs[a].x0.total_cmp(&pg.glyphs[b].x0));
            // (The digits that close the line, clear of its text.)
            let from = inside.iter().rposition(|&g| !pg.glyphs[g].ch.is_ascii_digit()).map_or(0, |k| k + 1);
            let digits = inside.split_off(from);
            let Some(&first) = digits.first() else { continue };
            let before = l.glyphs.iter().filter(|g| !digits.contains(g) && !is_space_char(pg.glyphs[**g].ch)).map(|&g| pg.glyphs[g].x1).fold(f32::MIN, f32::max);
            let n: String = digits.iter().map(|&g| pg.glyphs[g].ch).collect();
            if digits.len() <= 2 && pg.glyphs[first].x0 - before >= 3.0 && pg.glyphs[digits[digits.len() - 1]].x1 >= x1 - 6.0 {
                found.push((i, n.parse().unwrap_or(0), digits, before == f32::MIN));
            }
        }
        if found.is_empty() || found[0].1 == 0 || found.windows(2).any(|w| w[1].1 != w[0].1 + 1) {
            continue;
        }
        let at: Vec<f32> = found.iter().map(|f| pg.glyphs[f.2[0]].oy).collect();
        let mut titles: Vec<LayoutLine> = Vec::new();
        let mut spent: Vec<usize> = Vec::new();
        for (k, (i, n, digits, alone)) in found.iter().enumerate() {
            // The paragraph opens after the first gap in the text since the
            // number before it.
            let from = if k == 0 { top } else { at[k - 1] };
            let s = lines[*i].size.max(4.0);
            let mut between: Vec<&LayoutLine> = lines.iter().enumerate().filter(|(j, l)| !found.iter().any(|f| f.0 == *j && f.3) && l.furniture.is_none() && !l.glyphs.is_empty() && l.baseline <= at[k] + 0.6 * s && if k == 0 { l.y0 >= top - 1.0 } else { l.baseline >= from - 0.1 * s } && !FIGURE_LABEL_KEEP_RE.is_match(plain_line(&l.text).trim())).map(|(_, l)| l).collect();
            between.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
            // (A label of a drawing between them is in no paragraph.)
            let Some(edge) = between.iter().min_by(|a, b| (a.baseline - at[k]).abs().total_cmp(&(b.baseline - at[k]).abs())).map(|l| l.x0) else { continue };
            let aligned = |l: &LayoutLine| (l.x0 - edge).abs() <= 3.0 * s;
            // (Not between the items of a list.)
            let item = |l: &LayoutLine| l.text.trim_start_matches('*').split_once('.').is_some_and(|(n, _)| n.parse::<u32>().is_ok_and(|n| n > 1));
            let opens = if k == 0 { between.iter().find(|l| aligned(l)) } else { between.windows(2).find(|w| w[1].baseline - w[0].baseline > 1.35 * s && aligned(w[1]) && !item(w[1])).map(|w| &w[1]) };
            let Some(first) = opens else { continue };
            titles.push(LayoutLine { x1: first.x0 + 5.0 * s, y1: first.y0, y0: first.y0 - 0.5, baseline: first.baseline - 0.2, text: format!("Paragraph {n}"), glyphs: digits.clone(), bold_lead: false, unplaced: 0, code: false, char_width: 0.0, ..(*first).clone() });
            if *alone {
                spent.push(*i);
            }
        }
        if titles.len() < found.len() {
            continue;
        }
        for (i, n, digits, alone) in &found {
            let l = &mut lines[*i];
            if !alone {
                if let Some(t) = l.text.trim_end().strip_suffix(&n.to_string()).map(|t| t.trim_end().to_string()) {
                    l.text = t;
                    l.glyphs.retain(|g| !digits.contains(g));
                    l.x1 = l.glyphs.iter().map(|&g| pg.glyphs[g].x1).fold(l.x0, f32::max);
                }
            }
        }
        let head = lines.iter().position(|l| l.y1 == top && l.x0 == x0);
        spent.extend(head);
        spent.sort_unstable();
        for &i in spent.iter().rev() {
            lines.remove(i);
        }
        lines.extend(titles);
        lines.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
    }
}

/// Takes the numbers of a source text's lines (5, 10, 15 … down its left or
/// right margin) out of the lines they stand level with. They are told by
/// their column, with no text in it, and by the lines between them: five from
/// one to the next.
fn take_line_numbers(pg: &PageGlyphs, lines: &mut Vec<LayoutLine>) -> std::collections::BTreeMap<usize, u32> {
    struct Number {
        line: usize,
        n: u32,
        glyphs: Vec<usize>,
        x: [f32; 2],
        y: f32,
        alone: bool,
        left: bool,
        /// Close behind the text of a full line ("have triumphed in 10").
        tight: bool,
    }
    let text = |l: &LayoutLine| !l.code && !l.glyphs.is_empty() && !l.text.trim_start().starts_with('|');
    let mut found: Vec<Number> = Vec::new();
    for (i, l) in lines.iter().enumerate().filter(|(_, l)| text(l)) {
        let mut gs: Vec<usize> = l.glyphs.iter().copied().filter(|&g| !is_space_char(pg.glyphs[g].ch)).collect();
        gs.sort_by(|&a, &b| pg.glyphs[a].x0.total_cmp(&pg.glyphs[b].x0));
        for left in [true, false] {
            if !left {
                gs.reverse();
            }
            // (Up to a gap: "to create 100 000    15".)
            let apart = |a: &Glyph, b: &Glyph| a.x0.max(b.x0) - a.x1.min(b.x1) > 1.2 * a.size.max(4.0);
            let digits: Vec<usize> = gs.chunk_by(|&a, &b| !apart(&pg.glyphs[a], &pg.glyphs[b])).next().unwrap_or_default().iter().copied().take_while(|&g| pg.glyphs[g].ch.is_ascii_digit()).collect();
            let alone = digits.len() == gs.len();
            if digits.is_empty() || digits.len() > 3 || alone && !left {
                continue;
            }
            let x = [digits.iter().map(|&g| pg.glyphs[g].x0).fold(f32::MAX, f32::min), digits.iter().map(|&g| pg.glyphs[g].x1).fold(f32::MIN, f32::max)];
            let mut tight = false;
            if !alone {
                let next = &pg.glyphs[gs[digits.len()]];
                let gap = if left { next.x0 - x[1] } else { x[0] - next.x1 };
                tight = gap < 5.0;
                if gap < 2.0 || tight && left {
                    continue;
                }
            }
            let mut written: String = digits.iter().map(|&g| pg.glyphs[g].ch).collect();
            if !left {
                written = written.chars().rev().collect();
            }
            let n: u32 = written.parse().unwrap_or(0);
            if n == 1 || n > 0 && n % 5 == 0 && !written.starts_with('0') {
                found.push(Number { line: i, n, glyphs: digits, x, y: (l.y0 + l.y1) * 0.5, alone, left, tight });
            }
        }
    }
    let mut taken: Vec<usize> = Vec::new();
    for left in [true, false] {
        let side: Vec<usize> = (0..found.len()).filter(|&k| found[k].alone || found[k].left == left).collect();
        for &k in &side {
            let mut column: Vec<usize> = side.iter().copied().filter(|&o| !taken.contains(&o) && ((found[o].x[1] - found[k].x[1]).abs() <= 2.5 || (found[o].x[0] - found[k].x[0]).abs() <= 2.5)).collect();
            column.sort_by(|&a, &b| found[a].y.total_cmp(&found[b].y));
            // (Each text of the page counts its lines from the first again.)
            let column = column.chunk_by(|&a, &b| found[a].n < found[b].n && found[b].n - found[a].n <= 15).find(|run| run.contains(&k)).map(<[usize]>::to_vec).unwrap_or_default();
            if column.iter().filter(|&&c| !found[c].tight).count() < 2 {
                continue;
            }
            let (x0, x1) = column.iter().fold((f32::MAX, f32::MIN), |a, &c| (a.0.min(found[c].x[0]), a.1.max(found[c].x[1])));
            let (top, foot) = (found[column[0]].y, found[column[column.len() - 1]].y);
            let numbers: Vec<usize> = column.iter().flat_map(|&c| found[c].glyphs.iter().copied()).collect();
            // The text's own lines beside the column.
            let beside: Vec<f32> = lines
                .iter()
                .enumerate()
                .filter(|(i, l)| text(l) && !column.iter().any(|&c| found[c].alone && found[c].line == *i))
                .map(|(_, l)| (l.y0 + l.y1) * 0.5)
                .collect();
            let clear = lines.iter().filter(|l| !l.glyphs.is_empty() && l.y1 > top - 2.0 && l.y0 < foot + 2.0).flat_map(|l| l.glyphs.iter()).filter(|g| !numbers.contains(g) && !is_space_char(pg.glyphs[**g].ch)).all(|&g| if left { pg.glyphs[g].x0 >= x1 + 2.0 } else { pg.glyphs[g].x1 <= x0 - 2.0 });
            let between: Vec<(usize, usize)> = column
                .windows(2)
                .map(|w| {
                    let (a, b) = (&found[w[0]], &found[w[1]]);
                    (beside.iter().filter(|y| **y > a.y + 4.0 && **y <= b.y + 4.0).count(), (b.n - a.n) as usize)
                })
                .collect();
            if clear && between.iter().all(|(lines, n)| lines + 1 >= *n) && between.iter().any(|(lines, n)| lines.abs_diff(*n) <= 1) {
                taken.extend(column);
            }
        }
    }
    // One number by itself, of a text too short for two or one that goes on
    // from the page before: set clear of every line's end, in the middle of a
    // sentence. (An allocation ends one.)
    for k in (0..found.len()).filter(|&k| !found[k].left && !found[k].alone && !found[k].tight).collect::<Vec<_>>() {
        let c = &found[k];
        let host = &lines[c.line];
        let s = host.size.max(4.0);
        let ends = |l: &LayoutLine| l.glyphs.iter().filter(|g| !c.glyphs.contains(g) && !is_space_char(pg.glyphs[**g].ch)).map(|&g| pg.glyphs[g].x1).fold(f32::MIN, f32::max);
        let near = |l: &&LayoutLine| text(l) && !std::ptr::eq(*l, host) && ((l.y0 + l.y1) * 0.5 - c.y).abs() <= 8.0 * s && (l.size - host.size).abs() <= 1.0;
        let said = host.text.trim().trim_end_matches(|ch: char| ch.is_ascii_digit()).trim_end();
        let next = lines.iter().filter(|l| text(l) && l.y0 + l.y1 > host.y0 + host.y1 + s && l.x0 < host.x1).min_by(|a, b| a.y0.total_cmp(&b.y0)).map(|l| l.text.trim());
        let open = said.split_whitespace().count() >= 6 && said.ends_with(|ch: char| ch.is_lowercase() || ch == ',' || ch.is_ascii_digit()) && next.is_some_and(|t| t.starts_with(|ch: char| ch.is_lowercase() || ch.is_ascii_digit()));
        if !taken.contains(&k) && c.x[0] - ends(host) >= 1.2 * s && open && lines.iter().filter(near).count() >= 2 && lines.iter().filter(near).all(|l| ends(l) <= c.x[0] - 2.0 || taken.iter().any(|&t| std::ptr::eq(&lines[found[t].line], l))) {
            taken.push(k);
        }
    }
    let mut numbers: std::collections::BTreeMap<usize, u32> = std::collections::BTreeMap::new();
    let mut spent: Vec<usize> = Vec::new();
    for &k in &taken {
        let c = &found[k];
        if c.alone {
            // (Set a little off the line it counts.)
            let host = lines.iter().enumerate().filter(|(i, l)| *i != c.line && text(l)).map(|(i, l)| (i, ((l.y0 + l.y1) * 0.5 - c.y).abs(), l.size)).min_by(|a, b| a.1.total_cmp(&b.1)).filter(|h| h.1 <= 0.8 * h.2.max(4.0));
            if let Some((i, ..)) = host {
                numbers.insert(i, c.n);
                spent.push(c.line);
            }
            continue;
        }
        let l = &mut lines[c.line];
        let n = c.n.to_string();
        let t = l.text.trim();
        let rest = if c.left {
            t.strip_prefix(n.as_str()).or_else(|| t.strip_prefix(format!("$\\mathbf{{{n}}}$").as_str())).map(|r| r.trim_start())
        } else {
            t.strip_suffix(n.as_str()).map(|r| r.trim_end())
        };
        let Some(rest) = rest.map(str::to_string).filter(|r| !r.is_empty()) else { continue };
        l.text = rest;
        l.glyphs.retain(|g| !c.glyphs.contains(g));
        l.x0 = l.glyphs.iter().map(|&g| pg.glyphs[g].x0).fold(f32::MAX, f32::min);
        l.x1 = l.glyphs.iter().map(|&g| pg.glyphs[g].x1).fold(f32::MIN, f32::max);
        if c.left {
            l.bold_lead = l.glyphs.iter().filter(|&&g| !is_space_char(pg.glyphs[g].ch)).min_by(|&&a, &&b| pg.glyphs[a].x0.total_cmp(&pg.glyphs[b].x0)).is_some_and(|&g| pg.glyphs[g].bold);
        }
        numbers.insert(c.line, c.n);
    }
    // (The lines the numbers stood on by themselves are gone.)
    spent.sort_unstable();
    for &i in spent.iter().rev() {
        lines.remove(i);
    }
    numbers.into_iter().map(|(i, n)| (i - spent.iter().filter(|&&s| s < i).count(), n)).collect()
}

/// Rules of one length one over another, their values set at their ends: the
/// levels of an energy diagram.
fn level_ladders(lp: &LayoutPage) -> Vec<DrawnPart> {
    let rules: Vec<[f32; 4]> = lp.parts.iter().filter(|p| p.kind == PartKind::Rule && (40.0..=0.45 * lp.width).contains(&(p.rect[2] - p.rect[0]))).map(|p| p.rect).collect();
    let mut out: Vec<DrawnPart> = Vec::new();
    for r in &rules {
        let set: Vec<&[f32; 4]> = rules.iter().filter(|o| (o[0] - r[0]).abs() <= 2.0 && (o[2] - r[2]).abs() <= 2.0).collect();
        let b = set.iter().fold(*r, |a, o| [a[0], a[1].min(o[1]), a[2], a[3].max(o[3])]);
        if set.len() < 3 || out.iter().any(|p| box_gap(&p.rect, &b) <= 0.0) || b[3] - b[1] > 0.5 * lp.height {
            continue;
        }
        let named = |o: &&&[f32; 4]| {
            let y = (o[1] + o[3]) * 0.5;
            lp.runs.iter().any(|t| !t.prose && t.chars <= 12 && t.rect[1] <= y && t.rect[3] >= y && ((0.0..=16.0).contains(&(t.rect[0] - o[2])) || (0.0..=16.0).contains(&(o[0] - t.rect[2]))))
        };
        let clear = !lp.runs.iter().any(|t| t.rect[0] < b[2] - 2.0 && t.rect[2] > b[0] + 2.0 && t.rect[1] < b[3] && t.rect[3] > b[1] && (t.prose || t.chars > 12));
        if clear && 2 * set.iter().filter(named).count() > set.len() {
            out.push(DrawnPart { rect: b, kind: PartKind::Drawing });
        }
    }
    out
}

/// A part's label at the start of some print, or its marks at the end (spaces
/// left out).
static PART_OR_MARKS_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\((?:[a-h]|i{1,3}|iv|v|vi)\)|[\[(]\d{1,2}(?:marks?)?[\])]$").unwrap());

/// Whether an arrow in `r` leads through a side of a box in it, or runs free
/// in it with a word or two at its ends: what is set there is a drawing.
fn leads_across(pg: &PageGlyphs, r: &[f32; 4]) -> bool {
    let inside = |b: &[f32; 4]| b[0] >= r[0] - 1.0 && b[1] >= r[1] - 1.0 && b[2] <= r[2] + 1.0 && b[3] <= r[3] + 1.0;
    let print: Vec<&Glyph> = pg.glyphs.iter().filter(|g| !is_space_char(g.ch) && inside(&[g.x0, g.y0, g.x1, g.y1])).collect();
    if print.is_empty() || print.len() > 60 {
        return false;
    }
    let strokes: Vec<[f32; 4]> = pg.paths.iter().filter(|p| p.filled || p.stroked).flat_map(separate_strokes).map(|s| [s.x0, s.y0, s.x1, s.y1]).filter(inside).collect();
    let arrows: Vec<&[f32; 4]> = strokes.iter().filter(|b| b[2] - b[0] >= 14.0 && b[3] - b[1] <= 2.0 && arrow_tipped(pg, **b)).collect();
    let crossed = |a: &[f32; 4]| strokes.iter().any(|s| s[2] - s[0] <= 2.0 && s[3] - s[1] >= 10.0 && s[0] > a[0] + 2.0 && s[2] < a[2] + 10.0 && s[1] < a[1] - 3.0 && s[3] > a[3] + 3.0);
    // (A head has a barb on each side of its shaft; the hook of a root under
    // its bar has none above.)
    let two_barbed = |a: &[f32; 4]| {
        let y = 0.5 * (a[1] + a[3]);
        let barbs = || strokes.iter().filter(|s| s[2] - s[0] <= 12.0 && s[3] - s[1] <= 12.0 && s[3] - s[1] >= 1.0 && s[1] <= y + 1.0 && s[3] >= y - 1.0 && ((s[0] - a[2]).abs() <= 6.0 || (s[2] - a[2]).abs() <= 6.0 || (s[0] - a[0]).abs() <= 6.0 || (s[2] - a[0]).abs() <= 6.0));
        barbs().any(|s| s[1] < y - 1.0) && barbs().any(|s| s[3] > y + 1.0)
    };
    let free = |a: &[f32; 4]| {
        let level = |g: &&&Glyph| (g.cy() - 0.5 * (a[1] + a[3])).abs() <= 0.6 * g.size;
        !strokes.iter().any(|s| !std::ptr::eq(s, a) && s[2] - s[0] >= 14.0 && s[3] - s[1] <= 2.0 && s[1] > r[1] + 2.0 && s[3] < r[3] - 2.0) && print.iter().filter(level).any(|g| g.x1 <= a[0] + 1.0) && print.iter().filter(level).any(|g| g.x0 >= a[2] - 1.0)
    };
    arrows.iter().filter(|a| crossed(a)).count() >= 2 || arrows.len() == 1 && two_barbed(arrows[0]) && free(arrows[0])
}

/// The drawings of a page that no figure region holds: a benzene ring, a
/// plan drawn in straight lines, the arms of an apparatus. Apart from them
/// the ones with nothing in them to read (boxes to draw in). A root, a bar
/// code, a corner of the page's border and a panel of text are none.
fn stray_drawings(pg: &PageGlyphs, lp: &LayoutPage, shapes: &[RadicalShape], answer_grids: &[[f32; 4]]) -> (Vec<[f32; 4]>, Vec<[f32; 4]>, Vec<[f32; 4]>) {
    let (w, h) = (pg.width, pg.height);
    if lp.ocr {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let area = |b: &[f32; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let shared = |a: &[f32; 4], b: &[f32; 4]| area(&common_box(a, b));
    let strokes: Vec<VPath> = pg.paths.iter().filter(|p| p.filled || p.stroked).flat_map(separate_strokes).collect();
    // The lines of the page's border and margins.
    let mut borders: Vec<[f32; 4]> = Vec::new();
    for s in &strokes {
        let (sw, sh) = (s.x1 - s.x0, s.y1 - s.y0);
        if sw <= 2.5 && sh >= 0.6 * h || sh <= 2.5 && sw >= 0.8 * w {
            borders.push([s.x0, s.y0, s.x1, s.y1]);
        } else if sw * sh >= 0.5 * w * h {
            borders.extend([[s.x0, s.y0, s.x1, s.y0], [s.x0, s.y1, s.x1, s.y1], [s.x0, s.y0, s.x0, s.y1], [s.x1, s.y0, s.x1, s.y1]]);
        }
    }
    // (A bar code: a dozen bars or more, all as tall as each other.)
    let bars: Vec<[f32; 4]> = strokes.iter().map(|s| [s.x0, s.y0, s.x1, s.y1]).filter(|b| b[2] - b[0] <= 6.0 && (12.0..=60.0).contains(&(b[3] - b[1]))).collect();
    let bar_code = |r: &[f32; 4]| {
        bars.iter().filter(|a| shared(&[a[0], a[1], a[2] + 0.5, a[3]], r) > 0.0).any(|a| bars.iter().filter(|b| (b[1] - a[1]).abs() <= 0.5 && (b[3] - a[3]).abs() <= 0.5 && (b[0] - a[0]).abs() <= 160.0).count() >= 12)
    };
    // How far the text of the page reaches: the boxes beyond it are for the
    // examiner's marks.
    let prose = lp.runs.iter().filter(|t| t.prose && t.line.is_some());
    let (left, right) = prose.fold((f32::MAX, f32::MIN), |a, t| (a.0.min(t.rect[0]), a.1.max(t.rect[2])));
    let inside = |b: &[f32; 4], r: &[f32; 4]| b[0] >= r[0] - 2.0 && b[1] >= r[1] - 2.0 && b[2] <= r[2] + 2.0 && b[3] <= r[3] + 2.0;
    let (mut blank, mut strays, mut small) = (Vec::new(), Vec::new(), Vec::new());
    // (A circle as small as a letter runs along its box all round.)
    let circle = |r: &[f32; 4]| r[2] - r[0] <= 16.0 && r[3] - r[1] <= 16.0 && !lp.tick_boxes.iter().any(|t| box_gap(t, r) <= 0.0) && pg.curves.keys().any(|&i| inside(&[pg.paths[i].x0, pg.paths[i].y0, pg.paths[i].x1, pg.paths[i].y1], r));
    for part in lp.parts.iter().filter(|p| p.kind == PartKind::Drawing || p.kind == PartKind::Frame && circle(&p.rect)) {
        let r = part.rect;
        let (rw, rh) = (r[2] - r[0], r[3] - r[1]);
        if rw.min(rh) < 5.0 || r[2] < 0.08 * w || r[0] > 0.92 * w || r[3] < 0.05 * h || r[1] > 0.95 * h || r[0] > 0.8 * w && r[0] >= right - 2.0 || r[2] < 0.2 * w && r[2] <= left + 2.0 {
            continue;
        }
        if lp.figures.iter().chain(answer_grids).chain(&lp.tables).chain(&lp.text_grids).any(|o| box_gap(o, &r) <= 0.0) || borders.iter().any(|b| box_gap(b, &r) <= 2.5) || bar_code(&r) {
            continue;
        }
        if shapes.iter().any(|s| shared(&[s.x0, s.y0, s.x1, s.y1], &r) >= 0.25 * area(&r)) {
            continue;
        }
        let over: Vec<&TextRun> = lp.runs.iter().filter(|t| shared(&t.rect, &r) >= 0.3 * area(&t.rect)).collect();
        if over.iter().any(|t| t.line.is_some() && (t.prose || t.chars >= 24)) || over.iter().map(|t| area(&t.rect)).sum::<f32>() >= 0.4 * area(&r) {
            continue;
        }
        let slanted = pg.paths.iter().any(|p| inside(&[p.x0, p.y0, p.x1, p.y1], &r) && has_oblique(p));
        let picture = lp.pictures.iter().any(|b| box_gap(b, &r) <= 0.0);
        // Print in a box with nothing else drawn there is text (a word bank,
        // an answer in a frame).
        let within: Vec<[f32; 4]> = strokes.iter().map(|s| [s.x0, s.y0, s.x1, s.y1]).filter(|b| inside(b, &r)).collect();
        let round = |b: &[f32; 4]| (0..4).all(|k| (b[k] - r[k]).abs() <= 4.0);
        // (A frame's sides run along its box, whatever its corners do.)
        let frame = strokes.iter().filter(|s| round(&[s.x0, s.y0, s.x1, s.y1])).any(|s| {
            let straight: f32 = s.pts.windows(2).filter(|q| !q[1].0).map(|q| (q[0].1, q[1].1)).filter(|(a, z)| (a[0] - z[0]).abs() < 0.5 || (a[1] - z[1]).abs() < 0.5).map(|(a, z)| (a[0] - z[0]).abs() + (a[1] - z[1]).abs()).sum();
            straight >= 1.2 * (rw + rh)
        });
        let ruled = |b: &[f32; 4]| b[3] - b[1] <= 2.0 || shapes.iter().any(|s| inside(b, &[s.x0, s.y0, s.x1, s.y1]));
        if !picture && frame && within.iter().all(|b| round(b) || !over.is_empty() && ruled(b)) {
            continue;
        }
        // (A drawing as low as a line of text but longer than a symbol: the
        // zigzag of a carbon chain, a detector drawn as a tube. An arrow is
        // one stroke from end to end.)
        let long = || slanted && rw >= 40.0 && rh >= 12.0 && over.is_empty() && !within.iter().any(|b| b[2] - b[0] >= 0.75 * rw && b[3] - b[1] <= 2.0);
        if !(rw >= 20.0 && rh >= 20.0 || rw.max(rh) >= 100.0 && rw.min(rh) >= 6.5 || long()) {
            small.push(r);
            continue;
        }
        let labelled = !over.is_empty() || lp.runs.iter().any(|t| !t.prose && t.chars <= 12 && matches!(t.furniture, None | Some(FurnitureKind::Figure | FurnitureKind::Rotated)) && box_gap(&t.rect, &r) <= 14.0);
        if slanted || picture || labelled {
            strays.push(r);
        } else if rw > 60.0 || rh < 1.8 * rw {
            // (A column of boxes is for ticks.)
            blank.push(r);
        }
    }
    // (Nor is a row or a column of the same small shape one: the lozenges to
    // shade.)
    let alike = |a: &[f32; 4]| small.iter().filter(|b: &&[f32; 4]| (b[2] - b[0] - a[2] + a[0]).abs() <= 2.0 && (b[3] - b[1] - a[3] + a[1]).abs() <= 2.0).count() >= 3;
    let small = small.iter().copied().filter(|r| !alike(r)).collect();
    (blank, strays, small)
}

fn text_runs(pg: &PageGlyphs, lp: &LayoutPage) -> Vec<TextRun> {
    let mut out = Vec::new();
    let body = lp.lines.iter().enumerate().map(|(i, l)| (Some(i), l));
    for (line, l) in body.chain(lp.furniture.iter().map(|l| (None, l))) {
        let s = l.size.max(4.0);
        let mut glyphs: Vec<&Glyph> = l.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).collect();
        glyphs.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut runs: Vec<([f32; 4], String)> = Vec::new();
        for g in &glyphs {
            match runs.last_mut() {
                Some((r, t)) if g.x0 - r[2] <= 0.8 * s => {
                    *r = [r[0].min(g.x0), r[1].min(g.y0), r[2].max(g.x1), r[3].max(g.y1)];
                    t.push(g.ch);
                }
                _ => runs.push(([g.x0, g.y0, g.x1, g.y1], g.ch.to_string())),
            }
        }
        let table = l.text.trim_start().starts_with('|');
        let whole = line.is_some() && (table || kept_beside_figure(lp.width, l) || runs.len() == 1 && reads_as_sentence(pg, &lp.lines, l));
        let mut prose: Vec<bool> = runs
            .iter()
            .enumerate()
            .map(|(i, (r, t))| {
                let n = t.chars().count();
                line.is_some()
                    && (whole
                        || n > 24
                        || n >= 4 && t.ends_with(['.', '?', ':', ';']) && !t.ends_with("..")
                        || i == 0 && l.bold_lead && t.starts_with(|c: char| c.is_ascii_digit())
                        || FIGURE_LABEL_KEEP_RE.is_match(t)
                        || r[0] >= 0.8 * lp.width && BRACKETED_MARK_RE.is_match(t))
            })
            .collect();
        // (A sentence set wide has gaps in it too.)
        for i in 1..runs.len() {
            if runs[i].0[0] - runs[i - 1].0[2] < 1.6 * s && (prose[i] || prose[i - 1]) {
                (prose[i - 1], prose[i]) = (true, true);
            }
        }
        out.extend(runs.into_iter().zip(prose).map(|((rect, t), prose)| TextRun { rect, chars: t.chars().count(), furniture: l.furniture, line, prose, letter: t.chars().next().filter(|c| c.is_alphabetic() && t.chars().count() == 1) }));
    }
    out
}

/// The quarter turns, clockwise, that set print at `angle` upright; none for
/// print that is upright, upside down or oblique.
fn quarter_turns(angle: f32) -> Option<u32> {
    let a = angle.rem_euclid(360.0);
    [(270.0f32, 1), (90.0, 3)].into_iter().find(|(t, _)| (a - t).abs() < 5.0).map(|(_, n)| n)
}

/// The quarter turns, clockwise, that set a picture of `r` upright: a chart
/// printed sideways on its page has nearly all its print turned one way, its
/// caption included (Figure 5a of Edexcel A Geography Jun 2022's booklet).
/// One with a turned axis title alone is upright, and so is one with the
/// values of its scale upright, whatever names stand up under its bars
/// (Edexcel A Biology Jun 2018 P1 Q8).
pub fn turned_print(lp: &LayoutPage, r: &[f32; 4]) -> u32 {
    let inside = |x: f32, y: f32| x > r[0] && x < r[2] && y > r[1] && y < r[3];
    let upright: usize = lp.runs.iter().filter(|t| t.furniture != Some(FurnitureKind::Rotated) && inside((t.rect[0] + t.rect[2]) * 0.5, (t.rect[1] + t.rect[3]) * 0.5)).map(|t| t.chars).sum();
    if lp.upright_digits.iter().filter(|c| inside(c[0], c[1])).count() >= 4 {
        return 0;
    }
    let turned = |n: u32| lp.sideways.iter().filter(move |(c, t)| *t == n && inside(c[0], c[1])).map(|(c, _)| c[0]);
    // (Values, an axis title and a caption: three lines or more. A credit up
    // the side of a photograph is one.)
    let lines = |n: u32| {
        let mut xs: Vec<f32> = turned(n).collect();
        xs.sort_by(f32::total_cmp);
        xs.dedup_by(|a, b| (*a - *b).abs() < 5.0);
        xs.len()
    };
    [1, 3].into_iter().find(|&n| turned(n).count() >= 12 && lines(n) >= 3 && turned(n).count() >= 4 * (upright + turned(4 - n).count())).unwrap_or(0)
}

/// A page with print on it (pictures or drawn strokes, text converted to
/// outlines included), not a blank one.
pub fn page_has_print(pg: &PageGlyphs) -> bool {
    let area = |b: [f32; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let ink: f32 = pg.images.iter().map(|&im| area(im)).sum::<f32>() + pg.paths.iter().map(|p| area([p.x0, p.y0, p.x1, p.y1])).sum::<f32>();
    ink >= 0.01 * pg.width * pg.height
}

/// A page whose text layer holds nothing but a watermark.
pub fn page_text_free(lp: &LayoutPage) -> bool {
    lp.lines.is_empty() && lp.furniture.iter().all(|f| f.furniture == Some(FurnitureKind::Watermark))
}

/// A scanned page's lines from local OCR: word boxes in image pixels, `px`
/// points per pixel. Page furniture is told from each line's text and
/// place, as for printed lines; there are no glyphs, so no maths structure.
pub fn set_ocr_lines(lp: &mut LayoutPage, lines: &[crate::ocr::OcrLine], px: f32) {
    let (w, h) = (lp.width, lp.height);
    let mut body = Vec::new();
    for l in lines {
        let [x0, y0, x1, y1] = l.bbox().map(|v| v * px);
        let text = escape_prose(&l.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
        let mut line = LayoutLine { x0, x1, y0, y1, baseline: y1, size: (y1 - y0).max(4.0), text, glyphs: Vec::new(), furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0 };
        let t = line.text.trim().to_string();
        let plain = plain_line(&t);
        let zone = line.y1 < 0.068 * h || line.y0 > 0.915 * h;
        line.furniture = if is_answer_line_text(&t) || answer_space_mark(&t).is_some() || dotted_answer_prompt(&t).is_some() {
            Some(FurnitureKind::AnswerLine)
        } else if CONTINUED_RE.is_match(&t) {
            Some(FurnitureKind::Continued)
        } else if NAVIGATION_RE.is_match(&plain) || PRINTED_ON_RE.is_match(&plain) {
            Some(FurnitureKind::Navigation)
        } else if WATERMARK_RE.is_match(&plain) {
            Some(FurnitureKind::Watermark)
        } else if zone && HEADER_FOOTER_RE.is_match(&plain) {
            Some(if line.y1 < 0.068 * h { FurnitureKind::Header } else { FurnitureKind::Footer })
        } else if line.x0 > 0.84 * w && MARGIN_TEXT_RE.is_match(&t) {
            Some(FurnitureKind::Margin)
        } else {
            None
        };
        // (An allocation closing a line of answer space is the question's.)
        if line.furniture == Some(FurnitureKind::AnswerLine) {
            if let Some(tag) = answer_space_tag(&line.text) {
                body.push(LayoutLine { text: tag, furniture: None, ..line.clone() });
            }
        }
        if line.furniture.is_some() {
            lp.furniture.push(line);
        } else {
            body.push(line);
        }
    }
    body.sort_by(|a, b| a.baseline.partial_cmp(&b.baseline).unwrap_or(std::cmp::Ordering::Equal));
    lp.lines = body;
    lp.ocr = true;
}

/// Pictures printed at one place on several pages (each page's QR code, a
/// logo, the "do not write" margin strips): page furniture, per page.
fn repeated_images(pages: &[PageGlyphs]) -> Vec<Vec<[f32; 4]>> {
    // The same place: centres within a few points, sizes within 15% (each
    // page's own QR code is placed a point or two apart).
    let same = |a: &[f32; 4], b: &[f32; 4]| {
        let (aw, ah, bw, bh) = (a[2] - a[0], a[3] - a[1], b[2] - b[0], b[3] - b[1]);
        ((a[0] + a[2]) - (b[0] + b[2])).abs() <= 12.0
            && ((a[1] + a[3]) - (b[1] + b[3])).abs() <= 12.0
            && (aw - bw).abs() <= 0.15 * aw.max(bw)
            && (ah - bh).abs() <= 0.15 * ah.max(bh)
    };
    // A small picture (a code, a logo) on three pages; a larger one on a
    // quarter of the paper too.
    let need = |im: &[f32; 4]| if (im[2] - im[0]).max(im[3] - im[1]) <= 90.0 { 3 } else { 3.max((pages.len() + 3) / 4) };
    pages
        .iter()
        .map(|pg| pg.images.iter().copied().filter(|im| pages.iter().filter(|o| o.images.iter().any(|b| same(im, b))).count() >= need(im)).collect())
        .collect()
}

/// Lay out every page of a document: pictures repeated as page furniture
/// are set aside first, so no page takes one for a figure.
pub fn layout_document(mut pages: Vec<PageGlyphs>) -> Vec<LayoutPage> {
    let furniture = repeated_images(&pages);
    share_italics(&mut pages);
    pages
        .iter_mut()
        .zip(furniture)
        .map(|(pg, f)| {
            pg.images.retain(|im| !f.contains(im));
            let mut lp = layout_page(pg);
            lp.furniture_images = f;
            lp
        })
        .collect()
}

/// Stream-order phrase runs → margin boilerplate / watermark furniture.
fn mark_stream_run_furniture(pg: &PageGlyphs, furniture: &mut [Option<FurnitureKind>]) {
    let n = pg.glyphs.len();
    let mut i = 0;
    while i < n {
        if furniture[i].is_some() {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < n && furniture[j].is_none() {
            let a = &pg.glyphs[j - 1];
            let b = &pg.glyphs[j];
            let same_base = (a.oy - b.oy).abs() <= 0.2 * a.size.max(b.size);
            let same_size = (a.size - b.size).abs() <= 0.12 * a.size.max(b.size);
            let gap = b.x0 - a.x1;
            let adjacent = gap >= -0.3 * a.size && gap <= 0.9 * a.size;
            if !(same_base && same_size && adjacent) {
                break;
            }
            j += 1;
        }
        let text: String = pg.glyphs[i..j].iter().map(|g| g.ch).collect();
        let t = text.trim();
        let x0 = pg.glyphs[i..j].iter().filter(|g| !is_space_char(g.ch)).map(|g| g.x0).fold(f32::MAX, f32::min);
        let kind = if WATERMARK_RE.is_match(t) {
            Some(FurnitureKind::Watermark)
        } else if x0 > 0.84 * pg.width && (MARGIN_TEXT_RE.is_match(t) || matches!(t, "For" | "Use") && beside_examiner(pg, i, j)) {
            Some(FurnitureKind::Margin)
        } else {
            None
        };
        if let Some(k) = kind {
            for f in furniture.iter_mut().take(j).skip(i) {
                *f = Some(k);
            }
        }
        i = j;
    }
}

/// A sentence of its own ("The graph shows the results."), or the end of the
/// one on the line above ("Figure 5 shows the area of land used … /
/// worldwide from 2005 to 2014."): the question's text, however close to a
/// drawing it stands.
fn reads_as_sentence(pg: &PageGlyphs, all: &[LayoutLine], line: &LayoutLine) -> bool {
    static OWN_LABEL_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\**\s*(?:\d{1,2}\b|\()").unwrap());
    let (t, s) = (line.text.trim(), line.size.max(4.0));
    let sentence = t.ends_with(['.', '?']) && !t.ends_with("..") && t.split_whitespace().count() >= 4 && t.chars().next().is_some_and(char::is_uppercase);
    // (Neither line is set in columns, as rows of labels are.)
    let columns = |l: &LayoutLine| l.text.trim().split('\t').map(str::trim).filter(|c| c.chars().filter(|c| c.is_alphanumeric()).count() > 3).count() > 1;
    // A caption's second and third lines ("Figure 1: Annual average yields on
    // long-term / bonds, … / years, 2007 to 2019").
    let caption = || {
        static CAPTION_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^(?:figure|fig\.?|table|extract|source|map|photo(?:graph)?|item|resource)\d*[a-z]?\d*(?:\.\d+)?[:.–-]?\p{L}{3}").unwrap());
        let mut x = spaced_entries(pg, line).first().map_or(line.x0, |e| e.1);
        let mut at = line;
        for _ in 0..4 {
            let above = all.iter().filter(|o| at.baseline - o.baseline > 0.5 * s && at.baseline - o.baseline <= 1.5 * s && (o.size - line.size).abs() <= 1.0 && o.bold_lead == line.bold_lead);
            let Some((o, x0, named)) = above.flat_map(|o| spaced_entries(pg, o).into_iter().map(move |(t, x0, _)| (o, x0, CAPTION_RE.is_match(&t)))).find(|(_, x0, named)| (x0 - x).abs() <= 3.0 || *named && x - x0 > 0.0 && x - x0 <= 70.0) else {
                return false;
            };
            if named {
                return true;
            }
            (x, at) = (x0, o);
        }
        false
    };
    // (One that runs on: "The diagram shows the curve with equation … together
    // with a set of rectangles of / unit width.")
    let starts = || {
        t.chars().next().is_some_and(char::is_uppercase)
            && t.split_whitespace().count() >= 8
            && line.x1 - line.x0 >= 0.6 * pg.width
            && !columns(line)
            && all.iter().any(|o| {
                let gap = o.baseline - line.baseline;
                gap > 0.5 * s && gap <= 1.7 * s && (o.x0 - line.x0).abs() <= 3.0 && (o.size - line.size).abs() <= 1.0
            })
    };
    sentence || caption() || starts() || !line.text.trim().contains('\t') && all.iter().any(|o| {
        let gap = line.baseline - o.baseline;
        let under = (o.x0 - line.x0).abs() <= 3.0 || o.x0 < line.x0 && line.x0 - o.x0 <= 60.0 && OWN_LABEL_RE.is_match(o.text.trim());
        gap > 0.5 * s && gap <= 1.7 * s && under && o.x1 - o.x0 >= 0.45 * pg.width && o.x1 > line.x1 && (o.size - line.size).abs() <= 1.0 && !o.text.trim_end().ends_with(['.', '?', '!', ':', '|', ']']) && !columns(o)
    })
}

/// "Answer(b)(ii)  [1]", with the allocation it may close with.
static ANSWER_LABEL_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^Answer\s*(?:\([a-z]{1,4}\)\s*)+(?:[A-Za-z]{1,2}\s*=\s*)?(\[\d{1,2}\])?$").unwrap());

/// What labels a space for rough work ("Workings:", "Space for working"),
/// standing alone at its head.
static WORKING_LABEL_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?i:(?:space for )?(?:your )?workings?(?: space)?\s*:?)$").unwrap());

/// A unit printed alone after a ruled space ("______ cm³"), or the sign set
/// over a dotted one ("± ………"): the rest of an answer line.
/// (Not what stands at the end of a drawing's line: the "V" of an axis.)
fn beside_answer_space(pg: &PageGlyphs, all: &[LayoutLine], idx: usize, rule_used: &[bool], regions: &[[f32; 4]]) -> bool {
    let line = &all[idx];
    let s = line.size.max(6.0);
    let t: String = line.text.replace("\\mathrm{", "").replace("\\text{", "").replace("\\%", "%").chars().filter(|c| !matches!(c, '$' | '{' | '}' | '^' | ' ')).collect();
    if matches!(t.as_str(), "\\pm" | "±") {
        return all.iter().enumerate().any(|(i, o)| i != idx && ANSWER_RUN_RE.is_match(&o.text) && o.x0 < line.x0 && o.x1 > line.x1 && o.baseline >= line.baseline && o.baseline - line.baseline <= 0.8 * s);
    }
    UNIT_ONLY_RE.is_match(&t)
        && pg.rules.iter().enumerate().any(|(ri, r)| {
            let drawn = || regions.iter().any(|g| r.x0 < g[2] + 1.0 && r.x1 > g[0] - 1.0 && r.cy() > g[1] - 3.0 && r.cy() < g[3] + 3.0);
            !rule_used[ri] && r.w() >= 4.0 * s && r.x1 <= line.x0 + 1.0 && r.x1 >= line.x0 - 1.5 * s && r.cy() >= line.baseline - 0.5 * s && r.cy() <= line.baseline + 0.6 * s && !drawn()
        })
}

/// The letter of an answer line, "A ………".
static LETTERED_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^[A-Z]\s*[.…_\s]{3,}(?:\[\d{1,2}\])?$").unwrap());

/// A name over what somebody says, printed beside their picture: "Gérard"
/// over "J’aimerais voir beaucoup de destinations différentes …" (CIE French
/// Jun 2024 P2 Q5).
fn names_paragraph(pg: &PageGlyphs, all: &[LayoutLine], idx: usize, regions: &[[f32; 4]]) -> bool {
    let line = &all[idx];
    let s = line.size.max(4.0);
    let outside = |l: &LayoutLine| !regions.iter().any(|r| l.x0 < r[2] && l.x1 > r[0] && l.y0 < r[3] && l.y1 > r[1]);
    let printed = |l: &LayoutLine| l.glyphs.iter().filter(|&&g| !is_space_char(pg.glyphs[g].ch)).count();
    line.bold_lead
        && outside(line)
        && line.text.trim_start_matches(|c: char| !c.is_alphanumeric()).starts_with(char::is_uppercase)
        && all.iter().any(|o| (o.x0 - line.x0).abs() <= 1.5 && (0.8 * s..=1.6 * s).contains(&(o.baseline - line.baseline)) && !o.bold_lead && !o.code && printed(o) >= 25 && plain_line(&o.text).split_whitespace().count() >= 5 && outside(o))
}

fn classify_line_furniture(pg: &PageGlyphs, all: &[LayoutLine], idx: usize, rule_used: &[bool], regions: &[[f32; 4]], answer_grids: &[[f32; 4]], charts: &[[f32; 4]]) -> Option<FurnitureKind> {
    let line = &all[idx];
    let t = line.text.trim();
    // The scales and axis titles of graph paper to draw on belong to that
    // answer space ("Frequency", "120 140 ... 220" around the grid); an
    // allocation, a part label or the question's total printed beside it
    // does not.
    let s = line.size.max(4.0);
    // (Nor a sentence, or the end of one.)
    let wrapped = reads_as_sentence(pg, all, line);
    let question_text = wrapped || kept_beside_figure(pg.width, line) || QUESTION_FOOTER_RE.is_match(plain_line(t).trim());
    let inside = |g: &[f32; 4]| line.x0 >= g[0] - 1.0 && line.x1 <= g[2] + 1.0 && line.y0 >= g[1] - 1.0 && line.y1 <= g[3] + 1.0;
    let title = |g: &[f32; 4]| {
        line.x0 > g[0] + 0.05 * (g[2] - g[0]) && line.x1 < g[2] + s && line.y0 >= g[3] && !t.ends_with(['.', '?', ':']) && ((line.x0 + line.x1) - (g[0] + g[2])).abs() <= 0.2 * (g[2] - g[0])
    };
    let beside = |g: &[f32; 4]| {
        (line.glyphs.len() <= 30 || inside(g) || title(g)) && line.x0 <= g[2] + 2.0 * s && line.x1 >= g[0] - 6.0 * s && line.y0 <= g[3] + 2.5 * s && line.y1 >= g[1] - 0.5 * s
    };
    if !question_text && charts.iter().any(beside) {
        return Some(FurnitureKind::Figure);
    }
    if (line.glyphs.len() <= 30 || answer_grids.iter().any(|g| inside(g) || title(g)))
        && !question_text
        && answer_grids.iter().any(|g| line.x0 <= g[2] + 2.0 * s && line.x1 >= g[0] - 6.0 * s && line.y0 <= g[3] + 2.5 * s && line.y1 >= g[1] - 0.5 * s)
    {
        return Some(FurnitureKind::AnswerLine);
    }
    // The last gap of a sentence that began on the line above ("… is run on
    // / the ……… .") is question text, however little is printed beside it.
    let ends_sentence = ends_gapped_sentence(t)
        && all
            .iter()
            .filter(|o| o.baseline < line.baseline - 0.5 * s && line.baseline - o.baseline <= 3.0 * s)
            .max_by(|a, b| a.baseline.total_cmp(&b.baseline))
            .is_some_and(|o| o.text.trim_end().ends_with(|c: char| c.is_alphabetic() || c == ','));
    // (So is what its question asks to complete: the bounds of an interval,
    // or the start of an answer, "1s² ………"; not the letter of one, "A ………".)
    let begun = || t.trim_start_matches('$').starts_with(char::is_alphanumeric) && !t.contains('\t') && is_answer_line_text(t) && !LETTERED_RE.is_match(plain_line(t).trim());
    if ends_sentence || (BOUNDS_RE.is_match(&t.replace('$', "")) || begun()) && to_complete(all, idx) {
        return None;
    }
    // (A line of a program with a gap in it is the program's: "RETURN ………".)
    if !(line.code && t.starts_with(|c: char| c.is_ascii_alphabetic())) && (is_answer_line_text(t) || answer_space_mark(t).is_some()) {
        return Some(FurnitureKind::AnswerLine);
    }
    // (The label of a space that prints no line of its own: "Answer(b)(ii)".)
    if ANSWER_LABEL_RE.is_match(plain_line(t).replace('$', "").trim()) || WORKING_LABEL_RE.is_match(plain_line(t).trim()) || beside_answer_space(pg, all, idx, rule_used, regions) {
        return Some(FurnitureKind::AnswerPrompt);
    }
    let heading = line.bold_lead && t.chars().next().is_some_and(|c| c.is_ascii_digit());
    if !heading && !line.code && dotted_answer_prompt(t).is_some() && !to_complete(all, idx) {
        return Some(FurnitureKind::AnswerPrompt);
    }
    if CONTINUED_RE.is_match(t) {
        return Some(FurnitureKind::Continued);
    }
    let plain_text = plain_line(t);
    if NAVIGATION_RE.is_match(&plain_text) || PRINTED_ON_RE.is_match(&plain_text) {
        return Some(FurnitureKind::Navigation);
    }
    // What is to be written in the space under it ("PLAN:", "ARTICLE:"), with
    // no text there of its own.
    static WRITTEN_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:PLAN|ARTICLE|LETTER|REPORT|REVIEW|SPEECH|LEAFLET|ESSAY):$").unwrap());
    let to_be_written = || !all.iter().any(|o| (1.0..=5.0 * s).contains(&(o.baseline - line.baseline)) && !is_answer_line_text(o.text.trim()));
    if WRITTEN_RE.is_match(plain_text.trim()) && to_be_written() {
        return Some(FurnitureKind::Navigation);
    }
    // The rest of a blank page's notice ("BLANK PAGE / PLEASE DO NOT WRITE /
    // ON THIS PAGE"), on the page that carries it.
    if BLANK_NOTICE_RE.is_match(plain_line(t).trim()) && all.iter().any(|o| plain_line(&o.text).trim().eq_ignore_ascii_case("blank page")) {
        return Some(FurnitureKind::Navigation);
    }
    // (The box for the number of the alternative answered.)
    if QUESTION_NO_RE.is_match(plain_line(t).trim()) {
        return Some(FurnitureKind::AnswerPrompt);
    }
    // The list of whose pictures and texts a booklet prints, under its own
    // heading ("Acknowledgments", Edexcel Geography Jun 2022 P1).
    static THANKS_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^acknowledge?ments?\s*:?$").unwrap());
    static THANKED_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\b(?:acknowledges?\b.*\bsources?|permission\b.*\breproduce|reproduce\b.*\bpermission|copyright\s+(?:holders?|material))\b").unwrap());
    let thanks = |l: &LayoutLine| THANKS_RE.is_match(plain_line(&l.text).trim());
    if all.iter().any(|o| thanks(o) && o.y0 <= line.y0 + 1.0 && all.iter().any(|n| n.y0 > o.y0 && n.y0 - o.y0 <= 5.0 * s && THANKED_RE.is_match(&plain_line(&n.text)))) {
        return Some(FurnitureKind::Footer);
    }
    // The publisher's small-print notices at the foot of a page (copyright
    // acknowledgements): a block of small lines one of which names it.
    let page_body = median(all.iter().map(|l| l.size).collect());
    // (CIE closes a paper with such a block, higher up on an otherwise blank
    // page: the notice's first line and what follows it in its size.)
    let notice = |l: &LayoutLine| l.size <= 8.5 && NOTICE_RE.is_match(plain_line(&l.text).trim());
    if line.size <= 8.5 && all.iter().any(|o| notice(o) && o.y0 <= line.y0 && (o.size - line.size).abs() <= 0.6 && o.x0 <= line.x0 + 2.0) {
        return Some(FurnitureKind::Footer);
    }
    let small_print = |l: &LayoutLine| l.y0 > 0.85 * pg.height && l.size <= 0.75 * page_body;
    if small_print(line) && all.iter().any(|o| small_print(o) && BOILERPLATE_RE.is_match(&o.text)) {
        return Some(FurnitureKind::Footer);
    }
    // Short text hugging a diagram is one of its labels (a label placed just
    // outside the drawn strokes, or the remainder of a label straddling the
    // region edge). Question headings above a diagram are kept.
    // Visible length: the characters printed, not the LaTeX that spells them
    // ("$2.8 \mathrm{m} \mathrm{s}^{-1}$" is seven characters).
    let printed = line.glyphs.iter().filter(|&&g| !is_space_char(pg.glyphs[g].ch)).count();
    let plain_len = if printed > 0 { printed } else { t.replace('$', "").chars().count() };
    // (A caption, a mark allocation or a part label is never a label.)
    static BESIDE_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^•\s*\S+\s+\S|^(?:Extract|Source|Item|Text|Resource|Passage|Document) (?:[A-Z]|\d{1,2})$").unwrap());
    let (cx, cy) = ((line.x0 + line.x1) * 0.5, (line.y0 + line.y1) * 0.5);
    // (Nor is an entry of a list or the heading of a source, outside it.)
    let beside = || BESIDE_RE.is_match(plain_line(t).trim()) && !regions.iter().any(|r| cx >= r[0] && cx <= r[2] && cy >= r[1] && cy <= r[3]);
    let keep = wrapped || kept_beside_figure(pg.width, line) || beside() || names_paragraph(pg, all, idx, regions);
    if !heading && !keep && plain_len <= 24 {
        let _ = rule_used;
        if regions.iter().any(|r| cx >= r[0] - 18.0 && cx <= r[2] + 18.0 && cy >= r[1] - 18.0 && cy <= r[3] + 18.0) {
            return Some(FurnitureKind::Figure);
        }
        // A label set at the tip of a stroke, starting just past the
        // drawing's right edge ("does not win" at a branch end, "7.6 cm"
        // beside a side) or ending just before its left edge.
        let s = line.size.max(4.0);
        if regions.iter().any(|r| {
            line.y1 >= r[1] && line.y0 <= r[3] && (line.x0 >= r[2] - s && line.x0 <= r[2] + s || line.x1 <= r[0] + s && line.x1 >= r[0] - s)
        }) {
            return Some(FurnitureKind::Figure);
        }
        // The rest of a label that starts inside the drawing and runs out of
        // it ("2x² + 2xy + y² = 50" across the region's edge).
        let s = line.size.max(4.0);
        let straddles = regions.iter().any(|r| {
            pg.glyphs.iter().any(|g| {
                !is_space_char(g.ch)
                    && (g.oy - line.baseline).abs() < 1.0
                    && g.cx() >= r[0] - 2.0
                    && g.cx() <= r[2] + 2.0
                    && g.cy() >= r[1] - 2.0
                    && g.cy() <= r[3] + 2.0
                    && g.x1 <= line.x0 + 1.0
                    && g.x1 >= line.x0 - s
            })
        });
        if straddles {
            return Some(FurnitureKind::Figure);
        }
    }
    // Right-margin examiner boxes (page mark totals).
    if line.x0 > 0.9 * pg.width && t.chars().count() <= 4 && t.chars().all(|c| c.is_ascii_digit()) {
        return Some(FurnitureKind::Margin);
    }
    // "Answer" beside the answer boxes drawn for it is part of that space.
    if plain_line(t).trim().eq_ignore_ascii_case("answer")
        && regions.iter().any(|r| r[0] >= line.x1 - 1.0 && r[0] <= line.x1 + 6.0 * s && r[1] <= line.baseline && r[3] >= line.y0)
    {
        return Some(FurnitureKind::AnswerPrompt);
    }
    // A question/part heading line is never an answer prompt, and neither is
    // code (an SQL skeleton "CREATE TABLE Animal (" before its answer lines).
    if !heading && !line.code && (is_answer_prompt(pg, line, rule_used) || is_answer_template(pg, line, rule_used)) && !to_complete(all, idx) {
        return Some(FurnitureKind::AnswerPrompt);
    }
    // An empty tall bracket pair is an answer grid ("M = ( __ __ )").
    if t.replace("\\left(\\right)", "").replace("\\left[\\right]", "").replace('$', "").trim().is_empty() {
        return Some(FurnitureKind::AnswerPrompt);
    }
    let plain: String = t.replace('$', "");
    let plain = plain.trim();
    let top_zone = line.y1 < 0.068 * pg.height;
    let bottom_zone = line.y0 > 0.915 * pg.height;
    // Running headers/footers stand apart from the body: a zone line that
    // touches a neighbouring body line (an exponent, a stacked limit) is not
    // page furniture.
    // (Answer space is no body line: "© OCR 2024" under the last dotted line.)
    // (Nor is another line of the page's furniture: "Turn over" over a number.)
    let furnishes = |o: &LayoutLine| {
        let t = plain_line(&o.text);
        o.y0 > 0.915 * pg.height && !t.chars().all(|c| c.is_ascii_digit()) && HEADER_FOOTER_RE.is_match(t.trim())
    };
    // Clear of every body line above or below it by `ems` of its size.
    let clear_by = |ems: f32| {
        !all.iter().enumerate().any(|(j, o)| {
            j != idx && !is_answer_line_text(&o.text) && !furnishes(o) && {
                let s = line.size.max(o.size).max(4.0);
                let hov = o.x1 >= line.x0 - 2.0 * s && o.x0 <= line.x1 + 2.0 * s;
                let vgap = (o.y0.max(line.y0) - o.y1.min(line.y1)).max(0.0);
                hov && vgap < ems * s
            }
        })
    };
    let isolated = clear_by(0.9);
    if (top_zone || bottom_zone) && isolated && (HEADER_FOOTER_RE.is_match(plain) || WATERMARK_RE.is_match(plain)) {
        return Some(if top_zone { FurnitureKind::Header } else { FurnitureKind::Footer });
    }
    // The page's own number, alone and centred at the head of the page:
    // WJEC sets it 72 pt down an 842 pt page (0.086), below the header zone;
    // OCR A sets it in the zone, 9 pt above the first line, whose exponent
    // rises to 0.8 em of it. Within the top eighth, within a twentieth of the
    // width of the centre, nothing above it, and half a line clear of the
    // text (an exponent or a limit set to a line touches it).
    // (Its digits may be set apart: "1 4".)
    let digits: String = if plain.split(' ').all(|d| d.len() == 1) { plain.replace(' ', "") } else { plain.to_string() };
    let own_page_number = digits.parse::<usize>().is_ok_and(|n| n == pg.page + 1);
    let centred = ((line.x0 + line.x1) * 0.5 - 0.5 * pg.width).abs() <= 0.05 * pg.width;
    if own_page_number && centred && clear_by(0.5) && line.y1 < 0.12 * pg.height && !all.iter().any(|o| o.y1 < line.y0 && !WATERMARK_RE.is_match(o.text.trim())) {
        return Some(FurnitureKind::Header);
    }
    if line.x0 > 0.84 * pg.width && MARGIN_TEXT_RE.is_match(t) {
        return Some(FurnitureKind::Margin);
    }
    None
}

/// The bounds of a rounded length, to write in: "…… ≤ l < …… cm".
static BOUNDS_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"^\s*[.…_]{5,}\s*((?:\\[lg]eq?(?:slant)?|[<>])\s*(?:[A-Za-z]|\\mathrm\{[A-Za-z]\})\s*(?:\\[lg]eq?(?:slant)?|[<>]))\s*[.…_]{5,}\s*((?:[a-z]{1,3}\s*)?(?:\[\d\])?)$").unwrap()
});

/// What a question's or a part's first line starts with: "3", "(b)", "0 4 . 2".
static PART_START_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:\d ?\d ?\. ?\d|\d{1,2}(?:\s|$)|\(?[a-z]{1,4}\)|\d{1,2}\s*\([a-z]\))").unwrap());

/// Whether the line belongs to a text its question asks to complete
/// ("Complete the sentences.", "… to make a correct statement each time."):
/// then the words around a gap are the question, not a label of answer space.
fn to_complete(all: &[LayoutLine], idx: usize) -> bool {
    static TASK_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\bcomplete (?:the|each|these|this|both)(?: [\w-]+){0,3}? (?:sentence|statement|equation|expression|paragraph|passage|description|summary|definition|interval|configuration|coordinate)s?\b|\bcomplete (?:the|each|these|this)(?: [\w-]+){0,3}? (?:inequality|inequalities|formulae?)\b|\bmake (?:a|the|each|these)(?: \w+)? (?:correct|true)\b|\bfill in the (?:gap|blank|missing)|\b(?:words?|answers?) (?:from|in) the (?:box|list)\b").unwrap()
    });
    static OWN_SPACE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^(?:answer|reason|explanation|extra space|workings?|unit)s?\b|=\s*(?:$|\.{3}|…|_)").unwrap());
    let line = &all[idx];
    let plain = plain_line(&line.text);
    if OWN_SPACE_RE.is_match(plain.trim()) || PART_START_RE.is_match(plain.trim()) || !plain.chars().any(char::is_alphabetic) {
        return false;
    }
    let mut above: Vec<&LayoutLine> = all.iter().filter(|o| o.baseline < line.baseline - 0.3 * line.size && o.x1 - o.x0 >= 6.0 * o.size.max(4.0)).collect();
    above.sort_by(|a, b| b.baseline.total_cmp(&a.baseline));
    for o in above.into_iter().take(16) {
        let t = plain_line(&o.text);
        if TASK_RE.is_match(&t) {
            return true;
        }
        if PART_START_RE.is_match(t.trim()) {
            return false;
        }
    }
    false
}

/// The letters a question lists as what it asks about, each at the start of
/// its own answer line: "Identify the stages of the cell cycle shown by:",
/// then "P ………", "Q ………" and "R ………" (Biology WJEC England AS Oct 2020 Q5).
/// The sentence says nothing without them. Two or more, under a line that
/// stops at a colon or in mid-sentence.
fn asked_letters(all: &[LayoutLine], kinds: &[Option<FurnitureKind>]) -> Vec<usize> {
    static TAG_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\s*[\[(]\d{1,2}(?: marks?)?[\])]\s*$").unwrap());
    let lettered = |i: usize| kinds[i] == Some(FurnitureKind::AnswerLine) && LETTERED_RE.is_match(plain_line(&all[i].text).trim());
    let mut order: Vec<usize> = (0..all.len()).filter(|&i| kinds[i].is_none() || kinds[i] == Some(FurnitureKind::AnswerLine)).collect();
    order.sort_by(|&a, &b| all[a].baseline.total_cmp(&all[b].baseline));
    let mut out = Vec::new();
    let mut k = 1;
    while k < order.len() {
        let run = order[k..].iter().take_while(|&&i| lettered(i)).count();
        let above = &all[order[k - 1]];
        let asks = plain_line(&above.text);
        let asks = TAG_RE.replace(asks.trim(), "");
        let close = all[order[k]].baseline - above.baseline <= 3.0 * above.size.max(4.0);
        if run >= 2 && close && kinds[order[k - 1]].is_none() && asks.chars().count() > 12 && asks.ends_with(|c: char| c == ':' || c.is_lowercase()) {
            out.extend(&order[k..k + run]);
        }
        k += run.max(1);
    }
    out
}

/// A lone capital just off the edge of a figure that holds others like it:
/// the label at the end of a pointer that leads out of the picture ("P" beside
/// the photograph with Q and R on it). (A to E may be the letter of an option
/// whose picture it stands beside.)
fn points_into(pg: &PageGlyphs, furniture: &[Option<FurnitureKind>], line: &LayoutLine, regions: &[[f32; 4]]) -> bool {
    let mut ink = line.glyphs.iter().map(|&i| &pg.glyphs[i]).filter(|g| !is_space_char(g.ch));
    let (Some(own), None) = (ink.next(), ink.next()) else { return false };
    let capital = |g: &Glyph| g.ch.is_ascii_uppercase() && !('A'..='E').contains(&g.ch) && (g.size - own.size).abs() <= 0.5;
    let alone = |g: &Glyph| !pg.glyphs.iter().any(|o| o.idx != g.idx && !is_space_char(o.ch) && (o.oy - g.oy).abs() <= 1.0 && (o.x0 - g.x1).max(g.x0 - o.x1) <= 0.6 * g.size);
    let s = own.size.max(4.0);
    capital(own)
        && regions.iter().any(|r| {
            let level = own.cy() > r[1] && own.cy() < r[3] || own.cx() > r[0] && own.cx() < r[2];
            level && box_gap(&[own.x0, own.y0, own.x1, own.y1], r) <= 1.5 * s && pg.glyphs.iter().zip(furniture).any(|(g, f)| *f == Some(FurnitureKind::Figure) && g.idx != own.idx && capital(g) && g.cx() > r[0] && g.cx() < r[2] && g.cy() > r[1] && g.cy() < r[3] && alone(g))
        })
}

/// A short prompt line ("Answer", "x =", "dy/dx =", "a = … b = …") whose
/// answer is written on a rule directly to its right.
fn is_answer_prompt(pg: &PageGlyphs, line: &LayoutLine, rule_used: &[bool]) -> bool {
    let t = line.text.trim();
    if t.is_empty() || t.chars().count() > 60 {
        return false;
    }
    let plain = t.replace('$', "");
    let plain = plain.trim();
    let words = plain.split_whitespace().count();
    let lower = plain.to_ascii_lowercase();
    let looks_prompt = lower == "answer"
        || lower.starts_with("answer ")
        || lower.starts_with("answer\t")
        || plain.ends_with('=')
        || plain.ends_with("= ")
        || plain.contains("=\t")
        || t.contains("=$\t")
        || t.ends_with("=$");
    let s = line.size.max(6.0);
    // A short label followed on its own baseline by a long fill-in rule
    // ("Function 1 ______", "Working ______", "Advantage ______").
    // (A numbered one may close with a colon: "Reason 1: ______".)
    static NUMBERED_LABEL_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\p{Lu}\p{Ll}+ \d:$").unwrap());
    let labelled_space = words <= 4
        && (!plain.ends_with(['.', '?', '!', ':', ';']) || NUMBERED_LABEL_RE.is_match(plain))
        && pg.rules.iter().enumerate().any(|(ri, r)| {
            !rule_used[ri]
                && r.w() >= 8.0 * s
                && r.x0 >= line.x1 - 2.0
                && r.x0 <= line.x1 + 1.5 * s
                && r.cy() >= line.baseline - 0.5 * s
                && r.cy() <= line.baseline + 0.6 * s
        });
    if labelled_space {
        return true;
    }
    if !looks_prompt || words > 8 {
        return false;
    }
    let ends_eq = plain.ends_with('=');
    // ("Answer" beside a row of answer boxes: their edges belong to a grid.)
    let label = lower == "answer";
    pg.rules.iter().enumerate().any(|(ri, r)| {
        (!rule_used[ri] || label)
            && r.w() >= 1.5 * s
            && r.x0 >= line.x0 - 1.0
            && r.x0 <= line.x1 + if ends_eq { 6.0 } else { 4.0 } * s
            && r.cy() >= line.baseline - if ends_eq { 2.5 } else { 0.5 } * s
            && r.cy() <= line.baseline + if ends_eq { 2.5 } else { 1.2 } * s
    })
}

/// A labels-and-blanks template line ("Stationary point ( , ) Nature") whose
/// blanks are answer rules laid within the line.
fn is_answer_template(pg: &PageGlyphs, line: &LayoutLine, rule_used: &[bool]) -> bool {
    let plain = line.text.replace('$', "");
    let plain = plain.trim();
    if plain.is_empty() || plain.split_whitespace().count() > 8 || plain.ends_with('.') || plain.ends_with('?') || plain.contains("mark") || plain.contains("rightarrow") {
        return false;
    }
    let s = line.size.max(6.0);
    let blank: f32 = pg
        .rules
        .iter()
        .enumerate()
        .filter(|(ri, r)| {
            // (A rule under print is an edge or an underline, no blank.)
            !rule_used[*ri] && r.x0 >= line.x0 - 0.5 * s && r.x0 <= line.x1 + 2.0 * s && r.cy() >= line.baseline - 0.3 * s && r.cy() <= line.baseline + 0.9 * s && r.w() < 0.6 * pg.width
                && !line.glyphs.iter().map(|&g| &pg.glyphs[g]).any(|g| !is_space_char(g.ch) && g.cx() > r.x0 + 0.5 && g.cx() < r.x1 - 0.5)
        })
        .map(|(_, r)| r.w())
        .sum();
    blank >= 3.0 * s && blank >= 0.4 * (line.x1 - line.x0)
}

fn items_in(items: &[Item], f: impl Fn(&Item) -> bool) -> Vec<usize> {
    items.iter().enumerate().filter(|(_, it)| f(it)).map(|(i, _)| i).collect()
}

/// Remove `idx` from `items`; returns (taken in index order, rest).
fn take_items(items: Vec<Item>, idx: &[usize]) -> (Vec<Item>, Vec<Item>) {
    let set: std::collections::HashSet<usize> = idx.iter().copied().collect();
    let mut taken = Vec::new();
    let mut rest = Vec::new();
    for (i, it) in items.into_iter().enumerate() {
        if set.contains(&i) {
            taken.push((i, it));
        } else {
            rest.push(it);
        }
    }
    taken.sort_by_key(|(i, _)| *i);
    (taken.into_iter().map(|(_, it)| it).collect(), rest)
}

/// Split `taken` (in index order of `idx_sorted`) into the members listed in
/// `part`.
fn select(idx_sorted: &[usize], taken: &[Item], part: &[usize]) -> Vec<Item> {
    let set: std::collections::HashSet<usize> = part.iter().copied().collect();
    idx_sorted.iter().zip(taken.iter()).filter(|(i, _)| set.contains(i)).map(|(_, it)| it.clone()).collect()
}

fn composite(node: Node, members: &[Item], base: f32, size: f32, force_base: bool) -> Item {
    let (x0, x1, y0, y1) = union_box(members);
    let lx0 = members.iter().map(|m| m.lx0).fold(f32::MAX, f32::min).min(x0);
    let lx1 = members.iter().map(|m| m.lx1).fold(f32::MIN, f32::max).max(x1);
    Item { node, x0, x1, y0, y1, base, size, glyphs: members.iter().flat_map(|m| m.glyphs.iter().copied()).collect(), force_base, lx0, lx1, numeral: false, bracket: false }
}

fn bar_item(r: &Rule, size: f32) -> Item {
    Item { node: Node::Space, x0: r.x0, x1: r.x1, y0: r.y0, y1: r.y1, base: r.cy(), size, glyphs: vec![], force_base: false, lx0: r.x0, lx1: r.x1, numeral: false, bracket: false }
}

fn box_item(x0: f32, x1: f32, y0: f32, y1: f32, size: f32) -> Item {
    Item { node: Node::Space, x0, x1, y0, y1, base: y1, size, glyphs: vec![], force_base: false, lx0: x0, lx1: x1, numeral: false, bracket: false }
}

/// Rules that are the top/bottom edges of a box or table cell (a matching
/// rule of the same horizontal extent on the other side of the enclosed text)
/// are borders, never fraction bars or overlines.
fn mark_box_edges(pg: &PageGlyphs, items: &[Item], rule_used: &mut [bool]) {
    let n = pg.rules.len();
    for i in 0..n {
        for j in 0..n {
            if i == j {
                continue;
            }
            let (t, b) = (pg.rules[i], pg.rules[j]);
            let sep = b.cy() - t.cy();
            if !(5.0..=70.0).contains(&sep) || (t.x0 - b.x0).abs() > 1.5 || (t.x1 - b.x1).abs() > 1.5 {
                continue;
            }
            // Something must sit between them (a boxed number, a cell), and
            // a vertical side must join them: two equal fraction bars in
            // consecutive MCQ options are not a box.
            let enclosed = items.iter().any(|it| it.cy() > t.cy() && it.cy() < b.cy() && it.cx() >= t.x0 - 0.5 && it.cx() <= t.x1 + 0.5);
            let side = |x: f32| {
                pg.paths.iter().any(|p| {
                    p.x1 - p.x0 <= 1.6 && (p.x0 + p.x1) * 0.5 >= x - 1.5 && (p.x0 + p.x1) * 0.5 <= x + 1.5 && p.y0 <= t.cy() + 0.3 * sep && p.y1 >= b.cy() - 0.3 * sep
                })
            };
            if enclosed && (side(t.x0) || side(t.x1)) {
                rule_used[i] = true;
                rule_used[j] = true;
            }
        }
    }
}

/// True when a path has an oblique or curved stroke of useful length (drawing
/// evidence; rules, boxes and table grids are axis-aligned).
fn has_oblique(p: &VPath) -> bool {
    let mut prev: Option<[f32; 2]> = None;
    for (mv, q) in &p.pts {
        if let (Some(a), false) = (prev, *mv) {
            let dx = (q[0] - a[0]).abs();
            let dy = (q[1] - a[1]).abs();
            if dx > 0.6 && dy > 0.6 && dx.hypot(dy) >= 2.0 {
                return true;
            }
        }
        prev = Some(*q);
    }
    false
}

/// A stroke ending in an arrowhead, a small oblique path across one of its
/// ends: an arrow, or an axis however far it runs (aea '24's x-axis spans the
/// page under two small circles). `b` is the stroke's box.
fn arrow_tipped(pg: &PageGlyphs, b: [f32; 4]) -> bool {
    let horizontal = b[2] - b[0] >= b[3] - b[1];
    pg.paths.iter().any(|a| {
        let (aw, ah) = (a.x1 - a.x0, a.y1 - a.y0);
        if aw > 12.0 || ah > 12.0 || aw < 1.5 && ah < 1.5 {
            return false;
        }
        let at_end = if horizontal {
            a.y0 <= b[3] + 1.0 && a.y1 >= b[1] - 1.0 && ((a.x0 - b[2]).abs() <= 4.0 || (a.x1 - b[2]).abs() <= 4.0 || (a.x1 - b[0]).abs() <= 4.0 || (a.x0 - b[0]).abs() <= 4.0)
        } else {
            a.x0 <= b[2] + 1.0 && a.x1 >= b[0] - 1.0 && ((a.y0 - b[3]).abs() <= 4.0 || (a.y1 - b[3]).abs() <= 4.0 || (a.y1 - b[1]).abs() <= 4.0 || (a.y0 - b[1]).abs() <= 4.0)
        };
        at_end && has_oblique(a)
    })
}

/// Whether the stroke with box `b` meets, at right angles and within 2 pt, a
/// stroke 10 pt or longer that ends in an arrowhead: with an arrowhead of its
/// own (the callers ask), the two are a pair of axes.
fn is_axis(pg: &PageGlyphs, b: [f32; 4]) -> bool {
    let horizontal = b[2] - b[0] >= b[3] - b[1];
    pg.paths.iter().any(|q| {
        let (qw, qh) = (q.x1 - q.x0, q.y1 - q.y0);
        q.stroked
            && (qw >= 10.0 && qh <= 2.0 || qh >= 10.0 && qw <= 2.0)
            && (qw >= qh) != horizontal
            && q.x0 <= b[2] + 2.0
            && q.x1 >= b[0] - 2.0
            && q.y0 <= b[3] + 2.0
            && q.y1 >= b[1] - 2.0
            && arrow_tipped(pg, [q.x0, q.y0, q.x1, q.y1])
    })
}

/// The colour a box is filled in; white where it is not.
fn fill_of(pg: &PageGlyphs, b: &[f32; 4]) -> [u8; 3] {
    let same = |k: usize| pg.paths.get(k).is_some_and(|p| [p.x0, p.y0, p.x1, p.y1].iter().zip(b).all(|(a, b)| (a - b).abs() <= 1.5) && axis_rectangles(&p.pts).len() == 1);
    pg.fills.iter().filter(|(k, _)| same(**k)).max_by_key(|(k, _)| **k).map_or([255; 3], |(_, c)| *c)
}

/// Whether two colours are told apart in print.
fn unlike(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(&b).any(|(a, b)| a.abs_diff(*b) >= 24)
}

/// The empty boxes to tick beside the statements of a page: near-square,
/// nothing in them, and standing clear of every other stroke.
fn tick_boxes(pg: &PageGlyphs) -> Vec<[f32; 4]> {
    let square = |b: &[f32; 4]| {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        (8.0..=45.0).contains(&w) && (8.0..=45.0).contains(&h) && w <= 1.7 * h && h <= 1.7 * w
    };
    let mut boxes: Vec<[f32; 4]> = Vec::new();
    for b in pg.paths.iter().flat_map(|p| axis_rectangles(&p.pts)).filter(square) {
        // (A fill and its outline are one box.)
        if !boxes.iter().any(|o| (0..4).all(|k| (o[k] - b[k]).abs() <= 1.5)) {
            boxes.push(b);
        }
    }
    let empty = |b: &[f32; 4]| !pg.glyphs.iter().any(|g| !is_space_char(g.ch) && g.cx() > b[0] && g.cx() < b[2] && g.cy() > b[1] && g.cy() < b[3]);
    let alone = |b: &[f32; 4]| {
        pg.paths.iter().map(|p| [p.x0, p.y0, p.x1, p.y1]).filter(|p| (p[2] - p[0]) * (p[3] - p[1]) < 0.5 * pg.width * pg.height).all(|p| box_gap(&p, b) >= 3.0 || (0..4).all(|k| (p[k] - b[k]).abs() <= 1.5))
    };
    // (The boxes to tick are alike: those of a chart's key are each filled in
    // their own colour.)
    let sample = |b: &[f32; 4]| {
        let level = |o: &[f32; 4]| (o[1] - b[1]).abs() <= 2.0 && (o[3] - b[3]).abs() <= 2.0 || (o[0] - b[0]).abs() <= 2.0 && (o[2] - b[2]).abs() <= 2.0;
        boxes.iter().any(|o| level(o) && unlike(fill_of(pg, o), fill_of(pg, b)))
    };
    let beside_text = |b: &[f32; 4]| pg.glyphs.iter().any(|g| !is_space_char(g.ch) && g.cy() > b[1] - 4.0 && g.cy() < b[3] + 4.0 && (g.x0 >= b[2] || g.x1 <= b[0]));
    boxes.iter().filter(|b| empty(b) && alone(b) && beside_text(b) && !sample(b)).copied().collect()
}

/// Answers side by side, each with an empty box to tick, "Germany ☐  USA ☐"
/// (WJEC GCSE Maths Jun 2022 Q1): without the boxes nothing says that they are
/// a choice.
fn show_choice_boxes(pg: &PageGlyphs, lines: &mut [LayoutLine], boxes: &[[f32; 4]]) {
    for line in lines.iter_mut().filter(|l| !l.code && l.text.contains('\t') && !l.text.contains('$')) {
        let mid = 0.5 * (line.y0 + line.y1);
        let mut own: Vec<&[f32; 4]> = boxes.iter().filter(|b| b[1] < mid && b[3] > mid && b[2] > line.x0 - 60.0 && b[0] < line.x1 + 60.0).collect();
        own.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let labels: Vec<&str> = line.text.split('\t').collect();
        if own.len() < 2 || own.len() != labels.len() {
            continue;
        }
        let ink: Vec<f32> = line.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).map(Glyph::cx).collect();
        let printed = |from: f32, to: f32| ink.iter().any(|x| *x > from && *x < to);
        // One label before each box and nothing after the last, or the other
        // way round.
        let after = (0..own.len()).all(|i| printed(if i == 0 { f32::MIN } else { own[i - 1][2] }, own[i][0])) && !printed(own[own.len() - 1][2], f32::MAX);
        let before = !printed(f32::MIN, own[0][0]) && (0..own.len()).all(|i| printed(own[i][2], own.get(i + 1).map_or(f32::MAX, |b| b[0])));
        if after || before {
            let shown: Vec<String> = labels.iter().map(|l| if after { format!("{} ☐", l.trim()) } else { format!("☐ {}", l.trim()) }).collect();
            line.text = shown.join("\t");
        }
    }
}

/// The answers a paper fills in for its examples: a cross in one option's box
/// where the others' are open (Edexcel's languages: "Example: The waiter came
/// out of the… ☒ B kitchen."), and a word written on the line left for it
/// ("Ejemplo: Venden regalos diferentes. ......SOL......").
fn show_example_answers(pg: &PageGlyphs, lines: &mut Vec<LayoutLine>) {
    let mut boxes: Vec<[f32; 4]> = Vec::new();
    for b in pg.paths.iter().flat_map(|p| axis_rectangles(&p.pts)) {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        if (6.0..=16.0).contains(&w) && (w - h).abs() <= 1.0 && !boxes.iter().any(|o| (0..4).all(|k| (o[k] - b[k]).abs() <= 1.5)) {
            boxes.push(b);
        }
    }
    boxes.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    // How many strokes run from corner to corner of a box. (An open box has
    // a pair of white ones in some papers, under the cross printed on it.)
    let strokes = |b: &[f32; 4]| {
        pg.paths
            .iter()
            .filter(|p| p.stroked && p.x0 >= b[0] - 1.5 && p.x1 <= b[2] + 1.5 && p.y0 >= b[1] - 1.5 && p.y1 <= b[3] + 1.5)
            .flat_map(|p| p.pts.windows(2))
            .filter(|w| !w[1].0 && (w[0].1[0] - w[1].1[0]).abs() >= 0.5 * (b[2] - b[0]) && (w[0].1[1] - w[1].1[1]).abs() >= 0.5 * (b[3] - b[1]))
            .count()
    };
    let mut at = 0;
    while at < boxes.len() {
        let mut end = at + 1;
        while end < boxes.len() && (boxes[end][0] - boxes[at][0]).abs() <= 1.0 && boxes[end][1] - boxes[end - 1][1] <= 45.0 {
            end += 1;
        }
        let counts: Vec<usize> = boxes[at..end].iter().map(strokes).collect();
        let open = counts.iter().copied().min().unwrap_or(0);
        let crossed: Vec<usize> = (0..counts.len()).filter(|&k| counts[k] >= open + 2).collect();
        if let ([k], true) = (crossed.as_slice(), counts.len() >= 3 && counts.iter().filter(|&&c| c == open).count() + 1 == counts.len()) {
            let b = boxes[at + k];
            let beside = lines.iter_mut().filter(|l| l.furniture.is_none() && l.x0 >= b[2] - 1.0 && l.baseline >= b[1] - 1.0 && l.baseline <= b[3] + 4.0).min_by(|x, y| x.x0.total_cmp(&y.x0));
            if let Some(line) = beside {
                line.text.push_str(" ☒");
            }
        }
        at = end;
    }
    // A word written over the dots of the line set just under it.
    let dots = |l: &LayoutLine| {
        let on: Vec<&Glyph> = l.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| matches!(g.ch, '.' | '…' | '_')).collect();
        (on.len() >= 10).then(|| (on.iter().map(|g| g.x0).fold(f32::MAX, f32::min), on.iter().map(|g| g.x1).fold(f32::MIN, f32::max)))
    };
    static DOTS_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"[.…_]{10,}").unwrap());
    static EXAMPLE_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^(?:for\s+example|example|e\.g\.|ejemplo|exemple|beispiel|esempio)\b").unwrap());
    let written = (0..lines.len()).find_map(|j| {
        let (x0, x1) = dots(&lines[j]).filter(|_| lines[j].furniture.is_none() && EXAMPLE_RE.is_match(&plain_line(&lines[j].text)))?;
        let i = (0..lines.len()).find(|&i| {
            let (l, on) = (&lines[i], &lines[j]);
            i != j && l.furniture.is_none() && l.x0 >= x0 && l.x1 <= x1 && l.baseline <= on.baseline + 0.5 && on.baseline - l.baseline <= 0.8 * on.size && dots(l).is_none()
        })?;
        Some((i, j))
    });
    if let Some((i, j)) = written {
        let answer = lines[i].text.clone();
        let text = &lines[j].text;
        lines[j].text = match DOTS_RE.find(text) {
            Some(m) => format!("{} {answer} {}", text[..m.start()].trim_end(), text[m.end()..].trim_start()).trim_end().to_string(),
            None => format!("{text} {answer}"),
        };
        let glyphs = std::mem::take(&mut lines[i].glyphs);
        lines[j].glyphs.extend(glyphs);
        lines.remove(i);
    }
}

/// "Draw one line from each hormone to the change it causes", "Draw a line to
/// match each type of crime with the appropriate example".
static LINE_TASK_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)\bdraw\s+(?:\w+\s+){0,3}lines?\s+(?:to\s+(?:connect|match|link|join)\b|from\s+(?:each|the word)\b|between\s+(?:these|the)\b)").unwrap()
});

/// What a page asks to complete where it is drawn and nothing else shows it:
/// a sum whose numbers go in boxes (Edexcel Computer Science 2022 Q3), a row
/// of boxes to put in order (WJEC Chemistry U1 Jun 2022 Q5), or a diagram
/// that is so far one line between its labels ("air" over the surface,
/// "water" under it; Edexcel A Biology Jun 2021 Q6).
fn completion_tasks(pg: &PageGlyphs, lines: &[LayoutLine], regions: &[[f32; 4]], tables: &[[f32; 4]], grids: &[TableGrid], parts: &[DrawnPart]) -> Vec<[f32; 4]> {
    static TASK_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\bcomplete\s+(?:the|this|these|each)\s+(?:[\w-]+\s+){0,2}?(expression|calculation|sum|formula|sequence|order|box(?:es)?|diagram|drawing)\b").unwrap());
    // (The numbers of a sum to complete are no question's.)
    static SUM_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\d+\s*(?:$|[+−×÷=/-])").unwrap());
    let meets = |a: &[f32; 4], b: &[f32; 4]| box_gap(a, b) <= 0.0;
    let mut out: Vec<[f32; 4]> = Vec::new();
    for task in lines {
        let Some(kind) = TASK_RE.captures(&plain_line(&task.text)).map(|c| c[1].to_ascii_lowercase()) else { continue };
        let s = task.size.max(6.0);
        let opens_next = |l: &&LayoutLine| {
            let t = plain_line(&l.text);
            l.baseline > task.baseline + 0.5 * s && PART_START_RE.is_match(t.trim()) && (l.x0 <= task.x0 + s || !SUM_RE.is_match(t.trim()))
        };
        let end = lines.iter().filter(opens_next).map(|l| l.y0).fold(0.93 * pg.height, f32::min);
        if regions.iter().chain(tables).any(|r| r[1] < end && r[3] > task.baseline) {
            continue;
        }
        let drawn = match kind.as_str() {
            "diagram" | "drawing" => line_between_labels(pg, lines, s, task.baseline..end),
            "order" | "sequence" => row_of_boxes(pg, lines, grids, s, task.baseline..end),
            _ => sum_in_boxes(pg, parts, s, task.baseline..end),
        };
        let Some(b) = drawn else { continue };
        let b = [b[0] - 4.0, b[1] - 3.0, b[2] + 4.0, b[3] + 3.0];
        // (Not over a sentence, nor one another task has.)
        if lines.iter().any(|l| word_count(l) >= 4 && meets(&[l.x0, l.y0, l.x1, l.y1], &b)) || out.iter().any(|o| meets(o, &b)) {
            continue;
        }
        out.push(b);
    }
    out
}

/// The words of a line, two letters or more.
fn word_count(line: &LayoutLine) -> usize {
    plain_line(&line.text).split_whitespace().filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2).count()
}

/// The one line drawn in a stretch of the page, with the labels over and
/// under it (`s` is the size of the text).
fn line_between_labels(pg: &PageGlyphs, lines: &[LayoutLine], s: f32, stretch: std::ops::Range<f32>) -> Option<[f32; 4]> {
    let long = |b: &[f32; 4]| b[1] > stretch.start && b[3] < stretch.end && (8.0 * s..=0.75 * pg.width).contains(&(b[2] - b[0]));
    let drawn: Vec<[f32; 4]> = pg.rules.iter().map(|r| [r.x0, r.y0, r.x1, r.y1]).filter(long).collect();
    let [r] = drawn[..] else { return None };
    let label = |l: &&LayoutLine| (1..=2).contains(&word_count(l)) && !l.text.contains('.') && l.x0 >= r[0] - 8.0 * s && l.x1 <= r[2] + 8.0 * s;
    let near = 0.0..=3.5 * s;
    let all = |side: &dyn Fn(&LayoutLine) -> f32| lines.iter().filter(label).filter(|l| near.contains(&side(l))).map(|l| [l.x0, l.y0, l.x1, l.y1]).reduce(|a, b| both_boxes(a, b));
    let (over, under) = (all(&|l| r[1] - l.y1)?, all(&|l| l.y0 - r[3])?);
    Some(both_boxes(r, both_boxes(over, under)))
}

/// The boxes of a sum drawn in a stretch of the page, two of them at least
/// still to fill in, with its signs between them: boxes alone are an answer's.
fn sum_in_boxes(pg: &PageGlyphs, parts: &[DrawnPart], s: f32, stretch: std::ops::Range<f32>) -> Option<[f32; 4]> {
    let fits = |b: &[f32; 4]| b[1] > stretch.start && b[3] < stretch.end && (1.2 * s..=0.4 * pg.width).contains(&(b[2] - b[0])) && (1.2 * s..=6.0 * s).contains(&(b[3] - b[1]));
    let mut boxes: Vec<[f32; 4]> = Vec::new();
    // (Its four sides may be drawn one by one.)
    let framed = parts.iter().filter(|p| p.kind == PartKind::Frame).map(|p| p.rect);
    for b in pg.paths.iter().flat_map(|p| axis_rectangles(&p.pts)).chain(framed).filter(fits) {
        // (The same box twice, as a path and as its four sides: they lie a
        // stroke's width apart.)
        if !boxes.iter().any(|o| (0..4).all(|k| (o[k] - b[k]).abs() <= 3.0)) {
            boxes.push(b);
        }
    }
    let holds = |b: &[f32; 4], sign: &dyn Fn(char) -> bool| pg.glyphs.iter().any(|g| sign(g.ch) && g.cx() > b[0] && g.cx() < b[2] && g.cy() > b[1] && g.cy() < b[3]);
    let open = boxes.iter().filter(|b| !holds(b, &|c| !is_space_char(c) && !matches!(c, '.' | '…' | '_'))).count();
    let all = boxes.iter().copied().reduce(|a, b| both_boxes(a, b))?;
    (open >= 2 && holds(&all, &|c| matches!(c, '+' | '−' | '×' | '÷' | '=' | '/' | '→' | '⇌'))).then_some(all)
}

/// A row of joined boxes in a stretch of the page, some with what goes in
/// them and two at least without, and the words set over its ends ("softest",
/// "hardest").
fn row_of_boxes(pg: &PageGlyphs, lines: &[LayoutLine], grids: &[TableGrid], s: f32, stretch: std::ops::Range<f32>) -> Option<[f32; 4]> {
    let row = grids.iter().find(|g| g.ys.len() == 2 && g.xs.len() >= 4 && g.ys[0] > stretch.start && g.ys[1] < stretch.end)?;
    let full = |x: &[f32]| pg.glyphs.iter().any(|g| !is_space_char(g.ch) && g.cx() > x[0] && g.cx() < x[1] && g.cy() > row.ys[0] && g.cy() < row.ys[1]);
    let filled = row.xs.windows(2).filter(|x| full(x)).count();
    if filled == 0 || filled + 3 > row.xs.len() {
        return None;
    }
    let boxes = [row.xs[0], row.ys[0], row.xs[row.xs.len() - 1], row.ys[1]];
    let over = lines.iter().filter(|l| (0.0..=2.5 * s).contains(&(boxes[1] - l.y1)) && l.baseline > stretch.start + 0.5 * s && l.x0 >= boxes[0] - s && l.x1 <= boxes[2] + s && word_count(l) <= 4);
    Some(over.map(|l| [l.x0, l.y0, l.x1, l.y1]).fold(boxes, |a, b| both_boxes(a, b)))
}

/// The matching tasks of a page: boxes in two columns or more, printed under
/// an instruction to draw lines between them. The task is where the boxes
/// stand and what is in them, so it is one drawing, its column headings
/// included. (A network of devices to join up has drawings for boxes, with
/// their names under them.)
fn matching_tasks(pg: &PageGlyphs, lines: &[LayoutLine]) -> Vec<[f32; 4]> {
    static TAG_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\s*[\[(]\s*\d{1,2}(?:\s*marks?)?\s*[\])]\s*$").unwrap());
    let mut order: Vec<&LayoutLine> = lines.iter().collect();
    order.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
    let within = |x: f32, y: f32, b: &[f32; 4]| x > b[0] - 1.0 && x < b[2] + 1.0 && y > b[1] - 1.0 && y < b[3] + 1.0;
    let mut out: Vec<[f32; 4]> = Vec::new();
    for (i, task) in order.iter().enumerate() {
        if !LINE_TASK_RE.is_match(&plain_line(&task.text)) {
            continue;
        }
        // Where the instruction's text starts, past its label ("(a)", "0 1 . 3").
        let mut print: Vec<&Glyph> = task.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).collect();
        print.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let text: String = print.iter().map(|g| g.ch.to_ascii_lowercase()).collect();
        let at = text.find("draw").map(|b| text[..b].chars().count()).filter(|&n| n <= 8).unwrap_or(0);
        let left = print.get(at).map_or(task.x0, |g| g.x0);
        let below = |b: &[f32; 4]| b[1] > task.baseline;
        let boxes: Vec<[f32; 4]> = pg
            .paths
            .iter()
            .flat_map(|p| axis_rectangles(&p.pts))
            .filter(|b| below(b) && b[2] > left && b[3] - b[1] >= 10.0 && b[3] - b[1] <= 90.0 && b[2] - b[0] >= 30.0 && b[2] - b[0] <= 0.62 * pg.width)
            .collect();
        // (Boxes drawn side by side as rules, or drawings: strokes that meet.)
        let mut drawn: Vec<[f32; 4]> = Vec::new();
        for p in pg.paths.iter().filter(|p| p.x1 - p.x0 <= 0.62 * pg.width && p.y1 - p.y0 <= 0.3 * pg.height) {
            let mut b = [p.x0, p.y0, p.x1, p.y1];
            if !below(&b) {
                continue;
            }
            while let Some(k) = drawn.iter().position(|a| box_gap(a, &b) <= 2.0) {
                let a = drawn.swap_remove(k);
                b = both_boxes(a, b);
            }
            drawn.push(b);
        }
        // (The examiner's box in the margin is none of them, nor the boxes the
        // next question's number is printed in.)
        drawn.retain(|b| b[2] > left && b[2] - b[0] >= 12.0 && b[3] - b[1] >= 10.0 && b[0] < 0.88 * pg.width);
        for shapes in [&boxes, &drawn] {
            let lettered = shapes.iter().filter(|b| pg.glyphs.iter().any(|g| !is_space_char(g.ch) && within(g.cx(), g.cy(), b))).count();
            let boxed = 2 * lettered >= shapes.len();
            let in_shape = |l: &LayoutLine| l.glyphs.first().is_some_and(|&g| shapes.iter().any(|b| within(pg.glyphs[g].cx(), pg.glyphs[g].cy(), b)));
            let columns = |l: &LayoutLine| TAG_RE.replace(l.text.trim(), "").contains('\t');
            let tag = |l: &LayoutLine| TAG_RE.replace(l.text.trim(), "").trim().is_empty();
            let after = |l: &LayoutLine| shapes.iter().any(|b| b[3] <= l.y0 + 2.0);
            // The task ends at the next text of the question.
            let end = order[i + 1..].iter().find(|l| !in_shape(l) && after(l) && (tag(l) || l.x0 <= left + 4.0 && !columns(l))).map_or(f32::MAX, |l| l.y0);
            let mut task_box: Option<[f32; 4]> = None;
            let mut shapes: Vec<[f32; 4]> = shapes.iter().copied().filter(|b| b[3] <= end + 2.0).collect();
            shapes.sort_by(|a, b| a[1].total_cmp(&b[1]));
            let mut taken: Vec<[f32; 4]> = Vec::new();
            for b in shapes {
                if task_box.is_some_and(|t| b[1] - t[3] > 90.0) {
                    break;
                }
                let t = task_box.unwrap_or(b);
                task_box = Some(both_boxes(t, b));
                taken.push(b);
            }
            let Some(mut t) = task_box else { continue };
            let columned = taken.iter().any(|a| taken.iter().any(|b| b[0] > a[2] + 10.0));
            if taken.len() < 3 || !columned {
                continue;
            }
            let top = t[1];
            for l in &order[i + 1..] {
                let named = columns(l) || l.x0 > left + 8.0;
                let heading = l.y1 <= top + 2.0;
                let caption = !boxed && l.y0 <= t[3] + 1.5 * l.size && l.y0 < end - 1.0;
                if !tag(l) && named && (heading || caption) {
                    t = [t[0].min(l.x0), t[1].min(l.y0), t[2].max(l.x1), t[3].max(l.y1)];
                }
            }
            // (Clear of the dots on the boxes' edges.)
            out.push([t[0] - 4.0, t[1] - 2.0, t[2] + 4.0, t[3] + 3.0]);
            break;
        }
    }
    out
}

/// The connected groups of a page's strokes (within 2 to 4 pt of each other)
/// and pictures, outside the tables and boxes `set_as_text` and the boxes to
/// tick. What stands inside an outline belongs to it.
fn drawn_parts(pg: &PageGlyphs, set_as_text: &[[f32; 4]], tick_boxes: &[[f32; 4]]) -> Vec<DrawnPart> {
    let (w, h) = (pg.width.max(1.0), pg.height.max(1.0));
    // (Cells of 2 pt; larger on a page the size of a wall.)
    let cell = (w * h / 4e6).sqrt().max(2.0);
    let (cols, rows) = ((w / cell).ceil() as usize + 1, (h / cell).ceil() as usize + 1);
    let mut ink = vec![false; cols * rows];
    let held = |b: [f32; 4], outer: &[f32; 4], slack: f32| b[0] >= outer[0] - slack && b[1] >= outer[1] - slack && b[2] <= outer[2] + slack && b[3] <= outer[3] + slack;
    let mut mark = |a: [f32; 2], b: [f32; 2]| {
        let n = (((b[0] - a[0]).abs().max((b[1] - a[1]).abs())) / (0.5 * cell)).ceil().max(1.0) as usize;
        for k in 0..=n.min(4000) {
            let t = k as f32 / n as f32;
            let (x, y) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
            if x >= 0.0 && y >= 0.0 && x < w && y < h {
                ink[(y / cell) as usize * cols + (x / cell) as usize] = true;
            }
        }
    };
    for (i, p) in pg.paths.iter().enumerate().filter(|(i, p)| (p.filled || p.stroked) && pg.masks.binary_search(i).is_err()) {
        let b = [p.x0, p.y0, p.x1, p.y1];
        // (A frame round the page, the page crossed through: no drawing.)
        if (b[2] - b[0]) * (b[3] - b[1]) >= 0.55 * w * h || set_as_text.iter().any(|t| held(b, t, 2.0)) || tick_boxes.iter().any(|t| held(b, t, 1.5)) {
            continue;
        }
        let curved = pg.curves.get(&i).map(|pts| VPath { pts: pts.clone(), ..p.clone() });
        for s in separate_strokes(curved.as_ref().unwrap_or(p)) {
            // (Nor are the long rules that frame a page's margins, "Do not
            // write outside the box".)
            let (sw, sh) = (s.x1 - s.x0, s.y1 - s.y0);
            if sw <= 2.5 && sh >= 0.6 * h || sh <= 2.5 && sw >= 0.8 * w || sw * sh >= 0.5 * w * h {
                continue;
            }
            for q in s.pts.windows(2) {
                mark(q[0].1, q[1].1);
            }
            // (An outline's last side may be left to the fill.)
            if let (true, Some(first), Some(last)) = (p.filled || s.pts.len() >= 4, s.pts.first(), s.pts.last()) {
                if p.filled || (first.1[0] - last.1[0]).abs() < 0.5 || (first.1[1] - last.1[1]).abs() < 0.5 {
                    mark(last.1, first.1);
                }
            }
        }
    }
    let pictures: Vec<[f32; 4]> = pg.images.iter().copied().filter(|b| b[2] - b[0] >= 6.0 && b[3] - b[1] >= 6.0 && (b[2] - b[0]) * (b[3] - b[1]) < 0.55 * w * h).collect();
    for b in &pictures {
        for (a, z) in [([b[0], b[1]], [b[2], b[1]]), ([b[2], b[1]], [b[2], b[3]]), ([b[2], b[3]], [b[0], b[3]]), ([b[0], b[3]], [b[0], b[1]])] {
            mark(a, z);
        }
    }
    let mut groups: Vec<([f32; 4], Vec<(usize, usize)>)> = Vec::new();
    let mut seen = vec![false; cols * rows];
    for start in 0..cols * rows {
        if !ink[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![(start % cols, start / cols)];
        let mut cells = Vec::new();
        while let Some((x, y)) = stack.pop() {
            cells.push((x, y));
            for ny in y.saturating_sub(1)..=(y + 1).min(rows - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(cols - 1) {
                    let i = ny * cols + nx;
                    if ink[i] && !seen[i] {
                        seen[i] = true;
                        stack.push((nx, ny));
                    }
                }
            }
        }
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for &(x, y) in &cells {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        groups.push(([x0 as f32 * cell, y0 as f32 * cell, (x1 + 1) as f32 * cell, (y1 + 1) as f32 * cell], cells));
    }
    // (Words drawn as outlines stand in rows, close together: they are text,
    // not drawings. Two set close are one piece: "with displacement".)
    let word = |r: &[f32; 4]| (5.0..=16.5).contains(&(r[3] - r[1])) && r[2] - r[0] <= 130.0;
    let mut words: Vec<[f32; 4]> = groups.iter().map(|g| g.0).filter(word).collect();
    words.sort_by(|a, b| a[3].total_cmp(&b[3]));
    let outlined = |r: &[f32; 4]| {
        let from = words.partition_point(|o| o[3] < r[3] - 4.5);
        let row: Vec<&[f32; 4]> = words[from..].iter().take_while(|o| o[3] <= r[3] + 4.5).collect();
        let (x0, x1) = row.iter().fold((f32::MAX, f32::MIN), |a, o| (a.0.min(o[0]), a.1.max(o[2])));
        row.len() >= 5 && row.iter().map(|o| o[2] - o[0]).sum::<f32>() >= 0.55 * (x1 - x0)
    };
    groups.retain(|g| !(word(&g.0) && outlined(&g.0)));
    let printed = |b: &[f32; 4]| pg.glyphs.iter().any(|g| !is_space_char(g.ch) && g.cx() > b[0] && g.cx() < b[2] && g.cy() > b[1] && g.cy() < b[3]);
    let squares: Vec<[f32; 4]> = pg
        .paths
        .iter()
        .flat_map(|p| axis_rectangles(&p.pts))
        .filter(|b| (8.0..=45.0).contains(&(b[2] - b[0])) && (8.0..=45.0).contains(&(b[3] - b[1])))
        .collect();
    let mut parts: Vec<DrawnPart> = groups
        .into_iter()
        .filter(|(rect, _)| (rect[2] - rect[0]) * (rect[3] - rect[1]) < 0.5 * w * h || pictures.iter().any(|b| held(*b, rect, 2.5)))
        .map(|(rect, cells)| {
            let (rw, rh) = (rect[2] - rect[0], rect[3] - rect[1]);
            let picture = pictures.iter().any(|b| held(*b, &rect, 2.5));
            // How far inside its own outline a group's strokes go.
            let hem = (0.2 * rw.min(rh)).clamp(3.0, 8.0);
            let inner = cells.iter().any(|&(x, y)| {
                let (cx, cy) = ((x as f32 + 0.5) * cell, (y as f32 + 0.5) * cell);
                cx - rect[0] > hem && rect[2] - cx > hem && cy - rect[1] > hem && rect[3] - cy > hem
            });
            // (A frame runs along its box: a hexagon or an oval does not.)
            let along = cells
                .iter()
                .filter(|&&(x, y)| {
                    let (cx, cy) = ((x as f32 + 0.5) * cell, (y as f32 + 0.5) * cell);
                    (cx - rect[0]).min(rect[2] - cx).min(cy - rect[1]).min(rect[3] - cy) <= 3.0
                })
                .count();
            // (An arrow is its shaft and a head wider than that.)
            let (thin, long) = (rw.min(rh), rw.max(rh));
            let shaft = cells
                .iter()
                .filter(|&&(x, y)| {
                    let off = if rw >= rh { (y as f32 + 0.5) * cell - (rect[1] + rect[3]) * 0.5 } else { (x as f32 + 0.5) * cell - (rect[0] + rect[2]) * 0.5 };
                    off.abs() <= 2.0
                })
                .count();
            let arrow = (5.5..=14.5).contains(&thin) && long >= 1.5 * thin && shaft < cells.len() && 5 * shaft >= 3 * cells.len();
            // (A column of boxes to tick or shade is answer space.)
            // (Boxes on wires are the resistors of a circuit.)
            let boxes: Vec<&[f32; 4]> = squares.iter().filter(|b| held(**b, &rect, 2.5)).collect();
            let filled = boxes.iter().map(|b| (b[2] - b[0]) * (b[3] - b[1])).sum::<f32>() >= 0.5 * rw * rh;
            let column = boxes.len() >= 2 && filled && thin <= 60.0 && long >= 1.8 * thin && !printed(&rect);
            let kind = if column {
                PartKind::Frame
            } else if picture || arrow || thin >= 6.5 && (inner || 4 * along < 3 * cells.len()) {
                PartKind::Drawing
            } else if rw.min(rh) < 6.5 {
                PartKind::Rule
            } else {
                PartKind::Frame
            };
            DrawnPart { rect, kind }
        })
        .collect();
    // What is drawn inside an outline makes the two one drawing: a dash or a
    // dot on a card, but no rule written over (a fraction bar, an underline)
    // or on (the lines of an answer box), nor a frame round some of its text.
    parts.sort_by(|a, b| ((b.rect[2] - b.rect[0]) * (b.rect[3] - b.rect[1])).total_cmp(&((a.rect[2] - a.rect[0]) * (a.rect[3] - a.rect[1]))));
    let mut out: Vec<DrawnPart> = Vec::new();
    for part in parts {
        let r = part.rect;
        let Some(outer) = out.iter_mut().find(|o| o.kind != PartKind::Rule && held(r, &o.rect, 0.0)) else {
            out.push(part);
            continue;
        };
        let written = |r: &[f32; 4]| pg.glyphs.iter().any(|g| !is_space_char(g.ch) && g.cx() > r[0] && g.cx() < r[2] && g.y0 <= r[3] + 0.4 * g.size && g.y1 >= r[1] - 0.4 * g.size);
        let drawn = match part.kind {
            PartKind::Drawing => true,
            PartKind::Rule => r[2] - r[0] <= 0.5 * (outer.rect[2] - outer.rect[0]) && !written(&r),
            PartKind::Frame => (r[2] - r[0]).max(r[3] - r[1]) <= 14.0 && !written(&r) && !printed(&r),
        };
        if drawn {
            outer.kind = PartKind::Drawing;
        }
    }
    out
}

/// Whether a rectangle is a drawing of one: nothing is printed in it, and
/// its sides are measured ("4.5 m" over it and "3 m" beside it) or its four
/// corners named.
fn measured_rectangle(pg: &PageGlyphs, all: &[LayoutLine], r: &[f32; 4]) -> bool {
    static SIDE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\(?[\w.+−–-]*(?:\d|[a-z])\)?(?:mm|cm|m|km|in|ft)?$").unwrap());
    if (r[2] - r[0]).min(r[3] - r[1]) < 20.0 || pg.glyphs.iter().any(|g| !is_space_char(g.ch) && g.cx() > r[0] && g.cx() < r[2] && g.cy() > r[1] && g.cy() < r[3]) {
        return false;
    }
    let near: Vec<(String, [f32; 4])> = all
        .iter()
        .filter(|l| l.y1 >= r[1] - 20.0 && l.y0 <= r[3] + 20.0)
        .flat_map(|l| spaced_entries(pg, l).into_iter().map(|(t, x0, x1)| (t, [x0, l.y0, x1, l.y1], l.size.max(4.0))))
        .filter(|(_, b, s)| box_gap(b, r) <= 1.6 * s)
        .map(|(t, b, _)| (t, b))
        .collect();
    let side = |(t, _): &&(String, [f32; 4])| t.chars().count() <= 12 && SIDE_RE.is_match(t) && t != "a" && t != "b";
    let across = near.iter().filter(side).any(|(_, b)| (b[3] <= r[1] + 2.0 || b[1] >= r[3] - 2.0) && b[0] >= r[0] && b[2] <= r[2]);
    let along = near.iter().filter(side).any(|(_, b)| (b[2] <= r[0] + 2.0 || b[0] >= r[2] - 2.0) && b[1] >= r[1] - 2.0 && b[3] <= r[3] + 2.0);
    let corner = |x: f32, y: f32| near.iter().any(|(t, b)| t.chars().count() == 1 && t.chars().all(|c| c.is_ascii_uppercase()) && ((b[0] + b[2]) * 0.5 - x).abs() <= 14.0 && ((b[1] + b[3]) * 0.5 - y).abs() <= 14.0);
    across && along || corner(r[0], r[1]) && corner(r[2], r[1]) && corner(r[0], r[3]) && corner(r[2], r[3])
}

/// How far the drawing goes that a proposed box `d` lies on: the drawn parts
/// it covers, whatever touches them, and the labels set against them. `None`
/// when nothing is drawn there but frames of text, answer boxes and rules.
///
/// One of a set of drawings, each named by its letter (`option`), keeps to
/// itself.
pub fn drawing_at(lp: &LayoutPage, d: [f32; 4], option: bool) -> Option<[f32; 4]> {
    let area = |r: &[f32; 4]| ((r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0)).max(1.0);
    let over = |a: &[f32; 4], b: &[f32; 4]| (a[2].min(b[2]) - a[0].max(b[0])).max(0.0) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    let join = |a: [f32; 4], b: &[f32; 4]| both_boxes(a, b);
    let boxed = |l: &LayoutLine| [l.x0, l.y0, l.x1, l.y1];
    // (The characters printed, not the LaTeX that spells them.)
    let printed = |l: &LayoutLine| if l.glyphs.is_empty() { plain_line(&l.text).chars().filter(|c| !is_space_char(*c)).count() } else { l.glyphs.len() };
    let short = |l: &LayoutLine| {
        let plain = plain_line(&l.text);
        let t = plain.trim();
        printed(l) <= if l.code { 8 } else { 24 } && !kept_beside_figure(lp.width, l) && !t.ends_with(['.', '?', ':', ';'])
    };
    let letter = |l: &LayoutLine| {
        let plain = plain_line(&l.text);
        let mut c = plain.trim().chars();
        matches!((c.next(), c.next()), (Some('A'..='H'), None))
    };
    // (Margin strips are none.)
    let strip = |r: &[f32; 4]| r[2] < 0.08 * lp.width || r[0] > 0.92 * lp.width;
    let parts: Vec<[f32; 4]> = lp.parts.iter().filter(|p| !strip(&p.rect) && p.kind == PartKind::Drawing).map(|p| p.rect).chain(lp.figures.iter().copied()).collect();
    // (A bond or a minus sign standing alone in a row of formulas.)
    let rules: Vec<[f32; 4]> = lp.parts.iter().filter(|p| !strip(&p.rect) && p.kind == PartKind::Rule && (p.rect[2] - p.rect[0]).max(p.rect[3] - p.rect[1]) <= 30.0).map(|p| p.rect).collect();
    let mut taken: Vec<bool> = parts.iter().map(|r| over(&d, r) >= 0.5 * area(&d).min(area(r))).collect();
    let mut core = parts.iter().zip(&taken).filter(|(_, t)| **t).map(|(r, _)| *r).reduce(|a, b| join(a, &b))?;
    // What lies beside a box, level with it, and what lies over or under it.
    let level = |a: &[f32; 4], b: &[f32; 4]| (a[3].min(b[3]) - a[1].max(b[1])) >= 0.5 * (a[3] - a[1]);
    let across = |a: &[f32; 4], b: &[f32; 4]| (a[0] - b[2]).max(b[0] - a[2]).max(0.0);
    let stacked = |a: &[f32; 4], b: &[f32; 4]| (a[2].min(b[2]) - a[0].max(b[0])) >= 0.8 * (a[2] - a[0]).max(b[2] - b[0]);
    let apart = |a: &[f32; 4], b: &[f32; 4]| lp.lines.iter().any(|l| !short(l) && l.y0 >= a[3].min(b[3]) - 2.0 && l.y1 <= a[1].max(b[1]) + 2.0 && l.x0 < a[2].max(b[2]) && l.x1 > a[0].min(b[0]));
    let mut out = core;
    let mut used = vec![false; lp.lines.len()];
    if option {
        for l in lp.lines.iter().chain(&lp.furniture).filter(|l| short(l) && over(&boxed(l), &d) >= 0.99 * area(&boxed(l))) {
            out = join(out, &boxed(l));
        }
    }
    while !option {
        // Drawings that touch it, stand in one row with it (the arrow and
        // the products of a reaction) or, as wide as it, close above or
        // below it (the spectra to compare, the arrow over them).
        let next = (0..parts.len()).find(|&i| {
            let r = &parts[i];
            !taken[i]
                && (box_gap(r, &core) <= 4.0
                    || over(r, &out) > 0.0
                    || (level(r, &core) || level(&core, r)) && across(r, &out) <= 33.0 && r[3] - r[1] <= 80.0
                    || stacked(r, &core) && box_gap(r, &core) <= 24.0 && !apart(r, &core))
        });
        if let Some(i) = next {
            taken[i] = true;
            core = join(core, &parts[i]);
            out = join(out, &core);
            continue;
        }
        // (So does each of a row of pieces as tall as it: dashed lines, the
        // particle on or between them.)
        let set = lp.parts.iter().filter(|p| !strip(&p.rect) && p.kind != PartKind::Frame && p.rect[3] - p.rect[1] >= 15.0).map(|p| p.rect).find(|r| {
            (r[1] - core[1]).abs() <= 3.0 && (r[3] - core[3]).abs() <= 3.0 && across(r, &core) > 0.0 && across(r, &core) <= 45.0
        });
        if let Some(r) = set {
            core = join(core, &r);
            out = join(out, &core);
            continue;
        }
        // A name at the end of one of its lines, though what follows it reads
        // as a place for an answer ("ground state ———— −5.5 eV").
        let name = lp.runs.iter().map(|t| (t, t.rect)).find(|(t, b)| {
            t.line.is_none() && matches!(t.furniture, Some(FurnitureKind::AnswerPrompt | FurnitureKind::Figure)) && t.chars <= 24 && over(b, &out) < area(b) - 1.0 && level(b, &core) && across(b, &core) <= 1.6 * (b[3] - b[1]).max(6.0)
        });
        if let Some((_, b)) = name {
            out = join(out, &b);
            continue;
        }
        // Labels reach out from it in steps.
        let label = (0..lp.lines.len()).find(|&i| {
            let l = &lp.lines[i];
            let (b, s) = (boxed(l), l.size.max(4.0));
            if used[i] || !short(l) || over(&b, &out) >= area(&b) - 1.0 {
                return false;
            }
            // (No line of the text above or below it: one that starts where
            // the line over it does.)
            let running = lp.lines.iter().any(|o| {
                let gap = (l.baseline - o.baseline).abs();
                gap > 0.5 && gap <= 1.5 * s && (o.x0 - l.x0).abs() <= 3.0 && printed(o) > 24
            });
            let beside = level(&b, &core) && across(&b, &out) <= if letter(l) { 60.0 } else { 1.6 * s };
            let under = b[1] >= out[3] - 1.0 && box_gap(&b, &out) <= 1.25 * s && ((b[0] + b[2]) - (out[0] + out[2])).abs() <= 0.3 * (out[2] - out[0]);
            // (In a row of formulas joined by signs, the next one.)
            let joined = level(&b, &core) && across(&b, &out) <= 33.0 && printed(l) <= 12 && core[3] - core[1] <= 80.0 && (lp.lines.iter().any(|o| level(&boxed(o), &core) && o.text.contains('+')) || rules.iter().any(|r| box_gap(r, &b) <= 3.0));
            !running && (box_gap(&b, &out) <= 0.9 * s || beside || under || joined)
        });
        let Some(i) = label else { break };
        used[i] = true;
        out = join(out, &boxed(&lp.lines[i]));
    }
    if option {
        return Some(with_margin(lp, out));
    }
    // Text with a border or a tint drawn round it is that text, and so is a
    // ruled list of options.
    let long: f32 = lp.lines.iter().filter(|l| !short(l)).map(|l| over(&boxed(l), &core)).sum::<f32>() + lp.tables.iter().map(|t| over(t, &core)).sum::<f32>();
    let listed = |c: char| {
        lp.lines.iter().any(|l| {
            let plain = plain_line(&l.text);
            let mut w = plain.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric));
            over(&boxed(l), &core) > 0.0 && w.next().is_some_and(|w| w.chars().eq([c])) && w.next().is_some_and(|w| w.chars().count() >= 2)
        })
    };
    if long >= 0.2 * area(&core) || ['A', 'B', 'C'].into_iter().all(listed) {
        return None;
    }
    let crop = figure_crop_rect(lp, core);
    Some(with_margin(lp, join(out, &[crop[0] + CROP_MARGIN, crop[1] + CROP_MARGIN, crop[2] - CROP_MARGIN, crop[3] - CROP_MARGIN])))
}

/// The text printed sideways, line by line: glyphs with one turn on one
/// baseline, read the way they run.
fn turned_lines(pg: &PageGlyphs) -> Vec<String> {
    let mut rows: Vec<(u32, f32, f32, Vec<(f32, f32, char)>)> = Vec::new();
    for g in pg.glyphs.iter().filter(|g| !is_space_char(g.ch)) {
        let Some(turn) = quarter_turns(g.angle) else { continue };
        // (One turn clockwise rights it: it runs up the page.)
        let (at, from, to) = if turn == 1 { (g.ox, -g.y1, -g.y0) } else { (g.ox, g.y0, g.y1) };
        // (A turned letter's own size is its width on the page: the font's is
        // told from the extent across the line, ascent to descent.)
        let s = (0.8 * (g.lx1 - g.lx0)).max(4.0);
        match rows.iter_mut().find(|r| r.0 == turn && (r.1 - at).abs() <= 0.15 * s && (r.2 - s).abs() <= 0.15 * s) {
            Some(r) => r.3.push((from, to, g.ch)),
            None => rows.push((turn, at, s, vec![(from, to, g.ch)])),
        }
    }
    rows.into_iter()
        .map(|(_, _, s, mut chars)| {
            chars.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut line = String::new();
            let mut last = f32::MAX;
            for (from, to, ch) in chars {
                if from - last > 0.18 * s {
                    line.push(' ');
                }
                line.push(ch);
                last = to;
            }
            line
        })
        .collect()
}

/// The entries a line is set in, told apart by the gaps between them:
/// their text and extent.
fn spaced_entries(pg: &PageGlyphs, line: &LayoutLine) -> Vec<(String, f32, f32)> {
    let words: Vec<&str> = line.text.split_whitespace().collect();
    // (A scale's values may stand no further apart than words do: "1996 1998
    // 2000 … 2016", Economics Eduqas Jun 2022's Figure 2.)
    // (Measured from advance to advance: a "1" stands clear in its own.)
    let scale = words.len() >= 4 && words.iter().all(|w| scale_value(w).is_some());
    let gap = if scale { 0.12 } else { 0.55 } * line.size.max(4.0);
    let mut glyphs: Vec<&Glyph> = line.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).collect();
    glyphs.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut out: Vec<(String, f32, f32)> = Vec::new();
    let mut last = f32::MIN;
    for g in glyphs {
        let joined = if scale { g.lx0 - last <= gap } else { out.last().is_some_and(|e| g.x0 - e.2 <= gap) };
        last = g.lx1;
        match out.last_mut() {
            Some((text, _, x1)) if joined => {
                text.push(g.ch);
                *x1 = x1.max(g.x1);
            }
            _ => out.push((g.ch.to_string(), g.x0, g.x1)),
        }
    }
    out
}

/// Points to construct from, a dot drawn over or under the letter of each
/// ("the same distance from points A and B", AQA GCSE Maths Nov 2017 Q10):
/// the box of the dots and the letters.
fn labelled_points(pg: &PageGlyphs, line: &LayoutLine) -> Option<[f32; 4]> {
    let s = line.size.max(4.0);
    let names = spaced_entries(pg, line);
    let letters = names.len() >= 2 && names.iter().all(|(t, ..)| t.len() == 1 && t.as_bytes()[0].is_ascii_uppercase()) && names.windows(2).all(|w| w[1].1 - w[0].2 >= 3.0 * s);
    if !letters {
        return None;
    }
    let mut out = [line.x0, line.y0, line.x1, line.y1];
    for (_, x0, x1) in &names {
        let by = |p: &&VPath| {
            let (pw, ph) = (p.x1 - p.x0, p.y1 - p.y0);
            (0.8..=6.0).contains(&pw) && (0.8..=6.0).contains(&ph) && (0.5 * (p.x0 + p.x1 - x0 - x1)).abs() <= 1.2 * s && (p.y0 - line.y1).max(line.y0 - p.y1) <= 1.5 * s
        };
        let dot = pg.paths.iter().find(by)?;
        out = both_boxes(out, [dot.x0, dot.y0, dot.x1, dot.y1]);
    }
    Some(out)
}

/// A question's number in two boxes, printed a little under the first line
/// beside it, opens that line (WJEC English Literature: "Romeo and Juliet is
/// a play about conflict. Write …" with "1 2" half a line lower).
/// (A star before the line, "* Romeo and Juliet is …", stands further out
/// than the boxes; it is the text's, after the number.)
fn seat_low_labels(pg: &PageGlyphs, lines: &mut Vec<LayoutLine>) {
    static PAIR_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\d[ \t]\d$").unwrap());
    let mut i = 1;
    while i < lines.len() {
        let (first, label) = (&lines[i - 1], &lines[i]);
        let low = label.baseline - first.baseline;
        let starred = first.text.trim_start().strip_prefix('*').filter(|t| t.starts_with(['\t', ' ']) && !t.trim().is_empty());
        let words_from = first.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch) && (starred.is_none() || g.ch != '*')).map(|g| g.x0).fold(f32::MAX, f32::min);
        if label.bold_lead && PAIR_RE.is_match(plain_line(&label.text).trim()) && words_from > label.x1 && !first.code && (0.0..=0.6 * label.size.max(first.size)).contains(&low) {
            let text = match starred {
                Some(rest) => format!("{} *{}", label.text.trim(), rest.trim_start()),
                None => format!("{} {}", label.text.trim(), first.text.trim_start()),
            };
            let label = lines.remove(i);
            let first = &mut lines[i - 1];
            first.text = text;
            first.glyphs.splice(0..0, label.glyphs);
            (first.x0, first.bold_lead) = (label.x0, true);
        } else {
            i += 1;
        }
    }
}

/// The value a scale's entry names: "0.25", "1 000", "−20", "2006–07".
fn scale_value(entry: &str) -> Option<f32> {
    static GROUPS_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\D?[1-9]\d{0,2}(?: \d{3})+$").unwrap());
    let e = entry.trim_matches(|c: char| matches!(c, '£' | '$' | '€' | '%' | '°' | ',' | '.')).replace(',', "");
    let e = if GROUPS_RE.is_match(&e) { e.replace(' ', "") } else { e };
    let negative = e.starts_with(['-', '\u{2212}', '\u{2013}']);
    let e = e.trim_start_matches(['-', '\u{2212}', '\u{2013}']);
    let digits: String = e.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let rest = &e[digits.len()..];
    // (A span of years; a unit or a letter makes it a label.)
    let span = rest.is_empty() || rest.starts_with(['-', '/', '\u{2013}', '\u{2212}']) && rest.chars().skip(1).all(|c| c.is_ascii_digit());
    let v: f32 = digits.parse().ok()?;
    span.then_some(if negative { -v } else { v })
}

/// A drawing with the axes drawn round it: one L-shaped stroke that stands
/// up its side and lies along its foot, no further out than a label's size.
/// Or two strokes that meet at its corner, and its curve may stay clear of the
/// level one (Eduqas Economics Jun 2022 C2 Figure 6).
fn with_axes(pg: &PageGlyphs, r: [f32; 4]) -> [f32; 4] {
    let upright = pg.paths.iter().filter(|p| p.stroked && p.x1 - p.x0 <= 2.0 && p.y0 <= r[1] + 6.0 && p.y1 >= r[3] - 6.0 && p.y1 - r[3] <= 120.0 && r[1] - p.y0 <= 120.0 && (-6.0..=20.0).contains(&(r[0] - p.x0)));
    let meets = |v: &VPath, h: &VPath| h.stroked && h.y1 - h.y0 <= 2.0 && h.x1 - h.x0 >= 60.0_f32.max(0.5 * (r[2] - r[0])) && (h.x0 - v.x0).abs() <= 3.0 && (h.y1 - v.y1).abs() <= 4.0;
    let crossed = upright.flat_map(|v| pg.paths.iter().filter(move |h| meets(v, h)).map(move |h| [v.x0, v.y0, h.x1, h.y1.max(v.y1)])).next();
    let r = crossed.map_or(r, |b| both_boxes(r, b));
    pg.paths
        .iter()
        .filter(|p| {
            let holds = p.x0 <= r[0] + 6.0 && p.y0 <= r[1] + 6.0 && p.x1 >= r[2] - 6.0 && p.y1 >= r[3] - 6.0;
            holds && r[0] - p.x0 <= 20.0 && r[1] - p.y0 <= 20.0 && p.x1 - r[2] <= 20.0 && p.y1 - r[3] <= 20.0
        })
        .fold(r, |r, p| [r[0].min(p.x0), r[1].min(p.y0), r[2].max(p.x1), r[3].max(p.y1)])
}

/// The lines that name a figure's axes, however long they are: the row of
/// values along one ("2007 2008 … 2018" under Economics Eduqas Jun 2022's
/// chart, "0 1 2 3 4 5" twice under two charts side by side), the row of
/// names under a chart whose upright axis has a scale ("Jan Feb Mar …"),
/// and the title centred beyond either ("Population living in urban areas,
/// 2019 (%)").
fn axis_labels(pg: &PageGlyphs, all: &[LayoutLine], regions: &[[f32; 4]]) -> Vec<bool> {
    // A legend's names stand each beside its sample stroke.
    let sampled = |l: &LayoutLine, x0: f32| {
        let sample = |a: f32, b: f32, y: f32| (8.0..=40.0).contains(&(b - a)) && b <= x0 + 1.0 && x0 - b <= 10.0 && y > l.y0 - 1.0 && y < l.y1 + 1.0;
        pg.rules.iter().any(|r| sample(r.x0, r.x1, r.cy())) || pg.paths.iter().any(|p| p.y1 - p.y0 <= 8.0 && sample(p.x0, p.x1, 0.5 * (p.y0 + p.y1)))
    };
    // A chart's axes can be one stroke around its curve: its labels stand by
    // the axes.
    let regions: Vec<[f32; 4]> = regions.iter().map(|r| with_axes(pg, *r)).collect();
    let regions = regions.as_slice();
    let mut out = vec![false; all.len()];
    let monotone = |v: &[f32]| v.len() >= 3 && (v.windows(2).all(|w| w[1] > w[0]) || v.windows(2).all(|w| w[1] < w[0]));
    let entries: Vec<Vec<(String, f32, f32)>> = all.iter().map(|l| spaced_entries(pg, l)).collect();
    // The entries of a line that stand under (or over) each region, or under
    // the values `feet` found for it.
    let split = |i: usize, reach: f32, feet: &[Option<f32>]| -> Option<Vec<(usize, Vec<usize>)>> {
        let l = &all[i];
        let s = l.size.max(4.0);
        let near: Vec<usize> = (0..regions.len()).filter(|&r| l.y0 <= feet.get(r).copied().flatten().map_or(regions[r][3], |f| f.max(regions[r][3])) + reach && l.y1 >= regions[r][1] - reach && regions[r][2] - regions[r][0] >= 40.0).collect();
        let mut held: Vec<(usize, Vec<usize>)> = Vec::new();
        for (e, (_, x0, x1)) in entries[i].iter().enumerate() {
            let cx = (x0 + x1) * 0.5;
            let r = near.iter().copied().find(|&r| cx >= regions[r][0] - 1.5 * s && cx <= regions[r][2] + 2.5 * s)?;
            match held.iter_mut().find(|(o, _)| *o == r) {
                Some((_, v)) => v.push(e),
                None => held.push((r, vec![e])),
            }
        }
        (!held.is_empty()).then_some(held)
    };
    // A scale stands up the region's side: three values or more, one over
    // another.
    let upright: Vec<bool> = regions
        .iter()
        .map(|r| {
            let mut ys: Vec<(f32, f32)> = Vec::new();
            for l in 0..all.len() {
                let line = &all[l];
                let s = line.size.max(4.0);
                if line.y1 < r[1] - s || line.y0 > r[3] + s {
                    continue;
                }
                let at_side = |x0: f32, x1: f32| x1 <= r[0] + 0.25 * (r[2] - r[0]) && x1 >= r[0] - 40.0 || x0 >= r[2] - 0.25 * (r[2] - r[0]) && x0 <= r[2] + 40.0;
                if let Some(v) = entries[l].iter().filter(|(_, x0, x1)| at_side(*x0, *x1)).find_map(|(t, ..)| scale_value(t)) {
                    ys.push((line.baseline, v));
                }
            }
            // (Values inside the drawing's box are its glyphs already.)
            let inside: Vec<&Glyph> = pg.glyphs.iter().filter(|g| g.ch.is_ascii_digit() && g.cx() >= r[0] - 2.0 && g.cx() <= r[0] + 0.2 * (r[2] - r[0]) && g.cy() >= r[1] - 2.0 && g.cy() <= r[3] + 2.0).collect();
            let mut rows: Vec<f32> = inside.iter().map(|g| g.oy).collect();
            rows.sort_by(f32::total_cmp);
            rows.dedup_by(|a, b| (*a - *b).abs() < 2.0);
            ys.sort_by(|a, b| a.0.total_cmp(&b.0));
            ys.len() >= 3 && monotone(&ys.iter().map(|y| y.1).collect::<Vec<_>>()) || rows.len() >= 3
        })
        .collect();
    // (Or the bars stand on squared paper, its upright scale left to fill in:
    // Edexcel Psychology Jun 2024 P2 Q4.)
    let squared = |r: &[f32; 4]| {
        let lines = |level: bool| {
            let (a, b) = if level { (0, 1) } else { (1, 0) };
            let long = 0.8 * (r[a + 2] - r[a]);
            let mut at: Vec<f32> = pg.paths.iter().flat_map(|p| sub_paths(&p.pts)).flat_map(|s| s.windows(2)).map(|w| (w[0].1, w[1].1)).filter(|(p, q)| (p[b] - q[b]).abs() <= 0.5 && (p[a] - q[a]).abs() >= long && p[b] >= r[b] - 2.0 && p[b] <= r[b + 2] + 2.0 && p[a].min(q[a]) >= r[a] - 3.0 && p[a].max(q[a]) <= r[a + 2] + 3.0).map(|(p, _)| p[b]).collect();
            at.sort_by(f32::total_cmp);
            at.dedup_by(|a, b| (*a - *b).abs() < 1.0);
            at.len()
        };
        lines(true) >= 8 && lines(false) >= 8
    };
    let evenly = |es: &[(String, f32, f32)]| {
        let steps: Vec<f32> = es.windows(2).map(|w| 0.5 * (w[1].1 + w[1].2 - w[0].1 - w[0].2)).collect();
        let (lo, hi) = steps.iter().fold((f32::MAX, f32::MIN), |a, &d| (a.0.min(d), a.1.max(d)));
        lo > 0.0 && hi <= 1.15 * lo
    };
    // (Or only the ends of an axis are named: "2006–07" and "2017–18", Eduqas
    // Economics Jun 2022 C2 Figure 6.)
    let ends_axis = |l: &LayoutLine, es: &[(String, f32, f32)]| {
        let s = l.size.max(4.0);
        let (a, b) = (0.5 * (es[0].1 + es[0].2), 0.5 * (es[1].1 + es[1].2));
        b - a >= 60.0 && es.iter().all(|e| e.0.chars().count() <= 16) && pg.paths.iter().any(|p| (p.x0 - a).abs() <= 1.5 * s && (p.x1 - b).abs() <= 1.5 * s && l.y0 >= p.y1 - 2.0 && l.y0 - p.y1 <= 1.8 * s)
    };
    // Where each region's row of values ends: its titles stand beyond.
    let mut unnamed: Vec<bool> = Vec::new();
    let mut foot: Vec<Option<f32>> = regions
        .iter()
        .map(|r| {
            // (A row inside the drawing's box, or one short enough to be a
            // label by its length alone.)
            let mut rows: Vec<(f32, f32, f32, f32)> = Vec::new();
            for g in pg.glyphs.iter().filter(|g| g.ch.is_ascii_digit() && g.cx() >= r[0] - 6.0 && g.cx() <= r[2] + 6.0 && g.cy() >= r[3] - 0.2 * (r[3] - r[1]) && g.cy() <= r[3] + 18.0) {
                match rows.iter_mut().find(|o| (o.0 - g.oy).abs() < 1.5) {
                    Some(o) => *o = (o.0, o.1.min(g.x0), o.2.max(g.x1), o.3.max(g.y1)),
                    None => rows.push((g.oy, g.x0, g.x1, g.y1)),
                }
            }
            // (Or of names set up the page, one under each bar: "no mutation",
            // "F508del" over "CFTR mutation", Edexcel A Biology Jun 2018 P1 Q8.)
            let mut turned: Vec<&Glyph> = pg.glyphs.iter().filter(|g| !is_space_char(g.ch) && (g.angle.rem_euclid(180.0) - 90.0).abs() <= 5.0 && g.cx() >= r[0] - 6.0 && g.cx() <= r[2] + 6.0 && g.cy() >= r[3] - 0.35 * (r[3] - r[1]) && g.cy() <= r[3] + 80.0).collect();
            turned.sort_by(|a, b| a.cx().total_cmp(&b.cx()));
            let columns: Vec<&[&Glyph]> = turned.chunk_by(|a, b| b.cx() - a.cx() < 4.0).collect();
            let reach = columns.first().zip(columns.last()).map_or(0.0, |(a, b)| b[0].cx() - a[0].cx());
            let names = (columns.len() >= 3 && reach >= 0.4 * (r[2] - r[0])).then(|| turned.iter().map(|g| g.y1).fold(f32::MIN, f32::max));
            // (Or an axis with nothing along it but its title: a sketch of
            // a curve, CIE Biology Jun 2021 P5 Fig. 1.2.)
            let bare = || {
                // (Both axes can be one stroke round the corner.)
                let strokes = || pg.paths.iter().flat_map(|p| sub_paths(&p.pts)).flat_map(|s| s.windows(2)).map(|q| (q[0].1, q[1].1));
                let level = |(a, b): &([f32; 2], [f32; 2])| (a[1] - b[1]).abs() <= 1.0 && (a[0] - b[0]).abs() >= 0.6 * (r[2] - r[0]) && (a[1] - r[3]).abs() <= 8.0;
                let upright = |(a, b): &([f32; 2], [f32; 2])| (a[0] - b[0]).abs() <= 1.0 && (a[1] - b[1]).abs() >= 0.6 * (r[3] - r[1]);
                let meet = |h: ([f32; 2], [f32; 2]), v: ([f32; 2], [f32; 2])| (v.0[0] - h.0[0].min(h.1[0])).abs() <= 4.0 && (v.0[1].max(v.1[1]) - h.0[1]).abs() <= 4.0;
                // (With a side along the top it is a frame.)
                let framed = strokes().any(|(a, b)| (a[1] - b[1]).abs() <= 1.0 && (a[0] - b[0]).abs() >= 0.6 * (r[2] - r[0]) && (a[1] - r[1]).abs() <= 8.0);
                (!framed && strokes().filter(level).any(|h| strokes().filter(upright).any(|v| meet(h, v)))).then_some(r[3])
            };
            let named = rows.iter().filter(|o| o.2 - o.1 >= 0.5 * (r[2] - r[0])).map(|o| o.3).chain(names).reduce(f32::max);
            unnamed.push(named.is_none());
            named.or_else(bare)
        })
        .collect();
    for i in 0..all.len() {
        if all[i].code || kept_beside_figure(pg.width, &all[i]) {
            continue;
        }
        let l = &all[i];
        let Some(held) = split(i, 18.0, &[]) else { continue };
        let row = held.iter().all(|(r, es)| {
            let b = &regions[*r];
            let values: Vec<f32> = es.iter().filter_map(|&e| scale_value(&entries[i][e].0)).collect();
            let span = es.iter().map(|&e| entries[i][e].2).fold(f32::MIN, f32::max) - es.iter().map(|&e| entries[i][e].1).fold(f32::MAX, f32::min);
            let wide = span >= 0.4 * (b[2] - b[0]);
            let scale = values.len() + 1 >= es.len() && monotone(&values);
            let under = || l.y0 >= b[3] - 2.0 && l.y0 - b[3] <= 1.6 * l.size.max(4.0) && es.len() == entries[i].len() && evenly(&entries[i]) && squared(b);
            let names = es.len() >= 3 && (upright[*r] || under()) && l.y0 >= b[3] - 0.1 * (b[3] - b[1]) && es.iter().all(|&e| entries[i][e].0.chars().count() <= 16) && !l.text.trim_end().ends_with(['.', '?', ':']);
            wide && (scale || names) || es.len() == 2 && entries[i].len() == 2 && upright[*r] && ends_axis(l, &entries[i])
        });
        if row {
            out[i] = true;
            for (r, _) in held {
                if l.y0 >= regions[r][3] - 0.2 * (regions[r][3] - regions[r][1]) {
                    foot[r] = Some(foot[r].map_or(l.y1, |f| f.max(l.y1)));
                }
            }
        }
    }
    // (Lines come in reading order: a title of two lines, one after the
    // other.)
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|&a, &b| all[a].y0.total_cmp(&all[b].y0));
    for i in order {
        let l = &all[i];
        let t = l.text.trim();
        // (Where a chart is from is no title of its axis.)
        let lower = t.to_lowercase();
        let credit = lower.trim_start_matches(['(', '[', '*']).starts_with("source") || ["source:", "http", "www.", "©"].iter().any(|w| lower.contains(w));
        if out[i] || l.code || credit || t.contains('=') || kept_beside_figure(pg.width, l) || t.ends_with(['.', '?', ':', ';']) || reads_as_sentence(pg, all, l) {
            continue;
        }
        let s = l.size.max(4.0);
        let Some(held) = split(i, 60.0, &foot) else { continue };
        let title = held.iter().all(|(r, es)| {
            let b = &regions[*r];
            let (x0, x1) = (es.iter().map(|&e| entries[i][e].1).fold(f32::MAX, f32::min), es.iter().map(|&e| entries[i][e].2).fold(f32::MIN, f32::max));
            let off = ((x0 + x1) - (b[0] + b[2])).abs();
            // (One wider than its chart is centred on it: "time to complete one
            // orbit in minutes", Edexcel GCSE Physics Jun 2024.)
            let centred = off <= 0.3 * (b[2] - b[0]) && x0 >= b[0] - 2.0 && x1 <= b[2] + 2.0 * s || off <= 2.0 * s && x1 - x0 <= 2.0 * (b[2] - b[0]);
            // (With no values between, it is a few words hard under the axis.)
            let near = if unnamed[*r] { 1.2 } else { 1.8 } * s;
            foot[*r].is_some_and(|f| l.y0 >= f - 0.5 * s && l.y0 <= f + near) && centred && !(unnamed[*r] && (t.chars().count() > 45 || x1 - x0 > b[2] - b[0]))
        });
        let legend = entries[i].iter().all(|(_, x0, _)| sampled(l, *x0)) && held.iter().all(|(r, _)| l.y0 >= regions[*r][3] - 2.0);
        if title || legend {
            out[i] = true;
            for (r, _) in held {
                foot[r] = Some(l.y1);
            }
        }
    }
    out
}

/// A graph's axis can reach as high as the label of the part it is printed
/// under ("(i)          y", OCR GCSE Nov 2021 Q18): the axis's letter is a
/// line of its own, not the part's first word.
/// Gives the places of the lines it adds, each as it was when added.
fn part_axis_names(pg: &PageGlyphs, lines: &mut Vec<LayoutLine>, regions: &[[f32; 4]]) -> Vec<usize> {
    let mut added = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let l = &lines[i];
        let s = l.size.max(4.0);
        let entries = spaced_entries(pg, l);
        let parted = match entries.as_slice() {
            [label, name] if PART_LABEL_RE.is_match(&label.0) && name.1 - label.2 >= 1.5 * s && name.0.chars().count() == 1 && name.0.chars().all(|c| c.is_ascii_lowercase()) => {
                let cx = 0.5 * (name.1 + name.2);
                let over = regions.iter().any(|r| cx > r[0] - 2.0 && cx < r[2] + 2.0 && r[1] > l.y0 - 0.5 * s && r[1] < l.y1 + 1.5 * s && r[3] - r[1] >= 4.0 * s);
                let text = l.text.trim_end().strip_suffix(&format!("${}$", name.0)).map(|t| t.trim_end().to_string());
                over.then_some(()).and(text).map(|t| (t, name.clone()))
            }
            _ => None,
        };
        if let Some((text, (name, x0, x1))) = parted {
            let mut axis = lines[i].clone();
            axis.glyphs.retain(|&g| pg.glyphs[g].cx() > x0 - 0.5);
            axis.text = format!("${name}$");
            axis.x0 = x0;
            axis.x1 = x1;
            axis.bold_lead = false;
            let label = &mut lines[i];
            label.glyphs.retain(|&g| pg.glyphs[g].cx() <= x0 - 0.5);
            label.text = text;
            label.x1 = label.glyphs.iter().map(|&g| pg.glyphs[g].x1).fold(label.x0, f32::max);
            lines.insert(i + 1, axis);
            i += 1;
            added.push(i);
        }
        i += 1;
    }
    added
}

/// Text set in a column beside a figure shares lines with the figure's own
/// labels ("3" of a scale, then "high pressure."): each is a line of its own,
/// or the text is taken for part of the label (WJEC Physics Unit 3 Jun 2022
/// Q6 lost the end of a sentence).
/// Gives the places of the lines it adds, as [`part_axis_names`] does.
fn part_columns(pg: &PageGlyphs, lines: &mut Vec<LayoutLine>, regions: &[[f32; 4]]) -> Vec<usize> {
    let mut added = Vec::new();
    let letters = |l: &LayoutLine| l.glyphs.iter().filter(|&&g| pg.glyphs[g].ch.is_alphabetic()).count();
    let mut i = 0;
    while i < lines.len() {
        let l = &lines[i];
        let s = l.size.max(4.0);
        let mut glyphs: Vec<usize> = l.glyphs.iter().copied().filter(|&g| !is_space_char(pg.glyphs[g].ch)).collect();
        glyphs.sort_by(|&a, &b| pg.glyphs[a].x0.total_cmp(&pg.glyphs[b].x0));
        let mut reach = f32::MIN;
        let gaps: Vec<(f32, f32)> = glyphs
            .iter()
            .filter_map(|&g| {
                let g = &pg.glyphs[g];
                let gap = (reach > f32::MIN && g.x0 - reach > 1.5 * s).then_some((reach, g.x0));
                reach = reach.max(g.x1);
                gap
            })
            .collect();
        let parted = if l.code || gaps.is_empty() || l.text.starts_with('|') {
            None
        } else {
            regions.iter().filter(|r| r[3] - r[1] >= 5.0 * s && l.baseline >= r[1] - 2.0 * s && l.baseline <= r[3] + 1.5 * s).find_map(|r| {
                let column = |x: f32, beside: &dyn Fn(&LayoutLine) -> bool| lines.iter().enumerate().filter(|(k, o)| *k != i && !o.code && (o.x0 - x).abs() <= 2.0 && o.y1 > r[1] - s && o.y0 < r[3] + s && beside(o) && letters(o) >= 8).count() >= 2;
                let (a, b) = gaps[0];
                if a <= r[2] + 0.5 * s && l.x0 >= r[0] - 8.0 * s && b >= r[2] + 0.6 * s && column(b, &|o| o.x0 >= r[2] + 0.6 * s) {
                    return Some((0.5 * (a + b), true));
                }
                let (a, b) = gaps[gaps.len() - 1];
                (b >= r[0] - 8.0 * s && l.x1 <= r[2] + s && a <= r[0] - 0.6 * s && column(l.x0, &|o| o.x1 <= r[0] - 0.6 * s)).then_some((0.5 * (a + b), false))
            })
        };
        let cells = parted.and_then(|(x, first)| {
            let (a, b) = if first { l.text.split_once('\t') } else { l.text.rsplit_once('\t') }?;
            // (The gap found on the page is the one in the text.)
            let count = |t: &str| plain_line(t).replace("\\mathrm", "").replace("\\text", "").chars().filter(|c| c.is_ascii_digit()).count();
            let digits = |left: bool| l.glyphs.iter().filter(|&&g| (pg.glyphs[g].cx() < x) == left && pg.glyphs[g].ch.is_ascii_digit()).count();
            let same = count(a) == digits(true) && count(b) == digits(false) && a.matches('$').count() % 2 == 0;
            same.then(|| (x, a.trim_end().to_string(), b.trim_start().to_string()))
        });
        if let Some((x, a, b)) = cells {
            let mut right = lines[i].clone();
            right.glyphs.retain(|&g| pg.glyphs[g].cx() >= x);
            right.text = b;
            right.x0 = right.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).map(|g| g.x0).fold(f32::MAX, f32::min);
            right.bold_lead = right.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).min_by(|p, q| p.x0.total_cmp(&q.x0)).is_some_and(|g| g.bold);
            let left = &mut lines[i];
            left.glyphs.retain(|&g| pg.glyphs[g].cx() < x);
            left.text = a;
            left.x1 = left.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).map(|g| g.x1).fold(f32::MIN, f32::max);
            lines.insert(i + 1, right);
            i += 1;
            added.push(i);
        }
        i += 1;
    }
    added
}

/// Diagram regions: clusters of oblique/curved vector strokes (plus the
/// axis-aligned strokes that touch them: axes, grid lines, polygon edges),
/// drawings of arrows, and raster images. Text inside a region is a figure
/// label.
fn figure_regions(pg: &PageGlyphs, shapes: &[RadicalShape], tables: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let (w, h) = (pg.width, pg.height);
    // (A radical drawn in strokes is no drawing.)
    let in_radical = |p: &VPath| shapes.iter().any(|sh| p.x0 >= sh.x0 - 1.0 && p.x1 <= sh.x1 + 1.0 && p.y0 >= sh.y0 - 1.5 && p.y1 <= sh.y1 + 1.5);
    let mut boxes: Vec<[f32; 4]> = Vec::new();
    for p in &pg.paths {
        let (pw, ph) = (p.x1 - p.x0, p.y1 - p.y0);
        // (Nor is a border round the page part of one, its corners rounded.)
        if pw > 0.85 * w || ph > 0.85 * h || pw * ph >= 0.55 * w * h {
            continue;
        }
        if pw < 6.0 && ph < 6.0 {
            continue; // glyph-sized symbol
        }
        if pw <= 8.0 && ph >= 2.5 * pw.max(0.5) {
            continue; // bracket-like tall thin stroke
        }
        if in_radical(p) {
            continue;
        }
        if has_oblique(p) {
            boxes.push([p.x0, p.y0, p.x1, p.y1]);
        }
    }
    let near = |a: &[f32; 4], b: &[f32; 4], gap: f32| a[0] <= b[2] + gap && b[0] <= a[2] + gap && a[1] <= b[3] + gap && b[1] <= a[3] + gap;
    let merge = |v: &mut Vec<[f32; 4]>, gap: f32| loop {
        let mut changed = false;
        'outer: for i in 0..v.len() {
            for j in i + 1..v.len() {
                if near(&v[i], &v[j], gap) {
                    let b = v.remove(j);
                    let a = &mut v[i];
                    a[0] = a[0].min(b[0]);
                    a[1] = a[1].min(b[1]);
                    a[2] = a[2].max(b[2]);
                    a[3] = a[3].max(b[3]);
                    changed = true;
                    break 'outer;
                }
            }
        }
        if !changed {
            break;
        }
    };
    merge(&mut boxes, 12.0);
    // A drawing on graph paper takes the whole sheet: "Reflect shape P in
    // the line x = −1" needs the grid (old Edexcel GCSE Jun 2016 Q22). The
    // sheet is one path too large for the strokes absorbed below.
    let sheets: Vec<&VPath> = pg.paths.iter().filter(|p| is_graph_paper(p)).collect();
    for &paper in &sheets {
        for r in boxes.iter_mut() {
            let (cx, cy) = ((r[0] + r[2]) * 0.5, (r[1] + r[3]) * 0.5);
            if cx >= paper.x0 && cx <= paper.x1 && cy >= paper.y0 && cy <= paper.y1 {
                r[0] = r[0].min(paper.x0);
                r[1] = r[1].min(paper.y0);
                r[2] = r[2].max(paper.x1);
                r[3] = r[3].max(paper.y1);
            }
        }
    }
    merge(&mut boxes, 12.0);
    let within = |p: &VPath, r: &[f32; 4]| p.x0 >= r[0] - 1.0 && p.x1 <= r[2] + 1.0 && p.y0 >= r[1] - 1.0 && p.y1 <= r[3] + 1.0;
    // Grow with axis-aligned strokes that touch a drawing (axes, grids), and
    // none inside the boxes `fence`.
    let grow = |boxes: &mut Vec<[f32; 4]>, fence: &[[f32; 4]]| loop {
        let mut grew = false;
        for r in boxes.iter_mut() {
            for p in &pg.paths {
                if fence.iter().any(|t| within(p, t)) {
                    continue;
                }
                let (pw, ph) = (p.x1 - p.x0, p.y1 - p.y0);
                // A long line through the middle of the drawing (a dashed
                // line of centres across two circles) belongs to it too.
                let (pcx, pcy) = ((p.x0 + p.x1) * 0.5, (p.y0 + p.y1) * 0.5);
                let through = pw <= 0.95 * w
                    && ph <= 0.95 * h
                    && (ph <= 3.0 && pcy > r[1] + 0.15 * (r[3] - r[1]) && pcy < r[3] - 0.15 * (r[3] - r[1]) && p.x0 < r[0] + 2.0 && p.x1 > r[2] - 2.0
                        || pw <= 3.0 && pcx > r[0] + 0.15 * (r[2] - r[0]) && pcx < r[2] - 0.15 * (r[2] - r[0]) && p.y0 < r[1] + 2.0 && p.y1 > r[3] - 2.0);
                if (pw > 0.6 * w || ph > 0.6 * h) && !(pw <= 0.95 * w && ph <= 0.95 * h && arrow_tipped(pg, [p.x0, p.y0, p.x1, p.y1])) && !through {
                    continue;
                }
                let b = [p.x0, p.y0, p.x1, p.y1];
                if near(r, &b, 1.5) && (b[0] < r[0] - 0.5 || b[1] < r[1] - 0.5 || b[2] > r[2] + 0.5 || b[3] > r[3] + 0.5) {
                    // Only strokes that reach into the drawing, not a long
                    // answer line merely touching its corner.
                    let inside = (b[0].max(r[0]) <= b[2].min(r[2])) && (b[1].max(r[1]) <= b[3].min(r[3]));
                    // (Or one running along its edge over half its width:
                    // the track the blocks of a drawing stand on.)
                    let along = ph <= 2.0 && b[2].min(r[2]) - b[0].max(r[0]) >= 0.5 * (r[2] - r[0]) || pw <= 2.0 && b[3].min(r[3]) - b[1].max(r[1]) >= 0.5 * (r[3] - r[1]);
                    if inside || along {
                        r[0] = r[0].min(b[0]);
                        r[1] = r[1].min(b[1]);
                        r[2] = r[2].max(b[2]);
                        r[3] = r[3].max(b[3]);
                        grew = true;
                    }
                }
            }
        }
        if !grew {
            break;
        }
    };
    grow(&mut boxes, &[]);
    // An arrow is drawn content (a force, a direction of motion): a drawing
    // of boxes and arrows has no oblique stroke to seed it (OCR B Physics AS
    // Jun 2018's blocks X and Y on their track). Not in a table, ruled or
    // drawn cell by cell, where it is an entry (Edexcel Chemistry Jun 2020
    // P1's orbital boxes), nor in a radical; and an arrow meeting another at
    // right angles is an axis: empty axes to sketch on are answer space (AQA
    // Jun 2019 Q7). Arrows seed after the drawings seeded by oblique strokes
    // have grown (seeded with them, an axis's arrowhead kept edexcel '18
    // p17's grid lines out of its graph) and grow, never into a table. A
    // small drawing of an arrow, however seeded, then joins a drawing within
    // 12 pt: OCR B Physics AS Jun 2018 Q5's phasor C, whose arrowheads seed
    // small drawings beside the diagram. A small drawing an arrow points
    // from or to, within 12 pt of it, joins the drawing that holds the arrow
    // (Biology OCR-A Nov 2021 P1's cell X, Chemistry Edexcel Jun 2024 P3's
    // cyclohexene before "Step 1").
    let shaft = |p: &VPath| {
        let (pw, ph) = (p.x1 - p.x0, p.y1 - p.y0);
        p.stroked && (pw >= 10.0 && ph <= 2.0 || ph >= 10.0 && pw <= 2.0)
    };
    let tipped = |p: &VPath| arrow_tipped(pg, [p.x0, p.y0, p.x1, p.y1]);
    let axis = |p: &VPath| is_axis(pg, [p.x0, p.y0, p.x1, p.y1]);
    let arrows: Vec<&VPath> = pg
        .paths
        .iter()
        .filter(|p| shaft(p) && p.x1 - p.x0 <= 0.6 * w && p.y1 - p.y0 <= 0.6 * h && !in_radical(p) && !tables.iter().any(|r| within(p, r)) && tipped(p) && !axis(p))
        .collect();
    let holds = |r: &[f32; 4]| arrows.iter().any(|p| within(p, r));
    // A drawing is big at 40 by 30 pt, or, for a drawing of arrows, 120 pt
    // wide (a fifth of the page) at 20 pt tall: OCR B Physics AS Jun 2018's
    // blocks on a track. (A line of outlined letters is as wide and as tall,
    // and is no drawing: edexcel '19 Q17(b)(ii).)
    // (Or one long shape, however flat: a string between two nodes.)
    let long_shape = |r: &[f32; 4]| pg.paths.iter().any(|p| within(p, r) && p.x1 - p.x0 >= 0.8 * (r[2] - r[0]) && has_oblique(p));
    let big = |r: &[f32; 4]| r[2] - r[0] >= 40.0 && r[3] - r[1] >= 30.0 || r[2] - r[0] >= 120.0 && (r[3] - r[1] >= 20.0 && holds(r) || r[3] - r[1] >= 12.0 && long_shape(r));
    let mut seeds: Vec<[f32; 4]> = arrows.iter().filter(|p| !boxes.iter().any(|r| within(p, r))).map(|p| [p.x0, p.y0, p.x1, p.y1]).collect();
    merge(&mut seeds, 12.0);
    grow(&mut seeds, tables);
    boxes.extend(seeds);
    // Arrows down a column from one word to the next are a flow chart, its
    // words and all (the stages of glycolysis, Eduqas Biology Jun 2023 Q3).
    loop {
        let upright = |r: &[f32; 4]| arrows.iter().any(|p| within(p, r) && p.x1 - p.x0 <= 2.0);
        let joined = (0..boxes.len()).flat_map(|i| (0..boxes.len()).map(move |j| (i, j))).filter(|(i, j)| i != j).find_map(|(i, j)| {
            let (a, b) = (&boxes[i], &boxes[j]);
            let foot = arrows.iter().filter(|p| within(p, a) && p.x1 - p.x0 <= 2.0).max_by(|p, q| p.y1.total_cmp(&q.y1))?;
            let head = arrows.iter().filter(|p| within(p, b) && p.x1 - p.x0 <= 2.0).min_by(|p, q| p.y0.total_cmp(&q.y0))?;
            if !upright(a) || !upright(b) || (foot.x0 - head.x0).abs() > 6.0 || !(4.0..=36.0).contains(&(head.y0 - foot.y1)) {
                return None;
            }
            let words: Vec<&Glyph> = pg.glyphs.iter().filter(|g| !is_space_char(g.ch) && g.cy() > foot.y1 - 2.0 && g.cy() < head.y0 + 2.0 && (g.cx() - foot.x0).abs() <= 0.3 * w).collect();
            let u = words.iter().fold(both_boxes(a, b), |u, g| both_boxes(u, [g.x0, g.y0, g.x1, g.y1]));
            // (The part of a question between two drawings is none.)
            let print: String = words.iter().map(|g| g.ch).collect();
            if PART_OR_MARKS_RE.is_match(&print) {
                return None;
            }
            ((2..=48).contains(&words.len()) && u[0] <= foot.x0 + 1.0 && u[2] >= foot.x0 - 1.0 && words.iter().map(|g| g.x0).fold(f32::MAX, f32::min) <= foot.x0 + 12.0 && words.iter().map(|g| g.x1).fold(f32::MIN, f32::max) >= foot.x0 - 12.0).then_some((i, j, u))
        });
        let Some((i, j, u)) = joined else { break };
        boxes[i] = u;
        boxes.remove(j);
    }
    loop {
        let pair = (0..boxes.len()).filter(|&i| !big(&boxes[i])).find_map(|i| {
            let a = &boxes[i];
            let j = if holds(a) {
                (0..boxes.len()).find(|&j| j != i && near(a, &boxes[j], 12.0))
            } else {
                arrows.iter().filter(|p| near(a, &[p.x0, p.y0, p.x1, p.y1], 12.0)).find_map(|p| (0..boxes.len()).find(|&j| j != i && within(p, &boxes[j])))
            };
            j.map(|j| (i, j))
        });
        let Some((i, j)) = pair else { break };
        let a = boxes.remove(i);
        let r = &mut boxes[if j > i { j - 1 } else { j }];
        r[0] = r[0].min(a[0]);
        r[1] = r[1].min(a[1]);
        r[2] = r[2].max(a[2]);
        r[3] = r[3].max(a[3]);
    }
    grow(&mut boxes, tables);
    // A small drawing just off a big one is part of it: under or over it
    // within 24 pt (a dimension line "<- 4 cm ->" under it), or else, if it
    // holds an arrow, beside the nearest one in its band (overlapping half
    // its own height or more) within 100 pt, as far as the import lets
    // pieces of one drawing stand apart, with nothing in the box the two make
    // but their strokes and labels hugging either (within 1.5 em): a
    // dimension line beside a drawing (Edexcel GCSE Jun 2022 Q28's 4x, 17 pt
    // off), or another drawing of the same diagram with its own dimension
    // lines (OCR B Physics AS Jun 2018 Q16's wire X, 59 pt from wire Y). (Its
    // arrow tells it from a margin's hatching or a word drawn in outlines,
    // which edexcel '19 sets beside its graphs.)
    // (A structure drawn atom by atom is one whatever its size, with the rings
    // its bonds lead to.)
    let mut structures = drawn_structures(pg);
    structures.retain(|s| !boxes.iter().any(|r| big(r) && box_gap(r, s) <= 0.0 && s[0] >= r[0] - 14.0 && s[1] >= r[1] - 14.0 && s[2] <= r[2] + 14.0 && s[3] <= r[3] + 14.0));
    let (mut large, small): (Vec<[f32; 4]>, Vec<[f32; 4]>) = boxes.into_iter().partition(|r| big(r));
    large.extend(structures);
    merge(&mut large, 4.0);
    let beside = |l: &[f32; 4], s: &[f32; 4]| -> Option<f32> {
        let gap = if s[2] <= l[0] { l[0] - s[2] } else { s[0] - l[2] };
        let band = l[3].min(s[3]) - l[1].max(s[1]);
        let u = both_boxes(l, s);
        let clear = pg.glyphs.iter().all(|g| {
            let b = [g.x0, g.y0, g.x1, g.y1];
            is_space_char(g.ch) || g.cx() <= u[0] || g.cx() >= u[2] || g.cy() <= u[1] || g.cy() >= u[3] || box_gap(l, &b).min(box_gap(s, &b)) <= 1.5 * g.size.max(4.0)
        });
        (gap >= 0.0 && gap <= 100.0 && band >= 0.5 * (s[3] - s[1]) && clear).then_some(gap)
    };
    // (The crossed box of "Kreuzen Sie ⊠ die vier richtigen Sätze an" and
    // those before its statements are print: German Edexcel 2020 P1 Q6.)
    let crossed_box = |s: &[f32; 4]| {
        s[2] - s[0] <= 14.0 && s[3] - s[1] <= 14.0 && pg.paths.iter().filter(|p| p.x1 - p.x0 <= 16.0 && p.y1 - p.y0 <= 16.0).flat_map(|p| axis_rectangles(&p.pts)).any(|b| (0..4).all(|i| (b[i] - s[i]).abs() <= 2.5))
    };
    for s in small.into_iter().filter(|s| !crossed_box(s)) {
        let under = large.iter().position(|l| near(l, &s, 24.0) && s[0] < l[2] && s[2] > l[0]);
        let nearest_beside = || (0..large.len()).filter_map(|i| beside(&large[i], &s).map(|gap| (i, gap))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
        if let Some(i) = under.or_else(|| if holds(&s) { nearest_beside() } else { None }) {
            let l = &mut large[i];
            l[0] = l[0].min(s[0]);
            l[1] = l[1].min(s[1]);
            l[2] = l[2].max(s[2]);
            l[3] = l[3].max(s[3]);
        }
    }
    let mut out: Vec<[f32; 4]> = large;
    for im in &pg.images {
        if im[2] - im[0] >= 20.0 && im[3] - im[1] >= 20.0 && (im[2] - im[0]) < 0.95 * w {
            out.push(*im);
        }
    }
    merge(&mut out, 4.0);
    // A labelled box at an arrow's tip ("Effort" over a lever's arrow, the
    // boxes of a flow chart) is the drawing's, and whatever its own arrows
    // lead to.
    let labelled: Vec<[f32; 4]> = pg
        .paths
        .iter()
        .filter(|p| p.stroked)
        .flat_map(|p| axis_rectangles(&p.pts))
        .filter(|b| b[2] - b[0] <= 0.5 * w && (10.0..=90.0).contains(&(b[3] - b[1])) && !tables.iter().any(|t| box_gap(t, b) <= 0.0))
        .filter(|b| pg.glyphs.iter().any(|g| !is_space_char(g.ch) && g.cx() > b[0] && g.cx() < b[2] && g.cy() > b[1] && g.cy() < b[3]))
        .collect();
    loop {
        let mut joined = false;
        for r in out.iter_mut() {
            for b in &labelled {
                let outside = b[0] < r[0] - 0.5 || b[1] < r[1] - 0.5 || b[2] > r[2] + 0.5 || b[3] > r[3] + 0.5;
                let pointed_at = |p: &VPath| {
                    let (pw, ph) = (p.x1 - p.x0, p.y1 - p.y0);
                    p.filled && pw <= 14.0 && ph <= 14.0 && pw.min(ph) >= 2.0 && has_oblique_edge(p) && near(b, &[p.x0, p.y0, p.x1, p.y1], 2.0) && within(p, r)
                };
                if outside && pg.paths.iter().any(pointed_at) {
                    *r = both_boxes(*r, b);
                    joined = true;
                }
            }
        }
        if !joined {
            break;
        }
        merge(&mut out, 4.0);
    }
    // Page furniture drawn as graphics is not a figure: anything mostly off
    // the page, the narrow full-height strips of the outer margins ("DO
    // NOT WRITE IN THIS AREA" columns), and a page crossed through as not
    // for answers (a diagonal across most of the page).
    out.retain(|r| {
        let area = ((r[2] - r[0]) * (r[3] - r[1])).max(1.0);
        let on_page = (r[2].min(w) - r[0].max(0.0)).max(0.0) * (r[3].min(h) - r[1].max(0.0)).max(0.0);
        let strip = r[2] - r[0] < 0.06 * w && r[3] - r[1] > 0.5 * h && (r[2] < 0.08 * w || r[0] > 0.92 * w);
        // (Graph paper with a drawing on it may cover most of a page.)
        let holds_sheet = sheets.iter().any(|s| s.x0 >= r[0] - 0.5 && s.y0 >= r[1] - 0.5 && s.x1 <= r[2] + 0.5 && s.y1 <= r[3] + 0.5);
        // (So may a grid of slanted lines to draw on: many of them, where a
        // page crossed through has one or two.)
        let slanted_grid = || pg.paths.iter().filter(|p| within(p, r) && p.x1 - p.x0 >= 0.1 * w && p.y1 - p.y0 >= 0.05 * h && has_oblique(p)).count() >= 12;
        let page_sized = area >= 0.55 * w * h && !holds_sheet && !slanted_grid();
        on_page >= 0.5 * area && !strip && !page_sized
    });
    out
}

/// The figure of each label in a row that names drawings standing side by
/// side over it (`below`: under it), with the label's box; nothing when the
/// row is anything else.
fn drawing_labels(pg: &PageGlyphs, all: &[LayoutLine], idx: usize, regions: &[[f32; 4]], below: bool) -> Vec<(usize, [f32; 4])> {
    static PART_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:\((?:[a-z]|[ivx]+)\)|\d+[.)]?)\s|[\[=]|\(\d+\s*marks?\)").unwrap());
    let l = &all[idx];
    let s = l.size.max(4.0);
    if l.code || PART_RE.is_match(&plain_line(&l.text)) {
        return Vec::new();
    }
    let mut glyphs: Vec<&Glyph> = l.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).collect();
    glyphs.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut labels: Vec<([f32; 4], String)> = Vec::new();
    for g in glyphs {
        match labels.last_mut() {
            Some((b, t)) if g.x0 - b[2] <= 1.5 * s => {
                if g.x0 - b[2] > 0.15 * s {
                    t.push(' ');
                }
                t.push(g.ch);
                *b = [b[0].min(g.x0), b[1].min(g.y0), b[2].max(g.x1), b[3].max(g.y1)];
            }
            _ => labels.push(([g.x0, g.y0, g.x1, g.y1], g.ch.to_string())),
        }
    }
    // (Options in a row, "A 5 B 6", are no names.)
    let option = |t: &str| t.len() > 2 && t.as_bytes()[0].is_ascii_uppercase() && t.as_bytes()[1] == b' ';
    if labels.len() < 2 || labels.iter().any(|(_, t)| t.chars().count() > 28) || labels.iter().filter(|(_, t)| option(t)).count() >= 2 {
        return Vec::new();
    }
    // What is drawn in a figure, piece by piece across it.
    let pieces = |r: &[f32; 4]| -> Vec<(f32, f32)> {
        let inside = |b: &[f32; 4]| b[0] >= r[0] - 1.0 && b[2] <= r[2] + 1.0 && b[1] >= r[1] - 1.0 && b[3] <= r[3] + 1.0;
        let mut xs: Vec<(f32, f32)> = pg.paths.iter().map(|p| [p.x0, p.y0, p.x1, p.y1]).chain(pg.images.iter().copied()).filter(|b| inside(b)).map(|b| (b[0], b[2])).chain(pg.glyphs.iter().filter(|g| !is_space_char(g.ch) && inside(&[g.x0, g.y0, g.x1, g.y1])).map(|g| (g.x0, g.x1))).collect();
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<(f32, f32)> = Vec::new();
        for (a, b) in xs {
            match out.last_mut() {
                Some(o) if a <= o.1 + 8.0 => o.1 = o.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    };
    let over = |k: usize| {
        let r = &regions[k];
        let (from, to) = if below { (l.y1, r[1]) } else { (r[3], l.y0) };
        // (The names of its axes hug it: "t" under each of two graphs.)
        let hugs = |o: &LayoutLine| spaced_entries(pg, o).iter().all(|e| e.0.chars().count() <= 3) && if below { r[1] - o.y1 <= 1.2 * s } else { o.y0 - r[3] <= 1.2 * s };
        (-0.3 * s..=2.8 * s).contains(&(to - from)) && !all.iter().enumerate().any(|(j, o)| j != idx && o.y0 >= from - 0.3 * s && o.y1 <= to + 0.3 * s && o.x0 < r[2] && o.x1 > r[0] && !hugs(o))
    };
    let near: Vec<(usize, Vec<(f32, f32)>)> = (0..regions.len()).filter(|&k| over(k)).map(|k| (k, pieces(&regions[k]))).collect();
    let mut out: Vec<(usize, [f32; 4])> = Vec::new();
    let mut taken: Vec<(usize, usize)> = Vec::new();
    for (b, t) in &labels {
        let cx = 0.5 * (b[0] + b[2]);
        let all = || near.iter().flat_map(|(k, p)| p.iter().enumerate().map(move |(n, x)| (*k, n, *x)));
        // (A letter may stand over the drawing's left corner.)
        let corner = || all().find(|(_, _, x)| t.len() == 1 && cx < x.0 && x.0 - cx <= 2.5 * s);
        let hit = all().find(|(_, _, x)| cx >= x.0 - 2.0 && cx <= x.1 + 2.0).or_else(corner);
        match hit {
            Some((k, n, _)) if !taken.contains(&(k, n)) => {
                taken.push((k, n));
                out.push((k, *b));
            }
            _ => return Vec::new(),
        }
    }
    out
}

/// The second line of a row of `labels` under drawings (each with its figure
/// and its box), one piece centred under each label it continues; `None` when
/// the line is anything else.
fn second_lines(pg: &PageGlyphs, l: &LayoutLine, labels: &[(usize, [f32; 4])]) -> Option<Vec<(usize, [f32; 4])>> {
    let s = l.size.max(4.0);
    let mut glyphs: Vec<&Glyph> = l.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).collect();
    glyphs.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut pieces: Vec<[f32; 4]> = Vec::new();
    for g in glyphs {
        let b = [g.x0, g.y0, g.x1, g.y1];
        match pieces.last_mut() {
            Some(p) if g.x0 - p[2] <= 1.5 * s => *p = both_boxes(*p, b),
            _ => pieces.push(b),
        }
    }
    if l.code || pieces.is_empty() || pieces.len() > labels.len() || l.text.trim_end().ends_with(['.', '?', ':']) {
        return None;
    }
    let under = |p: &[f32; 4]| labels.iter().find(|(_, b)| ((p[0] + p[2]) - (b[0] + b[2])).abs() <= 1.2 * s && (-0.3 * s..=0.9 * s).contains(&(p[1] - b[3]))).map(|(k, _)| (*k, *p));
    pieces.iter().map(under).collect()
}

/// The key of a chart printed over or under it: names one under another, each
/// after a small sample of its print ("▨ House prices", "◆ Total"), in a
/// column to each chart that stands beside another (Eduqas Economics Jun 2022
/// C2 Figure 5). For each entry, its chart, its box and its line.
fn chart_keys(pg: &PageGlyphs, all: &[LayoutLine], regions: &[[f32; 4]], parts: &[DrawnPart]) -> Vec<(usize, [f32; 4], usize)> {
    // (A chart's drawing reaches past its bars, to the ends of its axes.)
    let whole_of = |r: &[f32; 4]| {
        parts.iter().map(|p| p.rect).filter(|p| p[0].max(r[0]) < p[2].min(r[2]) && p[1].max(r[1]) < p[3].min(r[3]) && p[2] - p[0] <= 1.3 * (r[2] - r[0])).fold(*r, |a, p| both_boxes(a, p))
    };
    let regions: Vec<[f32; 4]> = regions.iter().map(whole_of).collect();
    // (Its line, its box with the sample, and where its name starts.)
    let mut entries: Vec<(usize, [f32; 4], f32)> = Vec::new();
    // (Names that are years, "■ 2018  ■ 2019": Business Edexcel GCSE P2 2023.
    // Numbers name samples only where each has a colour of its own.)
    let year = |t: &str| t.trim().len() >= 4 && t.trim().chars().all(|c| c.is_ascii_digit() || matches!(c, '/' | '-' | '–'));
    let mut whole: Vec<usize> = Vec::new();
    let mut years: Vec<usize> = Vec::new();
    for (i, l) in all.iter().enumerate().filter(|(_, l)| !l.code) {
        let s = l.size.max(4.0);
        let named: Vec<(String, f32, f32)> = spaced_entries(pg, l);
        let sampled: Vec<Option<[f32; 4]>> = named
            .iter()
            .map(|(t, x0, x1)| {
                // (A sample can be a square as high as its line: Edexcel A
                // Economics Jun 2023 P2 Q6.)
                let sample = pg.paths.iter().filter(|p| p.x1 <= x0 + 0.5 && x0 - p.x1 <= 1.2 * s && p.x1 - p.x0 <= 1.6 * s && (3.0..=1.5 * s).contains(&(p.y1 - p.y0)) && (p.y0 + p.y1) * 0.5 > l.y0 - 1.0 && (p.y0 + p.y1) * 0.5 < l.y1 + 1.0).map(|p| p.x0).fold(f32::MAX, f32::min);
                (sample < f32::MAX && (t.chars().filter(|c| c.is_alphabetic()).count() >= 3 || year(t))).then(|| [sample, l.y0, *x1, l.y1])
            })
            .collect();
        if !sampled.is_empty() && sampled.iter().all(Option::is_some) {
            whole.push(i);
            if named.iter().any(|n| year(&n.0)) {
                years.push(i);
            }
            entries.extend(sampled.into_iter().flatten().zip(&named).map(|(b, n)| (i, b, n.1)));
        }
    }
    let mut out: Vec<(usize, [f32; 4], usize)> = Vec::new();
    let mut spent = vec![false; entries.len()];
    for k in 0..entries.len() {
        if spent[k] {
            continue;
        }
        // (Or beside each other on one line, each sample in its own colour:
        // "■ Intra: within a region  ▨ Extra: outside a region", Economics
        // Edexcel A Jun 2023 P2.)
        let row: Vec<usize> = (0..entries.len()).filter(|&n| entries[n].0 == entries[k].0).collect();
        let colour = |n: usize| {
            let b = &entries[n].1;
            pg.fills.iter().filter_map(|(&i, c)| pg.paths.get(i).map(|p| (p, c))).find(|(p, _)| (p.x0 - b[0]).abs() <= 1.0 && p.x1 < entries[n].2 && (p.y0 + p.y1) * 0.5 > b[1] - 1.0 && (p.y0 + p.y1) * 0.5 < b[3] + 1.0).map_or([255; 3], |(_, c)| *c)
        };
        let coloured = row.len() >= 2 && whole.contains(&entries[k].0) && row.iter().enumerate().all(|(i, &a)| row[..i].iter().all(|&b| unlike(colour(a), colour(b))));
        let mut column = if coloured { row } else { vec![k] };
        for n in (k + 1..entries.len()).filter(|_| !coloured) {
            let last = &entries[column[column.len() - 1]];
            // (Samples in their own colours are one key, set wide as they are.)
            let apart = if unlike(colour(n), colour(column[column.len() - 1])) { 2.2 } else { 1.2 };
            if (entries[n].2 - last.2).abs() <= 2.0 && entries[n].1[1] - last.1[3] <= apart * (last.1[3] - last.1[1]) {
                column.push(n);
            }
        }
        column.iter().for_each(|&n| spent[n] = true);
        let own_colours = || column.iter().enumerate().all(|(i, &m)| column[..i].iter().all(|&n| unlike(colour(m), colour(n))));
        if column.len() < 3 && !coloured || years.contains(&entries[k].0) && !own_colours() {
            continue;
        }
        let b = column.iter().map(|&n| entries[n].1).reduce(|a, b| both_boxes(a, b)).unwrap_or_default();
        // (Such a row stands under the chart's scale and its unit, and is as
        // wide as the chart with the names of its bars.)
        let labelled = |r: [f32; 4]| {
            let beside = |l: &&LayoutLine| {
                let s = l.size.max(4.0);
                let level = l.x1 <= r[0] + 2.0 && r[0] - l.x1 <= 1.5 * s && l.y0 >= r[1] - s && l.y1 <= r[3] + s;
                let under = (l.x0 + l.x1) * 0.5 > r[0] && (l.x0 + l.x1) * 0.5 < r[2] && l.y0 >= r[3] - 2.0 && l.y0 - r[3] <= 3.5 * s;
                !l.code && l.x1 - l.x0 <= 1.1 * (r[2] - r[0]) && l.text.chars().count() <= 40 && !l.text.trim_end().ends_with(['.', '?', ':']) && (level || under)
            };
            all.iter().filter(beside).map(|l| [l.x0, l.y0, l.x1, l.y1]).filter(|l| l[1] < b[1] - 1.0).fold(r, |a, l| both_boxes(a, l))
        };
        let boxes: Vec<[f32; 4]> = regions.iter().map(|r| if coloured { labelled(*r) } else { *r }).collect();
        // (Boxes to tick stand before statements: a chart is as wide, and close.)
        let chart = (0..regions.len()).filter(|&r| b[0] >= boxes[r][0] - 40.0 && b[2] <= boxes[r][2] + 40.0 && regions[r][3] - regions[r][1] >= 40.0).map(|r| (r, (boxes[r][1] - b[3]).max(b[1] - boxes[r][3]))).filter(|(_, gap)| (-2.0..=30.0).contains(gap)).min_by(|a, b| a.1.total_cmp(&b.1));
        // (Or in a column beside it, each sample in its own colour: a pie
        // chart's "Firm 1" to "Firm 5", Edexcel IGCSE Economics Jan 2023.)
        let beside = |r: usize| {
            let c = &regions[r];
            let gap = (b[0] - c[2]).max(c[0] - b[2]);
            (c[3] - c[1] >= 40.0 && b[1] >= c[1] - 15.0 && b[3] <= c[3] + 15.0 && (0.0..=90.0).contains(&gap)).then_some((r, gap))
        };
        let chart = chart.or_else(|| if own_colours() { (0..regions.len()).filter_map(beside).min_by(|a, b| a.1.total_cmp(&b.1)) } else { None });
        if let Some((r, _)) = chart {
            out.extend(column.iter().map(|&n| (r, entries[n].1, entries[n].0)));
        }
    }
    // (A line goes when all it names is some chart's.)
    let held = |i: usize| entries.iter().filter(|e| e.0 == i).count() == out.iter().filter(|o| o.2 == i).count();
    let kept: Vec<usize> = whole.into_iter().filter(|&i| held(i)).collect();
    out.retain(|o| kept.contains(&o.2));
    out
}

/// A drawing in pieces is one picture. What is drawn between two lines of the
/// text, outside every table and answer space, goes with the nearest picture
/// there: the arrow of a "terminal velocity" beside its sphere, the screen past
/// a lens, the samples of a chart's key. With no picture there it makes one
/// where the text speaks of it (two slits and a detector, a Punnett square), and
/// so does a line numbered at its ends (a probability scale).
fn whole_drawings(pg: &PageGlyphs, lines: &[LayoutLine], regions: &mut Vec<[f32; 4]>, parts: &[DrawnPart], taken: &[[f32; 4]], roots: &[RadicalShape]) {
    static PART_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:\d ?\d ?\. ?\d|\(?[a-z]{1,4}\)|[A-H]\s+\S)").unwrap());
    static WORKING_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\b(?:workings?|(?:plan )?your answer|use this space)\b").unwrap());
    static SPOKEN_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\b(?:shown?|shows|diagrams?|arrangement|apparatus|fig(?:ure|\.)|square|scale|pictures?|drawings?|set-?up|symbols?)\b").unwrap());
    let (w, h) = (pg.width, pg.height);
    let bx = |l: &LayoutLine| [l.x0, l.y0, l.x1, l.y1];
    let within = |b: &[f32; 4], r: &[f32; 4]| {
        let (cx, cy) = (0.5 * (b[0] + b[2]), 0.5 * (b[1] + b[3]));
        cx > r[0] && cx < r[2] && cy > r[1] && cy < r[3]
    };
    let text = |l: &LayoutLine| {
        let t = plain_line(&l.text);
        l.code
            || l.text.starts_with('|')
            || PART_RE.is_match(t.trim())
            || kept_beside_figure(w, l)
            || l.bold_lead && t.trim().starts_with(|c: char| c.is_ascii_digit()) && word_count(l) >= 2
            || reads_as_sentence(pg, lines, l)
            || word_count(l) >= 4 && spaced_entries(pg, l).iter().any(|e| e.0.chars().count() >= 32)
    };
    let walls: Vec<[f32; 4]> = lines.iter().filter(|l| text(l)).map(bx).collect();
    // Two pieces are of one drawing with no line of the text between them.
    let open = |a: &[f32; 4], b: &[f32; 4]| {
        let u = both_boxes(*a, *b);
        let crossed = |r: &[f32; 4]| box_gap(r, &u) <= 0.0 && r[1].max(u[1]) < r[3].min(u[3]) - 1.0 && !within(r, a) && !within(r, b);
        !walls.iter().any(crossed) && !taken.iter().any(|t| box_gap(t, &u) <= 0.0 && box_gap(t, a) > 0.0)
    };
    let printed = |r: &[f32; 4]| pg.glyphs.iter().any(|g| !is_space_char(g.ch) && within(&[g.x0, g.y0, g.x1, g.y1], r));
    // (A root sign drawn in strokes is of its formula; "Space for working:"
    // names an answer space.)
    let root = |r: &[f32; 4]| roots.iter().any(|s| r[0] >= s.x0 - 3.0 && r[1] >= s.y0 - 3.0 && r[2] <= s.x1 + 3.0 && r[3] <= s.y1 + 3.0);
    let to_write_in = |r: &[f32; 4]| lines.iter().any(|l| within(&bx(l), r) && WORKING_RE.is_match(&plain_line(&l.text)));
    let mut loose: Vec<&DrawnPart> = parts
        .iter()
        .filter(|p| {
            let r = &p.rect;
            let (rw, rh) = (r[2] - r[0], r[3] - r[1]);
            let drawn = !root(r) && !(p.kind == PartKind::Frame && to_write_in(r)) && match p.kind {
                PartKind::Drawing => rw.min(rh) >= 5.0 && rw.max(rh) >= 14.0,
                PartKind::Frame => rw.max(rh) >= 14.0,
                PartKind::Rule => rh >= 40.0 && rw <= 6.5,
            };
            drawn
                && rh < 0.5 * h
                && r[0] >= 0.07 * w
                && r[2] <= 0.93 * w
                && r[0] <= 0.85 * w
                && r[1] >= 0.05 * h
                && r[3] <= 0.945 * h
                && !regions.iter().chain(taken).any(|t| box_gap(t, r) <= 0.0)
                && !walls.iter().any(|l| within(l, r))
                // (The outlines a line was read from are its words.)
                && !lines.iter().any(|l| l.glyphs.is_empty() && within(r, &bx(l)))
        })
        .collect();
    // (On a page whose letters are outlines the pieces are its words.)
    if loose.iter().filter(|p| p.kind == PartKind::Drawing && (8.0..=16.5).contains(&(p.rect[3] - p.rect[1])) && !printed(&p.rect)).count() >= 8 {
        return;
    }
    // (Three or more small ones alike are places to answer: boxes to tick,
    // lozenges to shade.)
    let size = |p: &DrawnPart| [p.rect[2] - p.rect[0], p.rect[3] - p.rect[1]];
    let small = |p: &DrawnPart| size(p)[0] <= 50.0 && size(p)[1] <= 45.0;
    let counted: Vec<[f32; 2]> = parts.iter().filter(|p| small(p)).map(size).collect();
    loose.retain(|p| !small(p) || counted.iter().filter(|o| (o[0] - size(p)[0]).abs() <= 2.0 && (o[1] - size(p)[1]).abs() <= 2.0).count() < 3);
    // Drawings to choose from in rows, their letters over them ("A  B", then
    // "C  D"): with one of them in no picture, the set is one picture.
    let heads: Vec<(usize, [f32; 4], usize)> = lines
        .iter()
        .filter_map(|l| {
            let e = spaced_entries(pg, l);
            let letters: Vec<u8> = e.iter().filter_map(|e| matches!(e.0.as_bytes(), [b'A'..=b'H']).then(|| e.0.as_bytes()[0])).collect();
            (e.len() >= 2 && letters.len() == e.len() && letters.windows(2).all(|p| p[1] == p[0] + 1)).then(|| (letters[0] as usize, bx(l), letters.len()))
        })
        .collect();
    for (_, head, _) in heads.iter().filter(|h| h.0 == b'A' as usize) {
        let wall = |b: &&[f32; 4]| !heads.iter().any(|o| o.1 == **b);
        let foot = walls.iter().filter(wall).filter(|b| b[1] > head[3]).map(|b| b[1]).fold(0.945 * h, f32::min);
        let rows: Vec<&(usize, [f32; 4], usize)> = heads.iter().filter(|o| o.1[1] >= head[1] - 2.0 && o.1[3] <= foot + 2.0).collect();
        let last = rows.iter().map(|o| o.1).max_by(|a, b| a[1].total_cmp(&b[1])).unwrap_or(*head);
        // (Or the letters stand under them: then nothing is drawn below the
        // last row.)
        let over = regions.iter().chain(loose.iter().map(|p| &p.rect)).any(|r| 0.5 * (r[1] + r[3]) > last[3] && r[3] <= foot + 2.0 && r[0] < last[2] && r[2] > last[0]);
        let roof = walls.iter().filter(wall).filter(|b| b[3] < head[1]).map(|b| b[3]).fold(0.05 * h, f32::max);
        let (top, base) = if over { (head[1], foot) } else { (roof, last[3]) };
        // (One can reach a little above the letter at its corner.)
        let mine = |r: &[f32; 4]| r[1] >= top - 12.0 && 0.5 * (r[1] + r[3]) > top && r[3] <= base + 2.0;
        let missed: Vec<[f32; 4]> = loose.iter().map(|p| p.rect).filter(|r| mine(r)).collect();
        // (Or with two of them in one: nothing says which half is whose; or with
        // the letters too far over them to be printed with each, AQA Physics
        // Jun 2020 P2 Q16.)
        let drawn = regions.iter().filter(|r| mine(r)).count();
        let far = regions.iter().filter(|r| mine(r)).any(|r| {
            let near = rows.iter().map(|o| (r[1] - o.1[3]).max(o.1[1] - r[3])).min_by(f32::total_cmp);
            near.is_some_and(|gap| (45.0..=80.0).contains(&gap))
        });
        let letters: usize = rows.iter().map(|o| o.2).sum();
        if missed.is_empty() && letters <= drawn && !far || missed.len() + drawn < 2 {
            continue;
        }
        let whole = missed.iter().copied().chain(regions.iter().copied().filter(|r| mine(r))).chain(rows.iter().map(|o| o.1)).reduce(|a, b| both_boxes(a, b)).unwrap_or(*head);
        if taken.iter().any(|t| box_gap(t, &whole) <= 0.0) {
            continue;
        }
        regions.retain(|r| !mine(r));
        regions.push(whole);
        loose.retain(|p| !mine(&p.rect));
    }
    // (The letters of drawings to choose from: each is a picture of its own.)
    let choice = |u: &[f32; 4]| {
        let letter = |l: &&LayoutLine| matches!(plain_line(&l.text).trim().as_bytes(), [b'A'..=b'H']) && box_gap(&bx(l), u) <= 20.0;
        lines.iter().filter(letter).count() >= 2
    };
    let near = |r: &[f32; 4], p: &DrawnPart| {
        let q = &p.rect;
        let level = r[3].min(q[3]) - r[1].max(q[1]) >= 0.5 * (r[3] - r[1]).min(q[3] - q[1]);
        let gap = box_gap(r, q);
        // (An empty box under a picture is to write in, unless it hugs it.)
        let blank = p.kind == PartKind::Frame && !printed(q) && q[2] - q[0] >= 40.0;
        // (So are the boxes of a line of text over it, an answer in its own.)
        // ("Not to scale" in a box, with nothing beside it, is the drawing's.)
        let boxed = p.kind == PartKind::Frame && q[3] - q[1] <= 24.0 && q[3] <= r[1] && lines.iter().any(|l| l.y0 < q[3] - 2.0 && l.y1 > q[1] + 2.0 && (l.x0 < q[0] - 2.0 || l.x1 > q[2] + 2.0));
        (gap <= if level { 160.0 } else if blank { 14.0 } else { 80.0 }) && !boxed && open(r, q)
    };
    while let Some((k, i)) = (0..loose.len())
        .flat_map(|k| (0..regions.len()).map(move |i| (k, i)))
        .filter(|&(k, i)| near(&regions[i], loose[k]) && !taken.contains(&regions[i]) && !choice(&both_boxes(regions[i], loose[k].rect)))
        .min_by(|a, b| box_gap(&regions[a.1], &loose[a.0].rect).total_cmp(&box_gap(&regions[b.1], &loose[b.0].rect)))
    {
        regions[i] = both_boxes(regions[i], loose[k].rect);
        let r = regions[i];
        loose.retain(|p| box_gap(&p.rect, &r) > 0.0);
        let mut n = 0;
        regions.retain(|o| {
            n += 1;
            n - 1 == i || !(o[0] >= r[0] - 1.0 && o[1] >= r[1] - 1.0 && o[2] <= r[2] + 1.0 && o[3] <= r[3] + 1.0)
        });
    }
    // (A page of hundreds is a map or a pattern, no drawing in a few pieces.)
    if loose.len() > 300 {
        return;
    }
    let mut sets: Vec<([f32; 4], Vec<&DrawnPart>)> = loose.iter().map(|p| (p.rect, vec![*p])).collect();
    while let Some((a, b)) = (0..sets.len()).flat_map(|a| (a + 1..sets.len()).map(move |b| (a, b))).find(|&(a, b)| sets[b].1.iter().any(|p| near(&sets[a].0, p)) || sets[a].1.iter().any(|p| near(&sets[b].0, p))) {
        let (r, ps) = sets.remove(b);
        sets[a].0 = both_boxes(sets[a].0, r);
        sets[a].1.extend(ps);
    }
    for (r, ps) in sets {
        let labels: Vec<&LayoutLine> = lines.iter().filter(|l| !walls.contains(&bx(l)) && box_gap(&bx(l), &r) <= 1.5 * l.size.max(4.0)).collect();
        // A line numbered at its ends, or a strip of narrow cells.
        let ends = || {
            let values: Vec<f32> = labels.iter().filter(|l| l.y0 >= r[1] - 2.0 || l.y1 <= r[3] + 2.0).flat_map(|l| spaced_entries(pg, l)).filter(|e| scale_value(&e.0).is_some()).map(|e| 0.5 * (e.1 + e.2)).collect();
            [r[0], r[2]].iter().all(|x| values.iter().any(|v| (v - x).abs() <= 9.0))
        };
        let scale = r[2] - r[0] >= 120.0 && r[3] - r[1] <= 18.0 && ends();
        let spoken = || {
            let mut above: Vec<&LayoutLine> = lines.iter().filter(|l| l.y1 <= r[1] + 2.0 && walls.contains(&bx(l))).collect();
            above.sort_by(|a, b| b.baseline.total_cmp(&a.baseline));
            above.iter().take(4).any(|l| SPOKEN_RE.is_match(&plain_line(&l.text)))
        };
        let worded = labels.iter().filter(|l| l.text.chars().any(char::is_alphabetic)).count();
        let drawn = ps.iter().any(|p| p.kind != PartKind::Frame);
        let several = ps.len() >= 2 && drawn && worded >= 1 || drawn && worded >= 2 && r[2] - r[0] >= 60.0 && r[3] - r[1] >= 40.0;
        if scale || several && !choice(&r) && spoken() {
            regions.push(labels.iter().map(|l| bx(l)).fold(r, both_boxes));
        }
    }
}

/// Drawings to choose from, one under another with their letters down the
/// left ("A" to "D" beside the phasors of OCR B Physics Jun 2018 P1 Q5): when
/// a figure holds two or more of them, the next in the column are of the same
/// set, small as they are. The figure's box with them, and their letters.
fn lettered_drawings(all: &[LayoutLine], regions: &[[f32; 4]], parts: &[DrawnPart]) -> Vec<((usize, [f32; 4]), Vec<usize>)> {
    let letter = |l: &LayoutLine| {
        let t = plain_line(&l.text);
        (t.len() == 1).then(|| t.as_bytes()[0]).filter(|c| (b'A'..=b'H').contains(c))
    };
    let mut out = Vec::new();
    for (k, r) in regions.iter().enumerate() {
        let beside = |l: &LayoutLine| l.x1 <= r[0] + 1.0 && r[0] - l.x1 <= 60.0 || l.x0 >= r[0] && l.x1 <= r[0] + 0.2 * (r[2] - r[0]);
        let held: Vec<(usize, u8)> = (0..all.len()).filter_map(|i| Some((i, letter(&all[i])?))).filter(|&(i, _)| beside(&all[i]) && all[i].y1 > r[1] && all[i].y0 < r[3]).collect();
        if held.len() < 2 || held.windows(2).any(|w| w[1].1 != w[0].1 + 1 || (all[w[1].0].x0 - all[w[0].0].x0).abs() > 4.0) {
            continue;
        }
        let (mut last, mut box_, mut letters) = (held[held.len() - 1], *r, held.iter().map(|h| h.0).collect::<Vec<_>>());
        // (Only where nothing but letters stands between one and the next.)
        while let Some(i) = (last.0 + 1..all.len()).find(|&i| all[i].furniture.is_none() && all[i].x0 < r[2] && all[i].x1 > r[0] - 60.0) {
            let l = &all[i];
            if letter(l) != Some(last.1 + 1) || (l.x0 - all[last.0].x0).abs() > 4.0 || l.y0 - box_[3] > 60.0 {
                break;
            }
            let level: Vec<[f32; 4]> = parts.iter().filter(|p| p.kind == PartKind::Drawing).map(|p| p.rect).filter(|p| p[0] >= l.x1 && p[0] <= r[2] && (l.y0 + l.y1) * 0.5 >= p[1] - 3.0 && (l.y0 + l.y1) * 0.5 <= p[3] + 3.0).collect();
            if level.is_empty() {
                break;
            }
            for p in &level {
                box_ = both_boxes(box_, p);
            }
            letters.push(i);
            last = (i, last.1 + 1);
        }
        if letters.len() > held.len() || letters.len() >= 3 {
            let x0 = letters.iter().map(|&i| all[i].x0).fold(box_[0], f32::min);
            let y1 = letters.iter().map(|&i| all[i].y1).fold(box_[3], f32::max);
            out.push(((k, [x0, box_[1], box_[2], y1]), letters));
        }
    }
    out
}

/// Structures drawn atom by atom, letters joined by short strokes: molecules
/// whose bonds run level and upright have no slanting side to show a drawing
/// (Edexcel A Biology AS Jun 2018 Q1's four molecules came out as rows of
/// letters; Edexcel Chemistry Jun 2017 P2 Q8's ethanoyl cation as "CH₃ C O +").
/// Each is the box round its strokes and atoms.
fn drawn_structures(pg: &PageGlyphs) -> Vec<[f32; 4]> {
    type P2 = [f32; 2];
    let bonds: Vec<(P2, P2)> = pg
        .paths
        .iter()
        .flat_map(|p| {
            // (All the bonds of a molecule may be one path: a stroke each,
            // Edexcel Chemistry Jun 2025 P3 Q2.)
            if p.stroked && (3..=80).contains(&p.pts.len()) && sub_paths(&p.pts).all(|s| s.len() == 2) {
                let long = |(a, b): &(P2, P2)| (5.0..=60.0).contains(&(a[0] - b[0]).hypot(a[1] - b[1]));
                return sub_paths(&p.pts).map(|s| (s[0].1, s[1].1)).filter(long).collect::<Vec<_>>();
            }
            let (pw, ph) = (p.x1 - p.x0, p.y1 - p.y0);
            let ends = if p.stroked && p.pts.len() == 2 {
                (p.pts[0].1, p.pts[1].1)
            } else if pw.min(ph) <= 1.5 && p.pts.len() <= 5 {
                if pw >= ph { ([p.x0, 0.5 * (p.y0 + p.y1)], [p.x1, 0.5 * (p.y0 + p.y1)]) } else { ([0.5 * (p.x0 + p.x1), p.y0], [0.5 * (p.x0 + p.x1), p.y1]) }
            } else {
                return Vec::new();
            };
            (5.0..=60.0).contains(&pw.hypot(ph)).then_some(ends).into_iter().collect()
        })
        .collect();
    let atoms: Vec<usize> = (0..pg.glyphs.len()).filter(|&i| pg.glyphs[i].angle == 0.0 && matches!(pg.glyphs[i].ch, 'C' | 'H' | 'O' | 'N' | 'S' | 'P' | 'F' | 'B' | 'I' | 'R' | 'l' | 'r')).collect();
    // The atom a bond's end points at.
    let gap = |p: P2, g: &Glyph| (g.x0 - p[0]).max(p[0] - g.x1).max(0.0).hypot((g.y0 - p[1]).max(p[1] - g.y1).max(0.0));
    let atom_at = |p: P2| atoms.iter().copied().map(|i| (i, gap(p, &pg.glyphs[i]))).filter(|(i, d)| *d <= 0.4 * pg.glyphs[*i].size).min_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0);
    let ends: Vec<(Option<usize>, Option<usize>)> = bonds.iter().map(|b| (atom_at(b.0), atom_at(b.1))).collect();
    let mut left: Vec<usize> = (0..bonds.len()).filter(|&k| matches!(ends[k], (Some(a), Some(b)) if a != b)).collect();
    // An atom and what is written with it: "CH₃", "OH", "O⁻".
    let word = |i: usize| -> [f32; 4] {
        let g = &pg.glyphs[i];
        let mut b = [g.x0, g.y0, g.x1, g.y1];
        loop {
            let next = pg.glyphs.iter().filter(|o| !is_space_char(o.ch) && o.angle == 0.0 && o.cy() >= b[1] - 0.3 * g.size && o.cy() <= b[3] + 0.4 * g.size).find(|o| o.x0 >= b[2] - 1.0 && o.x0 <= b[2] + 0.12 * g.size && o.x1 > b[2] + 0.1 || o.x1 <= b[0] + 1.0 && o.x1 >= b[0] - 0.12 * g.size && o.x0 < b[0] - 0.1);
            match next {
                Some(o) if b[2] - b[0] <= 4.0 * g.size => b = [b[0].min(o.x0), b[1].min(o.y0), b[2].max(o.x1), b[3].max(o.y1)],
                _ => return b,
            }
        }
    };
    let mut out = Vec::new();
    while let Some(first) = left.pop() {
        let mut group = vec![first];
        let mut held: Vec<[f32; 4]> = Vec::new();
        for a in [ends[first].0, ends[first].1].into_iter().flatten() {
            held.push(word(a));
        }
        loop {
            let joins = |k: usize| [ends[k].0, ends[k].1].into_iter().flatten().any(|a| held.iter().any(|h| pg.glyphs[a].cx() >= h[0] && pg.glyphs[a].cx() <= h[2] && pg.glyphs[a].cy() >= h[1] && pg.glyphs[a].cy() <= h[3]));
            let Some(n) = left.iter().position(|&k| joins(k)) else { break };
            let k = left.remove(n);
            group.push(k);
            for a in [ends[k].0, ends[k].1].into_iter().flatten() {
                held.push(word(a));
            }
        }
        // (Level bonds alone are a formula on its line, "CH₂=CH₂".)
        let upright = group.iter().any(|&k| (bonds[k].0[1] - bonds[k].1[1]).abs() > 3.0);
        if group.len() < 2 || !upright {
            continue;
        }
        let mut b = held.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, h| both_boxes(b, h));
        for &k in &group {
            let (p, q) = bonds[k];
            b = [b[0].min(p[0]).min(q[0]), b[1].min(p[1]).min(q[1]), b[2].max(p[0]).max(q[0]), b[3].max(p[1]).max(q[1])];
        }
        // (Its charge stands clear of the atom it belongs to.)
        for g in pg.glyphs.iter().filter(|g| matches!(g.ch, '+' | '−' | '-' | '–') && g.angle == 0.0 && g.cx() > b[0] - 2.0 && g.cx() < b[2] + 0.3 * g.size && g.y0 <= b[3] + 0.5 * g.size && g.y1 >= b[1] - 0.5 * g.size).collect::<Vec<_>>() {
            b = [b[0].min(g.x0), b[1].min(g.y0), b[2].max(g.x1), b[3].max(g.y1)];
        }
        out.push(b);
    }
    out
}

/// A slanting side of any length: an arrowhead's.
fn has_oblique_edge(p: &VPath) -> bool {
    p.pts.windows(2).any(|w| !w[1].0 && (w[0].1[0] - w[1].1[0]).abs() > 1.0 && (w[0].1[1] - w[1].1[1]).abs() > 1.0)
}

/// The gap between two boxes `[x0, y0, x1, y1]`, 0 where they meet.
pub(crate) fn box_gap(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    (a[0] - b[2]).max(b[0] - a[2]).max(a[1] - b[3]).max(b[1] - a[3]).max(0.0)
}

/// Graph paper: one stroked path drawn only in axis-aligned segments (the
/// lines, and the sheet's frame), at least four lines each way on one square
/// lattice. Lines may be missing from the lattice where they are drawn on
/// their own (an axis, the bolder line every centimetre).
fn is_graph_paper(p: &VPath) -> bool {
    if !p.stroked || p.filled {
        return false;
    }
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for w in p.pts.windows(2) {
        let ((_, a), (move_to, b)) = (w[0], w[1]);
        if move_to {
            continue;
        }
        let (dx, dy) = ((b[0] - a[0]).abs(), (b[1] - a[1]).abs());
        if dx < 0.5 && dy > 1.0 {
            xs.push(a[0]);
        } else if dy < 0.5 && dx > 1.0 {
            ys.push(a[1]);
        } else if dx >= 0.5 || dy >= 0.5 {
            return false;
        }
    }
    let lattice = |v: Vec<f32>| -> Option<f32> {
        let v = levels(v);
        if v.len() < 4 {
            return None;
        }
        let gaps: Vec<f32> = v.windows(2).map(|w| w[1] - w[0]).collect();
        let pitch = gaps.iter().copied().fold(f32::MAX, f32::min);
        gaps.iter().all(|g| ((g / pitch) - (g / pitch).round()).abs() < 0.1).then_some(pitch)
    };
    match (lattice(xs), lattice(ys)) {
        (Some(px), Some(py)) => (px - py).abs() <= 0.2 * px.max(py),
        _ => false,
    }
}

/// The separate strokes of a path.
fn separate_strokes(p: &VPath) -> Vec<VPath> {
    let mut out: Vec<VPath> = Vec::new();
    for &(start, q) in &p.pts {
        if start || out.is_empty() {
            out.push(VPath { x0: q[0], x1: q[0], y0: q[1], y1: q[1], pts: Vec::new(), filled: p.filled, stroked: p.stroked });
        }
        if let Some(s) = out.last_mut() {
            s.x0 = s.x0.min(q[0]);
            s.x1 = s.x1.max(q[0]);
            s.y0 = s.y0.min(q[1]);
            s.y1 = s.y1.max(q[1]);
            s.pts.push((start, q));
        }
    }
    out.retain(|s| s.pts.len() >= 2);
    out
}

/// Whether something is plotted between a chart's rules: a bar, a point, a
/// line. Grid lines (whole, or in pieces that make up a whole line), the
/// ticks on its axes and a tint behind it are none.
fn plotted(pg: &PageGlyphs, b: [f32; 4], xs: &[f32], ys: &[f32]) -> bool {
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    // (One path may hold every bar of the chart: each of its strokes counts.)
    let strokes: Vec<VPath> = pg.paths.iter().flat_map(separate_strokes).collect();
    let inside: Vec<&VPath> = strokes.iter().filter(|p| p.x0 >= b[0] - 1.5 && p.x1 <= b[2] + 1.5 && p.y0 >= b[1] - 1.5 && p.y1 <= b[3] + 1.5).collect();
    // How much of the chart's width or height the thin strokes along one
    // line cover together.
    let covered = |p: &VPath, upright: bool| -> f32 {
        let at = if upright { (p.x0 + p.x1) * 0.5 } else { (p.y0 + p.y1) * 0.5 };
        let mut spans: Vec<(f32, f32)> = inside
            .iter()
            .filter(|q| if upright { q.x1 - q.x0 <= 2.5 && ((q.x0 + q.x1) * 0.5 - at).abs() <= 0.8 } else { q.y1 - q.y0 <= 2.5 && ((q.y0 + q.y1) * 0.5 - at).abs() <= 0.8 })
            .map(|q| if upright { (q.y0, q.y1) } else { (q.x0, q.x1) })
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut sum, mut end) = (0.0, f32::MIN);
        for (a, z) in spans {
            sum += (z - a.max(end)).max(0.0);
            end = end.max(z);
        }
        sum
    };
    // (Asked once for each line: graph paper is drawn cell by cell in places.)
    let mut known: std::collections::HashMap<(bool, u32), f32> = std::collections::HashMap::new();
    let mut covered = |p: &VPath, upright: bool| -> f32 {
        let at = if upright { p.x0 + p.x1 } else { p.y0 + p.y1 };
        *known.entry((upright, at.to_bits())).or_insert_with(|| covered(p, upright))
    };
    let mut marks = 0;
    for p in inside.iter() {
        if marks >= 2 {
            break;
        }
        let (pw, ph) = (p.x1 - p.x0, p.y1 - p.y0);
        if pw >= 0.9 * w && ph >= 0.9 * h {
            // (The whole grid as one path, or its frame or tint.)
            continue;
        }
        let edge = p.x0 <= b[0] + 1.0 && pw <= 8.0 || p.y1 >= b[3] - 1.0 && ph <= 8.0 || p.x1 >= b[2] - 1.0 && pw <= 8.0 || p.y0 <= b[1] + 1.0 && ph <= 8.0;
        if pw <= 2.5 || ph <= 2.5 {
            let upright = pw <= ph;
            let (long, whole) = if upright { (ph, h) } else { (pw, w) };
            if long < 1.0 || edge && long <= 8.0 || covered(p, upright) >= 0.85 * whole {
                continue;
            }
            // (A lattice line broken by a label printed on it.)
            let lattice = if upright { xs } else { ys };
            let at = if upright { (p.x0 + p.x1) * 0.5 } else { (p.y0 + p.y1) * 0.5 };
            if covered(p, upright) >= 0.6 * whole && lattice.iter().any(|x| (x - at).abs() <= 1.0) {
                continue;
            }
            marks += 1;
        } else if !edge || pw > 8.0 && ph > 8.0 {
            // A bar, a dot, a cross; a line or a curve.
            let pitch = |v: &[f32]| v.windows(2).map(|w| w[1] - w[0]).fold(f32::MAX, f32::min);
            let shape = p.stroked && xs.len() > 1 && ys.len() > 1 && pw > 1.5 * pitch(xs) && ph > 1.5 * pitch(ys)
                && inside.iter().filter(|q| ((q.x1 - q.x0) - pw).abs() < 1.0 && ((q.y1 - q.y0) - ph).abs() < 1.0).count() < 4;
            marks += if p.filled && pw > 3.0 && ph > 3.0 || shape || has_oblique(p) { 2 } else { 1 };
        }
    }
    marks >= 2
}

/// Whether the bars of a chart stand on the foot of `b`, four or more of one
/// width and not all of one height (or lie along its left edge): a chart
/// whatever is printed on it, such as the value over each bar (Economics
/// Edexcel A Jun 2023 P2 Q2, whose values were taken for a table's).
fn holds_bars(pg: &PageGlyphs, b: [f32; 4]) -> bool {
    let bars: Vec<[f32; 4]> = pg
        .paths
        .iter()
        .filter(|p| p.filled && !has_oblique(p))
        .map(|p| [p.x0, p.y0, p.x1, p.y1])
        .filter(|r| r[2] - r[0] > 3.0 && r[3] - r[1] > 3.0 && r[0] >= b[0] - 1.5 && r[1] >= b[1] - 1.5 && r[2] <= b[2] + 1.5 && r[3] <= b[3] + 1.5)
        .collect();
    // (`base`: the edge they stand on, `far`: the edge that tells their size.)
    let stand = |base: usize, far: usize, side: usize| {
        let across = |r: &[f32; 4]| r[side + 2] - r[side];
        let row: Vec<&[f32; 4]> = bars.iter().filter(|r| (r[base] - b[base]).abs() <= 1.5 && across(r) <= 0.2 * (b[side + 2] - b[side]) && (across(r) - across(bars.iter().find(|r| (r[base] - b[base]).abs() <= 1.5).unwrap_or(r))).abs() <= 1.0).collect();
        let mut sides: Vec<f32> = row.iter().map(|r| r[side]).collect();
        sides.sort_by(f32::total_cmp);
        sides.dedup_by(|a, b| (*a - *b).abs() <= 1.0);
        let (low, high) = row.iter().fold((f32::MAX, f32::MIN), |a, r| (a.0.min(r[far]), a.1.max(r[far])));
        sides.len() >= 4 && high - low > 2.0
    };
    stand(3, 1, 0) || stand(0, 2, 1)
}

/// A chart printed blank but for its scales (a GANTT chart: activities down
/// its first column, week numbers along its last row): everything in the
/// grid stands in its first column or its first or last row, and both are
/// (all but) full.
fn only_scales(grid: &TableGrid, items: &[Item]) -> bool {
    let (nr, nc) = (grid.ys.len() - 1, grid.xs.len() - 1);
    let mut filled = vec![vec![false; nc]; nr];
    for it in items {
        match grid.cell_of(it.cx(), it.cy()) {
            Some((r, c)) => filled[r][c] = true,
            None => return false,
        }
    }
    let labels = (0..nr).filter(|&r| filled[r][0]).count();
    let along = |r: usize| (1..nc).filter(|&c| filled[r][c]).count();
    let scale = if along(0) >= along(nr - 1) { 0 } else { nr - 1 };
    let elsewhere = (0..nr).filter(|&r| r != scale).map(along).sum::<usize>();
    nr >= 5 && nc >= 10 && elsewhere == 0 && labels * 10 >= nr * 8 && along(scale) * 10 >= (nc - 1) * 8
}

/// Two axes drawn as one corner, without arrows, over nothing ("Price" at
/// the head of one and "Quantity" at the end of the other, Edexcel IGCSE
/// Economics Jan 2023): the box they span.
fn blank_corner_axes(pg: &PageGlyphs, regions: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let horizontal = |a: &[f32; 2], b: &[f32; 2]| (a[1] - b[1]).abs() <= 1.0;
    let vertical = |a: &[f32; 2], b: &[f32; 2]| (a[0] - b[0]).abs() <= 1.0;
    let mut boxes: Vec<[f32; 4]> = Vec::new();
    for p in pg.paths.iter().filter(|p| p.stroked && !p.filled) {
        let pts: Vec<[f32; 2]> = p.pts.iter().map(|q| q.1).collect();
        let corner = pts.len() == 3 && !p.pts[1].0 && !p.pts[2].0 && (vertical(&pts[0], &pts[1]) && horizontal(&pts[1], &pts[2]) || horizontal(&pts[0], &pts[1]) && vertical(&pts[1], &pts[2]));
        if corner && (pts[1][0] - p.x0).abs() <= 1.0 && (pts[1][1] - p.y1).abs() <= 1.0 {
            boxes.push([p.x0, p.y0, p.x1, p.y1]);
        }
    }
    let line = |p: &VPath| p.pts.len() == 2 && p.stroked;
    for hz in pg.paths.iter().filter(|p| line(p) && p.y1 - p.y0 <= 2.0) {
        for vt in pg.paths.iter().filter(|p| line(p) && p.x1 - p.x0 <= 2.0) {
            if (hz.x0 - vt.x0).abs() <= 2.5 && (hz.y1 - vt.y1).abs() <= 2.5 {
                boxes.push([vt.x0, vt.y0, hz.x1, hz.y1]);
            }
        }
    }
    boxes.retain(|b| {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        let letter = |f: &dyn Fn(&Glyph) -> bool| pg.glyphs.iter().any(|g| g.ch.is_alphanumeric() && f(g));
        let beside = |g: &Glyph| g.x1 <= b[0] + 1.0 && g.x1 >= b[0] - 40.0 && g.cy() >= b[1] - 15.0 && g.cy() <= b[3];
        let below = |g: &Glyph| g.y0 >= b[3] - 1.0 && g.y0 <= b[3] + 25.0 && g.cx() >= b[0] - 10.0 && g.cx() <= b[2] + 30.0;
        let within = |g: &Glyph| g.cx() > b[0] + 4.0 && g.cx() < b[2] && g.cy() > b[1] && g.cy() < b[3] - 4.0;
        // (A stroke inside, or closing the corner to a box, makes it another
        // drawing. A tick on an axis is short.)
        let drawn = pg.paths.iter().any(|p| {
            let own = p.x0 >= b[0] - 3.0 && p.x1 <= b[2] + 3.0 && p.y0 >= b[1] - 3.0 && p.y1 <= b[3] + 3.0;
            let axis = (p.x0 - b[0]).abs() <= 2.5 && (p.y1 - b[3]).abs() <= 2.5 && (p.x1 - p.x0 <= 2.5 || p.y1 - p.y0 <= 2.5 || p.pts.len() == 3);
            own && !axis && (p.x1 - p.x0).max(p.y1 - p.y0) > 10.0
        });
        let overlaps = |r: &[f32; 4]| r[0] < b[2] && r[2] > b[0] && r[1] < b[3] && r[3] > b[1];
        w >= 100.0 && h >= 80.0 && w <= 0.8 * pg.width && h <= 0.6 * pg.height && letter(&beside) && letter(&below) && !letter(&within) && !drawn && !regions.iter().any(overlaps) && !pg.images.iter().any(overlaps)
    });
    boxes.dedup_by(|a, b| (a[0] - b[0]).abs() <= 2.0 && (a[1] - b[1]).abs() <= 2.0);
    boxes
}

/// A pair of long arrow-tipped axes crossing with nothing drawn between them
/// ("Sketch the graph of …" over empty axes): the box they span.
fn blank_answer_axes(pg: &PageGlyphs, regions: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let line = |p: &VPath| p.pts.len() == 2 && p.stroked;
    let tipped = |p: &VPath, horizontal: bool| {
        pg.paths.iter().any(|a| {
            let (aw, ah) = (a.x1 - a.x0, a.y1 - a.y0);
            aw <= 12.0 && ah <= 12.0 && (aw >= 1.5 || ah >= 1.5) && has_oblique(a)
                && if horizontal { a.y0 <= p.y1 + 1.0 && a.y1 >= p.y0 - 1.0 && ((a.x0 - p.x1).abs() <= 4.0 || (a.x1 - p.x1).abs() <= 4.0) }
                   else { a.x0 <= p.x1 + 1.0 && a.x1 >= p.x0 - 1.0 && ((a.y0 - p.y0).abs() <= 4.0 || (a.y1 - p.y0).abs() <= 4.0) }
        })
    };
    let mut out = Vec::new();
    for hz in pg.paths.iter().filter(|p| line(p) && p.x1 - p.x0 >= 60.0 && p.y1 - p.y0 <= 2.0) {
        for vt in pg.paths.iter().filter(|p| line(p) && p.y1 - p.y0 >= 60.0 && p.x1 - p.x0 <= 2.0) {
            let crosses = vt.x0 >= hz.x0 && vt.x1 <= hz.x1 && hz.y0 >= vt.y0 && hz.y1 <= vt.y1;
            if !crosses || !tipped(hz, true) || !tipped(vt, false) {
                continue;
            }
            let b = [hz.x0, vt.y0, hz.x1, vt.y1];
            // A drawing between the axes makes them a graph, not answer space.
            let drawn = regions.iter().any(|r| r[0] < b[2] && r[2] > b[0] && r[1] < b[3] && r[3] > b[1]);
            if !drawn {
                out.push(b);
            }
        }
    }
    out
}

/// Merge vertically stacked bracket pieces (⎛⎜⎝ …) into one tall delimiter.
fn build_bracket_pieces(pg: &PageGlyphs, items: Vec<Item>) -> Vec<Item> {
    let pieces: Vec<usize> = items_in(&items, |it| matches!(it.node, Node::G(g) if piece_kind(pg.glyphs[g].ch).is_some()));
    if pieces.is_empty() {
        return items;
    }
    let mut order = pieces.clone();
    order.sort_by(|&a, &b| items[a].y0.partial_cmp(&items[b].y0).unwrap_or(std::cmp::Ordering::Equal));
    let mut used = vec![false; items.len()];
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &p in &order {
        if used[p] {
            continue;
        }
        used[p] = true;
        let mut group = vec![p];
        let mut bottom = items[p].y1;
        let cx = items[p].cx();
        let lx = items[p].lx0;
        let kind = |q: usize| match items[q].node {
            Node::G(g) => piece_kind(pg.glyphs[g].ch).map(|k| k.0),
            _ => None,
        };
        let integral = kind(p) == Some('∫');
        let part = |q: usize| match items[q].node {
            Node::G(g) => piece_kind(pg.glyphs[g].ch).map(|k| k.1),
            _ => None,
        };
        let top = items[p].y0;
        loop {
            // Pieces are drawn from one origin; an integral's hooks curve
            // away from its stem, so its pieces' centres differ. A short
            // bracket's bottom may overlap its extension almost entirely.
            let next = order.iter().copied().find(|&q| {
                !used[q]
                    && ((items[q].cx() - cx).abs() <= 2.5 || (items[q].lx0 - lx).abs() <= 0.8)
                    && (kind(q) == Some('∫')) == integral
                    && items[q].y0 <= bottom + 2.5
                    && (items[q].y0 >= bottom - 0.6 * items[q].size || kind(q) == kind(p) && part(q) != Some(0) && items[q].y0 > top)
            });
            match next {
                Some(q) => {
                    used[q] = true;
                    bottom = bottom.max(items[q].y1);
                    group.push(q);
                }
                None => break,
            }
        }
        groups.push(group);
    }
    let mut out_extra: Vec<Item> = Vec::new();
    for group in &groups {
        let members: Vec<Item> = group.iter().map(|&q| items[q].clone()).collect();
        let (x0, x1, y0, y1) = union_box(&members);
        let glyphs: Vec<usize> = members.iter().flat_map(|m| m.glyphs.iter().copied()).collect();
        let size = members.iter().map(|m| m.size).fold(0.0, f32::max);
        out_extra.push(Item { node: Node::G(glyphs[0]), x0, x1, y0, y1, base: (y0 + y1) * 0.5 + 0.3 * size, size, glyphs, force_base: true, lx0: x0, lx1: x1, numeral: false, bracket: false });
    }
    let mut out: Vec<Item> = items.into_iter().enumerate().filter(|(i, _)| !used[*i]).map(|(_, it)| it).collect();
    out.extend(out_extra);
    out
}

/// Tall delimiter character represented by an item (assembled pieces or a
/// single enlarged glyph), if any.
fn delimiter_of(pg: &PageGlyphs, it: &Item, ref_size: f32) -> Option<char> {
    if !matches!(it.node, Node::G(_)) {
        return None;
    }
    if it.glyphs.iter().any(|&g| piece_kind(pg.glyphs[g].ch).is_some_and(|k| k.0 == '∫')) {
        return None;
    }
    if it.glyphs.len() > 1 {
        for &g in &it.glyphs {
            if let Some((k, part)) = piece_kind(pg.glyphs[g].ch) {
                if part != 1 || k != '|' {
                    return Some(k);
                }
            }
        }
        return Some('|');
    }
    let Node::G(g) = it.node else { return None };
    let gl = &pg.glyphs[g];
    if let Some((k, _)) = piece_kind(gl.ch) {
        return Some(k);
    }
    let tall = gl.h() > 1.35 * ref_size.max(1.0) || gl.size > 1.3 * ref_size;
    if tall && matches!(gl.ch, '(' | ')' | '[' | ']' | '{' | '}' | '|' | '‖' | '〈' | '〉' | '⟨' | '⟩') {
        return Some(gl.ch);
    }
    None
}

/// A radical sign drawn as vector paths (no glyph in the text layer): the
/// check-mark stroke plus an overbar running right from its top.
#[derive(Debug, Clone, Copy)]
struct RadicalShape {
    /// Left edge of the sign (tick start).
    x0: f32,
    /// Where the overbar starts (top of the long up-stroke).
    xa: f32,
    /// Right end of the overbar.
    x1: f32,
    /// Overbar y (top).
    y0: f32,
    /// Lowest point of the sign.
    y1: f32,
    /// x of the lowest point.
    xb: f32,
    /// The top of the tick before it: an index stands over it.
    tick: f32,
}

/// Polylines of a page: each path's sub-paths, plus short open strokes
/// chained end-to-end (some producers draw the sign as separate strokes: its
/// tick, then its long stroke and bar, CIE Further Jun 2023 P2 Q7).
fn page_polylines(pg: &PageGlyphs) -> Vec<Vec<[f32; 2]>> {
    let mut lines: Vec<Vec<[f32; 2]>> = pg.paths.iter().flat_map(|p| sub_paths(&p.pts).map(|sub| sub.iter().map(|&(_, q)| q).collect())).collect();
    // Chain short segments whose endpoints meet.
    let close = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() <= 0.6 && (a[1] - b[1]).abs() <= 0.6;
    let end = |sg: &Vec<[f32; 2]>| sg[sg.len() - 1];
    let mut segs: Vec<Vec<[f32; 2]>> = lines.iter().filter(|l| l.len() == 2 || l.len() == 3 && !close(l[0], end(l))).cloned().collect();
    let mut chains: Vec<Vec<[f32; 2]>> = Vec::new();
    while let Some(mut chain) = segs.pop() {
        let mut strokes = 1;
        loop {
            let last = *chain.last().unwrap();
            let first = chain[0];
            if let Some(pos) = segs.iter().position(|sg| close(sg[0], last) || close(end(sg), last)) {
                let mut sg = segs.remove(pos);
                if !close(sg[0], last) {
                    sg.reverse();
                }
                chain.extend(sg.into_iter().skip(1));
                strokes += 1;
                continue;
            }
            if let Some(pos) = segs.iter().position(|sg| close(sg[0], first) || close(end(sg), first)) {
                let mut sg = segs.remove(pos);
                if close(sg[0], first) {
                    sg.reverse();
                }
                sg.pop();
                sg.append(&mut chain);
                chain = sg;
                strokes += 1;
                continue;
            }
            break;
        }
        if chain.len() >= 3 && strokes > 1 {
            chains.push(chain);
        }
    }
    lines.retain(|l| l.len() >= 3);
    lines.extend(chains);
    lines
}

fn radical_shapes(pg: &PageGlyphs) -> Vec<RadicalShape> {
    let mut out: Vec<RadicalShape> = Vec::new();
    for pl in page_polylines(pg) {
        let x0 = pl.iter().map(|q| q[0]).fold(f32::MAX, f32::min);
        let x1 = pl.iter().map(|q| q[0]).fold(f32::MIN, f32::max);
        let y0 = pl.iter().map(|q| q[1]).fold(f32::MAX, f32::min);
        let y1 = pl.iter().map(|q| q[1]).fold(f32::MIN, f32::max);
        let (w, h) = (x1 - x0, y1 - y0);
        if !(4.0..=90.0).contains(&h) || w < 0.4 * h {
            continue;
        }
        // The sign's tick and strokes are oblique; chained table borders are
        // all horizontal or vertical.
        // (A joint between two borders, offset by half a point, is not a
        // slant: it must lean at least ~7° from both axes.)
        let oblique = pl.windows(2).filter(|s| {
            let (dx, dy) = ((s[1][0] - s[0][0]).abs(), (s[1][1] - s[0][1]).abs());
            let len = dx.hypot(dy);
            len >= 1.0 && dx >= 0.12 * len && dy >= 0.12 * len
        }).count();
        if oblique < 2 {
            continue;
        }
        let top: Vec<f32> = pl.iter().filter(|q| q[1] <= y0 + 0.9).map(|q| q[0]).collect();
        if top.is_empty() {
            continue;
        }
        let top_left = top.iter().copied().fold(f32::MAX, f32::min);
        let top_right = top.iter().copied().fold(f32::MIN, f32::max);
        if top_right < x1 - 0.8 || top_right - top_left < 1.5 {
            continue;
        }
        let bottom = pl.iter().copied().max_by(|a, b| a[1].partial_cmp(&b[1]).unwrap_or(std::cmp::Ordering::Equal)).unwrap();
        let xb = bottom[0];
        if xb > top_left + 1.2 || xb < x0 + 0.3 {
            continue;
        }
        // The small tick left of the lowest point, mid-height.
        let tick = pl.iter().filter(|q| q[0] <= xb - 0.8 && q[1] >= y0 + 0.25 * h && q[1] <= y1 - 0.1 * h).map(|q| q[1]).fold(f32::MAX, f32::min);
        if tick == f32::MAX {
            continue;
        }
        let shape = RadicalShape { x0, xa: top_left, x1: top_right, y0, y1, xb, tick };
        // Producers often draw the sign twice (fill + stroke): dedupe.
        if out.iter().any(|o| (o.x0 - shape.x0).abs() < 1.5 && (o.x1 - shape.x1).abs() < 1.5 && (o.y0 - shape.y0).abs() < 1.5) {
            continue;
        }
        out.push(shape);
    }
    out
}

/// A script-size item set flush after another script-size item on its level
/// continues that script run (the "x" of e^{x/9} before a radical): an index
/// stands alone in the radical's crook.
fn continues_script_run(items: &[Item], i: usize) -> bool {
    let o = &items[i];
    items.iter().enumerate().any(|(k, q)| {
        k != i && q.x1 <= o.x0 + 0.5 && o.x0 - q.x1 <= 0.35 * o.size.max(1.0) && q.y0 < o.y1 && q.y1 > o.y0 && q.size <= 1.15 * o.size
    })
}

fn build_vector_radicals(pg: &PageGlyphs, mut items: Vec<Item>, rule_used: &mut [bool], shapes: &[RadicalShape], shape_used: &mut [bool]) -> Vec<Item> {
    loop {
        // Innermost unused shape: no other unused shape inside its radicand.
        let pick = (0..shapes.len()).find(|&k| {
            !shape_used[k] && {
                let a = shapes[k];
                !(0..shapes.len()).any(|j| j != k && !shape_used[j] && shapes[j].x0 >= a.xa - 0.5 && shapes[j].x1 <= a.x1 + 0.5 && shapes[j].y0 > a.y0 + 0.5)
                    && !pg.rules.iter().enumerate().any(|(ri, r)| {
                        !rule_used[ri] && r.x0 >= a.xa - 0.5 && r.x1 <= a.x1 + 0.5 && r.cy() > a.y0 + 1.5 && r.cy() < a.y1 - 0.5
                    })
            }
        });
        let Some(k) = pick else { return items };
        shape_used[k] = true;
        let sh = shapes[k];
        let h = sh.y1 - sh.y0;
        let radicand_idx = items_in(&items, |o| o.cx() > sh.xa - 0.5 && o.cx() < sh.x1 + 0.5 && o.y0 >= sh.y0 - 1.0 && o.y1 <= sh.y1 + 0.35 * o.size.max(1.0));
        if radicand_idx.is_empty() {
            continue;
        }
        // The radicand's text size: brackets stretched under the sign are
        // larger and say nothing of what a script there would be (Edexcel
        // Further Jun 2025 Q4: 20.7 pt brackets, and the "=" before the sign
        // at the text's 12 pt is no index).
        let radicand_items: Vec<Item> = radicand_idx.iter().map(|&i| items[i].clone()).collect();
        let s_rad = main_baseline(&radicand_items).1.max(1.0);
        let index_idx: Vec<usize> = items_in(&items, |o| {
            // The index sits in the crook of the sign: its foot between the
            // overbar and mid-height, never a line above the radical.
            o.size < 0.85 * s_rad
                && o.cx() >= sh.x0 - 0.6 * s_rad
                && o.cx() <= sh.xb
                && o.y1 <= (sh.y0 + 0.6 * h).max(sh.tick + 0.5)
                && o.y1 >= sh.y0 - 0.2 * s_rad
                && o.y0 >= sh.y0 - 1.0 * s_rad
        })
        .into_iter()
        .filter(|i| !radicand_idx.contains(i) && !continues_script_run(&items, *i) && !of_power_before(pg, rule_used, &items[*i], sh.x0))
        .collect();
        // Overbar strokes are part of the sign, never fraction bars/accents.
        for (ri, r) in pg.rules.iter().enumerate() {
            if (r.cy() - sh.y0).abs() <= 1.2 && r.x0 >= sh.x0 - 1.5 && r.x1 <= sh.x1 + 1.5 {
                rule_used[ri] = true;
            }
        }
        let mut all = radicand_idx.clone();
        all.extend(index_idx.iter().copied());
        all.sort();
        all.dedup();
        let (taken, rest) = take_items(items, &all);
        let radicand = select(&all, &taken, &radicand_idx);
        let index = select(&all, &taken, &index_idx);
        let (base, size) = main_baseline(&radicand);
        let body = parse_box(pg, build_delimited(pg, radicand)).0;
        let idx_nodes = if index.is_empty() { None } else { Some(parse_box(pg, index).0) };
        let mut members = taken;
        members.push(box_item(sh.x0, sh.x1, sh.y0, sh.y1, size));
        items = rest;
        items.push(composite(Node::Sqrt(idx_nodes, body), &members, base, size, false));
    }
}

/// Part of a fraction set as a power just before a root starting at `x`
/// ("x^{1/2}√(a − x)", Edexcel Jun 2024 Q13), and so no index of it: a bar
/// that ends before the sign runs under or over it.
fn of_power_before(pg: &PageGlyphs, rule_used: &[bool], it: &Item, x: f32) -> bool {
    pg.rules.iter().enumerate().any(|(ri, r)| !rule_used[ri] && r.x1 <= x + 0.5 && r.w() <= 4.0 * it.size && it.cx() >= r.x0 - 0.5 && it.cx() <= r.x1 + 0.5 && (r.cy() - it.y1).abs().min((r.cy() - it.y0).abs()) <= 0.4 * it.size)
}

/// What a tall sign without a bar roots when a bracket as tall follows it
/// ("√(ag/2)", Edexcel M3 Jan 2013 Q6): the bracket, up to its partner.
fn bracket_after(pg: &PageGlyphs, items: &[Item], sq: &Item) -> Option<Vec<usize>> {
    let tall = |o: &Item, open: bool| {
        delimiter_of(pg, o, 0.5 * (o.y1 - o.y0)).is_some_and(|c| if open { is_open_delim(c) } else { matches!(c, ')' | ']' | '}') }) && (o.y1.min(sq.y1) - o.y0.max(sq.y0)) >= 0.75 * (sq.y1 - sq.y0).max(o.y1 - o.y0)
    };
    let open = items.iter().position(|o| (-1.0..=0.4 * sq.size).contains(&(o.x0 - sq.x1)) && tall(o, true))?;
    let close = (0..items.len()).filter(|&k| items[k].x0 >= items[open].x1 && tall(&items[k], false)).min_by(|&a, &b| items[a].x0.total_cmp(&items[b].x0))?;
    if (0..items.len()).any(|k| k != open && items[k].x0 >= items[open].x1 && items[k].x1 <= items[close].x0 && tall(&items[k], true)) {
        return None;
    }
    let (y0, y1) = (items[open].y0.min(items[close].y0), items[open].y1.max(items[close].y1));
    Some(items_in(items, |o| o.x0 >= items[open].x0 - 0.1 && o.x1 <= items[close].x1 + 0.1 && o.cy() >= y0 && o.cy() <= y1 && o.glyphs != sq.glyphs))
}

/// Radical sign followed by an overbar (rule or extender glyphs): the
/// radicand is everything under the bar.
fn build_radicals(pg: &PageGlyphs, mut items: Vec<Item>, rule_used: &mut [bool]) -> Vec<Item> {
    loop {
        // (sqrt item, rule, bar right end or NaN for a bare sign)
        let mut found: Option<(usize, Option<usize>, f32)> = None;
        for (si, it) in items.iter().enumerate() {
            let Node::G(g) = it.node else { continue };
            if pg.glyphs[g].ch != '√' || it.glyphs.len() != 1 {
                continue;
            }
            let top = it.y0;
            let rule = pg.rules.iter().enumerate().find(|(ri, r)| {
                !rule_used[*ri] && r.x0 >= it.x0 + 0.2 * (it.x1 - it.x0) - 1.0 && r.x0 <= it.x1 + 1.5 && (r.cy() - top).abs() <= 2.0 && r.w() >= 2.0
            });
            if let Some((ri, r)) = rule {
                // Innermost: no unused bar under this one. (A bar set in glyph
                // pieces can end short of a fraction's under it by more than
                // half a point: 0.64 pt in AQA Jun 2021 Q7.)
                let slack = (0.1 * it.size).max(0.5);
                let inner_bar = pg.rules.iter().enumerate().any(|(rj, q)| {
                    rj != ri && !rule_used[rj] && q.x0 >= r.x0 - slack && q.x1 <= r.x1 + slack && q.y0 > r.y1 && q.y1 < it.y1
                });
                if inner_bar {
                    continue;
                }
                found = Some((si, Some(ri), r.x1));
                break;
            }
            let ext_right = items
                .iter()
                .filter(|o| matches!(o.node, Node::G(h) if pg.glyphs[h].ch == '\u{203E}') && (o.y0 - top).abs() <= 2.5 && o.x0 >= it.x1 - 1.5)
                .map(|e| e.x1)
                .fold(f32::MIN, f32::max);
            if ext_right > f32::MIN {
                found = Some((si, None, ext_right));
                break;
            }
            // (The fraction in a bracket it roots is built first.)
            if let Some(held) = bracket_after(pg, &items, it) {
                let (x0, x1) = held.iter().fold((f32::MAX, f32::MIN), |e, &k| (e.0.min(items[k].x0), e.1.max(items[k].x1)));
                if pg.rules.iter().enumerate().any(|(ri, r)| !rule_used[ri] && r.x0 >= x0 && r.x1 <= x1 && r.cy() > it.y0 && r.cy() < it.y1) {
                    continue;
                }
            }
            found = Some((si, None, f32::NAN));
            break;
        }
        let Some((si, rule, right)) = found else { return items };
        let mut sq = items[si].clone();
        let rooted = if right.is_nan() { bracket_after(pg, &items, &sq) } else { None };
        // (A sign drawn to the height of a bracket is of the type inside it.)
        let size = match &rooted {
            Some(held) => held.iter().map(|&k| items[k].size).fold(0.0, f32::max),
            None => sq.size,
        };
        // (A sign that hangs from the point it is set at stands on the
        // baseline of what it roots.)
        if sq.y0 >= sq.base - 0.1 * (sq.y1 - sq.y0) {
            let next = items.iter().filter(|o| o.glyphs != sq.glyphs && o.x0 >= sq.x1 - 1.0 && o.x0 - sq.x1 < 0.6 * size && o.y0 < sq.y1 && o.y1 > sq.y0).min_by(|a, b| a.x0.total_cmp(&b.x0));
            if let Some(base) = next.map(|o| o.base) {
                sq.base = base;
            }
        }
        let radicand_idx: Vec<usize> = if let Some(held) = rooted {
            held
        } else if right.is_nan() {
            let mut ordered = items_in(&items, |o| {
                o.x0 >= sq.x1 - 1.0 && (o.base - sq.base).abs() < 0.35 * size.max(o.size) && o.x0 - sq.x1 < 0.6 * size && o.glyphs != sq.glyphs
            });
            // A sign printed without a bar before a bracket ("√(125)") roots
            // the whole bracketed group: its members run past the sign.
            let opens_group = |k: usize| matches!(items[k].node, Node::G(h) if matches!(pg.glyphs[h].ch, '(' | '['));
            ordered.sort_by(|&a, &b| items[a].x0.partial_cmp(&items[b].x0).unwrap_or(std::cmp::Ordering::Equal));
            if ordered.first().is_some_and(|&k| opens_group(k)) {
                ordered = items_in(&items, |o| o.x0 >= sq.x1 - 1.0 && (o.base - sq.base).abs() < 0.35 * size.max(o.size) && o.glyphs != sq.glyphs);
                ordered.sort_by(|&a, &b| items[a].x0.partial_cmp(&items[b].x0).unwrap_or(std::cmp::Ordering::Equal));
            }
            let mut take: Vec<usize> = Vec::new();
            let mut last = sq.x1;
            let mut depth = 0i32;
            let group = ordered.first().is_some_and(|&k| opens_group(k));
            for (n, k) in ordered.into_iter().enumerate() {
                let o = &items[k];
                // (Scripts inside a group fill its gaps: "√(2^(x_n))".)
                let filled = group && n > 0 && items.iter().any(|q| q.x0 >= last - 0.5 && q.x1 <= o.x0 + 0.5 && q.y0 < sq.y1 && q.y1 > sq.y0);
                if o.x0 - last > 0.25 * size && !(filled && o.x0 - last <= 3.0 * size) {
                    break;
                }
                let ch = match o.node {
                    Node::G(h) => Some(pg.glyphs[h].ch),
                    _ => None,
                };
                if n == 0 && opens_group(k) || depth > 0 {
                    match ch {
                        Some('(' | '[') => depth += 1,
                        Some(')' | ']') => depth -= 1,
                        _ => {}
                    }
                    last = o.x1;
                    take.push(k);
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                let alnum = ch.map(|c| c.is_alphanumeric() || c == '.').unwrap_or(true);
                if !alnum {
                    break;
                }
                last = o.x1;
                take.push(k);
            }
            // (An unclosed group is not a radicand.)
            if depth != 0 {
                take.clear();
            }
            if group && !take.is_empty() {
                let held: Vec<Item> = take.iter().map(|&k| items[k].clone()).collect();
                let (x0, x1, y0, y1) = union_box(&held);
                take = items_in(&items, |o| o.x0 >= x0 - 0.5 && o.x1 <= x1 + 0.5 && o.cy() >= y0 - 0.2 * size && o.cy() <= y1 + 0.2 * size && o.glyphs != sq.glyphs);
            }
            take
        } else {
            let bar_y = match rule {
                Some(ri) => pg.rules[ri].y1,
                None => sq.y0,
            };
            items_in(&items, |o| {
                o.cx() > sq.x1 - 0.5
                    && o.cx() < right + 0.5
                    && o.y0 >= bar_y - 1.0
                    && o.y1 <= sq.y1 + 0.35 * size
                    && o.glyphs != sq.glyphs
                    && !matches!(o.node, Node::G(h) if pg.glyphs[h].ch == '\u{203E}')
            })
        };
        let ext_idx: Vec<usize> = items_in(&items, |o| {
            matches!(o.node, Node::G(h) if pg.glyphs[h].ch == '\u{203E}') && (o.y0 - sq.y0).abs() <= 2.5 && o.x0 >= sq.x1 - 1.5 && (right.is_nan() || o.x1 <= right + 0.5)
        });
        let index_idx: Vec<usize> = items_in(&items, |o| {
            o.size < 0.85 * size
                && o.cx() >= sq.x0 - 0.6 * size
                && o.cx() <= sq.x0 + 0.55 * (sq.x1 - sq.x0)
                && o.y1 <= sq.cy() + 0.5
                && o.y1 >= sq.y0 - 0.2 * size
                && o.y0 >= sq.y0 - 1.0 * size
                && o.glyphs != sq.glyphs
        })
        .into_iter()
        .filter(|k| !radicand_idx.contains(k) && !continues_script_run(&items, *k) && !of_power_before(pg, rule_used, &items[*k], sq.x0))
        .collect();
        let mut all: Vec<usize> = vec![si];
        all.extend(radicand_idx.iter().copied());
        all.extend(ext_idx.iter().copied());
        all.extend(index_idx.iter().copied());
        all.sort();
        all.dedup();
        let (taken, rest) = take_items(items, &all);
        let radicand = select(&all, &taken, &radicand_idx);
        let index = select(&all, &taken, &index_idx);
        let mut members = taken;
        if let Some(ri) = rule {
            rule_used[ri] = true;
            members.push(bar_item(&pg.rules[ri], size));
        }
        let base = if radicand.is_empty() { sq.base } else { main_baseline(&radicand).0 };
        let body = parse_box(pg, build_delimited(pg, radicand)).0;
        let idx_nodes = if index.is_empty() { None } else { Some(parse_box(pg, index).0) };
        items = rest;
        items.push(composite(Node::Sqrt(idx_nodes, body), &members, base, size, false));
    }
}

/// The bar of a mean inside a fraction or a root ("Σ(x − x̄)²" over "n − 1"):
/// a rule as wide as the one letter under it, with nothing on it. Read before
/// the bars around it, which take it for a fraction's of their own.
fn build_inner_means(pg: &PageGlyphs, mut items: Vec<Item>, rule_used: &mut [bool], shapes: &[RadicalShape]) -> Vec<Item> {
    for ri in 0..pg.rules.len() {
        let r = pg.rules[ri];
        if rule_used[ri] || r.w() < 2.0 || r.w() > 14.0 {
            continue;
        }
        let under: Vec<usize> = items_in(&items, |o| o.cx() >= r.x0 - 0.5 && o.cx() <= r.x1 + 0.5 && o.y0 >= r.y1 - 0.8 && o.y0 <= r.y1 + 0.45 * o.size);
        let [k] = under[..] else { continue };
        let letter = &items[k];
        let (s, w) = (letter.size.max(4.0), letter.x1 - letter.x0);
        if !matches!(letter.node, Node::G(g) if pg.glyphs[g].ch.is_alphabetic()) || r.w() > 1.3 * w + 1.0 || r.w() < 0.5 * w {
            continue;
        }
        let topped = items.iter().any(|o| o.cx() >= r.x0 - 0.5 && o.cx() <= r.x1 + 0.5 && o.y1 <= r.y0 + 0.8 && o.y1 >= r.y0 - 0.6 * s);
        let roots = items.iter().any(|o| matches!(o.node, Node::G(g) if pg.glyphs[g].ch == '√') && (o.x1 - r.x0).abs() <= 0.3 * s && (o.y0 - r.cy()).abs() <= 2.5) || shapes.iter().any(|h| (h.y0 - r.cy()).abs() <= 1.5 && r.x0 >= h.x0 - 1.5 && r.x1 <= h.x1 + 1.5);
        let wider = |x0: f32, x1: f32, y: f32| x0 <= r.x0 + 0.5 && x1 >= r.x1 - 0.5 && x1 - x0 >= 1.5 * r.w() && (y - r.cy()).abs() <= 3.0 * s;
        let within = pg.rules.iter().enumerate().any(|(rj, q)| rj != ri && !rule_used[rj] && q.w() <= 0.6 * pg.width && wider(q.x0, q.x1, q.cy())) || shapes.iter().any(|h| wider(h.x0, h.x1, h.y0));
        if topped || roots || !within {
            continue;
        }
        rule_used[ri] = true;
        let (taken, rest) = take_items(items, &[k]);
        let (base, size) = main_baseline(&taken);
        let node = Node::Accent(AccentKind::Bar, parse_box(pg, taken.clone()).0);
        items = rest;
        let mut members = taken;
        members.push(bar_item(&r, size));
        items.push(composite(node, &members, base, size, false));
    }
    items
}

/// Fraction bars: a thin rule with a compact group directly above AND below.
fn build_fractions(pg: &PageGlyphs, mut items: Vec<Item>, rule_used: &mut [bool]) -> Vec<Item> {
    let leaders = leader_dots(pg);
    let leader = |o: &Item| matches!(o.node, Node::G(g) if leaders.contains(&g));
    loop {
        let mut made = false;
        for ri in 0..pg.rules.len() {
            if rule_used[ri] {
                continue;
            }
            let r = pg.rules[ri];
            if r.w() > 0.6 * pg.width {
                continue;
            }
            let span = |o: &Item| o.cx() >= r.x0 - 1.0 && o.cx() <= r.x1 + 1.0;
            let near: Vec<f32> = items
                .iter()
                .filter(|o| span(o) && ((o.y1 - r.y0).abs() < 14.0 || (o.y0 - r.y1).abs() < 14.0))
                .map(|o| o.size)
                .collect();
            if near.is_empty() {
                continue;
            }
            let s = median(near).max(4.0);
            if r.w() > 25.0 * s {
                continue;
            }
            let above = items_in(&items, |o| span(o) && o.y1 <= r.y0 + 1.0 && o.y1 >= r.y0 - 1.15 * s && !leader(o));
            let below = items_in(&items, |o| span(o) && o.y0 >= r.y1 - 1.0 && o.y0 <= r.y1 + 1.15 * s && !leader(o));
            // A tall part (brackets, a radical) lifts some of its glyphs out
            // of the band next to the bar: a superscript inside the part's
            // own extent still belongs to it.
            let grow = |mut set: Vec<usize>, upper: bool| -> Vec<usize> {
                loop {
                    let ext = set.iter().fold((f32::MAX, f32::MIN), |e, &k| (e.0.min(items[k].y0), e.1.max(items[k].y1)));
                    let more: Vec<usize> = items_in(&items, |o| {
                        span(o)
                            && (if upper { o.y1 <= r.y0 + 1.0 } else { o.y0 >= r.y1 - 1.0 })
                            && o.y1 >= ext.0 - 0.5
                            && o.y0 <= ext.1 + 0.5
                            && !leader(o)
                    })
                    .into_iter()
                    .filter(|k| !set.contains(k))
                    .collect();
                    if more.is_empty() {
                        return set;
                    }
                    set.extend(more);
                }
            };
            let above = if above.is_empty() { above } else { grow(above, true) };
            let below = if below.is_empty() { below } else { grow(below, false) };
            // A part never holds a word of the line above or below it
            // ("portion" over cos θ = 4/5, "constants" under dy/dx).
            let above = without_text_lines(pg, &items, above);
            let below = without_text_lines(pg, &items, below);
            // Nor a value of the row over or under its own: the "0" set close
            // over "(x + 2)/5" in a piecewise function (WJEC Further Jun 2024
            // Unit 2 Q2). A whole-size character clear of the row beside the
            // bar is on another, unless brackets hold them both.
            let own_row = |set: Vec<usize>, upper: bool| -> Vec<usize> {
                // (Of the part's own size: powers beside the bar are none.)
                let s = set.iter().map(|&k| items[k].size).fold(s, f32::max);
                let hugs = |k: usize| items[k].size >= 0.9 * s && if upper { r.y0 - items[k].y1 } else { items[k].y0 - r.y1 } <= 0.45 * s;
                let mut row: Vec<usize> = set.iter().copied().filter(|&k| hugs(k)).collect();
                if row.is_empty() || set.iter().any(|&k| items[k].y1 - items[k].y0 > 1.5 * s) {
                    return set;
                }
                let base = main_baseline(&row.iter().map(|&k| items[k].clone()).collect::<Vec<_>>()).0;
                loop {
                    let ext = row.iter().fold((f32::MAX, f32::MIN), |e, &k| (e.0.min(items[k].y0), e.1.max(items[k].y1)));
                    let more: Vec<usize> = set.iter().copied().filter(|k| !row.contains(k) && items[*k].y1 >= ext.0 - 0.3 && items[*k].y0 <= ext.1 + 0.3).collect();
                    if more.is_empty() {
                        break;
                    }
                    row.extend(more);
                }
                let apart = |k: usize| matches!(items[k].node, Node::G(g) if pg.glyphs[g].ch.is_alphanumeric()) && items[k].size >= 0.9 * s && (items[k].base - base).abs() >= 0.6 * s;
                set.into_iter().filter(|k| row.contains(k) || !apart(*k)).collect()
            };
            // The bracket that ends a part may stand past the bar's own end
            // ("(dm³)" over a bar as wide as the words before its bracket).
            let closed = |mut set: Vec<usize>| -> Vec<usize> {
                let is = |k: usize, of: &[char]| matches!(items[k].node, Node::G(g) if of.contains(&pg.glyphs[g].ch));
                let open: Vec<usize> = set.iter().copied().filter(|&k| is(k, &['(', '['])).collect();
                if let Some(&last) = open.last().filter(|_| open.len() > set.iter().filter(|&&k| is(k, &[')', ']'])).count()) {
                    let end = set.iter().map(|&k| items[k].x1).fold(f32::MIN, f32::max);
                    set.extend((0..items.len()).find(|&k| !set.contains(&k) && is(k, &[')', ']']) && same_line(items[last].base, items[last].size, &items[k]) && (items[k].x0 - end).abs() <= 0.25 * s));
                }
                set
            };
            let (above, below) = (closed(own_row(above, true)), closed(own_row(below, false)));
            if above.is_empty() || below.is_empty() {
                continue;
            }
            // A fraction's numerator stands clear of its bar and its
            // denominator hugs it; text resting on a rule with the next line
            // of text below is underlined text ("Zoo(ZooName, …)").
            // (The numerator's own baseline, not a subscript's: r₁ − r₂.)
            let num_items: Vec<Item> = above.iter().map(|&k| items[k].clone()).collect();
            let num_base = main_baseline(&num_items).0;
            let den_top = below.iter().map(|&k| items[k].y0).fold(f32::MAX, f32::min);
            let resting = r.cy() - num_base < 0.15 * s;
            let next_line_below = den_top - r.y1 > 0.45 * s;
            // (Or the line below goes on past the rule: "R accel yeah I did …"
            // underlined over a line of the same speech.)
            let den_items: Vec<Item> = below.iter().map(|&k| items[k].clone()).collect();
            let goes_on = || {
                let den_base = main_baseline(&den_items).0;
                let (x0, x1, ..) = union_box(&den_items);
                let letters = den_items.iter().flat_map(|o| o.glyphs.iter()).filter(|&&g| pg.glyphs[g].ch.is_alphabetic()).count();
                letters >= 8 && items.iter().enumerate().any(|(k, o)| !below.contains(&k) && (o.base - den_base).abs() <= 0.12 * s && (o.x0 >= x1 - 1.0 && o.x0 - x1 <= 0.6 * s || o.x1 <= x0 + 1.0 && x0 - o.x1 <= 0.6 * s))
            };
            // (Figures over figures can stand well clear of it on both sides.)
            let clear = if r.cy() - num_base >= 0.3 * s { 0.85 } else { 0.7 };
            if resting && (next_line_below || goes_on()) || den_top - r.y1 > clear * s {
                continue;
            }
            // A numerator stands clear of other text on its baseline: letters
            // touching it there make it part of a word on the line above
            // (the "c" of "decays" over the bar of an antineutrino's v̄).
            // Each row passed alone above; this tests the rows together, on
            // the numerator's main baseline and its outer edges.
            if inside_word(pg, &items, &above) {
                continue;
            }
            let a_items: Vec<Item> = above.iter().map(|&k| items[k].clone()).collect();
            let b_items: Vec<Item> = below.iter().map(|&k| items[k].clone()).collect();
            let a_box = union_box(&a_items);
            let b_box = union_box(&b_items);
            // Innermost: no other unused bar inside either part's region.
            let inner = pg.rules.iter().enumerate().any(|(rj, q)| {
                rj != ri
                    && !rule_used[rj]
                    && q.w() >= 2.0
                    && q.x0 >= r.x0 - 1.0
                    && q.x1 <= r.x1 + 1.0
                    && ((q.cy() > a_box.2 && q.cy() < r.y0) || (q.cy() > r.y1 && q.cy() < b_box.3))
            });
            if inner {
                continue;
            }
            // A real fraction's parts fill the bar and have no column-sized
            // internal gaps (table rules fail this).
            let fill = (a_box.1 - a_box.0).max(b_box.1 - b_box.0);
            if fill < 0.4 * r.w() {
                continue;
            }
            let compact = |v: &[Item]| {
                let mut xs: Vec<(f32, f32)> = v.iter().map(|o| (o.x0, o.x1)).collect();
                xs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                let mut right = f32::MIN;
                for (x0, x1) in xs {
                    if right > f32::MIN && x0 - right > 2.0 * s {
                        return false;
                    }
                    right = right.max(x1);
                }
                true
            };
            if !compact(&a_items) || !compact(&b_items) {
                continue;
            }
            let mut all: Vec<usize> = above.iter().chain(below.iter()).copied().collect();
            all.sort();
            all.dedup();
            let (taken, rest) = take_items(items, &all);
            let num = select(&all, &taken, &above);
            let den = select(&all, &taken, &below);
            rule_used[ri] = true;
            let fsize = num.iter().chain(den.iter()).map(|o| o.size).fold(0.0, f32::max);
            // Brackets inside a part ("[ln(x+1) - 2 ln x]" over x^4) pair
            // within that part: the page-level pass runs after fractions.
            let node = Node::Frac(parse_box(pg, build_delimited(pg, num)).0, parse_box(pg, build_delimited(pg, den)).0);
            let mut members = taken;
            members.push(bar_item(&r, fsize));
            // The math axis sits ~0.27 em above the baseline.
            let base = r.cy() + 0.27 * fsize;
            items = rest;
            items.push(composite(node, &members, base, fsize, false));
            made = true;
            break;
        }
        if !made {
            return items;
        }
    }
}

/// Accent glyphs/rules directly above a glyph group: bars, hats, dots, arrows.
fn build_accents(pg: &PageGlyphs, mut items: Vec<Item>, rule_used: &mut [bool]) -> Vec<Item> {
    // A vector arrow typed as dashes ending in an arrowhead ("−−→") over the
    // letters it names (OA with an arrow above) is an over-arrow accent.
    loop {
        let is = |it: &Item, f: &dyn Fn(char) -> bool| matches!(it.node, Node::G(g) if f(pg.glyphs[g].ch));
        let mut found: Option<(Vec<usize>, Vec<usize>)> = None;
        for (ai, a) in items.iter().enumerate() {
            if !is(a, &|c| c == '→') {
                continue;
            }
            // The dashes leading into the arrowhead, touching it on its line.
            let mut shaft = vec![ai];
            let mut left = a.x0;
            loop {
                let next = items.iter().enumerate().find(|(k, o)| {
                    !shaft.contains(k) && is(o, &|c| matches!(c, '−' | '-' | '–')) && (o.base - a.base).abs() < 0.5 && o.x1 >= left - 0.8 && o.x0 < a.x0
                });
                match next {
                    Some((k, o)) => {
                        left = left.min(o.x0);
                        shaft.push(k);
                    }
                    None => break,
                }
            }
            if shaft.len() < 2 {
                continue;
            }
            let (x0, x1, y1) = (left, a.x1, shaft.iter().map(|&k| items[k].y1).fold(f32::MIN, f32::max));
            let body: Vec<usize> = items_in(&items, |b| b.cx() >= x0 - 1.5 && b.cx() <= x1 + 1.5 && b.y0 >= y1 - 1.5 && b.y0 <= y1 + 0.45 * b.size && !shaft.iter().any(|&k| items[k].glyphs == b.glyphs));
            if !body.is_empty() {
                found = Some((shaft, body));
                break;
            }
        }
        let Some((shaft, body_idx)) = found else { break };
        let mut all: Vec<usize> = shaft.iter().chain(body_idx.iter()).copied().collect();
        all.sort();
        all.dedup();
        let (taken, rest) = take_items(items, &all);
        let body = select(&all, &taken, &body_idx);
        let (base, size) = main_baseline(&body);
        items = rest;
        items.push(composite(Node::Accent(AccentKind::OverArrow, parse_box(pg, body).0), &taken, base, size, false));
    }
    loop {
        let mut hit: Option<(usize, AccentKind)> = None;
        for (ai, a) in items.iter().enumerate() {
            let Node::G(g) = a.node else { continue };
            if a.glyphs.len() != 1 {
                continue;
            }
            let kind = match pg.glyphs[g].ch {
                '¯' | 'ˉ' => AccentKind::Bar,
                'ˆ' | '\u{0302}' => AccentKind::Hat,
                '˜' | '\u{0303}' => AccentKind::Tilde,
                '˙' | '\u{0307}' => AccentKind::Dot,
                // A recurring-decimal dot set as a tiny bullet over a digit
                // (checked below: raised over its base, never on a line).
                '•' | '∙' | '●' if a.y1 - a.y0 <= 0.3 * a.size.max(4.0) || a.y1 - a.y0 <= 2.5 => AccentKind::Dot,
                '¨' | '\u{0308}' => AccentKind::DDot,
                '→' | '⃗' => AccentKind::Vec,
                '^' | '~' => {
                    if a.y1 - a.y0 > 0.35 * a.size {
                        continue;
                    }
                    if pg.glyphs[g].ch == '^' { AccentKind::Hat } else { AccentKind::Tilde }
                }
                _ => continue,
            };
            let has_base = items.iter().enumerate().any(|(bi, b)| {
                bi != ai && b.cx() >= a.x0 - 1.5 && b.cx() <= a.x1 + 1.5 && b.y0 >= a.y1 - 1.5 && b.y0 <= a.y1 + 0.45 * b.size
            });
            // An arrow (or a list bullet) on its own baseline is an
            // operator (or punctuation), not an accent.
            let on_line = items.iter().enumerate().any(|(bi, b)| bi != ai && (b.base - a.base).abs() < 0.2 * b.size && hgap(a, b) < 0.8 * b.size && b.size >= a.size * 0.9);
            let bullet = matches!(pg.glyphs[g].ch, '•' | '∙' | '●');
            if has_base && !((kind == AccentKind::Vec || bullet) && on_line) {
                hit = Some((ai, kind));
                break;
            }
        }
        let Some((ai, kind)) = hit else { break };
        let acc = items[ai].clone();
        let body_idx = items_in(&items, |b| {
            b.cx() >= acc.x0 - 1.5 && b.cx() <= acc.x1 + 1.5 && b.y0 >= acc.y1 - 1.5 && b.y0 <= acc.y1 + 0.5 * b.size && b.glyphs != acc.glyphs
        });
        let mut all = body_idx.clone();
        all.push(ai);
        all.sort();
        all.dedup();
        let (taken, rest) = take_items(items, &all);
        let body = select(&all, &taken, &body_idx);
        let kind = match kind {
            AccentKind::Vec if body.len() > 1 => AccentKind::OverArrow,
            AccentKind::Bar if body.len() > 1 => AccentKind::Overline,
            k => k,
        };
        let (base, size) = main_baseline(&body);
        items = rest;
        items.push(composite(Node::Accent(kind, parse_box(pg, body).0), &taken, base, size, false));
    }
    // Rules hugging a glyph group from above, with nothing directly above.
    // Innermost (lowest) first, so a stretched overline over already-barred
    // letters (Boolean negation of a product) wraps the inner accents.
    let mut order: Vec<usize> = (0..pg.rules.len()).collect();
    order.sort_by(|&a, &b| pg.rules[b].cy().partial_cmp(&pg.rules[a].cy()).unwrap_or(std::cmp::Ordering::Equal));
    for ri in order {
        if rule_used[ri] {
            continue;
        }
        let r = pg.rules[ri];
        let span = |o: &Item| o.cx() >= r.x0 - 0.5 && o.cx() <= r.x1 + 0.5;
        let touching = items_in(&items, |o| span(o) && o.y0 >= r.y1 - 0.8 && o.y0 <= r.y1 + 0.45 * o.size && o.x0 >= r.x0 - 2.0 && o.x1 <= r.x1 + 2.0);
        let above = items_in(&items, |o| span(o) && o.y1 <= r.y0 + 0.8 && o.y1 >= r.y0 - 0.6 * o.size);
        // (Letters of a word on the line above do not count.)
        if touching.is_empty() || !above.is_empty() && !inside_word(pg, &items, &above) {
            continue;
        }
        // Everything under the bar reaching into the touching items' band
        // belongs to the decorated group: an operator between two barred
        // letters, or the letter under a bar set high to clear its square
        // (the mean square c̄² in WJEC Physics Jun 2022: only the 2 touches).
        let band_top = touching.iter().map(|&k| items[k].y0).fold(f32::MAX, f32::min);
        let band_bot = touching.iter().map(|&k| items[k].y1).fold(f32::MIN, f32::max);
        let below = items_in(&items, |o| span(o) && o.y0 <= band_bot + 0.5 && o.y1 >= band_top - 0.5 && o.x0 >= r.x0 - 2.0 && o.x1 <= r.x1 + 2.0);
        let parts: Vec<Item> = below.iter().map(|&k| items[k].clone()).collect();
        let (bx0, bx1, _, _) = union_box(&parts);
        let s = parts.iter().map(|p| p.size).fold(0.0, f32::max);
        if r.w() > (bx1 - bx0) + 1.2 * s || r.w() < 0.5 * (bx1 - bx0) || r.w() > 8.0 * s {
            continue;
        }
        rule_used[ri] = true;
        let (taken, rest) = take_items(items, &below);
        let kind = if taken.len() == 1 && taken[0].glyphs.len() == 1 { AccentKind::Bar } else { AccentKind::Overline };
        let (base, size) = main_baseline(&taken);
        let node = Node::Accent(kind, parse_box(pg, taken.clone()).0);
        items = rest;
        let mut members = taken;
        members.push(bar_item(&r, size));
        items.push(composite(node, &members, base, size, false));
    }
    // Rules a word rests on, with nothing directly below: underlined text.
    for ri in 0..pg.rules.len() {
        if rule_used[ri] {
            continue;
        }
        let r = pg.rules[ri];
        let span = |o: &Item| o.cx() >= r.x0 - 0.5 && o.cx() <= r.x1 + 0.5;
        let resting = items_in(&items, |o| {
            span(o) && o.base <= r.cy() + 0.05 * o.size && o.base >= r.cy() - 0.3 * o.size && o.x0 >= r.x0 - 2.0 && o.x1 <= r.x1 + 2.0
        });
        if resting.is_empty() {
            continue;
        }
        let parts: Vec<Item> = resting.iter().map(|&k| items[k].clone()).collect();
        let (bx0, bx1, _, _) = union_box(&parts);
        let s = parts.iter().map(|p| p.size).fold(0.0, f32::max).max(4.0);
        // (The next line of text set close under the rule is no part below
        // it: Eduqas Computer Science Jun 2023 Q7's underlined key.)
        let below = without_text_lines(pg, &items, items_in(&items, |o| span(o) && o.y0 >= r.y1 - 0.5 && o.y0 <= r.y1 + 0.35 * s));
        if !below.is_empty() || r.w() > (bx1 - bx0) + 1.0 * s || r.w() < 0.8 * (bx1 - bx0) {
            continue;
        }
        rule_used[ri] = true;
        let (taken, rest) = take_items(items, &resting);
        let (base, size) = main_baseline(&taken);
        let node = Node::Accent(AccentKind::Underline, parse_box(pg, taken.clone()).0);
        items = rest;
        let mut members = taken;
        members.push(bar_item(&r, size));
        items.push(composite(node, &members, base, size, false));
    }
    items
}

/// Pair tall delimiters and wrap their contents (groups, matrices, cases).
fn build_delimited(pg: &PageGlyphs, mut items: Vec<Item>) -> Vec<Item> {
    let ref_size = median(items.iter().filter(|i| i.glyphs.len() == 1).map(|i| i.size).collect());
    let mut guard = 0;
    loop {
        guard += 1;
        if guard > 200 {
            return items;
        }
        // A bracket is tall against the type of its own line: small print
        // elsewhere on the page ("Examiner only" in the margin) does not make
        // a mark allocation's "[3]" beside a formula a stretched delimiter.
        let line_size = |it: &Item| {
            ref_size.max(median(
                items
                    .iter()
                    .filter(|o| o.glyphs.len() == 1 && !std::ptr::eq(*o, it) && (o.base - it.base).abs() <= 0.5 * it.size.max(1.0))
                    .filter(|o| !matches!(o.node, Node::G(g) if is_open_delim(pg.glyphs[g].ch) || matches!(pg.glyphs[g].ch, ')' | ']' | '}' | '|')))
                    .map(|o| o.size)
                    .collect(),
            ))
        };
        // (Only a bracket glyph is measured against it.)
        let bracket = |it: &Item| matches!(it.node, Node::G(g) if matches!(pg.glyphs[g].ch, '(' | ')' | '[' | ']' | '{' | '}' | '|' | '‖' | '〈' | '〉' | '⟨' | '⟩'));
        let delims: Vec<(usize, char)> = items.iter().enumerate().filter_map(|(i, it)| delimiter_of(pg, it, if bracket(it) { line_size(it) } else { ref_size }).map(|c| (i, c))).collect();
        if delims.is_empty() {
            return items;
        }
        let mut lefts: Vec<(usize, char)> = delims.iter().copied().filter(|(_, c)| is_open_delim(*c) || *c == '|').collect();
        // Innermost first: rightmost left delimiter.
        lefts.sort_by(|a, b| items[b.0].x0.partial_cmp(&items[a.0].x0).unwrap_or(std::cmp::Ordering::Equal));
        let mut pair: Option<(usize, Option<usize>, char, char)> = None;
        for &(li, lc) in &lefts {
            let l = &items[li];
            let lh = l.y1 - l.y0;
            let partner = delims
                .iter()
                .filter(|(ri, rc)| {
                    let r = &items[*ri];
                    *ri != li && r.x0 >= l.x1 - 0.5 && (!is_open_delim(*rc)) && {
                        let ov = (l.y1.min(r.y1) - l.y0.max(r.y0)).max(0.0);
                        ov >= 0.6 * lh.min(r.y1 - r.y0)
                    }
                })
                .min_by(|a, b| items[a.0].x0.partial_cmp(&items[b.0].x0).unwrap_or(std::cmp::Ordering::Equal))
                .copied();
            match partner {
                Some((ri, rc)) => {
                    pair = Some((li, Some(ri), lc, rc));
                    break;
                }
                None if lc == '{' => {
                    pair = Some((li, None, lc, '.'));
                    break;
                }
                None => continue,
            }
        }
        let Some((li, ri, lc, rc)) = pair else {
            // Statements one under another joined by a brace after them
            // ("3x + 2y = 14, 2x − 5y = 2 } ⇒ x = …").
            let joined = delims.iter().filter(|d| d.1 == '}').find_map(|&(i, _)| Some((i, rows_before_brace(pg, &items, i)?)));
            if let Some((r, content_idx)) = joined {
                let mut all = content_idx.clone();
                all.push(r);
                all.sort();
                let (top, bottom, size) = (items[r].y0, items[r].y1, ref_size.min(items[r].size));
                let (taken, rest) = take_items(items, &all);
                let rows = split_rows(&select(&all, &taken, &content_idx));
                let node = Node::Matrix('.', '}', rows.into_iter().map(|row| vec![parse_box(pg, row).0]).collect());
                items = rest;
                items.push(composite(node, &taken, (top + bottom) * 0.5 + 0.28 * size, size, true));
                continue;
            }
            for (i, _) in &delims {
                items[*i].force_base = true;
            }
            return items;
        };
        let l = items[li].clone();
        let right_x = ri.map(|r| items[r].x0).unwrap_or(f32::MAX);
        let (top, bottom) = match ri {
            Some(r) => (l.y0.min(items[r].y0), l.y1.max(items[r].y1)),
            None => (l.y0, l.y1),
        };
        let content_idx: Vec<usize> = items_in(&items, |o| o.cx() > l.x1 - 0.5 && o.cx() < right_x + 0.5 && o.cy() >= top - 1.0 && o.cy() <= bottom + 1.0)
            .into_iter()
            .filter(|&k| k != li && Some(k) != ri)
            .collect();
        // Brackets drawn around a remark of whole lines ("The Taylor series
        // expansion of f(x) about x = a is given by …") frame text, no matrix.
        let letters = content_idx.iter().filter(|&&k| matches!(items[k].node, Node::G(g) if pg.glyphs[g].ch.is_lowercase())).count();
        if let Some(r) = ri.filter(|_| letters >= 25 && right_x - l.x1 >= 0.4 * pg.width) {
            let mut k = 0;
            items.retain(|_| {
                k += 1;
                k - 1 != li && k - 1 != r
            });
            continue;
        }
        let mut all = content_idx.clone();
        all.push(li);
        if let Some(r) = ri {
            all.push(r);
        }
        all.sort();
        all.dedup();
        let (taken, rest) = take_items(items, &all);
        let content = select(&all, &taken, &content_idx);
        let size = content.iter().map(|c| c.size).fold(0.0, f32::max).max(ref_size.min(l.size));
        // A bracketed nuclide (13 over 6 before C) is one row of symbols with
        // full-size numbers stacked within half an em of it, not a matrix.
        let stacked_symbol = {
            let smax = content.iter().map(|c| c.size).fold(0.0, f32::max).max(1.0);
            let letters: Vec<&Item> = content.iter().filter(|c| !c.numeral && c.size >= 0.8 * smax).collect();
            !letters.is_empty()
                && letters.iter().all(|c| (c.base - letters[0].base).abs() <= 0.15 * smax)
                && content.iter().filter(|c| c.numeral).all(|c| (c.base - letters[0].base).abs() <= 0.6 * smax)
        };
        let rows = if stacked_symbol { vec![content.clone()] } else { split_rows(&content) };
        let multi = rows.len() >= 2;
        let node = if multi && lc == '{' && rc == '.' {
            Node::Cases(cases_rows(pg, rows))
        } else if multi {
            Node::Matrix(lc, rc, split_matrix(pg, rows))
        } else {
            Node::Delim(lc, rc, parse_box(pg, content.clone()).0)
        };
        let base = if content.is_empty() || multi { (top + bottom) * 0.5 + 0.28 * size } else { main_baseline(&content).0 };
        items = rest;
        items.push(composite(node, &taken, base, size, true));
    }
}

/// The rows of maths standing just before the closing brace that joins them:
/// two or more statements, no lines of prose.
fn rows_before_brace(pg: &PageGlyphs, items: &[Item], brace: usize) -> Option<Vec<usize>> {
    let r = &items[brace];
    let s = r.size.max(1.0);
    let mut left = items_in(items, |o| o.x1 <= r.x0 + 0.5 && o.cy() >= r.y0 - 1.0 && o.cy() <= r.y1 + 1.0);
    left.sort_by(|&a, &b| items[b].x1.total_cmp(&items[a].x1));
    let mut edge = r.x0;
    let mut content = Vec::new();
    for k in left {
        if edge - items[k].x1 > 1.2 * s {
            break;
        }
        edge = edge.min(items[k].x0);
        content.push(k);
    }
    content.sort();
    let rows = split_rows(&content.iter().map(|&k| items[k].clone()).collect::<Vec<_>>());
    let is = |i: &Item, f: fn(char) -> bool| matches!(i.node, Node::G(g) if f(pg.glyphs[g].ch));
    let statement = |row: &Vec<Item>| row.iter().any(|i| is(i, |c| matches!(c, '=' | '<' | '>' | '⩽' | '⩾' | '≤' | '≥' | '≡'))) && row.iter().filter(|i| is(i, char::is_alphabetic)).count() <= 8;
    (rows.len() >= 2 && rows.iter().all(statement)).then_some(content)
}

/// Split a content box into rows of ordinary-size items by baseline.
fn split_rows(items: &[Item]) -> Vec<Vec<Item>> {
    if items.is_empty() {
        return Vec::new();
    }
    let smax = items.iter().map(|i| i.size).fold(0.0, f32::max);
    let mut main: Vec<&Item> = items.iter().filter(|i| i.size >= 0.8 * smax).collect();
    main.sort_by(|a, b| a.base.partial_cmp(&b.base).unwrap_or(std::cmp::Ordering::Equal));
    let mut row_bases: Vec<f32> = Vec::new();
    for it in &main {
        match row_bases.last() {
            Some(&b) if (it.base - b).abs() <= 0.45 * smax => {}
            _ => row_bases.push(it.base),
        }
    }
    if row_bases.len() < 2 || !row_bases.windows(2).all(|w| w[1] - w[0] >= 0.8 * smax) {
        return vec![items.to_vec()];
    }
    let mut rows: Vec<Vec<Item>> = vec![Vec::new(); row_bases.len()];
    for it in items {
        let (k, _) = row_bases
            .iter()
            .enumerate()
            .map(|(k, b)| (k, (it.base - b).abs()))
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap();
        rows[k].push(it.clone());
    }
    rows.into_iter().filter(|r| !r.is_empty()).collect()
}

/// Columns for a matrix: gaps in the union x-projection of all rows.
/// Rows of a cases block. The conditions form a column starting at one x in
/// every row ("3x − 2   for −1 ⩽ x ⩽ 1" over "4/(5 − x)   for 1 < x ⩽ 4"):
/// each row is divided there by a gap node, however close its value comes.
fn cases_rows(pg: &PageGlyphs, rows: Vec<Vec<Item>>) -> Vec<Vec<Node>> {
    let smax = rows.iter().flatten().map(|i| i.size).fold(0.0, f32::max).max(1.0);
    // Each row's clear gaps (wider than a word space).
    let gaps: Vec<Vec<(f32, f32)>> = rows
        .iter()
        .map(|r| {
            let mut xs: Vec<(f32, f32)> = r.iter().map(|i| (i.x0, i.x1)).collect();
            xs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut out = Vec::new();
            let mut reach = f32::MIN;
            for (x0, x1) in xs {
                if reach > f32::MIN && x0 - reach >= 0.6 * smax {
                    out.push((reach, x0));
                }
                reach = reach.max(x1);
            }
            out
        })
        .collect();
    let aligned = |c: f32| gaps.iter().all(|g| g.iter().any(|&(_, x)| (x - c).abs() <= 0.5 * smax));
    let column = gaps.first().into_iter().flatten().map(|g| g.1).find(|&c| aligned(c));
    // (Conditions set to the middle of their column start where they will:
    // the gap that is clear in every row, WJEC Further Jun 2024 Unit 2 Q2.)
    let clear = |c: f32| gaps.iter().all(|g| g.iter().any(|&(a, b)| a < c && c < b));
    let middle = gaps.iter().flatten().map(|g| g.1 - 0.1).filter(|&c| gaps.len() >= 2 && clear(c)).min_by(|a, b| a.total_cmp(b));
    rows.into_iter()
        .zip(&gaps)
        .map(|(r, g)| {
            let split = match (column, middle) {
                (Some(c), _) => g.iter().map(|g| g.1).find(|&x| (x - c).abs() <= 0.5 * smax).unwrap_or(c),
                (None, Some(c)) => g.iter().find(|g| g.0 < c && c < g.1).map_or(c, |g| g.1),
                _ => return parse_box(pg, r).0,
            };
            let (value, condition): (Vec<Item>, Vec<Item>) = r.into_iter().partition(|i| i.x0 < split - 0.1);
            let mut nodes = parse_box(pg, value).0;
            nodes.push(Node::Gap);
            nodes.extend(parse_box(pg, condition).0);
            nodes
        })
        .collect()
}

fn split_matrix(pg: &PageGlyphs, rows: Vec<Vec<Item>>) -> Vec<Vec<Vec<Node>>> {
    let smax = rows.iter().flatten().map(|i| i.size).fold(0.0, f32::max).max(1.0);
    let mut spans: Vec<(f32, f32)> = rows.iter().flatten().map(|i| (i.x0, i.x1)).collect();
    spans.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut cols: Vec<(f32, f32)> = Vec::new();
    for (x0, x1) in spans {
        match cols.last_mut() {
            Some(c) if x0 <= c.1 + 0.6 * smax => c.1 = c.1.max(x1),
            _ => cols.push((x0, x1)),
        }
    }
    rows.into_iter()
        .map(|row| {
            let mut cells: Vec<Vec<Item>> = vec![Vec::new(); cols.len().max(1)];
            for it in row {
                let k = cols.iter().position(|c| it.cx() >= c.0 - 0.1 && it.cx() <= c.1 + 0.1).unwrap_or(0);
                cells[k].push(it);
            }
            cells.into_iter().map(|c| parse_box(pg, c).0).collect()
        })
        .collect()
}

/// A sign that takes limits: a sum, a product, an integral or its pieces.
fn is_big_operator(ch: char) -> bool {
    matches!(ch, '∑' | '∏' | '∫' | '∮' | '⌠' | '⌡' | '⎮')
}

/// Limits stacked directly above/below ∑ ∏ ∫.
fn build_big_op_limits(pg: &PageGlyphs, mut items: Vec<Item>) -> Vec<Item> {
    let mut done: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let body = median(pg.glyphs.iter().filter(|g| g.ch.is_alphanumeric()).map(|g| g.size).collect()).max(4.0);
    let font_text = font_text_sizes(pg);
    loop {
        let pos = items.iter().position(|it| {
            matches!(it.node, Node::G(g) if is_big_operator(pg.glyphs[g].ch) && !done.contains(&g))
        });
        let Some(i) = pos else { return items };
        let Node::G(g) = items[i].node else { return items };
        done.insert(g);
        let op = items[i].clone();
        let s = op.size;
        let w = op.x1 - op.x0;
        let h = op.y1 - op.y0;
        // Limits are script-size: measured against the page's text size, not
        // the (enlarged) operator glyph, so a neighbouring line of prose is
        // never taken for a limit. Sums/products carry them centred above and
        // below; integrals usually beside the top and bottom of the sign.
        let integral = matches!(pg.glyphs[g].ch, '∫' | '∮' | '⌠' | '⌡' | '⎮');
        // A sign hung from its origin (an extension-font glyph drawn below
        // the point it is set at, AQA's Advent Σ) is centred on the maths
        // axis of its line: that line's baseline lies a quarter em below
        // the sign's centre.
        let base = if op.y0 >= op.base - 0.1 * h { (op.y0 + op.y1) * 0.5 + 0.25 * body } else { op.base };
        // A font set larger than the text (AQA's italic maths at 12 pt
        // beside 11 pt text) has larger scripts: script size is measured
        // against the size the item's own font is set at in the text.
        let small = |o: &Item| {
            let text = o.glyphs.iter().filter_map(|&k| font_text.get(pg.glyphs[k].font.as_str())).fold(body, |a, &b| a.max(b));
            o.size <= 0.85 * text
        };
        // (A stacked fraction at an integral's corner is a limit whatever
        // its parts' size: Advent sets π at the text's size there, no
        // taller than the script-size 3 under it, AQA Further Jun 2019 Q8.)
        let corner_fraction = |o: &Item| integral && matches!(o.node, Node::Frac(..));
        // (An "∞" centred over a sum is its limit at the text's size too,
        // Edexcel Oct 2021 Q9.)
        let infinity = |o: &Item| !integral && matches!(o.node, Node::G(k) if pg.glyphs[k].ch == '∞') && (o.cx() - op.cx()).abs() <= 0.25 * w;
        let above = items_in(&items, |o| {
            o.glyphs != op.glyphs
                && ((small(o) || infinity(o))
                    && (o.cx() >= op.x0 - 0.4 * w && o.cx() <= op.x1 + 0.4 * w && o.y1 <= op.y0 + 1.0 && o.y1 >= op.y0 - 0.9 * body)
                    || (small(o) || corner_fraction(o))
                        && integral
                        && o.x0 >= op.x0 + 0.3 * w
                        && o.x0 <= op.x1 + 0.6 * body
                        && o.cy() >= op.y0 - 0.5 * body
                        && o.cy() <= op.y0 + 0.35 * h)
        });
        let above = extend_limit(&items, above, &[i], &small);
        let below = items_in(&items, |o| {
            o.glyphs != op.glyphs
                && !above.iter().any(|&a| items[a].glyphs == o.glyphs)
                && (small(o)
                    && (o.cx() >= op.x0 - 0.4 * w && o.cx() <= op.x1 + 0.4 * w && o.y0 >= op.y1 - 1.0 && o.y0 <= op.y1 + 0.9 * body)
                    || (small(o) || corner_fraction(o))
                        && integral
                        && o.x0 >= op.x0
                        && o.x0 <= op.x1 + 0.6 * body
                        && o.cy() >= op.y1 - 0.35 * h
                        && o.cy() <= op.y1 + 0.5 * body)
        });
        let mut beside = vec![i];
        beside.extend(&above);
        let below = extend_limit(&items, below, &beside, &small);
        if above.is_empty() && below.is_empty() {
            items[i].force_base = true;
            items[i].base = base;
            continue;
        }
        let mut all = vec![i];
        all.extend(above.iter().copied());
        all.extend(below.iter().copied());
        all.sort();
        all.dedup();
        let (taken, rest) = take_items(items, &all);
        let up = select(&all, &taken, &above);
        let lo = select(&all, &taken, &below);
        let node = Node::BigOp {
            op: g,
            lower: if lo.is_empty() { None } else { Some(parse_box(pg, lo).0) },
            upper: if up.is_empty() { None } else { Some(parse_box(pg, up).0) },
        };
        items = rest;
        items.push(composite(node, &taken, base, s, true));
    }
}

/// The size each font is set at in a page's text: the median size of its
/// letters and digits.
fn font_text_sizes(pg: &PageGlyphs) -> std::collections::HashMap<&str, f32> {
    let mut sizes: std::collections::HashMap<&str, Vec<f32>> = std::collections::HashMap::new();
    for g in pg.glyphs.iter().filter(|g| g.ch.is_alphanumeric()) {
        sizes.entry(g.font.as_str()).or_default().push(g.size);
    }
    sizes.into_iter().map(|(font, v)| (font, median(v))).collect()
}

/// A limit printed as several glyphs ("2.5") runs on along its own
/// baseline past the window that found its first glyphs: take the
/// script-size items that follow it there with no more than a script space
/// between them.
fn extend_limit(items: &[Item], mut limit: Vec<usize>, exclude: &[usize], small: &dyn Fn(&Item) -> bool) -> Vec<usize> {
    while !limit.is_empty() {
        let right = limit.iter().map(|&k| items[k].x1).fold(f32::MIN, f32::max);
        let base = limit.iter().map(|&k| items[k].base).sum::<f32>() / limit.len() as f32;
        let size = limit.iter().map(|&k| items[k].size).fold(0.0, f32::max);
        let next = (0..items.len())
            .filter(|k| !limit.contains(k) && !exclude.contains(k))
            .filter(|&k| {
                let o = &items[k];
                small(o)
                    && !o.force_base
                    && (o.base - base).abs() <= 0.25 * size
                    && o.x0 >= right - 0.15 * size
                    && o.x0 - right <= 0.5 * size
            })
            .min_by(|&a, &b| items[a].x0.total_cmp(&items[b].x0));
        match next {
            Some(k) => limit.push(k),
            None => break,
        }
    }
    limit
}

/// The dominant baseline and size of a set of items.
fn main_baseline(items: &[Item]) -> (f32, f32) {
    if items.is_empty() {
        return (0.0, 0.0);
    }
    // Enlarged single brackets do not set the line's size (the text does).
    let text_max = items.iter().filter(|i| !i.force_base && !i.bracket).map(|i| i.size).fold(0.0, f32::max);
    let mut smax = if text_max > 0.0 { text_max } else { items.iter().filter(|i| !i.force_base).map(|i| i.size).fold(0.0, f32::max) };
    // A bracketed group carries its content's size (a big operator's glyph
    // size is inflated and says nothing about the line).
    let forced_max = items
        .iter()
        .filter(|i| i.force_base && matches!(i.node, Node::Delim(..) | Node::Matrix(..) | Node::Cases(..)))
        .map(|i| i.size)
        .fold(0.0, f32::max);
    // When everything else is script-size (a bracketed group and its power,
    // "(1 - 5x)^2" alone in a denominator), the bracketed group defines the
    // line.
    let bracketed = |i: &Item| matches!(i.node, Node::Delim(..) | Node::Matrix(..) | Node::Cases(..));
    let use_forced = smax < 0.88 * forced_max;
    if use_forced {
        smax = forced_max;
    } else if smax <= 0.0 {
        smax = items.iter().map(|i| i.size).fold(0.0, f32::max);
    }
    // Letters and operators define the baseline when present: full-size
    // digits may be stacked above or below a symbol (nuclide notation).
    let full = |i: &&Item| i.size >= 0.88 * smax && (!i.force_base || use_forced && bracketed(i));
    let symbols = items.iter().filter(full).any(|i| !i.numeral);
    let mut cands: Vec<(f32, f32)> = items.iter().filter(full).filter(|i| !symbols || !i.numeral).map(|i| (i.base, (i.x1 - i.x0).max(0.5))).collect();
    if cands.is_empty() {
        cands = items.iter().map(|i| (i.base, (i.x1 - i.x0).max(0.5))).collect();
    }
    cands.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut best = (cands[0].0, 0.0f32);
    for k in 0..cands.len() {
        let mut cover = 0.0;
        let mut sum = 0.0;
        let mut j = k;
        while j < cands.len() && cands[j].0 - cands[k].0 <= 0.15 * smax {
            cover += cands[j].1;
            sum += cands[j].0 * cands[j].1;
            j += 1;
        }
        if cover > best.1 {
            best = (sum / cover, cover);
        }
    }
    (best.0, smax)
}

/// A digit or sign glyph: what a stacked nuclide/charge number is made of.
fn is_stack_numeral(pg: &PageGlyphs, it: &Item) -> bool {
    match it.node {
        Node::G(i) => {
            let c = pg.glyphs[i].ch;
            c.is_ascii_digit() || matches!(c, '-' | '−' | '–' | '+')
        }
        _ => false,
    }
}

/// A gap typed partly in dots and partly in ellipses ("= .....…", which reads
/// as "$= .....\\ldots$") as one run of dots, outside the maths it closes.
fn even_dots(t: &str) -> Option<String> {
    static RUN_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?:\\ldots\s*|…|\.){2,}").unwrap());
    static CLOSING_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\$([^$]*[^$\s.\\])\s*(\.{6,})\$").unwrap());
    if !t.contains("\\ldots") && !t.contains('…') {
        return None;
    }
    let even = RUN_RE.replace_all(t, |c: &regex::Captures| {
        let dots = c[0].matches("\\ldots").count() * 3 + c[0].matches('…').count() * 3 + c[0].matches('.').count();
        if dots >= 9 { ".".repeat(dots) } else { c[0].to_string() }
    });
    let even = CLOSING_RE.replace_all(&even, "$$$1$$ $2").to_string();
    (even != t).then_some(even)
}

/// Marks a line of a text to complete, whose gaps are the question's.
const COMPLETED: char = '\u{FDD5}';

/// A gap to fill in, as the card stores one that is drawn.
const DRAWN_GAP: &str = "__________";

/// A sentence whose gap is drawn, as a rule or as a box for a letter, not
/// typed in dots: "The process that makes carbon dioxide is ______ ." The
/// words alone would close over it. The gap may stand between words, or
/// close the line or open it where the sentence runs on.
fn ruled_gaps(pg: &PageGlyphs, lines: &[LayoutLine], i: usize, rule_used: &[bool]) -> Option<String> {
    let l = &lines[i];
    let s = l.size.max(6.0);
    static MATHS_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\$[^$]*\$").unwrap());
    let words = |t: &str| MATHS_RE.replace_all(t, " ").split_whitespace().filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2).count();
    // (Or a chemical equation: "calcium hydroxide + ______ acid → …".)
    let equation = l.text.contains("rightarrow");
    if l.code || l.text.contains('|') {
        return None;
    }
    let completed = to_complete(lines, i);
    if words(&l.text) < 2 && !equation && !completed {
        return None;
    }
    // A rule on the baseline between two abscissae.
    let ruled = |from: f32, to: f32| {
        pg.rules
            .iter()
            .enumerate()
            .any(|(ri, r)| !rule_used[ri] && r.x0 >= from - 2.0 && r.x1 <= to + 2.0 && r.w() >= 2.5 * s && r.cy() >= l.baseline - 0.2 * s && r.cy() <= l.baseline + 0.6 * s)
    };
    // The top and bottom of a box standing there.
    let boxed = |from: f32, to: f32| {
        let rules = || pg.rules.iter().filter(|r| r.x0 >= from - 2.0 && r.x1 <= to + 2.0 && r.w() >= 1.8 * s);
        rules().any(|a| {
            (l.baseline - 2.4 * s..l.baseline - 0.5 * s).contains(&a.cy())
                && rules().any(|b| (b.x0 - a.x0).abs() <= 1.5 && (b.x1 - a.x1).abs() <= 1.5 && b.cy() > l.baseline && b.cy() <= l.baseline + 1.8 * s)
        })
    };
    let mut print: Vec<&Glyph> = l.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).collect();
    print.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut right = print.first()?.x1;
    let mut gaps: Vec<(f32, f32)> = Vec::new();
    for g in &print[1..] {
        if g.x0 - right > 2.2 * l.size {
            gaps.push((right, g.x0));
        }
        right = right.max(g.x1);
    }
    let cells: Vec<&str> = l.text.split('\t').collect();
    let mut out = String::new();
    let mut found = false;
    for (k, cell) in cells.iter().enumerate() {
        if k > 0 {
            // (A box stands in a sentence for its missing word; one after a
            // sentence, or beside a "Yes", is for a tick.)
            // One between a part's number and small letters opens the
            // sentence: "0 5 . 2 [ ] is not as popular as predicted".
            let opens = k == 1 && out.contains('.') && out.trim().starts_with(|c: char| c.is_ascii_digit()) && out.chars().all(|c| c.is_ascii_digit() || matches!(c, ' ' | '.')) && cell.trim_start().starts_with(char::is_lowercase);
            let sentence = words(&out) >= 3 && !out.trim_end().ends_with(['.', '?', '!', ':']);
            let gap = (gaps.len() == cells.len() - 1 && (words(&out) >= 1 || equation || opens || completed) && !ANSWER_MARK_END_RE.is_match(cell))
                .then(|| gaps[k - 1])
                .filter(|g| ruled(g.0, g.1) || (sentence || opens) && boxed(g.0, g.1));
            found |= gap.is_some();
            out.push_str(&gap.map_or("\t".to_string(), |_| format!(" {DRAWN_GAP} ")));
        }
        out.push_str(cell);
    }
    // At the end of a line, or at its start, only in a sentence that runs on
    // (a rule after a short label is the label's answer space).
    let step = |o: &LayoutLine| (o.baseline - l.baseline).abs();
    let runs_on = lines.iter().any(|o| o.baseline > l.baseline + 0.5 * s && step(o) <= 3.0 * s && (o.x0 - l.x0).abs() <= 40.0 && o.text.trim_start().starts_with(|c: char| c.is_lowercase() || c == '.'));
    let open = !out.trim_end().ends_with(['.', '?', '!', ':', ';', '=', '$', ']', ')']);
    let ends_ruled = pg.rules.iter().enumerate().any(|(ri, r)| {
        !rule_used[ri] && (right - 2.0..right + 1.5 * s).contains(&r.x0) && r.w() >= 5.0 * s && r.cy() >= l.baseline - 0.2 * s && r.cy() <= l.baseline + 0.6 * s
    });
    let equation_open = equation && out.trim_end().ends_with(['+', '$']);
    if (open && (runs_on && words(&l.text) >= 4 || completed) || equation_open) && ends_ruled && !is_answer_line_text(&l.text) {
        out = format!("{} {DRAWN_GAP}", out.trim_end());
        found = true;
    }
    let first = print.first()?;
    if first.ch.is_lowercase() && words(&l.text) >= 3 && ruled((first.x0 - 0.5 * pg.width).max(0.0), first.x0) {
        out = format!("{DRAWN_GAP} {}", out.trim_start());
        found = true;
    }
    found.then(|| if completed { format!("{COMPLETED}{out}") } else { out })
}

/// The line that holds nothing but the full stop after a ruled gap, where
/// line `i` is the sentence left open above it: "In the modern periodic
/// table, the elements are arranged in order of / ______ ."
fn gap_on_next_line(pg: &PageGlyphs, lines: &[LayoutLine], i: usize, rule_used: &[bool]) -> Option<usize> {
    let l = &lines[i];
    let s = l.size.max(6.0);
    let text = plain_line(&l.text);
    if l.code || text.split_whitespace().count() < 3 || text.trim_end().ends_with(['.', '?', '!', ':', ';', ']', ')']) {
        return None;
    }
    let j = (0..lines.len()).filter(|&j| lines[j].baseline > l.baseline + 0.5 * s).min_by(|&a, &b| lines[a].baseline.total_cmp(&lines[b].baseline))?;
    let stop = &lines[j];
    let ruled = pg.rules.iter().enumerate().any(|(ri, r)| {
        !rule_used[ri] && (l.x0 - 2.0 * s..=l.x0 + 6.0 * s).contains(&r.x0) && r.w() >= 5.0 * s && (-1.0..=1.5 * s).contains(&(stop.x0 - r.x1)) && r.cy() >= stop.baseline - 0.2 * s && r.cy() <= stop.baseline + 0.6 * s
    });
    (stop.text.trim() == "." && stop.baseline - l.baseline <= 4.0 * s && ruled).then_some(j)
}

/// A word goes on over a line's end after its own hyphen ("Voice- / driven");
/// one left open for a later word does not ("pre- / and post-war").
pub(crate) fn breaks_at_hyphen(line: &str, next: &str) -> bool {
    let mut end = line.trim_end().chars().rev();
    matches!(end.next(), Some('-' | '‐')) && end.next().is_some_and(char::is_alphabetic) && next.trim_start().chars().next().is_some_and(char::is_lowercase) && !matches!(next.split_whitespace().next(), Some("and" | "or" | "to"))
}

/// A row of three short terms or more set in columns (a word bank), whose
/// longer terms run on to a second line under their own column ("MEMORY /
/// INSPECTOR"): the second line's words go back to their terms. Only where
/// the rows stand further apart than the two lines do.
fn join_wrapped_cells(pg: &PageGlyphs, lines: &mut Vec<LayoutLine>) {
    // The column spans of a line, where they match the cells of its text.
    let spans = |l: &LayoutLine| -> Option<Vec<(f32, f32)>> {
        let cells = l.text.split('\t').filter(|c| !c.trim().is_empty()).count();
        let mut g: Vec<&Glyph> = l.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).collect();
        g.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut out: Vec<(f32, f32)> = Vec::new();
        for g in g {
            match out.last_mut() {
                Some(s) if g.x0 - s.1 <= 2.2 * l.size => s.1 = s.1.max(g.x1),
                _ => out.push((g.x0, g.x1)),
            }
        }
        (out.len() == cells).then_some(out)
    };
    let terms = |l: &LayoutLine| !l.code && l.text.split('\t').all(|c| c.chars().count() <= 28 && !c.trim_end().ends_with(['.', ':', '?', ';'])) && l.text.chars().any(char::is_alphabetic);
    // (The captions of two pictures side by side, each on two lines: "Map 2.1a:
    // Population density in Great / Britain", Geography WJEC-England A Jun 2025.)
    static CAPTIONS_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^\**(?:Map|Fig(?:ure)?\.?|Graph|Photo(?:graph)?|Source|Image|Chart|Diagram|Resource)\s*\w+(?:\.\w+)?\s*[:\u{2013}-]").unwrap());
    let captions = |l: &LayoutLine| !l.code && l.text.contains('\t') && l.text.split('\t').all(|c| CAPTIONS_RE.is_match(c.trim()));
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|&a, &b| lines[a].baseline.total_cmp(&lines[b].baseline));
    let mut joined: Vec<usize> = Vec::new();
    // (Or two headings side by side, each a sentence over two lines or three:
    // "QE effects: those on lower incomes / saw a bigger …" beside "... but
    // wealthier households saw / much larger cash gains", Economics Eduqas Jun
    // 2022 C2.)
    let words_of = |l: &LayoutLine| l.text.split('\t').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect::<Vec<_>>();
    let headings = |l: &LayoutLine| {
        let c = words_of(l);
        // (The rows of a list in small letters, "il y a du vent", are no headings.)
        !l.code && l.furniture.is_none() && c.len() == 2 && !c.iter().any(|c| c.starts_with(char::is_lowercase)) && c.iter().all(|c| (12..=48).contains(&c.chars().count()) && c.split_whitespace().count() >= 3 && !c.contains(['$', '|', '_']) && !c.ends_with(['.', '?', ':', ';']))
    };
    let goes_on = |l: &LayoutLine| !l.code && l.furniture.is_none() && words_of(l).iter().all(|c| c.chars().count() <= 48 && c.starts_with(|x: char| x.is_lowercase()));
    // (The row of headings being joined, and the last line it took.)
    let mut open: Option<(usize, usize)> = None;
    for (w, v) in (0..order.len()).flat_map(|w| (w + 1..(w + 4).min(order.len())).map(move |v| (w, v))) {
        let (row, rest) = (&lines[order[w]], &lines[order[v]]);
        let step = rest.baseline - lines[order[v - 1]].baseline;
        let next = order.get(v + 1).map_or(f32::MAX, |&k| lines[k].baseline - rest.baseline);
        let named = captions(row) && !rest.code && !captions(rest) && rest.text.split('\t').all(|c| c.chars().count() <= 60);
        // (Every line of them, the last further from what follows.)
        let beside = (v == w + 1 && (headings(row) || captions(row)) || v > w + 1 && open == Some((w, v - 1))) && goes_on(rest) && {
            let more = order.get(v + 1).is_some_and(|&k| goes_on(&lines[k]) && next <= 1.1 * step);
            more || next >= 1.1 * step
        };
        if joined.contains(&order[w]) || step < 0.6 * row.size || step > 1.35 * row.size || !(beside || v == w + 1 && next >= 1.3 * step && (named || terms(row) && terms(rest))) {
            continue;
        }
        let (Some(cols), Some(ends)) = (spans(row), spans(rest)) else { continue };
        if !named && !beside && (cols.len() < 3 || ends.len() >= cols.len()) || ends.len() > cols.len() {
            continue;
        }
        // Each run-on stands under one column: they start together, or one
        // is centred on the other, or it hangs under a caption's words
        // ("Figure 1: Annual average yields … / bonds, Greece and …", AQA
        // Economics Jun 2021).
        let under = |e: &(f32, f32)| {
            let mut c = (0..cols.len()).filter(|&k| (e.0 - cols[k].0).abs() <= 3.0 || ((e.0 + e.1) - (cols[k].0 + cols[k].1)).abs() <= 6.0 || captions(row) && e.0 >= cols[k].0 - 3.0 && e.1 <= cols[k].1 + 2.0 * row.size);
            c.next().filter(|_| c.next().is_none())
        };
        let Some(at) = ends.iter().map(under).collect::<Option<Vec<usize>>>() else { continue };
        let mut cells: Vec<String> = row.text.split('\t').filter(|c| !c.trim().is_empty()).map(|c| c.trim().to_string()).collect();
        for (&k, more) in at.iter().zip(rest.text.split('\t').filter(|c| !c.trim().is_empty())) {
            let space = if breaks_at_hyphen(&cells[k], more.trim()) { "" } else { " " };
            cells[k] = format!("{}{space}{}", cells[k], more.trim());
        }
        let (a, b) = (order[w], order[v]);
        let rest = lines[b].clone();
        // (Its letters cell by cell, as it reads.)
        let within = |g: usize, s: &(f32, f32)| pg.glyphs[g].cx() >= s.0 - 0.5 && pg.glyphs[g].cx() <= s.1 + 0.5;
        let mut glyphs: Vec<usize> = Vec::new();
        for (k, col) in cols.iter().enumerate() {
            let mut own = |l: &LayoutLine, s: &(f32, f32)| {
                let from = glyphs.len();
                glyphs.extend(l.glyphs.iter().copied().filter(|&g| within(g, s)));
                glyphs[from..].sort_by(|&a, &b| pg.glyphs[a].x0.total_cmp(&pg.glyphs[b].x0));
            };
            own(&lines[a], col);
            if let Some(e) = at.iter().position(|&c| c == k) {
                own(&rest, &ends[e]);
            }
        }
        let row = &mut lines[a];
        let seen: std::collections::HashSet<usize> = glyphs.iter().copied().collect();
        glyphs.extend(row.glyphs.iter().chain(&rest.glyphs).copied().filter(|g| !seen.contains(g)));
        row.text = cells.join("\t");
        row.x0 = row.x0.min(rest.x0);
        row.x1 = row.x1.max(rest.x1);
        row.y1 = row.y1.max(rest.y1);
        row.glyphs = glyphs;
        joined.push(b);
        open = (beside || named).then_some((w, v));
    }
    joined.sort_unstable();
    for k in joined.into_iter().rev() {
        lines.remove(k);
    }
}

/// The full stop of a formula set a little higher than it stands on a line of
/// its own, with the allocation ("μ = 190√3/533 .   [6]", Maths WJEC A2 Unit 4
/// Jun 2023 Q9): it ends the formula, and the allocation follows.
fn seat_loose_stops(lines: &mut Vec<LayoutLine>) {
    static STOP_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^([.,;])(?:\s+([\[(]\d{1,2}(?: marks?)?[\])]))?$").unwrap());
    let mut i = 0;
    while i < lines.len() {
        let found = STOP_RE.captures(plain_line(&lines[i].text).trim()).map(|c| (c[1].to_string(), c.get(2).map(|m| m.as_str().to_string())));
        let l = &lines[i];
        let s = l.size.max(4.0);
        let formula = |o: &LayoutLine| !o.code && o.x1 <= l.x0 + 1.0 && l.x0 - o.x1 <= 1.2 * s && o.y0 < l.y1 && o.y1 > l.y0 && o.text.trim_end().ends_with('$');
        let Some(((stop, tag), k)) = found.and_then(|f| (0..lines.len()).find(|&k| k != i && formula(&lines[k])).map(|k| (f, k))) else {
            i += 1;
            continue;
        };
        lines[k].text = format!("{}{stop}{}", lines[k].text.trim_end(), tag.map(|t| format!("\t{t}")).unwrap_or_default());
        let loose = lines.remove(i);
        let k = if k > i { k - 1 } else { k };
        lines[k].x1 = lines[k].x1.max(loose.x1);
        lines[k].glyphs.extend(loose.glyphs);
    }
}

/// What an equation's arrow carries over or under it, a catalyst or a
/// condition ("H⁺", "PPO", "heat"), goes on the arrow: on a line of its own
/// nothing says what it belongs to.
fn label_arrows(pg: &PageGlyphs, lines: &mut Vec<LayoutLine>) {
    static TAG_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:[\[(].*[\])]|\d+[.)]?|[A-H]|.*[.:?;=])$").unwrap());
    let mut i = 0;
    while i < lines.len() {
        let l = &lines[i];
        let mut arrows = l.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| g.ch == '→');
        let (Some(arrow), None) = (arrows.next(), arrows.next()) else {
            i += 1;
            continue;
        };
        let printed = l.text.matches("\\rightarrow").count() + l.text.matches('→').count();
        let sides = |before: bool| l.glyphs.iter().map(|&g| &pg.glyphs[g]).any(|g| !is_space_char(g.ch) && if before { g.x1 <= arrow.x0 + 1.0 } else { g.x0 >= arrow.x1 - 1.0 });
        if l.code || printed != 1 || l.text.contains(['|', '\n']) || arrow.size < 0.7 * l.size || !sides(true) || !sides(false) {
            i += 1;
            continue;
        }
        let s = l.size.max(4.0);
        let (ax, ay) = (arrow.cx(), arrow.cy());
        let label = |over: bool| {
            let mut found = (0..lines.len()).filter(|&k| {
                let o = &lines[k];
                let t = plain_line(&o.text);
                let gap = if over { ay - o.baseline } else { o.y0 - ay };
                k != i && !o.code && !o.glyphs.is_empty() && o.glyphs.len() <= 24 && o.text.split_whitespace().count() <= 4 && !o.text.contains(['\t', '|', '\n']) && !TAG_RE.is_match(t.trim())
                    && (0.0..=1.2 * s).contains(&gap) && o.size <= 1.1 * s
                    && ((o.x0 + o.x1) * 0.5 - ax).abs() <= (0.25 * (arrow.x1 - arrow.x0)).max(0.35 * s)
                    && o.x1 - o.x0 <= (arrow.x1 - arrow.x0) + 5.0 * s
                    // (Not a paragraph's last words.)
                    && !lines.iter().any(|p| (o.baseline - p.baseline).abs() > 0.5 && (o.baseline - p.baseline).abs() <= 1.5 * s && !std::ptr::eq(p, l) && p.x0 <= o.x0 && p.x1 >= o.x1 && p.glyphs.len() > 24)
            });
            found.next().filter(|_| found.next().is_none())
        };
        let (over, under) = (label(true), label(false));
        if over.is_none() && under.is_none() {
            i += 1;
            continue;
        }
        let set = |k: usize| {
            let t = lines[k].text.trim().to_string();
            match maths_pieces(&t) {
                Some(pieces) => pieces.iter().enumerate().filter(|(_, p)| !p.is_empty()).map(|(n, p)| if n % 2 == 1 { p.clone() } else { format!("\\text{{{}}}", escape_text_in_math(p)) }).collect::<String>(),
                None => format!("\\text{{{}}}", escape_text_in_math(&t)),
            }
        };
        let sign = format!("\\xrightarrow{}{{{}}}", under.map(|k| format!("[{}]", set(k))).unwrap_or_default(), over.map(set).unwrap_or_default());
        let text = if l.text.contains("\\rightarrow") { l.text.replacen("\\rightarrow", &sign, 1) } else { l.text.replacen('→', &format!("${sign}$"), 1) };
        let spent: Vec<usize> = [over, under].into_iter().flatten().collect();
        let labels: Vec<LayoutLine> = spent.iter().map(|&k| lines[k].clone()).collect();
        let at = arrow.idx;
        let l = &mut lines[i];
        l.text = text;
        let place = l.glyphs.iter().position(|&g| pg.glyphs[g].idx == at).unwrap_or(0);
        for o in labels {
            (l.y0, l.y1) = (l.y0.min(o.y0), l.y1.max(o.y1));
            l.glyphs.splice(place..place, o.glyphs);
        }
        drop_lines(lines, |k| spent.contains(&k));
        i = (i + 1).saturating_sub(spent.iter().filter(|&&k| k < i).count());
    }
}

/// The left side of a word equation set on two lines, one over and one under
/// the level of its "=" ("blood glucose / concentration = mass ÷ volume"):
/// both lines come before the "=".
fn join_two_line_sides(lines: &mut Vec<LayoutLine>) {
    let words = |l: &LayoutLine| !l.code && !l.text.contains(['\t', '$', '=']) && l.text.chars().any(char::is_alphabetic) && !l.text.trim_end().ends_with(['.', ':', '?', ';']);
    // (Or its "+": "sulfuric / acid + ……… → ……… + ………".)
    let sign = |t: &str| t.starts_with('=') || t.starts_with(['+', '→']) && (t.contains(['→', '=']) || t.contains("\\rightarrow")) || t.starts_with("\\rightarrow");
    let found = (0..lines.len()).filter(|&k| !lines[k].code && sign(lines[k].text.trim_start_matches('$'))).find_map(|k| {
        let eq = &lines[k];
        // (Short, and not far off.)
        let side = |l: &LayoutLine| words(l) && l.text.chars().count() <= 40 && l.x1 < eq.x0 && eq.x0 - l.x1 <= 12.0 * l.size && l.y0 <= eq.y1 + 0.3 * l.size && l.y1 >= eq.y0 - 0.3 * l.size;
        let over = (0..lines.len()).filter(|&j| side(&lines[j]) && lines[j].baseline < eq.baseline).collect::<Vec<_>>();
        let under = (0..lines.len()).filter(|&j| side(&lines[j]) && lines[j].baseline > eq.baseline).collect::<Vec<_>>();
        let (&[a], &[b]) = (over.as_slice(), under.as_slice()) else { return None };
        let (up, low) = (&lines[a], &lines[b]);
        let level = (up.x0 - low.x0).abs() <= 3.0 || ((up.x0 + up.x1) - (low.x0 + low.x1)).abs() <= 6.0;
        (level && low.baseline - up.baseline <= 1.4 * up.size).then_some((a, k, b))
    });
    let Some((a, k, b)) = found else { return };
    let (up, low) = (lines[a].clone(), lines[b].clone());
    let eq = &mut lines[k];
    eq.text = format!("{} {} {}", up.text.trim(), low.text.trim(), eq.text.trim());
    (eq.x0, eq.y0, eq.y1) = (up.x0.min(low.x0), eq.y0.min(up.y0), eq.y1.max(low.y1));
    eq.bold_lead = up.bold_lead;
    eq.glyphs.splice(0..0, up.glyphs.into_iter().chain(low.glyphs));
    for j in [a.max(b), a.min(b)] {
        lines.remove(j);
    }
    join_two_line_sides(lines);
}

/// What the two sides of a table stand for, printed outside it: "Yvonne" over
/// the columns of a pay-off matrix and "Xander" beside its rows, "Woman" and
/// "Man" round a genetic diagram, "Employee" over the numbers of employees. Its
/// table gets a row and a column for them, so that they stay where they say
/// what they name.
fn title_tables(pg: &PageGlyphs, lines: &mut Vec<LayoutLine>, tables: &mut [LayoutLine], grids: &[TableGrid]) {
    for (table, g) in tables.iter_mut().zip(grids).filter(|(_, g)| g.xs.len() >= 3 && g.ys.len() >= 3) {
        let t = [g.xs[0], g.ys[0], g.xs[g.xs.len() - 1], g.ys[g.ys.len() - 1]];
        let mut rows: Vec<String> = table.text.trim_matches('\n').split('\n').map(str::to_string).collect();
        let columns = g.xs.len() - 1;
        if rows.len() < 3 || rows.iter().any(|r| !r.starts_with('|') || r.matches('|').count() - r.matches("\\|").count() != columns + 1) {
            continue;
        }
        let blank = |row: &str| row.chars().all(|c| matches!(c, '|' | ' '));
        // (Its own headings, where it has none printed bold.)
        let corner = |row: &str| row.starts_with("|  |") && !blank(row);
        let cornered = corner(if blank(&rows[0]) { rows.get(2).map_or("", String::as_str) } else { rows[0].as_str() });
        let headless = blank(&rows[0]);
        let name = |l: &LayoutLine| !l.code && l.furniture.is_none() && TITLE_RE.is_match(l.text.trim()) && !NUMBERED_RE.is_match(l.text.trim());
        join_side_name(lines, &t);
        let beside: Vec<usize> = (0..lines.len()).filter(|&i| lines[i].x1 <= t[0] + 2.0 && lines[i].y1 > t[1] && lines[i].y0 < t[3]).collect();
        let side = beside.first().copied().filter(|&i| {
            let (l, s) = (&lines[i], lines[i].size.max(4.0));
            beside.len() == 1 && name(l) && word_count(l) <= 3 && t[0] - l.x1 <= 3.0 * s && l.y0 > t[1] + 0.5 * s && l.y1 < t[3] - 0.5 * s
        });
        if !beside.is_empty() && side.is_none() {
            continue;
        }
        // Over the columns past the first, in the middle of them (all but the
        // last, where that holds their totals).
        let across = |l: &LayoutLine| {
            let off = |x1: f32| (0.5 * (l.x0 + l.x1 - g.xs[1] - x1)).abs();
            (g.xs.len() - 2..g.xs.len()).filter(|&e| e >= 2 && l.x1 < g.xs[e] + 1.0 && off(g.xs[e]) <= 1.2 * l.size.max(4.0)).min_by(|&a, &b| off(g.xs[a]).total_cmp(&off(g.xs[b])))
        };
        let over = (0..lines.len()).find(|&i| {
            let l = &lines[i];
            name(l) && (-1.0..=2.0 * l.size.max(4.0)).contains(&(t[1] - l.y1)) && l.x0 > g.xs[1] - 1.0 && across(l).is_some()
        });
        let over = over.filter(|_| side.is_some() || cornered);
        if over.is_none() && (side.is_none() || !cornered) {
            continue;
        }
        if side.is_some() {
            for (r, row) in rows.iter_mut().enumerate() {
                row.insert_str(0, if r == 1 { "| --- " } else { "|  " });
            }
            // (Beside the first of the rows it names.)
            // (A word over a column of numbers heads it: "Difference" over 0, 2.)
            let opens = |row: &String| row.trim_start_matches(['|', ' ']).split('|').next().is_some_and(|c| c.chars().any(char::is_alphabetic));
            let headed = rows.len() > 3 && opens(&rows[2]) && !rows[3..].iter().any(opens);
            let named = 2 + usize::from(headless && (cornered || headed));
            if let (Some(i), Some(row)) = (side, rows.get_mut(named)) {
                *row = format!("| {} {}", lines[i].text.trim(), &row[3..]);
            }
        }
        if let Some(i) = over {
            let before = "|  ".repeat(usize::from(side.is_some()) + 1);
            let spanned = across(&lines[i]).map_or(columns - 1, |e| e - 1);
            let title = format!("{before}| {} {}{}", lines[i].text.trim(), "|".repeat(spanned), "  |".repeat(columns - 1 - spanned));
            let rule = rows.remove(1);
            if headless {
                rows.remove(0);
            }
            rows.insert(0, rule);
            rows.insert(0, title);
        }
        // (Their letters where their words are, for what is printed bold.)
        if let Some(i) = side {
            let top = if headless && !cornered { t[1] } else { g.ys[1] };
            let at = table.glyphs.iter().position(|&k| pg.glyphs[k].cy() > top).unwrap_or(table.glyphs.len());
            table.glyphs.splice(at..at, lines[i].glyphs.iter().copied());
            table.x0 = table.x0.min(lines[i].x0);
        }
        if let Some(i) = over {
            table.glyphs.splice(0..0, lines[i].glyphs.iter().copied());
            (table.y0, table.baseline) = (lines[i].y0, lines[i].y0 + 0.1);
        }
        table.text = format!("\n{}\n", rows.join("\n"));
        drop_lines(lines, |k| Some(k) == side || Some(k) == over);
    }
}

/// Takes the lines at the places `spent` tells out of the page's.
fn drop_lines(lines: &mut Vec<LayoutLine>, spent: impl Fn(usize) -> bool) {
    let mut k = 0;
    lines.retain(|_| {
        k += 1;
        !spent(k - 1)
    });
}

/// A caption that numbers the table: a line of its own over it.
static NUMBERED_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\**(?i:table|fig(?:ure)?|source|item|extract|resource|data|text)\.?\s*(?:\d|[A-Z]\b)").unwrap());

/// A name of a few words, as stands over or beside a table.
static TITLE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\**[A-Za-z][A-Za-z’'-]+(?: [A-Za-z0-9’'-]+){0,6}\**$").unwrap());

/// The heading of a table's rows, printed beside it in the middle of its
/// height ("Second card" next to a table under "First card"): it is one line,
/// and stands over the table like the heading of its columns.
fn head_tables(lines: &mut Vec<LayoutLine>, tables: &[[f32; 4]]) {
    for t in tables {
        let Some(i) = join_side_name(lines, t) else { continue };
        let mut head = lines.remove(i);
        let s = head.size.max(4.0);
        (head.baseline, head.y0, head.y1) = (t[1] - 0.2, t[1] - s, t[1] - 0.1);
        lines.push(head);
    }
}

/// Joins the words beside a table in the middle of its height into one line,
/// where they name its rows, though they are set on two or three ("Second /
/// card"). The place of that line.
fn join_side_name(lines: &mut Vec<LayoutLine>, t: &[f32; 4]) -> Option<usize> {
    static WORDS_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\**[A-Za-z][A-Za-z’'-]+(?: [A-Za-z0-9’'-]+){0,3}\**$").unwrap());
    let mut beside: Vec<usize> = (0..lines.len()).filter(|&i| lines[i].x1 <= t[0] + 2.0 && lines[i].y1 > t[1] && lines[i].y0 < t[3]).collect();
    beside.sort_by(|&a, &b| lines[a].baseline.total_cmp(&lines[b].baseline));
    let (&first, &last) = (beside.first()?, beside.last()?);
    let s = lines[first].size.max(4.0);
    let near = |l: &LayoutLine| t[0] - l.x1 <= 3.0 * s && l.y0 > t[1] + s && l.y1 < t[3] - s;
    if beside.len() > 3 || !beside.iter().all(|&i| !lines[i].code && near(&lines[i]) && WORDS_RE.is_match(lines[i].text.trim())) || lines[last].baseline - lines[first].baseline > 1.5 * s * (beside.len() - 1) as f32 {
        return None;
    }
    if beside.len() > 1 {
        let mut head = lines[first].clone();
        head.text = beside.iter().map(|&i| lines[i].text.trim()).collect::<Vec<_>>().join(" ").replace("** **", " ");
        head.glyphs = beside.iter().flat_map(|&i| lines[i].glyphs.iter().copied()).collect();
        for &i in &beside {
            (head.x0, head.x1, head.y1) = (head.x0.min(lines[i].x0), head.x1.max(lines[i].x1), head.y1.max(lines[i].y1));
        }
        lines[first] = head;
        drop_lines(lines, |k| k != first && beside.contains(&k));
    }
    Some(first - beside.iter().filter(|&&i| i < first).count())
}

/// A reaction scheme set as words round a drawn arrow, over its caption: "ONPG
/// ——→ ONP + galactose" with the enzyme's name on the arrow, "Fig. 1.1"
/// (Biology CAIE P5 Jun 2021 Q1). Read as text it loses the arrow and what
/// stands on it, so it is one picture: everything between the sentence above
/// and the caption.
fn captioned_schemes(pg: &PageGlyphs, all: &[LayoutLine], regions: &[[f32; 4]], parts: &[DrawnPart]) -> Vec<[f32; 4]> {
    static CAPTION_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:Fig(?:ure)?\.?|Scheme|Diagram)\s+\d+(?:\.\d+)?$").unwrap());
    let mut out = Vec::new();
    for cap in all.iter().filter(|l| CAPTION_RE.is_match(plain_line(&l.text).trim())) {
        let s = cap.size.max(4.0);
        let above = |l: &&LayoutLine| l.baseline < cap.baseline - 0.5 * s;
        let top = all.iter().filter(above).filter(|l| l.code || reads_as_sentence(pg, all, l) || l.text.trim_end().ends_with(['.', ':', '?', ',', ')']) && l.text.split_whitespace().count() >= 6 && !l.text.contains('\t') || l.x1 - l.x0 >= 0.7 * pg.width).map(|l| l.y1).fold(0.0, f32::max);
        let words: Vec<&LayoutLine> = all.iter().filter(above).filter(|l| l.y0 >= top - 0.2 * s).collect();
        let arrow = parts.iter().map(|p| p.rect).find(|r| {
            let level = |side: bool| words.iter().flat_map(|l| &l.glyphs).map(|&g| &pg.glyphs[g]).any(|g| !is_space_char(g.ch) && g.y0 < r[3] && g.y1 > r[1] && if side { g.x1 <= r[0] + 1.0 && r[0] - g.x1 <= 4.0 * s } else { g.x0 >= r[2] - 1.0 && g.x0 - r[2] <= 4.0 * s });
            let shaft = pg.paths.iter().map(|p| [p.x0, p.y0, p.x1, p.y1]).any(|b| b[3] - b[1] <= 1.5 && b[2] - b[0] >= 0.7 * (r[2] - r[0]) && b[0] >= r[0] - 2.5 && b[2] <= r[2] + 2.5 && b[1] >= r[1] - 2.5 && b[3] <= r[3] + 2.5 && arrow_tipped(pg, b));
            r[2] - r[0] >= 3.0 * s && r[3] - r[1] <= 14.5 && r[1] > top && r[3] < cap.y0 && cap.y0 - r[3] <= 8.0 * s && shaft && level(true) && level(false)
        });
        let Some(arrow) = arrow else { continue };
        let whole = words.iter().fold(arrow, |b, l| both_boxes(b, [l.x0, l.y0, l.x1, l.y1]));
        if !regions.iter().any(|r| box_gap(r, &whole) <= 0.0) {
            out.push([whole[0] - 2.0, whole[1] - 2.0, whole[2] + 2.0, whole[3] + 2.0]);
        }
    }
    out
}

/// The key to a transcript, a sign and what it stands for on each line, is a
/// table of two columns: "//    overlap", "(.)    micropause", under "KEY TO
/// TRANSCRIPTION" (English Language Eduqas AS Oct 2020 Q1).
fn table_of_signs(pg: &PageGlyphs, lines: &mut Vec<LayoutLine>) {
    static KEY_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^\**\s*(?:transcription\s+)?key\b[^.?]*$").unwrap());
    // The two cells of a line, and where the second one starts.
    let cells = |l: &LayoutLine| -> Option<(String, String, f32)> {
        let (sign, meaning) = l.text.trim().split_once('\t')?;
        let (sign, meaning) = (sign.trim(), meaning.trim());
        if l.code || meaning.contains('\t') || sign.is_empty() || meaning.is_empty() || meaning.chars().count() > 60 || meaning.ends_with(['.', '?', ':']) {
            return None;
        }
        // (Its first glyph is the one after the widest gap.)
        let mut ink: Vec<&Glyph> = l.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).collect();
        ink.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let at = ink.windows(2).max_by(|a, b| (a[1].x0 - a[0].x1).total_cmp(&(b[1].x0 - b[0].x1))).map(|w| w[1].x0)?;
        // (Bold is a sign too: "rolling   emphatic stress".)
        let bold = ink.iter().filter(|g| g.x0 < at).all(|g| g.bold) && !sign.contains(['*', '$']);
        Some((if bold { format!("**{sign}**") } else { sign.to_string() }, meaning.to_string(), at))
    };
    let mut head = 0;
    while head < lines.len() {
        if !KEY_RE.is_match(plain_line(&lines[head].text).trim()) {
            head += 1;
            continue;
        }
        let mut below: Vec<usize> = (0..lines.len()).filter(|&i| lines[i].baseline > lines[head].baseline + 1.0).collect();
        below.sort_by(|&a, &b| lines[a].baseline.total_cmp(&lines[b].baseline));
        let mut rows: Vec<(usize, String, String)> = Vec::new();
        let mut column = 0.0;
        for i in below {
            let Some((sign, meaning, at)) = cells(&lines[i]) else { break };
            if rows.is_empty() {
                column = at;
            }
            let above = rows.last().map_or(head, |r| r.0);
            if (at - column).abs() > 2.0 || lines[i].baseline - lines[above].baseline > 3.0 * lines[i].size.max(4.0) {
                break;
            }
            rows.push((i, sign, meaning));
        }
        if rows.len() >= 4 {
            let cell = |t: &str| t.replace('|', "\\|");
            let mut table = lines[rows[0].0].clone();
            table.text = std::iter::once("|  |  |\n| --- | --- |".to_string()).chain(rows.iter().map(|(_, s, m)| format!("| {} | {} |", cell(s), cell(m)))).collect::<Vec<_>>().join("\n");
            for (i, ..) in &rows[1..] {
                let l = &lines[*i];
                (table.x0, table.x1, table.y1) = (table.x0.min(l.x0), table.x1.max(l.x1), table.y1.max(l.y1));
                table.glyphs.extend(&l.glyphs);
            }
            table.bold_lead = false;
            let first = rows[0].0;
            lines[first] = table;
            let spent: Vec<usize> = rows[1..].iter().map(|r| r.0).collect();
            drop_lines(lines, |k| spent.contains(&k));
        }
        head += 1;
    }
}

/// A mark tag printed beside a line of a program ("print(12 …… 2)   [1]")
/// is a line of its own: it is not of the program, whose type it is not in.
fn part_program_tag(pg: &PageGlyphs, mut items: Vec<Item>) -> Vec<Vec<Item>> {
    static TAG_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:\[\d{1,2}\]|\(\d{1,2}\))$").unwrap());
    items.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let Some(at) = (1..items.len()).rev().find(|&i| items[i].x0 - items[i - 1].x1 >= 3.0 * items[i].size.max(4.0)) else { return vec![items] };
    let printed = |items: &[Item]| -> Vec<usize> {
        let mut g: Vec<usize> = items.iter().flat_map(|it| it.glyphs.iter().copied()).filter(|&g| !is_space_char(pg.glyphs[g].ch)).collect();
        g.sort_by(|&a, &b| pg.glyphs[a].x0.total_cmp(&pg.glyphs[b].x0));
        g
    };
    let (program, tag) = (printed(&items[..at]), printed(&items[at..]));
    let text: String = tag.iter().map(|&g| pg.glyphs[g].ch).collect();
    let mono = |glyphs: &[usize]| glyphs.iter().filter(|&&g| pg.glyphs[g].mono).count();
    if !TAG_RE.is_match(&text) || mono(&tag) > 0 || mono(&program) * 5 < program.len() * 4 {
        return vec![items];
    }
    let tag = items.split_off(at);
    vec![items, tag]
}

/// The verbatim text of a line set (almost) entirely in a monospace font,
/// with the spacing its glyph positions show, and the font's advance.
fn code_line_text(pg: &PageGlyphs, glyphs: &[usize]) -> Option<(String, f32)> {
    let mut gl: Vec<&Glyph> = glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).collect();
    if gl.is_empty() {
        return None;
    }
    let mono = gl.iter().filter(|g| g.mono).count();
    if mono * 5 < gl.len() * 4 {
        return None;
    }
    gl.sort_by(|a, b| a.lx0.partial_cmp(&b.lx0).unwrap_or(std::cmp::Ordering::Equal));
    let advance = median(gl.iter().filter(|g| g.mono).map(|g| g.lx1 - g.lx0).collect()).max(1.0);
    let mut text = String::new();
    let mut right: Option<(f32, bool)> = None;
    for g in gl {
        // A drawn mark (a binary point) stands apart from its neighbours.
        let drawn = g.font == "VectorDot";
        if let Some((r, prev_drawn)) = right {
            let gap = g.lx0 - r;
            if gap > 0.5 * advance || drawn || prev_drawn {
                text.push_str(&" ".repeat(((gap / advance).round() as usize).max(1)));
            }
        }
        text.push(g.ch);
        right = Some((g.lx1, drawn));
    }
    Some((text, advance))
}

/// Multiple-choice letters set in their own column are vertically centred on
/// a wrapped option: a two-line option's "A" sits between its lines, a
/// three-line option's on the middle line. In reading order the letter
/// heads the option's first line, so it is moved there. Only a column of
/// three or more letters in sequence (A, B, C…) is treated this way, and a
/// letter on a text line moves only in a column whose other letters show the
/// centred style (one stands alone between lines).
fn attach_option_letters(pg: &PageGlyphs, built: &mut Vec<LayoutLine>) {
    use std::cmp::Ordering::Equal;
    struct Head {
        idx: usize,
        letter: char,
        glyph: usize,
        x0: f32,
        x1: f32,
        alone: bool,
        rest_x0: f32,
    }
    let mut heads: Vec<Head> = Vec::new();
    for (i, l) in built.iter().enumerate() {
        if l.code {
            continue;
        }
        let mut gl: Vec<usize> = l.glyphs.clone();
        gl.sort_by(|&a, &b| pg.glyphs[a].x0.partial_cmp(&pg.glyphs[b].x0).unwrap_or(Equal));
        let Some(&first) = gl.first() else { continue };
        let c = pg.glyphs[first].ch;
        if !matches!(c, 'A'..='E') || !l.text.starts_with(c) {
            continue;
        }
        let s = l.size.max(4.0);
        let (x0, x1) = (pg.glyphs[first].x0, pg.glyphs[first].x1);
        if gl.len() == 1 && l.text.trim().len() == 1 {
            heads.push(Head { idx: i, letter: c, glyph: first, x0, x1, alone: true, rest_x0: f32::NAN });
        } else if gl.len() > 1 && l.text[1..].starts_with(' ') && pg.glyphs[gl[1]].x0 - x1 >= 0.4 * s {
            heads.push(Head { idx: i, letter: c, glyph: first, x0, x1, alone: false, rest_x0: pg.glyphs[gl[1]].x0 });
        }
    }
    if heads.len() < 3 {
        return;
    }
    let mut order: Vec<usize> = (0..built.len()).collect();
    order.sort_by(|&a, &b| built[a].baseline.partial_cmp(&built[b].baseline).unwrap_or(Equal));
    let mut pos = vec![0usize; built.len()];
    for (i, &j) in order.iter().enumerate() {
        pos[j] = i;
    }
    // (head index, line that starts the option)
    let mut moves: Vec<(usize, usize)> = Vec::new();
    let mut done = vec![false; heads.len()];
    let mut lists: Vec<Vec<usize>> = Vec::new();
    for h in 0..heads.len() {
        if done[h] {
            continue;
        }
        let mut col: Vec<usize> = (0..heads.len()).filter(|&k| !done[k] && (heads[k].x0 - heads[h].x0).abs() <= 2.0).collect();
        for &k in &col {
            done[k] = true;
        }
        col.sort_by(|&a, &b| built[heads[a].idx].baseline.partial_cmp(&built[heads[b].idx].baseline).unwrap_or(Equal));
        // (A page's questions set their options in the same column: A to D,
        // and A to D again.)
        lists.extend(col.chunk_by(|&a, &b| heads[b].letter as u32 == heads[a].letter as u32 + 1).map(<[usize]>::to_vec));
    }
    for col in lists.into_iter().filter(|col| col.len() >= 3) {
        // (Or beside the middle one of three lines or five: the letters' own
        // lines run on from lines set as close above them as below.)
        let over = |k: usize| {
            let hl = &built[heads[k].idx];
            let gap = |dir: isize| {
                let mut i = pos[heads[k].idx] as isize + dir;
                while i >= 0 && (i as usize) < order.len() {
                    let l = &built[order[i as usize]];
                    if (l.x0 - heads[k].rest_x0).abs() <= 2.5 && !l.code {
                        return Some((l.baseline - hl.baseline).abs());
                    }
                    i += dir;
                }
                None
            };
            matches!((gap(-1), gap(1)), (Some(a), Some(b)) if (a - b).abs() <= 0.1 * a && a <= 1.5 * hl.size.max(4.0))
        };
        let centred = col.iter().any(|&k| heads[k].alone) || col.iter().all(|&k| over(k));
        if !centred {
            continue;
        }
        let head_lines: Vec<usize> = col.iter().map(|&k| heads[k].idx).collect();
        for &k in &col {
            let hd = &heads[k];
            let hl = &built[hd.idx];
            let s = hl.size.max(4.0);
            // The option's text column: right of the letter column.
            let xt = if hd.alone {
                order
                    .iter()
                    .copied()
                    .filter(|&j| {
                        j != hd.idx
                            && !built[j].code
                            && built[j].x0 > hd.x1 + 0.15 * s
                            && built[j].x0 < hd.x1 + 4.0 * s
                            && (built[j].baseline - hl.baseline).abs() <= 1.5 * s
                    })
                    .min_by(|&a, &b| (built[a].baseline - hl.baseline).abs().partial_cmp(&(built[b].baseline - hl.baseline).abs()).unwrap_or(Equal))
                    .map(|j| built[j].x0)
            } else {
                Some(hd.rest_x0)
            };
            let Some(xt) = xt else { continue };
            // The option's lines above / below the letter, up to a gap or
            // another option's letter.
            let walk = |dir: isize| -> Vec<usize> {
                let mut got = Vec::new();
                let mut cur = hl.baseline;
                let mut i = pos[hd.idx] as isize + dir;
                while i >= 0 && (i as usize) < order.len() {
                    let j = order[i as usize];
                    if (built[j].baseline - cur).abs() > 1.5 * s || head_lines.contains(&j) {
                        break;
                    }
                    if (built[j].x0 - xt).abs() <= 2.5 && !built[j].code {
                        got.push(j);
                        cur = built[j].baseline;
                    }
                    i += dir;
                }
                got
            };
            let above = walk(-1);
            let below = walk(1);
            let m = below.len();
            if m == 0 || above.len() < m {
                continue;
            }
            let first = above[m - 1];
            let mid = (built[first].baseline + built[below[m - 1]].baseline) * 0.5;
            if (mid - hl.baseline).abs() > 0.35 * s {
                continue;
            }
            moves.push((k, first));
        }
    }
    if moves.is_empty() {
        return;
    }
    let mut remove: Vec<usize> = Vec::new();
    for (k, first) in moves {
        let hd = &heads[k];
        let bold = pg.glyphs[hd.glyph].bold;
        let f = &mut built[first];
        f.text = format!("{} {}", hd.letter, f.text);
        f.x0 = f.x0.min(hd.x0);
        f.glyphs.insert(0, hd.glyph);
        f.bold_lead = bold;
        if hd.alone {
            remove.push(hd.idx);
        } else {
            let l = &mut built[hd.idx];
            l.text = l.text[1..].trim_start().to_string();
            l.glyphs.retain(|&g| g != hd.glyph);
            l.x0 = hd.rest_x0;
            l.bold_lead = l.glyphs.iter().min_by(|&&a, &&b| pg.glyphs[a].x0.partial_cmp(&pg.glyphs[b].x0).unwrap_or(Equal)).map(|&g| pg.glyphs[g].bold).unwrap_or(false);
        }
    }
    remove.sort_unstable();
    for i in remove.into_iter().rev() {
        built.remove(i);
    }
}

/// The letters printed in a row under what they name ("23 - 19", "13 - 9" in
/// boxes with "A", "B" below; CIE German Jun 2024 P1 Q13) stand before it, as
/// in any list of options.
fn letters_before_entries(pg: &PageGlyphs, built: &mut Vec<LayoutLine>) {
    let mut k = 0;
    while k < built.len() {
        let l = &built[k];
        let letters = spaced_entries(pg, l);
        let row = letters.len() >= 3 && letters.iter().enumerate().all(|(i, e)| e.0.as_bytes() == [b'A' + i as u8]);
        let over = row.then(|| (0..built.len()).filter(|&i| built[i].y1 <= l.y0 && built[i].x0 < l.x1 && built[i].x1 > l.x0).max_by(|&a, &b| built[a].y1.total_cmp(&built[b].y1))).flatten();
        let named = over.filter(|&i| {
            let o = &built[i];
            let entries = spaced_entries(pg, o);
            let s = o.size.max(4.0);
            let cells: Vec<&str> = o.text.split('\t').collect();
            // (Each on its own, and no letter there already.)
            !o.code && !o.text.contains('$') && o.furniture.is_none() && l.y0 - o.y1 <= 3.5 * s
                && cells.len() == letters.len() && entries.len() == letters.len()
                && entries.iter().zip(&letters).all(|(e, a)| (e.1 + e.2 - a.1 - a.2).abs() <= 2.0 * s && e.0.chars().count() >= 2)
        });
        let Some(i) = named else {
            k += 1;
            continue;
        };
        let starts: Vec<f32> = spaced_entries(pg, &built[i]).iter().map(|e| e.1).collect();
        let letters = built.remove(k);
        let o = &mut built[if i > k { i - 1 } else { i }];
        let mut names: Vec<usize> = letters.glyphs.iter().copied().filter(|&g| !is_space_char(pg.glyphs[g].ch)).collect();
        names.sort_by(|&a, &b| pg.glyphs[a].x0.total_cmp(&pg.glyphs[b].x0));
        o.text = o.text.split('\t').zip(&names).map(|(t, &g)| format!("{} {}", pg.glyphs[g].ch, t.trim())).collect::<Vec<_>>().join("\t");
        for (&g, x) in names.iter().zip(starts) {
            let at = o.glyphs.iter().position(|&e| !names.contains(&e) && pg.glyphs[e].x0 >= x - 0.5).unwrap_or(o.glyphs.len());
            o.glyphs.insert(at, g);
        }
    }
}

/// A part's number set beside the middle of its two lines ("Teenagers feel
/// frustrated if they do not understand social / 0 8 . 3 / media.") opens the
/// first of them.
fn raise_centred_numbers(pg: &PageGlyphs, built: &mut Vec<LayoutLine>) {
    static NUMBER_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:\d\s*\d\s*\.\s*\d|\d{1,2}\.\d|\([a-z]{1,4}\))$").unwrap());
    let mut i = 0;
    while i < built.len() {
        let l = &built[i];
        let s = l.size.max(4.0);
        let beside = |dir: f32| {
            let off = |b: &LayoutLine| (b.baseline - l.baseline) * dir;
            let near = |b: &&LayoutLine| (0.25 * s..=0.95 * s).contains(&off(b)) && b.x0 > l.x1 && b.x0 - l.x1 <= 4.0 * s && !b.code && b.furniture.is_none();
            built.iter().enumerate().filter(|(_, b)| near(b)).min_by(|a, b| off(a.1).total_cmp(&off(b.1))).map(|(k, _)| k)
        };
        let pair = NUMBER_RE.is_match(&plain_line(&l.text)).then(|| (beside(-1.0), beside(1.0)));
        let Some((Some(a), Some(_))) = pair.filter(|p| matches!(p, (Some(a), Some(b)) if (built[*a].x0 - built[*b].x0).abs() <= 2.5)) else {
            i += 1;
            continue;
        };
        let number = built.remove(i);
        let first = &mut built[if a > i { a - 1 } else { a }];
        first.text = format!("{} {}", number.text.trim(), first.text);
        first.x0 = first.x0.min(number.x0);
        first.bold_lead = number.glyphs.first().is_some_and(|&g| pg.glyphs[g].bold);
        first.glyphs.splice(0..0, number.glyphs);
    }
}

/// `set` less every row of it that is a line of text reaching into it: a row
/// running on into letters outside `set` (see `touches_word`). The line's
/// raised and lowered glyphs, level with its letters, go with it.
fn without_text_lines(pg: &PageGlyphs, items: &[Item], set: Vec<usize>) -> Vec<usize> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for &k in &set {
        match rows.iter_mut().find(|row| same_line(items[row[0]].base, items[row[0]].size, &items[k])) {
            Some(row) => row.push(k),
            None => rows.push(vec![k]),
        }
    }
    let (lines, kept): (Vec<Vec<usize>>, Vec<Vec<usize>>) = rows.into_iter().partition(|row| touches_word(pg, items, row, &set));
    let level_with_line = |k: usize| lines.iter().flatten().any(|&j| items[k].y0 <= items[j].y1 && items[k].y1 >= items[j].y0);
    kept.into_iter().flatten().filter(|&k| !level_with_line(k)).collect()
}

/// The dots of the page's answer lines (ten or more in a row, evenly set):
/// they stand close over a tall formula and are no part of it (the "½" of an
/// integral's limit under one, CIE Further Jun 2023 P2 Q3).
fn leader_dots(pg: &PageGlyphs) -> std::collections::HashSet<usize> {
    let mut dots: Vec<usize> = (0..pg.glyphs.len()).filter(|&i| pg.glyphs[i].ch == '.').collect();
    dots.sort_by(|&a, &b| ((pg.glyphs[a].oy * 2.0).round(), pg.glyphs[a].x0).partial_cmp(&((pg.glyphs[b].oy * 2.0).round(), pg.glyphs[b].x0)).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = std::collections::HashSet::new();
    for run in dots.chunk_by(|&a, &b| {
        let (a, b) = (&pg.glyphs[a], &pg.glyphs[b]);
        (a.oy - b.oy).abs() <= 0.5 && b.x0 - a.x1 <= 0.8 * a.size.max(4.0)
    }) {
        if run.len() >= 10 {
            out.extend(run.iter().copied());
        }
    }
    out
}

/// The items `set` are letters inside a longer word on their own baseline:
/// another letter or digit of their size touches them there.
fn inside_word(pg: &PageGlyphs, items: &[Item], set: &[usize]) -> bool {
    touches_word(pg, items, set, set)
}

/// `item` is set on the line of text at `base` in type of `size`.
fn same_line(base: f32, size: f32, item: &Item) -> bool {
    (item.base - base).abs() < 0.1 * size && (item.size - size).abs() < 0.15 * size
}

/// A letter or digit outside `part`, on the baseline and in the size of the
/// items `row`, touches them: they are letters of a longer word.
fn touches_word(pg: &PageGlyphs, items: &[Item], row: &[usize], part: &[usize]) -> bool {
    if row.is_empty() {
        return false;
    }
    let members: Vec<Item> = row.iter().map(|&k| items[k].clone()).collect();
    let base = main_baseline(&members).0;
    let size = members.iter().map(|o| o.size).fold(0.0, f32::max).max(1.0);
    let (l, r) = members.iter().fold((f32::MAX, f32::MIN), |e, o| (e.0.min(o.lx0), e.1.max(o.lx1)));
    items.iter().enumerate().any(|(k, o)| {
        !part.contains(&k)
            && matches!(o.node, Node::G(g) if pg.glyphs[g].ch.is_alphanumeric())
            && same_line(base, size, o)
            && ((o.lx1 - l).abs() < 0.08 * size || (o.lx0 - r).abs() < 0.08 * size)
    })
}

/// A single ordinary bracket glyph (not an assembled tall delimiter).
fn is_bracket_glyph(pg: &PageGlyphs, it: &Item) -> bool {
    matches!(it.node, Node::G(i) if matches!(pg.glyphs[i].ch, '(' | ')' | '[' | ']'))
}

/// A letter glyph (a symbol a stacked number can belong to).
fn is_letter_item(pg: &PageGlyphs, it: &Item) -> bool {
    match &it.node {
        Node::G(i) => pg.glyphs[*i].ch.is_alphabetic(),
        Node::Accent(_, inner) => inner.iter().any(|n| matches!(n, Node::G(i) if pg.glyphs[*i].ch.is_alphabetic())),
        _ => false,
    }
}

/// Structures positioned on the math axis rather than a glyph baseline: a
/// stacked fraction, a matrix, cases, or delimiters around one of them.
fn axis_hung(n: &Node) -> bool {
    match n {
        Node::Frac(..) | Node::Matrix(..) | Node::Cases(..) => true,
        Node::BigOp { .. } => true,
        Node::Delim(_, _, inner) => inner.iter().any(axis_hung),
        _ => false,
    }
}

/// A full stop printed raised between two digits ("2·5", WJEC) is that
/// number's decimal point: it takes the digits' baseline, so it stays on
/// their line instead of starting one of its own. The point touches both
/// digits and sits above `group_lines`' row tolerance (0.18 of the size)
/// but below the digits' middle: WJEC raises it 3 pt in 11 pt text (0.27).
fn seat_raised_decimal_points(pg: &PageGlyphs, items: &mut [Item]) {
    let digit = |it: &Item| matches!(it.node, Node::G(g) if pg.glyphs[g].ch.is_ascii_digit());
    for d in 0..items.len() {
        if !matches!(items[d].node, Node::G(g) if pg.glyphs[g].ch == '.') {
            continue;
        }
        let dot = &items[d];
        let s = dot.size.max(4.0);
        // (Digits of the point's own row: a digit of another line can stand
        // at the same x, as in WJEC Maths Unit 1 Jun 2023 Q14's "1·25".)
        let below = |o: &Item| digit(o) && o.base - dot.base > 0.18 * s && o.base - dot.base < 0.45 * s;
        let left = items.iter().find(|o| below(o) && o.x1 >= dot.x0 - 0.3 * s && o.x1 <= dot.x0 + 0.1 * s);
        let right = items.iter().find(|o| below(o) && o.x0 >= dot.x1 - 0.1 * s && o.x0 <= dot.x1 + 0.4 * s);
        let (Some(l), Some(r)) = (left, right) else { continue };
        if (l.base - r.base).abs() <= 0.18 * s {
            let base = l.base;
            items[d].base = base;
        }
    }
}

/// A degree sign drawn from an origin set high (a ring of MathType's, Edexcel
/// Oct 2021 Q9's "cos(180n)°") stands on the baseline of what it follows.
fn seat_raised_degrees(pg: &PageGlyphs, items: &mut [Item]) {
    for d in 0..items.len() {
        if !matches!(items[d].node, Node::G(g) if pg.glyphs[g].ch == '°') {
            continue;
        }
        let ring = &items[d];
        let s = ring.size.max(4.0);
        let before = items
            .iter()
            .enumerate()
            .filter(|(k, o)| *k != d && o.x1 <= ring.x0 + 0.1 * s && ring.x0 - o.x1 <= 0.3 * s && o.base - ring.base > 0.18 * s && o.base - ring.base <= 0.8 * s && ring.cy() >= o.y0 - 0.35 * s && ring.cy() <= o.cy())
            .max_by(|a, b| a.1.x1.total_cmp(&b.1.x1));
        if let Some(base) = before.map(|(_, o)| o.base) {
            items[d].base = base;
        }
    }
}

/// A part's label, as the glyphs before a gap read without spaces ("b)",
/// "(ii)", "07b)"): a row it stands in holds its part's expression in its
/// gap (see `group_lines`).
static GAP_ROW_PART_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(&format!(r"^\d{{0,2}}\(?{PART_LABEL}\)$")).unwrap());
/// An allocation after a gap ("[3]", "(3)"), which does the same.
static GAP_ROW_MARK_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^[\[(]\d{1,2}[\])]$").unwrap());

/// Group page items into visual lines: baseline rows, with small raised /
/// lowered items attached to the adjacent larger row as scripts.
fn group_lines(pg: &PageGlyphs, mut items: Vec<Item>) -> Vec<Vec<Item>> {
    if items.is_empty() {
        return Vec::new();
    }
    seat_raised_decimal_points(pg, &mut items);
    seat_raised_degrees(pg, &mut items);
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| items[a].base.partial_cmp(&items[b].base).unwrap_or(std::cmp::Ordering::Equal));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut row_base: Vec<f32> = Vec::new();
    // A stacked fraction hangs from the math axis, and how far its bar sits
    // above the text baseline depends on its parts (a radical denominator
    // lifts it): its estimated baseline is not exact, so fractions are placed
    // after the glyph rows exist. So is an enlarged sign set without limits,
    // centred on the axis of its line: WJEC lowers a 25 pt integral 7.4 pt.
    let big_sign = |it: &Item| it.force_base && matches!(it.node, Node::G(g) if is_big_operator(pg.glyphs[g].ch));
    let on_axis = |it: &Item| axis_hung(&it.node) || big_sign(it);
    // (A big operator, with limits or without, is enlarged.)
    let enlarged = |it: &Item| matches!(it.node, Node::BigOp { .. }) || big_sign(it);
    for &i in &order {
        let it = &items[i];
        if on_axis(it) {
            continue;
        }
        let tol = 0.18 * it.size.max(4.0);
        match row_base.last() {
            Some(&b) if (it.base - b).abs() <= tol => {
                rows.last_mut().unwrap().push(i);
                let r = rows.last().unwrap();
                *row_base.last_mut().unwrap() = r.iter().map(|&k| items[k].base).sum::<f32>() / r.len() as f32;
            }
            _ => {
                rows.push(vec![i]);
                row_base.push(it.base);
            }
        }
    }
    // A fraction joins the row whose baseline lies near its axis and whose
    // glyphs sit beside it within its height; otherwise it starts its own row
    // (or shares one with fractions on the same axis).
    let glyph_rows = rows.len();
    // A big operator is enlarged: the text it is set in is full size, never
    // a row of its own limits' script ("lim" over "δx→0" beside Σ).
    let body = median(items.iter().filter(|it| matches!(it.node, Node::G(g) if pg.glyphs[g].ch.is_alphanumeric())).map(|it| it.size).collect()).max(4.0);
    let text_rows: Vec<bool> = rows.iter().map(|r| r.iter().any(|&k| items[k].size >= 0.8 * body)).collect();
    for &i in &order {
        let it = &items[i];
        if !on_axis(it) {
            continue;
        }
        let s = it.size.max(4.0);
        let big_op = enlarged(it);
        let text_beside = big_op
            && (0..glyph_rows).any(|ri| {
                let b = row_base[ri];
                text_rows[ri] && b >= it.y0 && b <= it.y1 && rows[ri].iter().any(|&k| hgap(&items[k], it) <= 3.0 * s && items[k].cy() >= it.y0 && items[k].cy() <= it.y1)
            });
        let mut best: Option<(usize, f32)> = None;
        for ri in 0..glyph_rows {
            let b = row_base[ri];
            let d = b - it.base;
            if d < -0.35 * s || d > 0.45 * s || b < it.y0 || b > it.y1 {
                continue;
            }
            if text_beside && !text_rows[ri] {
                continue;
            }
            let beside = rows[ri].iter().any(|&k| {
                let o = &items[k];
                hgap(o, it) <= 3.0 * s && o.cy() >= it.y0 && o.cy() <= it.y1
            });
            if beside && best.map(|(_, bd)| d.abs() < bd).unwrap_or(true) {
                best = Some((ri, d.abs()));
            }
        }
        // One set off its line, up or down, stands in the hole left for it
        // there, next to a sign that wants it: "0 < x < π/2," with π/2 a line
        // height up (Edexcel FP2 Jun 2005 Q2).
        if best.is_none() && matches!(it.node, Node::Frac(..)) {
            let wants = |k: usize| matches!(items[k].node, Node::G(g) if matches!(pg.glyphs[g].ch, '<' | '>' | '≤' | '≥' | '⩽' | '⩾' | '=' | '+' | '−' | '×'));
            best = (0..glyph_rows)
                .filter(|&ri| {
                    let b = row_base[ri];
                    let apart = |k: &&usize| items[**k].x1 <= it.x0 + 1.0 || items[**k].x0 >= it.x1 - 1.0;
                    let left = rows[ri].iter().filter(|&&k| items[k].x1 <= it.x0 + 1.0).max_by(|&&a, &&b| items[a].x1.total_cmp(&items[b].x1));
                    let right = rows[ri].iter().filter(|&&k| items[k].x0 >= it.x1 - 1.0).min_by(|&&a, &&b| items[a].x0.total_cmp(&items[b].x0));
                    let asked = left.is_some_and(|&k| wants(k) && it.x0 - items[k].x1 <= 1.2 * s) || right.is_some_and(|&k| wants(k) && items[k].x0 - it.x1 <= 1.2 * s);
                    left.is_some() && right.is_some() && asked && rows[ri].iter().all(|k| apart(&k)) && (b - it.base).abs() <= 1.3 * s && b > it.y0 && b - 0.7 * s < it.y1 - 1.0
                })
                .map(|ri| (ri, (row_base[ri] - it.base).abs()))
                .min_by(|a, b| a.1.total_cmp(&b.1));
        }
        // No neighbour beside it: the plain baseline rule (table cells, a
        // display line of fractions).
        if best.is_none() {
            for ri in 0..rows.len() {
                let d = (row_base[ri] - it.base).abs();
                if d <= 0.18 * s && best.map(|(_, bd)| d < bd).unwrap_or(true) {
                    best = Some((ri, d));
                }
            }
        }
        match best {
            Some((ri, _)) => rows[ri].push(i),
            None => {
                rows.push(vec![i]);
                row_base.push(it.base);
            }
        }
    }
    // Full-size rows side by side whose baselines differ slightly are one
    // line: an embedded equation object is vertically centred on its text
    // line, not baseline-aligned ("C" beside a taller r(x/y)^(1/3)). A big
    // operator likewise spans the rows set beside it within its height
    // ("K ∫₀⁹ e^{x/9} …" with K centred on the sign, the integrand on its own
    // baseline).
    loop {
        let ext = |r: &Vec<usize>| {
            let mut e = (f32::MAX, f32::MIN, 0.0f32);
            for &k in r {
                e.0 = e.0.min(items[k].x0);
                e.1 = e.1.max(items[k].x1);
                if !enlarged(&items[k]) {
                    e.2 = e.2.max(items[k].size);
                }
            }
            e
        };
        let spans = |a: usize, b: usize, s: f32| {
            rows[a].iter().any(|&t| {
                let op = &items[t];
                matches!(op.node, Node::BigOp { .. })
                    && rows[b].iter().any(|&k| {
                        let o = &items[k];
                        o.size >= 0.8 * s && o.cy() > op.y0 && o.cy() < op.y1 && hgap(o, op) <= 1.5 * s
                    })
            })
        };
        // Row x has items both sides of the span (x0, x1) and none across
        // it, and is the span's line: the span fills the gap, within 2 em, as
        // a symbol or a fraction set off the baseline fills its place in a
        // sentence (AQA Physics 2015 Q1's "Tick (✓)", the fraction in physics
        // '18 Q9's "What is the ratio … ?"), or row x is a part's label row,
        // a part label before the gap or an allocation after it (WJEC's "b)
        // … [3]"). A chart's data labels at different heights stand in wide
        // gaps of each other's rows (Edexcel-A Economics Jun 2021 Q5).
        let in_gap = |x: usize, (x0, x1): (f32, f32), s: f32| {
            let r = &rows[x];
            if r.iter().any(|&k| items[k].x1 > x0 && items[k].x0 < x1) {
                return false;
            }
            let side = |before: bool| -> Vec<usize> {
                let mut ks: Vec<usize> = r.iter().copied().filter(|&k| if before { items[k].x1 <= x0 } else { items[k].x0 >= x1 }).collect();
                ks.sort_by(|&a, &b| items[a].x0.total_cmp(&items[b].x0));
                ks
            };
            let (before, after) = (side(true), side(false));
            let (Some(&last), Some(&next)) = (before.last(), after.first()) else { return false };
            let text = |ks: &[usize]| -> String { ks.iter().filter_map(|&k| if let Node::G(g) = items[k].node { Some(pg.glyphs[g].ch) } else { None }).filter(|c| !c.is_whitespace()).collect() };
            items[next].x0 - items[last].x1 - (x1 - x0) <= 2.0 * s || GAP_ROW_PART_RE.is_match(&text(&before)) || GAP_ROW_MARK_RE.is_match(&text(&after))
        };
        let mut pair: Option<(usize, usize)> = None;
        'find: for a in 0..rows.len() {
            for b in (a + 1)..rows.len() {
                let (ea, eb) = (ext(&rows[a]), ext(&rows[b]));
                let s = ea.2.max(eb.2).max(4.0);
                if ea.2 > 0.0 && eb.2 > 0.0 && ea.2.min(eb.2) < 0.8 * s {
                    continue;
                }
                let gap = if ea.1 <= eb.0 {
                    eb.0 - ea.1
                } else if eb.1 <= ea.0 {
                    ea.0 - eb.1
                } else {
                    // A row set in a gap of the other, a little off its
                    // baseline, is the same line: WJEC sets a part's
                    // expression 3.2 pt below its label and allocation.
                    if (row_base[a] - row_base[b]).abs() <= 0.45 * s && (in_gap(a, (eb.0, eb.1), s) || in_gap(b, (ea.0, ea.1), s)) {
                        pair = Some((a, b));
                        break 'find;
                    }
                    continue;
                };
                let near = (row_base[a] - row_base[b]).abs() <= 0.25 * s && gap <= 3.0 * s;
                if near || spans(a, b, s) || spans(b, a, s) {
                    pair = Some((a, b));
                    break 'find;
                }
            }
        }
        let Some((a, b)) = pair else { break };
        let moved = rows.remove(b);
        row_base.remove(b);
        rows[a].extend(moved);
        let r = &rows[a];
        let full: Vec<f32> = r.iter().filter(|&&k| !items[k].force_base).map(|&k| items[k].base).collect();
        if !full.is_empty() {
            row_base[a] = full.iter().sum::<f32>() / full.len() as f32;
        }
    }
    // (An enlarged sign is no measure of its line's text size: a line of
    // text beside it is no script of the sign's size.)
    // (Nor is a sign from a larger font: the 16 pt "⇌" of an 11 pt equation,
    // AQA Chemistry Jun 2017 P1 Q5, left its subscripts on a line of their own.)
    let row_size: Vec<f32> = rows
        .iter()
        .map(|r| {
            let largest = |keep: &dyn Fn(&Item) -> bool| r.iter().map(|&k| &items[k]).filter(|it| !big_sign(it) && keep(it)).map(|it| it.size).fold(0.0, f32::max);
            let sign = |it: &Item| matches!(it.node, Node::G(g) if matches!(pg.glyphs[g].ch, '⇌' | '→' | '←' | '↔' | '⇒' | '⇔'));
            let text = largest(&|it| !sign(it));
            if text > 0.0 { text } else { largest(&|_| true) }
        })
        .collect();
    let mut target = vec![0usize; items.len()];
    for (ri, r) in rows.iter().enumerate() {
        for &k in r {
            target[k] = ri;
        }
    }
    // Script clusters: horizontally contiguous small items within one row
    // move together to the adjacent larger row they decorate.
    for (own, r) in rows.iter().enumerate() {
        let mut xs: Vec<usize> = r.clone();
        xs.sort_by(|&a, &b| items[a].x0.partial_cmp(&items[b].x0).unwrap_or(std::cmp::Ordering::Equal));
        let mut clusters: Vec<Vec<usize>> = Vec::new();
        for &k in &xs {
            match clusters.last_mut() {
                Some(c) if hgap(&items[*c.last().unwrap()], &items[k]) <= 0.7 * items[k].size.max(items[*c.last().unwrap()].size) => c.push(k),
                _ => clusters.push(vec![k]),
            }
        }
        for c in clusters {
            // A script's size is its text's: brackets around a script are
            // often set at the body size (e^{f(x_n)} with Symbol parentheses).
            let text_size = c.iter().filter(|&&k| !is_bracket_glyph(pg, &items[k])).map(|&k| items[k].size).fold(0.0, f32::max);
            let csize = if text_size > 0.0 { text_size } else { c.iter().map(|&k| items[k].size).fold(0.0, f32::max) };
            let cbase = c.iter().map(|&k| items[k].base).sum::<f32>() / c.len() as f32;
            let first = c[0];
            let last = *c.last().unwrap();
            let numeric = c.iter().all(|&k| is_stack_numeral(pg, &items[k]));
            let mut best: Option<(usize, f32)> = None;
            for (hi, hr) in rows.iter().enumerate() {
                if hi == own {
                    continue;
                }
                let hs = row_size[hi];
                let d = cbase - row_base[hi];
                // A full-size number stacked within about two thirds of an
                // em above or below a symbol (Word nuclide notation: 235
                // over 92 before U) is a prescript; rows that close are
                // never separate lines of text.
                // (A little further where the other of the two stands as far on
                // its other side: AQA Physics Jun 2019 P1 Q30's ²₁H.)
                let twin = || {
                    rows.iter().enumerate().any(|(o, r)| {
                        let e = row_base[o] - row_base[hi];
                        o != own && o != hi && e * d < 0.0 && (e.abs() - d.abs()).abs() <= 0.2 * hs && r.iter().any(|&k| is_stack_numeral(pg, &items[k]) && (items[k].x1 - items[last].x1).abs() <= 2.0)
                    })
                };
                let stacked = numeric && csize > 0.88 * hs && d.abs() >= 0.3 * hs && (d.abs() <= 0.7 * hs || d.abs() <= 0.8 * hs && twin());
                if stacked {
                    let host = hr.iter().any(|&k| {
                        let h = &items[k];
                        is_letter_item(pg, h) && hgap(&items[last], h) <= 0.5 * hs && h.x0 >= items[last].x1 - 0.5 * hs
                    });
                    if host && best.map(|(_, bd)| d.abs() < bd).unwrap_or(true) {
                        best = Some((hi, d.abs()));
                    }
                    continue;
                }
                // A superscript set at the text's own size (AQA Further Jun
                // 2019 Q9's "re^{iθ}", its i at 12 pt raised 3.9 pt) is told
                // by its place: a few characters raised a quarter to half an
                // em, set tight after a letter of a row of its own size (never
                // a subscript's). Two lines of text never stand that close
                // beside each other.
                let raised_tight = c.len() <= 3
                    && csize <= 1.15 * hs
                    && d <= -0.25 * hs
                    && d >= -0.45 * hs
                    && hr.iter().any(|&k| {
                        let h = &items[k];
                        is_letter_item(pg, h) && h.size >= 0.88 * hs && hgap(&items[first], h) <= 0.15 * hs && h.x1 <= items[first].x0 + 0.1 * hs
                    });
                if csize > 0.88 * hs && !raised_tight {
                    continue;
                }
                if d.abs() < 0.1 * hs {
                    continue;
                }
                // Scripts follow their base (left end adjacent); prescripts
                // precede it (right end adjacent). A tall host (big
                // delimiter, stacked fraction) raises/lowers its scripts in
                // proportion to its own extent.
                let adjacent = hr.iter().any(|&k| {
                    let h = &items[k];
                    let up = (0.85 * hs).max(h.base - h.y0 + 0.35 * csize);
                    let down = (0.6 * hs).max(h.y1 - h.base + 0.5 * csize);
                    h.size > csize
                        && d >= -up
                        && d <= down
                        && (hgap(&items[first], h) <= 0.9 * hs && h.x1 <= items[first].x0 + 0.5 * hs || hgap(&items[last], h) <= 0.5 * hs && h.x0 >= items[last].x1 - 0.5 * hs)
                });
                if !adjacent && !raised_tight {
                    continue;
                }
                if best.map(|(_, bd)| d.abs() < bd).unwrap_or(true) {
                    best = Some((hi, d.abs()));
                }
            }
            if let Some((hi, _)) = best {
                for &k in &c {
                    target[k] = hi;
                }
            }
        }
    }
    // A script attached to a row that itself moved (the subscript n of an
    // exponent f(x_n)) follows that row to its final line. A row has moved
    // when all its items end on one line, together or by way of other rows:
    // the square of mp1_t Q10's (x − 2)² went to its own bracket's row and
    // then on, and the square on the x of (e²)^{x² − 4x + 5}, set on the
    // same exponent row, stayed behind as a line of its own. Rows set on each
    // other (a "1ˢᵗ" standing alone: "st" on the 1, the 1 a prescript of the
    // s) end together, on the row first reached.
    fn row_lands(r: usize, rows: &[Vec<usize>], target: &[usize], memo: &mut [Option<usize>], open: &mut [bool]) -> usize {
        if let Some(d) = memo[r] {
            return d;
        }
        if open[r] {
            return r;
        }
        open[r] = true;
        let mut ends = rows[r].iter().map(|&k| if target[k] == r { r } else { row_lands(target[k], rows, target, memo, open) });
        let first = ends.next().unwrap_or(r);
        let d = if first != r && ends.all(|e| e == first) { first } else { r };
        memo[r] = Some(d);
        d
    }
    let mut memo = vec![None; rows.len()];
    let mut open = vec![false; rows.len()];
    let lands: Vec<usize> = target.iter().map(|&t| row_lands(t, &rows, &target, &mut memo, &mut open)).collect();
    let mut out: Vec<Vec<Item>> = vec![Vec::new(); rows.len()];
    for (i, it) in items.into_iter().enumerate() {
        out[lands[i]].push(it);
    }
    out.into_iter().filter(|r| !r.is_empty()).collect()
}

/// Parse a box of items into nodes: the base sequence plus attached scripts.
/// Returns (nodes, baseline, size, unplaced count).
fn parse_box(pg: &PageGlyphs, items: Vec<Item>) -> (Vec<Node>, f32, f32, usize) {
    parse_box_in(pg, items, false)
}

/// [`parse_box`] of a box that is itself a script (`in_script`): there a
/// smaller character on its neighbour's baseline is no subscript of it (the
/// θ of "e^{iθ}" beside its full-size i, AQA Further Jun 2019 Q9).
fn parse_box_in(pg: &PageGlyphs, items: Vec<Item>, in_script: bool) -> (Vec<Node>, f32, f32, usize) {
    if items.is_empty() {
        return (Vec::new(), 0.0, 0.0, 0);
    }
    let (b, s) = main_baseline(&items);
    let s = s.max(1.0);
    #[derive(PartialEq, Clone, Copy)]
    enum Role {
        Base,
        Sup,
        Sub,
    }
    // Set tight after: the ink or the advance of one abuts the other's (a
    // "1" inks well inside its advance).
    let abuts = |it: &Item, o: &Item| [it.x0 - o.x1, it.lx0 - o.lx1].iter().any(|&gap| gap >= -0.1 * s && gap <= 0.12 * s);
    // A subscript never opens with a stop, and a run of stops set small
    // after a word is an answer line's leader ("Answer ………" in Edexcel A
    // Biology Jun 2021). A lone stop inside a subscript is its decimal point.
    let stop = |it: &Item| matches!(it.node, Node::G(g) if matches!(pg.glyphs[g].ch, '.' | '…'));
    let leader = |it: &Item| {
        matches!(it.node, Node::G(g) if pg.glyphs[g].ch == '…') || stop(it) && items.iter().any(|q| !std::ptr::eq(q, it) && stop(q) && (abuts(q, it) || abuts(it, q)))
    };
    let mut roles: Vec<Role> = items
        .iter()
        .map(|it| {
            if it.force_base {
                return Role::Base;
            }
            // The pointer of "Turn over ►" is set smaller and lower than its
            // words, and is no script (AQA Further Jun 2025).
            if matches!(it.node, Node::G(g) if matches!(pg.glyphs[g].ch, '►' | '▶' | '◄' | '◀')) {
                return Role::Base;
            }
            // A stacked fraction whose parts span the line's baseline, its bar
            // on the text's maths axis, stands on the line however small its
            // parts ("is 11/25" in Edexcel M2 Jan 2009). An exponent fraction
            // stands clear above the baseline, its bar higher; a subscript
            // fraction's bar is lower. (`build_fractions` sets a fraction's
            // base 0.27 of its size below its bar.)
            if matches!(it.node, Node::Frac(..)) {
                let bar = it.base - 0.27 * it.size;
                if it.y0 < b - 0.4 * s && it.y1 > b + 0.1 * s && (b - 0.5 * s..=b - 0.15 * s).contains(&bar) {
                    return Role::Base;
                }
            }
            let d = it.base - b;
            let small = it.size < 0.9 * s;
            // Full-size stacked numbers (see group_lines) sit at least
            // 0.3 em off the line; rows nearer than that were merged as one.
            let stacked = !small && d.abs() >= 0.3 * s && (is_stack_numeral(pg, it) || is_bracket_glyph(pg, it));
            // A reduced-size character set tight against the letter before
            // it, (almost) on that letter's baseline, is its subscript: Word
            // drops E_k's k by under half a point.
            let tight_sub = !in_script
                && it.size < 0.8 * s
                && d > -0.05 * s
                && !stop(it)
                && items.iter().any(|o| {
                    o.size >= 0.9 * s
                        && (o.base - b).abs() < 0.1 * s
                        && abuts(it, o)
                        && matches!(o.node, Node::G(g) if pg.glyphs[g].ch.is_alphabetic())
                });
            // (A superscript at the text's own size, see group_lines: the
            // character raised a quarter to half an em and set tight after a
            // letter on the line, where at most three stand at that height.
            // Smaller characters after it are scripts by their size, the θ
            // of "e^{iθ}".)
            let raised_tight = !small
                && (-0.45 * s..=-0.25 * s).contains(&d)
                && items.iter().filter(|q| (q.base - it.base).abs() < 0.05 * s && q.x0 >= it.x0 - 0.05 * s && q.x0 <= it.x1 + 3.0 * s).count() <= 3
                && items.iter().any(|o| {
                    o.size >= 0.9 * s && (o.base - b).abs() < 0.1 * s && abuts(it, o) && matches!(o.node, Node::G(g) if pg.glyphs[g].ch.is_alphabetic())
                });
            if small && d < -0.14 * s || stacked && d < 0.0 || raised_tight {
                Role::Sup
            } else if small && d > 0.07 * s || stacked && d > 0.0 || tight_sub {
                Role::Sub
            } else {
                Role::Base
            }
        })
        .collect();
    // The rest of such a subscript follows its first character at the same
    // size and depth, each set tight after the one before ("14" of C₆H₁₄,
    // "2n–2" of CₙH₂ₙ₋₂).
    let mut by_x: Vec<usize> = (0..items.len()).collect();
    by_x.sort_by(|&x, &y| items[x].x0.partial_cmp(&items[y].x0).unwrap_or(std::cmp::Ordering::Equal));
    for &i in &by_x {
        let it = &items[i];
        if roles[i] != Role::Base || it.force_base || it.size >= 0.8 * s || leader(it) {
            continue;
        }
        let continues = items.iter().enumerate().any(|(k, q)| {
            roles[k] == Role::Sub && (q.size - it.size).abs() <= 0.15 * it.size && (q.base - it.base).abs() < 0.05 * s && abuts(it, q)
        });
        if continues {
            roles[i] = Role::Sub;
        }
    }
    // Small capitals ("ROMEO" set as a capital and smaller letters) stand on
    // the line itself, three or more after a capital: a word, no subscript.
    for at in 0..by_x.len() {
        let small_letter = |i: usize| {
            roles[i] == Role::Sub && !items[i].force_base && (items[i].base - b).abs() < 0.03 * s && matches!(items[i].node, Node::G(g) if pg.glyphs[g].ch.is_alphabetic() && !pg.glyphs[g].italic)
        };
        let run: Vec<usize> = by_x[at..].iter().copied().take_while(|&i| small_letter(i)).collect();
        let capital = at > 0 && matches!(items[by_x[at - 1]].node, Node::G(g) if pg.glyphs[g].ch.is_uppercase() && !pg.glyphs[g].italic);
        if run.len() >= 3 && capital {
            for i in run {
                roles[i] = Role::Base;
            }
        }
    }
    let mut base_idx: Vec<usize> = (0..items.len()).filter(|&i| roles[i] == Role::Base).collect();
    base_idx.sort_by(|&x, &y| items[x].x0.partial_cmp(&items[y].x0).unwrap_or(std::cmp::Ordering::Equal));
    let mut script_idx: Vec<usize> = (0..items.len()).filter(|&i| roles[i] != Role::Base).collect();
    script_idx.sort_by(|&x, &y| items[x].x0.partial_cmp(&items[y].x0).unwrap_or(std::cmp::Ordering::Equal));
    let mut groups: Vec<(Role, Vec<usize>)> = Vec::new();
    for &k in &script_idx {
        let r = roles[k];
        if let Some((_, gv)) = groups.iter_mut().rev().find(|(gr, _)| *gr == r) {
            let last = *gv.last().unwrap();
            let gap = items[k].x0 - items[last].x1;
            // (An italic letter's tail may reach under the script before it:
            // the y of "12x³y²", AQA GCSE Nov 2017 Q15.)
            let between = base_idx.iter().map(|&bi| &items[bi]).any(|o| o.x0 >= items[last].x1 - 0.3 && o.x1 <= items[k].x0 + 0.3 || o.cx() > items[last].x1 && o.cx() < items[k].x0);
            if gap <= 0.55 * s && !between {
                gv.push(k);
                continue;
            }
        }
        groups.push((r, vec![k]));
    }
    let mut subs: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    let mut sups: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    let mut pre_sub: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    let mut pre_sup: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    let mut unplaced: Vec<usize> = Vec::new();
    // A number set tight before a capital letter and a word space after what
    // comes before it is that symbol's ("the ¹H spectra", "the isotope
    // ²³⁸U"), and so is the number over or under it.
    let numbers_symbol = |members: &[usize], room: f32| {
        let gx0 = members.iter().map(|&k| items[k].x0).fold(f32::MAX, f32::min);
        let gx1 = members.iter().map(|&k| items[k].x1).fold(f32::MIN, f32::max);
        let number = members.iter().all(|&k| matches!(items[k].node, Node::G(g) if pg.glyphs[g].ch.is_ascii_digit()));
        let right = base_idx.iter().copied().filter(|&bi| items[bi].x0 >= gx1 - 0.2 * s).min_by(|&x, &y| items[x].x0.total_cmp(&items[y].x0));
        let left = base_idx.iter().copied().filter(|&bi| items[bi].x0 < gx0 && items[bi].x1 <= gx0 + 0.2 * s).max_by(|&x, &y| items[x].x1.total_cmp(&items[y].x1));
        // (Nothing is raised on an opening bracket or a sign.)
        let bare = |bi: usize| matches!(items[bi].node, Node::G(g) if matches!(pg.glyphs[g].ch, '(' | '[' | '+' | '=' | '→'));
        let spaced = left.is_none_or(|bi| bare(bi) || gx0 - items[bi].x1 > 0.12 * s && (gx0 - items[bi].x1 > 0.2 * s || space_glyph_between(pg, items[bi].x1 - 0.3, gx0 + 0.3, b, s)));
        let particle = left.is_none_or(bare);
        let letter = |bi: usize| match items[bi].node {
            Node::G(g) if pg.glyphs[g].ch.is_ascii_alphabetic() && !pg.glyphs[g].italic => Some(pg.glyphs[g].ch),
            _ => None,
        };
        // (Set a little way off, it is an element's: "states of ⁵⁹₂₇ Co".)
        let element = |bi: usize| {
            let mut name = String::new();
            let mut end = items[bi].x0;
            for o in base_idx.iter().copied().filter(|&o| items[o].x0 >= items[bi].x0) {
                let Some(c) = letter(o).filter(|_| items[o].x0 - end <= 0.1 * s) else { break };
                name.push(c);
                end = items[o].x1;
            }
            is_element(&name)
        };
        // (A 1 has wide room of its own: its advance meets the letter's.)
        let glx1 = members.iter().map(|&k| items[k].lx1).fold(f32::MIN, f32::max);
        let symbol = right.is_some_and(|bi| {
            let gap = (items[bi].x0 - gx1).min(if spaced && (items[bi].lx0 - glx1).abs() <= 0.05 * s { 0.1 * s } else { f32::MAX });
            letter(bi).is_some_and(|c| c.is_ascii_uppercase() || particle && matches!(c, 'n' | 'p' | 'e')) && (gap <= room * s || gap <= 0.45 * s && element(bi))
        });
        (number && symbol && spaced, gx0, gx1)
    };
    // One label over another, tight before a letter and a word space after
    // the text before them, are both that letter's: "of ¹₀n", and the
    // notation itself, "in the form ᴬ_Z X".
    let label_before = |members: &[usize]| {
        let (_, gx0, gx1) = numbers_symbol(members, 0.15);
        let chars: Vec<char> = members.iter().filter_map(|&k| if let Node::G(g) = items[k].node { Some(pg.glyphs[g].ch) } else { None }).collect();
        let label = chars.len() == members.len() && (chars.iter().all(char::is_ascii_digit) || matches!(chars.as_slice(), [c] if c.is_ascii_uppercase()));
        let letter = |bi: usize| matches!(items[bi].node, Node::G(g) if pg.glyphs[g].ch.is_ascii_alphabetic());
        let before = base_idx.iter().any(|&bi| letter(bi) && (-0.2 * s..=0.25 * s).contains(&(items[bi].x0 - gx1)));
        let left = base_idx.iter().copied().filter(|&bi| items[bi].x0 < gx0).max_by(|&x, &y| items[x].x1.total_cmp(&items[y].x1));
        let spaced = left.is_none_or(|bi| gx0 - items[bi].x1 > 0.2 * s || gx0 - items[bi].x1 > 0.08 * s && space_glyph_between(pg, items[bi].x1 - 0.3, gx0 + 0.3, b, s));
        (label && before && spaced, gx0, gx1)
    };
    let labels: Vec<(bool, f32, f32)> = groups.iter().map(|(_, m)| label_before(m)).collect();
    let tight: Vec<(bool, f32, f32)> = groups.iter().map(|(_, m)| numbers_symbol(m, 0.15)).collect();
    let of_symbol: Vec<bool> = groups
        .iter()
        .enumerate()
        .map(|(n, (role, m))| {
            let (_, x0, x1) = tight[n];
            let paired = labels[n].0 && groups.iter().zip(&labels).any(|((r, _), t)| r != role && t.0 && t.1 < x1 && x0 < t.2);
            paired || tight[n].0 || numbers_symbol(m, 0.8).0 && groups.iter().zip(&tight).any(|((r, _), t)| r != role && t.0 && t.1 < x1 && x0 < t.2)
        })
        .collect();
    for (n, (role, members)) in groups.iter().enumerate() {
        let gx0 = members.iter().map(|&k| items[k].x0).fold(f32::MAX, f32::min);
        let gx1 = members.iter().map(|&k| items[k].x1).fold(f32::MIN, f32::max);
        let left = base_idx
            .iter()
            .copied()
            .filter(|&bi| items[bi].x1 <= gx0 + 0.35 * s && items[bi].x0 < gx0)
            .max_by(|&x, &y| items[x].x1.partial_cmp(&items[y].x1).unwrap_or(std::cmp::Ordering::Equal));
        let right = base_idx
            .iter()
            .copied()
            .filter(|&bi| items[bi].x0 >= gx1 - 0.35 * s)
            .min_by(|&x, &y| items[x].x0.partial_cmp(&items[y].x0).unwrap_or(std::cmp::Ordering::Equal));
        // Measured from the base's own scripts placed so far (E_k^{1.5}: the
        // exponent follows the subscript, not the E).
        let left_gap = left
            .map(|bi| {
                let reach = subs.get(&bi).into_iter().chain(sups.get(&bi)).flatten().fold(items[bi].x1, |x, &m| x.max(items[m].x1));
                gx0 - reach
            })
            .unwrap_or(f32::MAX);
        let right_gap = right.map(|bi| items[bi].x0 - gx1).unwrap_or(f32::MAX);
        // A full-size stacked number belongs to the symbol after it.
        let stacked_pre = of_symbol[n]
            || members.iter().all(|&k| items[k].size >= 0.9 * s && is_stack_numeral(pg, &items[k]))
                && right.is_some_and(|bi| is_letter_item(pg, &items[bi]))
                && right_gap <= 0.5 * s;
        // A limit set centred under an operator name ("δx→0" under "lim")
        // is that operator's subscript.
        let under_op = if *role == Role::Sub { limit_operator_over(pg, &items, &base_idx, 0.5 * (gx0 + gx1), s) } else { None };
        if let Some(last) = under_op {
            subs.entry(last).or_default().extend(members.iter().copied());
        } else if stacked_pre {
            let map = if *role == Role::Sub { &mut pre_sub } else { &mut pre_sup };
            map.entry(right.unwrap()).or_default().extend(members.iter().copied());
        } else if left.is_some() && left_gap <= 0.7 * s && !(right_gap < 0.15 * s && left_gap > 0.35 * s) {
            let map = if *role == Role::Sub { &mut subs } else { &mut sups };
            map.entry(left.unwrap()).or_default().extend(members.iter().copied());
        } else if right.is_some() && right_gap <= 0.4 * s {
            let map = if *role == Role::Sub { &mut pre_sub } else { &mut pre_sup };
            map.entry(right.unwrap()).or_default().extend(members.iter().copied());
        } else {
            unplaced.extend(members.iter().copied());
        }
    }
    let mut seq = base_idx.clone();
    seq.extend(unplaced.iter().copied());
    seq.sort_by(|&x, &y| items[x].x0.partial_cmp(&items[y].x0).unwrap_or(std::cmp::Ordering::Equal));
    let sub_nodes = |v: &Vec<usize>| -> Vec<Node> { parse_box_in(pg, v.iter().map(|&k| items[k].clone()).collect(), true).0 };
    let mut nodes = Vec::new();
    let mut prev_right: Option<(f32, f32, f32)> = None; // (tight right, loose right, centre)
    // An upright letter whose following letters spell a function name
    // exactly ("sin" in "i sin θ"): letters of one word abut, so any clear
    // advance gap before the name is a word space, however thin.
    let upright_letter = |k: usize| matches!(items[k].node, Node::G(g) if pg.glyphs[g].ch.is_ascii_alphabetic() && !pg.glyphs[g].italic);
    let letter_item = |k: usize| matches!(items[k].node, Node::G(g) if pg.glyphs[g].ch.is_alphabetic());
    // (Glyphs of one word abut; a number set a clear gap before a word is a
    // quantity and its unit: "200 N".)
    let digit_item = |k: usize| matches!(items[k].node, Node::G(g) if pg.glyphs[g].ch.is_ascii_digit());
    let starts_function_name = |at: usize| {
        let mut name = String::new();
        let mut j = at;
        while j < seq.len() && upright_letter(seq[j]) && (j == at || items[seq[j]].lx0 - items[seq[j - 1]].lx1 <= 0.03 * s) {
            if let Node::G(g) = items[seq[j]].node {
                name.push(pg.glyphs[g].ch);
            }
            j += 1;
        }
        FUNCTION_NAMES.contains(&name.as_str())
    };
    for (pos, &k) in seq.iter().enumerate() {
        let it = &items[k];
        // A prescript stands before its base: the gap before them is the
        // gap before the prescript (¹₁p after "+", not a wide space).
        let (ix0, ilx0) = pre_sub
            .get(&k)
            .into_iter()
            .chain(pre_sup.get(&k))
            .flatten()
            .fold((it.x0, it.lx0), |(a, l), &m| (a.min(items[m].x0), l.min(items[m].lx0)));
        // Closing punctuation takes a clear word space, not a kern (a ratio
        // colon is spaced on both sides, so it is not one).
        let closing = matches!(it.node, Node::G(g) if matches!(pg.glyphs[g].ch, ',' | '.' | ';' | ')' | ']'));
        if let Some((pr, plr, pc)) = prev_right {
            let gap = ix0 - pr;
            let loose_gap = ilx0 - plr;
            // (A typed space may sit under an italic overhang: "of the", or
            // the swash of an italic f reaching back over it: "is f".)
            let origin = if pre_sub.contains_key(&k) || pre_sup.contains_key(&k) || it.glyphs.is_empty() {
                ix0
            } else {
                it.glyphs.iter().map(|&g| pg.glyphs[g].ox).fold(f32::MAX, f32::min).max(ix0)
            };
            if gap > 2.2 * s {
                nodes.push(Node::Gap);
            } else if loose_gap > 0.9 * s {
                nodes.push(Node::WideSpace);
            } else if space_glyph_between(pg, pr.min(pc.max(pr - 0.3 * s)), origin, b, s)
                || pos > 0 && letter_item(k) && subs.get(&seq[pos - 1]).into_iter().chain(sups.get(&seq[pos - 1])).flatten().any(|&m| space_glyph_between(pg, pr - 0.3, origin, items[m].base, s))
                || !closing && generated_space_between(pg, pr, ix0, b, s)
                || loose_gap > if closing { 0.25 } else { 0.12 } * s
                || loose_gap > 0.06 * s && pos > 0 && upright_letter(seq[pos - 1]) && upright_letter(k) && starts_function_name(pos)
                || pos > 0 && letter_item(seq[pos - 1]) && letter_item(k) && space_between(&pg.thin_spaces, pr - 0.3, ix0 + 0.3, b, s)
                || loose_gap > 0.08 * s && pos > 0 && digit_item(seq[pos - 1]) && letter_item(k)
            {
                nodes.push(Node::Space);
            }
        }
        if pre_sub.contains_key(&k) || pre_sup.contains_key(&k) {
            nodes.push(Node::Pre { sub: pre_sub.get(&k).map(&sub_nodes), sup: pre_sup.get(&k).map(&sub_nodes) });
        }
        let mut right = it.x1;
        let mut lright = it.lx1;
        if subs.contains_key(&k) || sups.contains_key(&k) {
            for v in subs.get(&k).into_iter().chain(sups.get(&k)) {
                for &m in v {
                    right = right.max(items[m].x1);
                    lright = lright.max(items[m].lx1);
                }
            }
            nodes.push(Node::Scripted { base: Box::new(it.node.clone()), sub: subs.get(&k).map(&sub_nodes), sup: sups.get(&k).map(&sub_nodes) });
        } else {
            nodes.push(it.node.clone());
        }
        prev_right = Some((right, lright, (it.x0 + it.x1) * 0.5));
    }
    (nodes, b, s, unplaced.len())
}

/// The last letter of an upright limit operator name ("lim", "max", "min",
/// "sup", "inf") whose extent covers `cx`.
fn limit_operator_over(pg: &PageGlyphs, items: &[Item], base_idx: &[usize], cx: f32, s: f32) -> Option<usize> {
    let letter = |k: usize| matches!(items[k].node, Node::G(g) if pg.glyphs[g].ch.is_ascii_alphabetic() && !pg.glyphs[g].italic);
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for &k in base_idx {
        if !letter(k) {
            runs.push(Vec::new());
            continue;
        }
        match runs.last_mut() {
            Some(r) if r.last().is_some_and(|&p| items[k].x0 - items[p].x1 <= 0.2 * s) => r.push(k),
            _ => runs.push(vec![k]),
        }
    }
    runs.into_iter().find_map(|r| {
        let word: String = r.iter().filter_map(|&k| if let Node::G(g) = items[k].node { Some(pg.glyphs[g].ch) } else { None }).collect();
        let (x0, x1) = (items[*r.first()?].x0, items[*r.last()?].x1);
        (matches!(word.as_str(), "lim" | "max" | "min" | "sup" | "inf") && cx >= x0 && cx <= x1).then(|| *r.last().unwrap())
    })
}

// ── Tables ──────────────────────────────────────────────────────────────────
//
// A table is a connected set of border strokes: horizontal rules plus
// vertical strokes (line segments or thin filled rectangles, as Word draws
// cell borders). Its distinct rule levels are the row and column boundaries.

#[derive(Debug, Clone, Copy)]
struct BorderSeg {
    horizontal: bool,
    /// y of a horizontal segment, x of a vertical one.
    at: f32,
    from: f32,
    to: f32,
    /// Index into `PageGlyphs::rules` for a horizontal rule.
    rule: Option<usize>,
}

#[derive(Debug, Clone)]
struct TableGrid {
    /// Column boundaries, ascending.
    xs: Vec<f32>,
    /// Row boundaries, ascending (y down).
    ys: Vec<f32>,
    /// The horizontal rules that are this grid's borders.
    rules: Vec<usize>,
    /// Vertical border strokes (x, y0, y1): an interior column boundary
    /// missing in a row band marks merged cells.
    verticals: Vec<(f32, f32, f32)>,
}

impl TableGrid {
    fn contains(&self, x: f32, y: f32) -> bool {
        x > self.xs[0] && x < self.xs[self.xs.len() - 1] && y > self.ys[0] && y < self.ys[self.ys.len() - 1]
    }
    fn cell_of(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let mut c = self.xs.windows(2).position(|w| x >= w[0] && x < w[1])?;
        let r = self.ys.windows(2).position(|w| y >= w[0] && y < w[1])?;
        // A merged cell ("Memory locations" over three columns) belongs to
        // the first column of its span.
        while c > 0 && !self.boundary_in_band(c, r) {
            c -= 1;
        }
        Some((r, c))
    }
    /// Whether the column boundary `xs[c]` is drawn across row band `r`.
    fn boundary_in_band(&self, c: usize, r: usize) -> bool {
        let (x, y0, y1) = (self.xs[c], self.ys[r], self.ys[r + 1]);
        let covered: f32 = self
            .verticals
            .iter()
            .filter(|v| (v.0 - x).abs() <= 1.5)
            .map(|v| (v.2.min(y1) - v.1.max(y0)).max(0.0))
            .sum();
        covered >= 0.5 * (y1 - y0)
    }
}

fn border_segments(pg: &PageGlyphs) -> Vec<BorderSeg> {
    // (An arrow's shaft is no border: OCR B Physics AS Jun 2018's blocks X
    // and Y on their track, joined by arrows, made a grid. An axis is: Nov
    // 2024 Q1's answer grid reaches as far as its axes.)
    let shaft = |b: [f32; 4]| arrow_tipped(pg, b) && !is_axis(pg, b);
    let mut out: Vec<BorderSeg> = pg
        .rules
        .iter()
        .enumerate()
        .filter(|(_, r)| r.w() >= 3.0 && !shaft([r.x0, r.y0, r.x1, r.y1]))
        .map(|(ri, r)| BorderSeg { horizontal: true, at: r.cy(), from: r.x0, to: r.x1, rule: Some(ri) })
        .collect();
    for p in &pg.paths {
        let (w, h) = (p.x1 - p.x0, p.y1 - p.y0);
        if p.filled && w <= 1.6 && h >= 3.0 {
            out.push(BorderSeg { horizontal: false, at: 0.5 * (p.x0 + p.x1), from: p.y0, to: p.y1, rule: None });
            continue;
        }
        if !p.stroked || p.pts.len() == 2 && shaft([p.x0, p.y0, p.x1, p.y1]) {
            continue;
        }
        let mut prev: Option<[f32; 2]> = None;
        for &(moved, q) in &p.pts {
            if let (false, Some(a)) = (moved, prev) {
                if (a[0] - q[0]).abs() <= 0.8 && (a[1] - q[1]).abs() >= 3.0 {
                    out.push(BorderSeg { horizontal: false, at: 0.5 * (a[0] + q[0]), from: a[1].min(q[1]), to: a[1].max(q[1]), rule: None });
                }
            }
            prev = Some(q);
        }
    }
    out
}

/// A path's sub-paths: each runs from a move to just before the next one.
fn sub_paths(pts: &[(bool, [f32; 2])]) -> impl Iterator<Item = &[(bool, [f32; 2])]> {
    pts.chunk_by(|_, next| !next.0)
}

/// The axis-aligned rectangles among a path's sub-paths, `[x0, y0, x1, y1]`:
/// four corners in turn (a fifth back at the first allowed), each side
/// horizontal or vertical, at least 3 pt each way (a thinner one is a rule).
fn axis_rectangles(pts: &[(bool, [f32; 2])]) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    for sub in sub_paths(pts) {
        let mut c: Vec<[f32; 2]> = sub.iter().map(|&(_, q)| q).collect();
        if c.len() == 5 && (c[4][0] - c[0][0]).abs() <= 0.5 && (c[4][1] - c[0][1]).abs() <= 0.5 {
            c.pop();
        }
        if c.len() != 4 {
            continue;
        }
        let sides_on_axes = (0..4).all(|i| {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            ((a[0] - b[0]).abs() <= 0.5) != ((a[1] - b[1]).abs() <= 0.5)
        });
        let (x0, x1) = c.iter().fold((f32::MAX, f32::MIN), |e, q| (e.0.min(q[0]), e.1.max(q[0])));
        let (y0, y1) = c.iter().fold((f32::MAX, f32::MIN), |e, q| (e.0.min(q[1]), e.1.max(q[1])));
        if sides_on_axes && x1 - x0 >= 3.0 && y1 - y0 >= 3.0 {
            out.push([x0, y0, x1, y1]);
        }
    }
    out
}

/// Tables drawn as one stroked rectangle per cell, which give no rules
/// (Edexcel C4 Jan 2006 Q2's table of x and y to complete). Rectangles that
/// share sides make a grid of the levels of their sides, and are a table's
/// cells only when together they cover each cell of that grid exactly once
/// (a merged cell spans several). A lone box, a frame, a metre rule drawn as
/// a box with ticks, or overlapping boxes make none.
fn cell_rectangle_grids(pg: &PageGlyphs) -> Vec<TableGrid> {
    const T: f32 = 1.5;
    let rects: Vec<[f32; 4]> = pg.paths.iter().filter(|p| p.stroked).flat_map(|p| axis_rectangles(&p.pts)).collect();
    let n = rects.len();
    let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| a0.max(b0) < a1.min(b1) - T;
    let share_side = |a: &[f32; 4], b: &[f32; 4]| {
        ((a[2] - b[0]).abs() <= T || (b[2] - a[0]).abs() <= T) && overlap(a[1], a[3], b[1], b[3])
            || ((a[3] - b[1]).abs() <= T || (b[3] - a[1]).abs() <= T) && overlap(a[0], a[2], b[0], b[2])
    };
    let mut group: Vec<usize> = (0..n).collect();
    fn root(g: &mut [usize], i: usize) -> usize {
        let mut r = i;
        while g[r] != r {
            r = g[r];
        }
        g[i] = r;
        r
    }
    for i in 0..n {
        for j in (i + 1)..n {
            if share_side(&rects[i], &rects[j]) {
                let (a, b) = (root(&mut group, i), root(&mut group, j));
                group[a] = b;
            }
        }
    }
    let mut members: std::collections::BTreeMap<usize, Vec<[f32; 4]>> = std::collections::BTreeMap::new();
    for i in 0..n {
        let r = root(&mut group, i);
        members.entry(r).or_default().push(rects[i]);
    }
    let mut grids = Vec::new();
    for cells in members.into_values().filter(|c| c.len() >= 2) {
        let xs = levels(cells.iter().flat_map(|c| [c[0], c[2]]).collect());
        let ys = levels(cells.iter().flat_map(|c| [c[1], c[3]]).collect());
        if xs.len() < 3 || ys.len() < 2 || xs[xs.len() - 1] - xs[0] > 0.95 * pg.width {
            continue;
        }
        let level = |v: &[f32], at: f32| v.iter().position(|&l| (l - at).abs() <= T);
        let mut cover = vec![0u32; (xs.len() - 1) * (ys.len() - 1)];
        let tiled = cells.iter().all(|c| {
            let (Some(c0), Some(c1), Some(r0), Some(r1)) = (level(&xs, c[0]), level(&xs, c[2]), level(&ys, c[1]), level(&ys, c[3])) else { return false };
            for r in r0..r1 {
                for k in c0..c1 {
                    cover[r * (xs.len() - 1) + k] += 1;
                }
            }
            true
        }) && cover.iter().all(|&k| k == 1);
        if !tiled {
            continue;
        }
        let verticals = cells.iter().flat_map(|c| [(c[0], c[1], c[3]), (c[2], c[1], c[3])]).collect();
        grids.push(TableGrid { xs, ys, rules: Vec::new(), verticals });
    }
    grids.sort_by(|a, b| (a.ys[0], a.xs[0]).partial_cmp(&(b.ys[0], b.xs[0])).unwrap_or(std::cmp::Ordering::Equal));
    grids
}

fn segments_touch(a: &BorderSeg, b: &BorderSeg) -> bool {
    const T: f32 = 1.5;
    match (a.horizontal, b.horizontal) {
        (true, true) | (false, false) => (a.at - b.at).abs() <= 1.0 && a.from <= b.to + T && b.from <= a.to + T,
        (true, false) => b.at >= a.from - T && b.at <= a.to + T && a.at >= b.from - T && a.at <= b.to + T,
        (false, true) => segments_touch(b, a),
    }
}

/// Distinct coordinates (within 1.5 pt), ascending.
fn levels(mut v: Vec<f32>) -> Vec<f32> {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<f32> = Vec::new();
    for x in v {
        match out.last() {
            Some(&l) if x - l <= 1.5 => {}
            _ => out.push(x),
        }
    }
    out
}

fn table_grids(pg: &PageGlyphs) -> Vec<TableGrid> {
    /// The strokes of a table drawn against one side of a frame that holds
    /// text above and below it (AQA Biology Jun 2017 Q6: the page's own
    /// frame): every rule but the frame's top and foot stops short of its
    /// other side. The text in the frame is no row of the table.
    fn within_frame(hs: &[BorderSeg], vs: &[BorderSeg]) -> Option<(Vec<BorderSeg>, Vec<BorderSeg>)> {
        let (top, foot) = hs.iter().fold((f32::MAX, f32::MIN), |a, s| (a.0.min(s.at), a.1.max(s.at)));
        let (left, right) = vs.iter().fold((f32::MAX, f32::MIN), |a, s| (a.0.min(s.at), a.1.max(s.at)));
        let inner: Vec<BorderSeg> = hs.iter().copied().filter(|s| s.at > top + 12.0 && s.at < foot - 12.0).collect();
        let (y0, y1) = inner.iter().fold((f32::MAX, f32::MIN), |a, s| (a.0.min(s.at), a.1.max(s.at)));
        if levels(inner.iter().map(|s| s.at).collect()).len() < 3 || hs.iter().any(|s| s.at <= top + 12.0 && s.at > top + 2.0 || s.at >= foot - 12.0 && s.at < foot - 2.0) {
            return None;
        }
        let short = |off: &dyn Fn(&BorderSeg) -> f32| inner.iter().all(|s| off(s) > 5.0);
        let open_left = short(&|s| s.from - left);
        let open_right = short(&|s| right - s.to);
        if !(open_left || open_right) || vs.iter().any(|s| s.at > left + 2.0 && s.at < right - 2.0 && (s.from < y0 - 2.0 || s.to > y1 + 2.0)) {
            return None;
        }
        let sides = vs.iter().filter(|s| !(open_left && s.at <= left + 2.0) && !(open_right && s.at >= right - 2.0)).filter(|s| s.from < y1 && s.to > y0);
        Some((inner.clone(), sides.map(|s| BorderSeg { from: s.from.max(y0), to: s.to.min(y1), ..*s }).collect()))
    }
    let segs = border_segments(pg);
    let n = segs.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], i: usize) -> usize {
        let mut r = i;
        while p[r] != r {
            r = p[r];
        }
        let mut c = i;
        while p[c] != r {
            let next = p[c];
            p[c] = r;
            c = next;
        }
        r
    }
    for i in 0..n {
        for j in (i + 1)..n {
            if segments_touch(&segs[i], &segs[j]) {
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                if a != b {
                    parent[a] = b;
                }
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    for i in 0..n {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    let mut grids = Vec::new();
    let mut sets: Vec<(Vec<BorderSeg>, Vec<BorderSeg>)> = groups.values().map(|members| members.iter().map(|&i| segs[i]).partition(|s| s.horizontal)).collect();
    while let Some((hs, vs)) = sets.pop() {
        if hs.len() < 2 || vs.is_empty() {
            continue;
        }
        // Two tables may be joined by a stroke down one side of the space
        // between them, where the first one's name is printed (OCR Computer
        // Science Jun 2022 Q2's "Membership" and "Package"): a space closed
        // on one side only is no row of a table.
        let (left, right) = (vs.iter().map(|s| s.at).fold(f32::MAX, f32::min), vs.iter().map(|s| s.at).fold(f32::MIN, f32::max));
        let rows = levels(hs.iter().map(|s| s.at).collect());
        let open = rows.windows(2).enumerate().find(|(k, y)| {
            let beside: Vec<f32> = vs.iter().filter(|s| s.from <= y[0] + 2.0 && s.to >= y[1] - 2.0).map(|s| s.at).collect();
            *k > 0 && k + 2 < rows.len() && right - left >= 30.0 && !beside.is_empty() && (beside.iter().all(|x| x - left <= 2.0) || beside.iter().all(|x| right - x <= 2.0))
        });
        if let Some((_, y)) = open {
            let (top, bottom) = (y[0] + 2.0, y[1] - 2.0);
            let part = |keep: &dyn Fn(&BorderSeg) -> bool| (hs.iter().copied().filter(|s| keep(s)).collect::<Vec<_>>(), vs.iter().copied().filter(|s| keep(s)).collect::<Vec<_>>());
            sets.push(part(&|s| if s.horizontal { s.at <= top } else { s.to <= top }));
            sets.push(part(&|s| if s.horizontal { s.at >= bottom } else { s.from >= bottom }));
            continue;
        }
        if let Some(framed) = within_frame(&hs, &vs) {
            sets.push(framed);
            continue;
        }
        let hx0 = hs.iter().map(|s| s.from).fold(f32::MAX, f32::min);
        let hx1 = hs.iter().map(|s| s.to).fold(f32::MIN, f32::max);
        let vy0 = vs.iter().map(|s| s.from).fold(f32::MAX, f32::min);
        let vy1 = vs.iter().map(|s| s.to).fold(f32::MIN, f32::max);
        let mut xs = levels(vs.iter().map(|s| s.at).collect());
        let mut ys = levels(hs.iter().map(|s| s.at).collect());
        // Open sides (a stem-and-leaf diagram has no outer border): the
        // strokes' own extent bounds the outer cells.
        if hx0 < xs[0] - 2.0 {
            xs.insert(0, hx0);
        }
        if hx1 > xs[xs.len() - 1] + 2.0 {
            xs.push(hx1);
        }
        if vy0 < ys[0] - 2.0 {
            ys.insert(0, vy0);
        }
        if vy1 > ys[ys.len() - 1] + 2.0 {
            ys.push(vy1);
        }
        if xs.len() < 3 || ys.len() < 2 || xs[xs.len() - 1] - xs[0] > 0.95 * pg.width {
            continue;
        }
        // The bars of a chart stand across its lines, clear of every column's
        // edge (Edexcel B Economics Jun 2023 P2, Extract C).
        let bar = |(k, p): (usize, &VPath)| {
            p.filled
                && pg.masks.binary_search(&k).is_err()
                && p.x1 - p.x0 >= 4.0
                && p.x0 > xs[0]
                && p.x1 < xs[xs.len() - 1]
                && p.y1 <= ys[ys.len() - 1] + 2.0
                && xs.iter().all(|x| (p.x0 - x).abs() > 2.0 && (p.x1 - x).abs() > 2.0 && !(p.x0 < *x && p.x1 > *x))
                && ys[1..ys.len() - 1].iter().any(|y| p.y0 < y - 2.0 && p.y1 > y + 2.0)
        };
        if pg.paths.iter().enumerate().filter(|p| bar(*p)).count() >= 3 {
            continue;
        }
        let rules = hs.iter().filter_map(|s| s.rule).collect();
        let verticals = vs.iter().map(|s| (s.at, s.from, s.to)).collect();
        grids.push(TableGrid { xs, ys, rules, verticals });
    }
    grids.sort_by(|a, b| (a.ys[0], a.xs[0]).partial_cmp(&(b.ys[0], b.xs[0])).unwrap_or(std::cmp::Ordering::Equal));
    grids
}

/// The grid widened by a label column when short labels sit just left of
/// it, each within one row band, in at least two rows.
fn with_row_labels(pg: &PageGlyphs, grid: &TableGrid, items: &[Item]) -> Option<TableGrid> {
    let (left, top, bottom) = (grid.xs[0], grid.ys[0], *grid.ys.last()?);
    let mut rows_labelled = std::collections::BTreeSet::new();
    let mut x_min = f32::MAX;
    // (The heading of all the rows, "Second / card" halfway down, is none of
    // them: it stands between the lines of rows that are named already.)
    let of_row = |it: &Item| {
        let row = grid.ys.windows(2).find(|w| it.cy() > w[0] && it.cy() < w[1]);
        let named: Vec<&Item> = items.iter().filter(|o| row.is_some_and(|w| o.cy() > w[0] && o.cy() < w[1]) && o.cx() > left && o.cx() < grid.xs[1]).collect();
        // (A letter or a number is an option's label, wherever in its row.)
        let letter = items.iter().filter(|o| o.x1 <= left + 1.0 && (o.base - it.base).abs() <= 1.0).flat_map(|o| &o.glyphs).filter(|&&g| !is_space_char(pg.glyphs[g].ch)).count() <= 2;
        letter || named.is_empty() || named.iter().any(|o| (o.base - it.base).abs() <= 0.35 * it.size.max(4.0))
    };
    for it in items {
        let s = it.size.max(4.0);
        if it.x1 > left + 1.0 || it.x1 < left - 3.0 * s || it.x0 < left - 6.0 * s || it.cy() <= top || it.cy() >= bottom {
            continue;
        }
        let r = grid.ys.windows(2).position(|w| it.y0 >= w[0] - 1.0 && it.y1 <= w[1] + 1.0)?;
        if !of_row(it) {
            return None;
        }
        rows_labelled.insert(r);
        x_min = x_min.min(it.x0);
    }
    if rows_labelled.len() < 2 {
        return None;
    }
    let mut g = grid.clone();
    g.xs.insert(0, x_min - 1.0);
    Some(g)
}

/// A label centred against two rows ("output p.d. / V" beside "mean" and
/// "uncertainty") has its line on the border between them: one line of a
/// column belongs to one cell, the upper one.
fn join_spanning_labels(cells: &mut [Vec<Vec<Item>>]) {
    for r in 1..cells.len() {
        for c in 0..cells[r].len() {
            let (above, below) = cells.split_at_mut(r);
            let (up, down) = (&mut above[r - 1][c], &mut below[0][c]);
            let shared = |a: &Item, b: &Item| (a.base - b.base).abs() <= 0.12 * a.size.min(b.size).max(4.0) && a.x0 < b.x1 + 0.6 * b.size && b.x0 < a.x1 + 0.6 * a.size;
            if !up.iter().any(|a| down.iter().any(|b| shared(a, b))) {
                continue;
            }
            let base = |cell: &[Item], other: &[Item]| -> Vec<f32> { cell.iter().filter(|a| other.iter().any(|b| shared(a, b))).map(|a| a.base).collect() };
            let line = base(up, down);
            let (moved, kept): (Vec<Item>, Vec<Item>) = std::mem::take(down).into_iter().partition(|it| line.iter().any(|y| (it.base - y).abs() <= 0.12 * it.size.max(4.0)));
            *down = kept;
            up.extend(moved);
        }
    }
}

/// The text lines of a cell: its items by baseline, top to bottom.
fn cell_rows(cell: &[Item]) -> Vec<(f32, Vec<Item>)> {
    let mut items = cell.to_vec();
    items.sort_by(|a, b| a.base.partial_cmp(&b.base).unwrap_or(std::cmp::Ordering::Equal));
    let mut rows: Vec<(f32, Vec<Item>)> = Vec::new();
    for it in items {
        match rows.last_mut() {
            Some((base, row)) if (it.base - *base).abs() <= 0.35 * it.size.max(4.0) => row.push(it),
            _ => rows.push((it.base, vec![it])),
        }
    }
    rows
}

/// Rows set inside one ruled band with no rule between them (CIE Economics:
/// "W X Y Z" beside "20 40 300 600"): the lines of every column stand on
/// the same baselines, and all but the first column hold numbers.
fn split_unruled_rows(pg: &PageGlyphs, xs: &[f32], cells: Vec<Vec<Vec<Item>>>) -> Vec<Vec<Vec<Item>>> {
    let numeric = |row: &[Item]| {
        let glyphs = || row.iter().flat_map(|it| it.glyphs.iter()).map(|&g| pg.glyphs[g].ch);
        // (Dotted answer lines are none.)
        glyphs().any(|c| c.is_ascii_digit()) && glyphs().all(|c| {
            c.is_ascii_digit() || c.is_whitespace() || matches!(c, '.' | ',' | '-' | '–' | '−' | '+' | '%' | '£' | '$' | '€' | '(' | ')' | '\u{00a0}')
        })
    };
    let mut out = Vec::with_capacity(cells.len());
    for row in cells {
        let split: Vec<Vec<(f32, Vec<Item>)>> = row.iter().map(|c| cell_rows(c)).collect();
        let lines: Vec<f32> = split.iter().max_by_key(|c| c.len()).map(|c| c.iter().map(|l| l.0).collect()).unwrap_or_default();
        let on_line = |y: f32| lines.iter().position(|b| (b - y).abs() <= 2.0);
        let filled = split.iter().filter(|c| !c.is_empty()).count();
        // (Or its first column stacks the letters of the options, each with
        // the first line of its row: "A B C D" beside "decrease increase …".)
        let letters: Vec<f32> = split.first().filter(|c| c.len() >= 3 && c.iter().enumerate().all(|(i, (_, l))| {
            let t: String = l.iter().flat_map(|it| it.glyphs.iter()).map(|&g| pg.glyphs[g].ch).filter(|c| !c.is_whitespace()).collect();
            t == ((b'A' + i as u8) as char).to_string()
        })).map(|c| c.iter().map(|l| l.0).collect()).unwrap_or_default();
        let row_of = |y: f32| letters.iter().rposition(|a| *a <= y + 2.0);
        // (Or every column lists as many entries, each on a line of its own,
        // and in one of them most stop well before the column does.)
        let width = |l: &[Item]| l.iter().fold((f32::MAX, f32::MIN), |m, it| (m.0.min(it.x0), m.1.max(it.x1)));
        let entries = |c: &[(f32, Vec<Item>)]| {
            let left = c.iter().map(|(_, l)| width(l).0).fold(f32::MAX, f32::min);
            c.iter().all(|(_, l)| {
                let first = l.iter().min_by(|a, b| a.x0.total_cmp(&b.x0)).and_then(|it| it.glyphs.first()).map(|&g| pg.glyphs[g].ch);
                (width(l).0 - left).abs() <= 1.0 && first.is_some_and(|c| c.is_uppercase() || c.is_ascii_digit())
            })
        };
        let short = |k: usize, c: &[(f32, Vec<Item>)]| c.windows(2).filter(|w| xs[k + 1] - width(&w[0].1).1 > 2.5 * w[0].1[0].size.max(4.0)).count() * 2 >= c.len() - 1;
        let listed = lines.len() >= 3
            && filled >= 2
            && split.iter().filter(|c| !c.is_empty()).all(|c| c.len() == lines.len() && c.iter().all(|(y, _)| on_line(*y).is_some()) && entries(c))
            && split.iter().enumerate().any(|(k, c)| !c.is_empty() && short(k, c));
        if !letters.is_empty() && filled >= 2 && split.iter().skip(1).filter(|c| !c.is_empty()).all(|c| letters.iter().all(|a| c.iter().any(|(y, _)| (a - y).abs() <= 2.0)) && c.iter().all(|(y, _)| row_of(*y).is_some())) {
            let mut rows: Vec<Vec<Vec<Item>>> = vec![vec![Vec::new(); split.len()]; letters.len()];
            for (c, cell) in split.into_iter().enumerate() {
                for (y, line) in cell {
                    if let Some(k) = row_of(y) {
                        rows[k][c].extend(line);
                    }
                }
            }
            out.extend(rows);
            continue;
        }
        let ok = lines.len() >= 2
            && filled >= 2
            && split.first().is_some_and(|c| c.len() == lines.len())
            && split.iter().all(|c| c.iter().all(|(y, _)| on_line(*y).is_some()))
            && split.iter().skip(1).all(|c| c.iter().all(|(_, l)| numeric(l)))
            && split.iter().skip(1).any(|c| c.len() == lines.len());
        if !ok && !listed {
            out.push(row);
            continue;
        }
        let mut rows: Vec<Vec<Vec<Item>>> = vec![vec![Vec::new(); split.len()]; lines.len()];
        for (c, cell) in split.into_iter().enumerate() {
            for (y, line) in cell {
                if let Some(k) = on_line(y) {
                    rows[k][c].extend(line);
                }
            }
        }
        out.extend(rows);
    }
    out
}

/// A cell's text without its maths markup.
fn plain_cell(cell: &str) -> String {
    static MARKUP_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\\(?:mathrm|mathbf|mathit|text|textbf|boldsymbol)\b|[${}`*]").unwrap());
    MARKUP_RE.replace_all(cell, "").trim().to_string()
}

/// Whether the first row names what the columns hold ("Drink | Number
/// sold"): it holds words or symbols only, and under one of its headings
/// there are only values, single letters, ticks or space to fill.
fn names_columns(text: &[Vec<String>]) -> bool {
    static VALUE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        // (A number, with its sign, bounds and a short unit; a fraction; a
        // letter naming a sample; a tick; answer space.)
        regex::Regex::new(r"^(?:[-+±–−£$€<>≤≥]|\\geqslant|\\leqslant|\\frac|\\pm)*\s*\d.{0,24}$|^[-–−+]?\\frac.{0,24}$|^[A-Z]$|^(?:✓|✗|√|\\checkmark|\\times|\\sqrt)$|^[.…_\s]*$").unwrap()
    });
    let (Some(first), true) = (text.first(), text.len() >= 2) else { return false };
    let heads: Vec<String> = first.iter().map(|c| plain_cell(c)).collect();
    let label = |h: &str| h.chars().any(char::is_alphabetic) && !h.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '–' | '−' | '±' | '£' | '(')) && !h.contains("....");
    let named = heads.iter().filter(|h| !h.is_empty()).count();
    if named < 2 || !heads.iter().all(|h| h.is_empty() || label(h)) || heads[0].is_empty() {
        return false;
    }
    // (With two columns an empty heading leaves a list of labels.)
    if named < heads.len() && heads.len() < 3 {
        return false;
    }
    (0..heads.len()).any(|c| {
        // (Two rows of labels and values, "Adults (£) | a", are no heading.)
        let below: Vec<String> = text[1..].iter().map(|row| row.get(c).map(|x| plain_cell(x)).unwrap_or_default()).collect();
        let letters = below.iter().all(|b| b.chars().count() == 1);
        !heads[c].is_empty() && below.iter().all(|b| VALUE_RE.is_match(b)) && (!letters || heads[c].chars().count() >= 3)
    })
}

/// The statements of a list to tick, each with its letter in its own cell
/// and boxes to tick beside it, as rows of a letter and a text. The letter
/// can stand beside the second of its text's lines.
fn lettered_cells(pg: &PageGlyphs, cells: &[Vec<Vec<Item>>]) -> Option<Vec<Vec<Vec<Item>>>> {
    let used: Vec<usize> = (0..cells[0].len()).filter(|&c| cells.iter().any(|row| !row[c].is_empty())).collect();
    let (&[c], true) = (used.as_slice(), cells.len() >= 3) else { return None };
    let split = |(i, row): (usize, &Vec<Vec<Item>>)| {
        let (lead, rest): (Vec<Item>, Vec<Item>) = {
            let x = row[c].iter().map(|it| it.x0).fold(f32::MAX, f32::min);
            row[c].iter().cloned().partition(|it| it.x0 <= x + 0.1)
        };
        let [letter] = lead.as_slice() else { return None };
        let named = matches!(letter.glyphs.as_slice(), &[g] if pg.glyphs[g].ch == (b'A' + i as u8) as char);
        let apart = rest.iter().all(|it| it.x0 - letter.x1 >= 0.4 * letter.size);
        (named && apart && !rest.is_empty()).then(|| vec![lead, rest])
    };
    cells.iter().enumerate().map(split).collect()
}

/// A framed list of lettered choices ("A | Chef", "P | right to education"),
/// one line each. A row above them that spans the frame ("Il y a de
/// nombreuses possibilités :") opens the list.
fn lettered_rows(text: &[Vec<String>]) -> Option<String> {
    let letter = |row: &[String]| -> Option<u8> {
        let l = plain_cell(row.first()?);
        let l = l.trim_end_matches(['.', ')']).trim_start_matches('(');
        (l.len() == 1 && l.as_bytes()[0].is_ascii_uppercase()).then(|| l.as_bytes()[0])
    };
    let title = text.first().filter(|row| letter(row).is_none() && row.len() >= 2 && !row[0].is_empty() && row[1..].iter().all(String::is_empty));
    let rows = &text[usize::from(title.is_some())..];
    let first = letter(rows.first()?)?;
    if rows.len() < 2 || !matches!(first, b'A' | b'P' | b'W') {
        return None;
    }
    let ok = rows.iter().enumerate().all(|(i, row)| letter(row) == Some(first + i as u8) && row[1..].iter().any(|c| !c.is_empty()));
    // (Numbers or single symbols beside the letters are data, not choices,
    // unless there are the four options of a question.)
    let words = rows.iter().all(|row| row[1..].iter().any(|c| plain_cell(c).chars().filter(|x| x.is_alphabetic()).count() >= 2));
    if !ok || !(words || rows.len() == 4 && first == b'A' && rows[0].len() == 2) {
        return None;
    }
    let mut lines: Vec<String> = title.map(|t| t[0].clone()).into_iter().collect();
    lines.extend(rows.iter().enumerate().map(|(i, row)| {
        let parts: Vec<&str> = row[1..].iter().map(String::as_str).filter(|c| !c.is_empty()).collect();
        format!("{} {}", (first + i as u8) as char, parts.join("; "))
    }));
    Some(lines.join("\n"))
}

/// A text written on ruled paper (a student's answer): the one column of
/// the grid with any text, whose lines run on from row to row.
fn ruled_text(text: &[Vec<String>]) -> Option<String> {
    let used: Vec<usize> = (0..text[0].len()).filter(|&c| text.iter().any(|row| !row[c].is_empty())).collect();
    let &[c] = used.as_slice() else { return None };
    let lines: Vec<&str> = text.iter().map(|row| row[c].as_str()).filter(|t| !t.is_empty()).collect();
    let goes_on = |w: &[&str]| !w[0].ends_with(['.', '?', '!', ':', ';']) && w[1].starts_with(char::is_lowercase) && w[0].split_whitespace().count() >= 4;
    (lines.len() >= 3 && 2 * lines.windows(2).filter(|w| goes_on(w)).count() >= lines.len()).then(|| lines.join(" "))
}

/// The Markdown table for one grid, or the items back when the grid is not
/// a table of text (graph paper, an empty answer grid).
fn table_line(pg: &PageGlyphs, grid: &TableGrid, inside: Vec<Item>) -> Result<LayoutLine, Vec<Item>> {
    let (nr, nc) = (grid.ys.len() - 1, grid.xs.len() - 1);
    let mut cells: Vec<Vec<Vec<Item>>> = vec![vec![Vec::new(); nc]; nr];
    let mut stray = Vec::new();
    for it in inside {
        match grid.cell_of(it.cx(), it.cy()) {
            Some((r, c)) => cells[r][c].push(it),
            None => stray.push(it),
        }
    }
    join_spanning_labels(&mut cells);
    let cells = split_unruled_rows(pg, &grid.xs, cells);
    let nr = cells.len();
    let filled = cells.iter().flatten().filter(|c| !c.is_empty()).count();
    let filled_rows = cells.iter().filter(|row| row.iter().any(|c| !c.is_empty())).count();
    // An answer table to complete (a trace table) is mostly empty under a
    // full header row; graph paper and empty answer grids carry no text.
    let header_row = cells.iter().take(2).any(|row| row.iter().filter(|c| !c.is_empty()).count() * 5 >= row.len() * 4);
    // A single boxed row is a table only as a row of named fields
    // ("Destination Address | Source Address | Payload (data) | Checksum"),
    // never a row of answer boxes or bits.
    let word_cells = cells
        .first()
        .map(|row| {
            row.iter()
                .filter(|c| c.iter().flat_map(|it| it.glyphs.iter()).filter(|&&g| pg.glyphs[g].ch.is_alphabetic()).count() >= 3)
                .count()
        })
        .unwrap_or(0);
    let single_row_ok = nr == 1 && word_cells >= 2 && word_cells * 2 >= nc;
    // Or the headings of a table whose rows are all to be filled in (a trace
    // table).
    let headings_only = nr >= 2 && nc >= 2 && filled_rows == 1 && word_cells >= 2 && cells[0].iter().filter(|c| !c.is_empty()).count() * 5 >= nc * 4;
    // Or its rows named, before them or after, and every other cell to be
    // filled in (the bits of a sum in binary, "Carry" and "Answer" under them).
    let names_only = nr >= 3 && nc >= 3 && filled == nr && [0, nc - 1].iter().any(|&c| cells.iter().all(|row| row[c].iter().flat_map(|it| it.glyphs.iter()).any(|&g| pg.glyphs[g].ch.is_alphanumeric())));
    if !stray.is_empty() || filled < 2 || filled_rows < 2 && !single_row_ok && !headings_only || ((filled as f32) < 0.3 * (nr * nc) as f32 && !header_row && !names_only) {
        let mut back = stray;
        back.extend(cells.into_iter().flatten().flatten());
        return Err(back);
    }
    // The cells blacked out in a table to complete: nothing goes in them
    // (Computer Science OCR AS Jun 2025 P2 Q3).
    let dark: Vec<[f32; 4]> = pg.fills.iter().filter(|(_, c)| c.iter().all(|v| *v < 90)).filter_map(|(&k, _)| pg.paths.get(k)).flat_map(|p| axis_rectangles(&p.pts)).filter(|b| b[2] - b[0] >= 6.0 && b[3] - b[1] >= 6.0).collect();
    let blacked: Vec<Vec<bool>> = if nr + 1 == grid.ys.len() && !dark.is_empty() {
        let black = |r: usize, c: usize| cells[r][c].is_empty() && dark.iter().any(|b| b[0] <= grid.xs[c] + 3.0 && b[2] >= grid.xs[c + 1] - 3.0 && b[1] <= grid.ys[r] + 3.0 && b[3] >= grid.ys[r + 1] - 3.0);
        (0..nr).map(|r| (0..nc).map(|c| black(r, c)).collect()).collect()
    } else {
        Vec::new()
    };
    let glyphs: Vec<usize> = cells.iter().flatten().flatten().flat_map(|it| it.glyphs.iter().copied()).collect();
    let sizes: Vec<f32> = cells.iter().flatten().flatten().map(|it| it.size).collect();
    // A cell that reaches over the next column ("data" over the columns 0 to
    // 4): no side is drawn between them in its row, as there is in others.
    let bands = grid.ys.len() - 1;
    let joined: Vec<Vec<bool>> = cells.iter().map(|row| {
        let band = row.iter().flatten().next().and_then(|it| grid.ys.windows(2).position(|w| it.cy() >= w[0] && it.cy() < w[1]));
        let mut over = vec![false; nc];
        for c in 1..nc {
            over[c] = row[c].is_empty() && (over[c - 1] || !row[c - 1].is_empty()) && band.is_some_and(|b| !grid.boundary_in_band(c, b)) && (0..bands).any(|b| grid.boundary_in_band(c, b));
        }
        over
    }).collect();
    let (cells, joined) = seat_in_columns(cells, joined, &grid.xs);
    let (cells, nc, to_tick) = match lettered_cells(pg, &cells) {
        Some(split) => (split, 2, true),
        None => (cells, nc, false),
    };
    let render = |items: Vec<Item>| -> String {
        let mut rows: Vec<Vec<Item>> = group_lines(pg, items);
        rows.sort_by(|a, b| {
            let ba = a.iter().map(|i| i.base).sum::<f32>() / a.len().max(1) as f32;
            let bb = b.iter().map(|i| i.base).sum::<f32>() / b.len().max(1) as f32;
            ba.partial_cmp(&bb).unwrap_or(std::cmp::Ordering::Equal)
        });
        rows.into_iter()
            .map(|row| printed_ticks(emit_nodes(pg, &parse_box(pg, row).0, false).replace('\t', " ").trim()))
            .filter(|t| !t.is_empty())
            .reduce(|cell, line| format!("{cell}{}{line}", if breaks_at_hyphen(&cell, &line) { "" } else { " " }))
            .unwrap_or_default()
            .replace('|', "\\|")
    };
    // A header row is printed bold, heads a two-way table from an empty
    // corner cell, or names what the columns under it hold; otherwise the
    // table has no header and gets an empty one (Markdown requires a header
    // row; neither the app nor a worksheet shows an empty one).
    let first_bold = {
        let g: Vec<usize> = cells[0].iter().flatten().flat_map(|it| it.glyphs.iter().copied()).collect();
        !g.is_empty() && g.iter().all(|&i| pg.glyphs[i].bold || !pg.glyphs[i].ch.is_alphanumeric())
    };
    let corner_empty = cells[0][0].is_empty() && cells[0].iter().skip(1).any(|c| !c.is_empty()) && cells.iter().any(|row| !row[0].is_empty());
    let mut text: Vec<Vec<String>> = cells.into_iter().map(|row| row.into_iter().map(render).collect()).collect();
    for (t, _) in text.iter_mut().zip(&blacked).flat_map(|(row, black)| row.iter_mut().zip(black)).filter(|(t, black)| **black && t.is_empty()) {
        t.push('■');
    }
    // A table whose rows are the answer options A, B, C, D… (first column)
    // under column headings: each option becomes one option line carrying
    // its headings, so the card keeps one tagged line per option. (Columns
    // named A, B, C… as well make it a table of distances between them: OCR
    // MEI Further Jun 2019 Q3.)
    let between_them = text[0].iter().skip(1).enumerate().all(|(i, head)| plain_cell(head) == ((b'A' + (i % 26) as u8) as char).to_string());
    let option_rows = nr >= 4
        && corner_empty
        && !between_them
        && text.iter().skip(1).enumerate().all(|(i, row)| row[0] == ((b'A' + i as u8) as char).to_string());
    let body = if let Some(options) = lettered_rows(&text).filter(|_| !to_tick) {
        options
    } else if option_rows {
        text.iter()
            .skip(1)
            .map(|row| {
                let parts: Vec<String> = (1..nc)
                    .filter(|&c| !row[c].is_empty())
                    .map(|c| if text[0][c].is_empty() { row[c].clone() } else { format!("{}: {}", text[0][c], row[c]) })
                    .collect();
                format!("{} {}", row[0], parts.join("; "))
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else if let Some(written) = ruled_text(&text) {
        written
    } else {
        let mut text_rows: Vec<String> = Vec::with_capacity(nr + 2);
        let header_in_source = first_bold && !names_only || corner_empty || headings_only || names_columns(&text);
        if !header_in_source {
            text_rows.push(format!("|{}", "  |".repeat(nc)));
            text_rows.push(format!("|{}", " --- |".repeat(nc)));
        }
        for (r, row) in text.iter().enumerate() {
            let cell = |(c, t): (usize, &String)| if joined.get(r).and_then(|j| j.get(c)) == Some(&true) && !to_tick { String::new() } else { format!(" {t} ") };
            text_rows.push(format!("|{}|", row.iter().enumerate().map(cell).collect::<Vec<_>>().join("|")));
            if r == 0 && header_in_source {
                text_rows.push(format!("|{}", " --- |".repeat(nc)));
            }
        }
        format!("\n{}\n", text_rows.join("\n"))
    };
    Ok(LayoutLine {
        x0: grid.xs[0],
        x1: grid.xs[grid.xs.len() - 1],
        y0: grid.ys[0],
        y1: grid.ys[grid.ys.len() - 1],
        baseline: grid.ys[0] + 0.1,
        size: median(sizes).max(1.0),
        text: body,
        glyphs,
        furniture: None,
        bold_lead: false,
        unplaced: 0,
        code: false,
        char_width: 0.0,
    })
}

/// The entries of a row with no sides drawn between them, but each standing
/// in its column and clear of the next ("2.71  3.84  6.64  10.83" under the
/// ruled headings of a table of critical values, Biology CAIE P5 Jun 2021 Q2),
/// are one to a column.
fn seat_in_columns(mut cells: Vec<Vec<Vec<Item>>>, mut joined: Vec<Vec<bool>>, xs: &[f32]) -> (Vec<Vec<Vec<Item>>>, Vec<Vec<bool>>) {
    for (row, over) in cells.iter_mut().zip(joined.iter_mut()) {
        let mut c = 0;
        while c < row.len() {
            let end = (c + 1..row.len()).find(|&k| !over[k]).unwrap_or(row.len());
            let mut seats: Vec<Vec<Item>> = (c..end).map(|_| Vec::new()).collect();
            for it in &row[c] {
                let k = (c..end).find(|&k| it.cx() < xs[k + 1]).unwrap_or(end - 1);
                seats[k - c].push(it.clone());
            }
            let clear = |w: &[Vec<Item>]| {
                let (left, right) = (w[0].iter().map(|i| i.x1).fold(f32::MIN, f32::max), w[1].iter().map(|i| i.x0).fold(f32::MAX, f32::min));
                right - left >= w[0].iter().map(|i| i.size).fold(4.0, f32::max)
            };
            if end > c + 1 && seats.iter().all(|s| !s.is_empty()) && seats.windows(2).all(clear) {
                for (k, seat) in seats.into_iter().enumerate() {
                    row[c + k] = seat;
                    over[c + k] = false;
                }
            }
            c = end;
        }
    }
    (cells, joined)
}

// ── Emission ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WordClass {
    /// Prose (multi-letter words in a text font, labels, mark tags).
    Text,
    /// Mathematics (structures, math fonts, operators, italic variables).
    Math,
    /// Numbers, brackets, punctuation, single upright letters: follows context.
    Neutral,
    /// Function name (sin, cos, ln …).
    Func,
}

static PART_LABEL_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(&format!(r"^\({PART_LABEL}\)[.,:]?$")).unwrap()
});
static MARK_TOKEN_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    // Includes AEA style-and-clarity allocations "(+S1)".
    regex::Regex::new(r"^(?:\[\d{1,2}(?:\+\d{1,2})*\]|\(\d{1,2}\)|\(\+S\d\)|\[\d{1,2}|marks?\]|QER\]|\[Total:?|\d{1,2}\])[.,]?$").unwrap()
});


fn node_glyphs<'a>(pg: &'a PageGlyphs, word: &[Node]) -> Vec<&'a Glyph> {
    word.iter()
        .filter_map(|n| match n {
            Node::G(i) => Some(&pg.glyphs[*i]),
            _ => None,
        })
        .collect()
}

fn word_string(pg: &PageGlyphs, word: &[Node]) -> String {
    node_glyphs(pg, word).iter().map(|g| g.ch).collect()
}

/// A chemical element's symbol. ("At" and "No" open sentences.)
fn is_element(s: &str) -> bool {
    const OTHERS: &str = "H|Sc|Ti|V|Cr|Mn|Fe|Co|Ni|Cu|Zn|Se|Y|Zr|Nb|Mo|Tc|Ru|Rh|Pd|Ag|Cd|La|Ce|Eu|Gd|W|Ir|Pt|Au|Hg|Tl|Pb|Bi|Po|Fr|Ra|Ac|Pa|Np|Am|Cm|Cf";
    crate::doc_map::NUCLIDE_ELEMENTS.split('|').chain(OTHERS.split('|')).any(|e| e == s)
}

fn is_minus_like(c: char) -> bool {
    matches!(c, '−' | '–' | '‒' | '-')
}

fn classify_word(pg: &PageGlyphs, word: &[Node]) -> WordClass {
    if word.iter().any(|n| n.is_struct()) {
        return WordClass::Math;
    }
    let gl = node_glyphs(pg, word);
    let s: String = gl.iter().map(|g| g.ch).collect();
    if PART_LABEL_RE.is_match(&s) || MARK_TOKEN_RE.is_match(&s) {
        return WordClass::Text;
    }
    // A picture in the line stands alone.
    if s.contains(INLINE_IMAGE) {
        return WordClass::Text;
    }
    // A list bullet is prose punctuation whatever font draws it.
    if !s.is_empty() && s.chars().all(|c| matches!(c, '•' | '●' | '▪' | '■' | '◦')) {
        return WordClass::Text;
    }
    let letters: Vec<&&Glyph> = gl.iter().filter(|g| g.ch.is_alphabetic() && !is_greek(g.ch)).collect();
    let trimmed: String = s.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    if FUNCTION_NAMES.contains(&trimmed.as_str()) && letters.iter().all(|g| !g.italic) {
        return WordClass::Func;
    }
    if gl.iter().any(|g| is_greek(g.ch) || g.ch == UNKNOWN_GLYPH || matches!(g.ch, 'ℕ' | 'ℤ' | 'ℚ' | 'ℝ' | 'ℂ' | 'ℙ')) {
        return WordClass::Math;
    }
    // A web address is no formula, whatever stands in it, nor is the rest of
    // one on the next line ("00144feab7de.html?ftcamp=published_links").
    static ADDRESS_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"://|^\(?www\.|[\w-]{2,}\.(?:html?|pdf|aspx?|php|jsp)\b|[a-z]{2,}=[\w%-]+&[a-z]{2,}=").unwrap());
    if ADDRESS_RE.is_match(&s) {
        return WordClass::Text;
    }
    // (So is a name with an ampersand, "S&P", "M&S".)
    if s.contains('&') && gl.iter().filter(|g| g.ch != '&').all(|g| g.ch.is_ascii_uppercase() || matches!(g.ch, '(' | ')' | ',' | '.' | '’' | 's')) {
        return WordClass::Text;
    }
    // An italic word and its ending ("*Ocado*'s") is a word.
    {
        let head = gl.iter().take_while(|g| g.italic && g.ch.is_ascii_alphabetic()).count();
        if head >= 4
            && gl[1..head].iter().all(|g| g.ch.is_ascii_lowercase())
            && gl[..head].iter().any(|g| "aeiouyAEIOU".contains(g.ch))
            && (gl.get(head).is_some_and(|g| matches!(g.ch, '’' | '\''))
                && gl[head + 1..].iter().all(|g| g.ch.is_ascii_lowercase() || matches!(g.ch, ',' | '.' | ';' | ':' | ')'))
                // (So is one and a part's label: "*Answer*(a)(i)".)
                || s.chars().skip(head).collect::<String>().strip_prefix('(').and_then(|r| r.strip_suffix(')')).is_some_and(|r| r.split(")(").all(|l| PART_LABEL_RE.is_match(&format!("({l})")))))
        {
            return WordClass::Text;
        }
    }
    // Operators; a dash is a minus only when it binds to what follows.
    let chars: Vec<char> = s.chars().collect();
    // How many upright letters end just before `k`, or start at it.
    let upright = |g: &&Glyph| g.ch.is_alphabetic() && !g.italic && !is_greek(g.ch);
    let word_to = |k: usize| gl[..k].iter().rev().take_while(|g| upright(g)).count();
    let word_from = |k: usize| gl[k..].iter().take_while(|g| upright(g)).count();
    // A dash (or two, typed for a long one) between two words is prose, and
    // so is one between a word or an element's symbol and its number
    // ("charge−discharge", "it--they", "americium−241", "U−238").
    let prose_dash = |k: usize| {
        let a = (0..k).rev().find(|&m| !is_minus_like(chars[m])).map_or(0, |m| m + 1);
        let b = (k + 1..chars.len()).find(|&m| !is_minus_like(chars[m])).unwrap_or(chars.len());
        let (before, after) = (word_to(a), word_from(b));
        let name: String = chars[a - before..a].iter().collect();
        if FUNCTION_NAMES.contains(&name.as_str()) {
            return false;
        }
        let number = chars[b..].iter().take_while(|c| c.is_ascii_digit()).count();
        let ends = chars[b + number..].iter().all(|c| matches!(c, ',' | '.' | ';' | ':' | ')'));
        before >= 3 && after >= 3
            || b - a >= 2 && (before >= 1 || a == 0) && after >= 1
            || (2..=3).contains(&number) && ends && b - a == 1 && (before >= 3 || before == a && is_element(&name))
    };
    for (k, &c) in chars.iter().enumerate() {
        if is_minus_like(c) && prose_dash(k) {
            continue;
        }
        if is_operator_char(c) {
            return WordClass::Math;
        }
        if is_minus_like(c) && c != '-' {
            // A dash joining two upright words ("east–west") is prose, and so
            // is an en dash between two numbers (the range "0–12").
            let joins_words = k > 0
                && k + 1 < chars.len()
                && (gl.get(k - 1).is_some_and(|g| g.ch.is_alphabetic() && !g.italic) && gl.get(k + 1).is_some_and(|g| g.ch.is_alphabetic() && !g.italic)
                    || c == '–' && gl.get(k - 1).is_some_and(|g| g.ch.is_ascii_digit()) && gl.get(k + 1).is_some_and(|g| g.ch.is_ascii_digit()));
            if !joins_words && chars.len() > 1 && k + 1 < chars.len() && (chars[k + 1].is_alphanumeric() || chars[k + 1] == '(') {
                return WordClass::Math;
            }
        }
    }
    // Upright letter runs that are all function names ("4sinx", "cos2x").
    {
        let mut runs: Vec<String> = Vec::new();
        let mut cur = String::new();
        for g in &gl {
            if g.ch.is_ascii_alphabetic() && !g.italic {
                cur.push(g.ch);
            } else if !cur.is_empty() {
                runs.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            runs.push(cur);
        }
        if !runs.is_empty() && runs.iter().all(|r| FUNCTION_NAMES.contains(&r.as_str())) {
            return WordClass::Math;
        }
    }
    // A plain number times a bold serif letter ("4k", "2i") is a vector
    // term.
    if letters.len() == 1
        && letters[0].bold
        && !is_sans_font(&letters[0].font)
        && gl.len() >= 2
        && gl.last().is_some_and(|g| g.ch == letters[0].ch)
        && gl[..gl.len() - 1].iter().all(|g| g.ch.is_ascii_digit() && !g.bold)
    {
        return WordClass::Math;
    }
    // (Punctuation or brackets around it do not change that: "i.", "j,",
    // "{I,".)
    // ("a)" alone is a part label.)
    let core = s.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | ',' | '.' | ';' | ':'));
    let label = s.ends_with(')') && !s.contains('(');
    if letters.len() == 1 && letters[0].bold && core.chars().count() == 1 && !label {
        // A lone bold serif letter is a vector/matrix name; a bold sans
        // letter is a label in prose ("Section B", "capacitor C").
        if is_sans_font(&letters[0].font) {
            return WordClass::Neutral;
        }
        return WordClass::Math;
    }
    if letters.len() >= 2 {
        let all_italic = letters.iter().all(|g| g.italic);
        if all_italic {
            let has_vowel = letters.iter().any(|g| "aeiouyAEIOUY".contains(g.ch));
            let sans = letters.iter().any(|g| is_sans_font(&g.font));
            // Italic serif capitals name points ("triangle ABC", "angle
            // AOB"), whatever their vowels.
            if !sans && letters.iter().all(|g| g.ch.is_ascii_uppercase()) && gl.iter().all(|g| g.ch.is_ascii_uppercase() || matches!(g.ch, ',' | '.' | ';' | ':')) {
                return WordClass::Math;
            }
            if letters.len() >= 3 && has_vowel || sans && letters.len() >= 3 {
                return WordClass::Text;
            }
            return WordClass::Math;
        }
        // Mixed: a number glued to an italic variable ("2x") is maths.
        if letters.iter().any(|g| g.italic) && letters.iter().filter(|g| !g.italic).count() <= 1 {
            return WordClass::Math;
        }
        return WordClass::Text;
    }
    if letters.len() == 1 {
        let l = letters[0];
        if l.italic || is_math_font(&l.font) {
            return WordClass::Math;
        }
        return WordClass::Neutral;
    }
    if gl.iter().any(|g| is_math_font(&g.font) && !g.ch.is_ascii_digit() && !g.ch.is_ascii_punctuation()) {
        return WordClass::Math;
    }
    WordClass::Neutral
}

fn is_numeric_word(s: &str) -> bool {
    let t = s.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | ',' | ';' | ':'));
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',' || c == '°') && t.chars().any(|c| c.is_ascii_digit())
}

/// A root sign with nothing under it is the sign itself, printed for a tick
/// ("Tick (√) one box", a "√" in a table's cell).
fn printed_ticks(text: &str) -> String {
    text.replace("$(\\sqrt{})$", "(√)").replace("$\\sqrt{}$", "√")
}

/// Emit a node sequence. `in_math` = the caller is already inside math mode
/// (a numerator, script, radicand …): prose words become `\text{…}`.
fn emit_nodes(pg: &PageGlyphs, nodes: &[Node], in_math: bool) -> String {
    // Split into words separated by Space / Gap.
    let mut words: Vec<(Vec<Node>, Option<Node>)> = Vec::new(); // (word, following separator)
    let mut cur: Vec<Node> = Vec::new();
    for n in nodes {
        match n {
            Node::Space | Node::WideSpace | Node::Gap => {
                if !cur.is_empty() {
                    words.push((std::mem::take(&mut cur), Some(n.clone())));
                } else if let Some(last) = words.last_mut() {
                    if matches!(n, Node::Gap) || matches!(n, Node::WideSpace) && !matches!(last.1, Some(Node::Gap)) {
                        last.1 = Some(n.clone());
                    }
                }
            }
            _ => cur.push(n.clone()),
        }
    }
    if !cur.is_empty() {
        words.push((cur, None));
    }
    if words.is_empty() {
        return String::new();
    }
    let mut classes: Vec<WordClass> = words.iter().map(|(w, _)| classify_word(pg, w)).collect();
    let mut texts: Vec<String> = words.iter().map(|(w, _)| word_string(pg, w)).collect();
    // A function's argument set a little off its name ("f (x)", "log₁₀ (a)")
    // is no part's label: its letter is italic.
    for k in 1..words.len() {
        let argument = match node_glyphs(pg, &words[k].0).as_slice() {
            [open, letter, close, ..] => open.ch == '(' && close.ch == ')' && letter.italic && letter.ch.is_ascii_lowercase() && words[k].0.len() <= 4,
            _ => false,
        };
        if !argument || classes[k] != WordClass::Text || matches!(words[k - 1].1, Some(Node::Gap)) {
            continue;
        }
        let name = texts[k - 1].trim_start_matches('(');
        let letter = matches!(name, "f" | "g" | "h" | "F" | "G" | "H" | "P" | "Q");
        if letter || FUNCTION_NAMES.contains(&name) {
            classes[k] = WordClass::Math;
            if letter {
                classes[k - 1] = WordClass::Math;
            }
        }
    }
    // An italic letter hyphenated to a prose word ("the x-axis", "the
    // y-coordinate"): the letter stays maths inside the prose word (marked
    // here, set as maths when the prose is written).
    for (k, (w, _)) in words.iter().enumerate() {
        let gl = node_glyphs(pg, w);
        // (A Greek letter's hyphen is no minus either: "α-glucose",
        // "β-carotene", "γ-rays", "α-1,4-glycosidic".)
        if !in_math && gl.len() >= 5 && w.iter().all(|n| matches!(n, Node::G(_))) && is_greek(gl[0].ch) && is_minus_like(gl[1].ch) {
            let rest = &gl[2..];
            let word = rest.split(|g| !(g.ch.is_ascii_alphabetic() && !g.italic)).map(|r| r.len()).max().unwrap_or(0);
            if word >= 3 && rest.iter().all(|g| !is_greek(g.ch) && (!g.italic || !g.ch.is_alphabetic()) && (g.ch.is_ascii_alphanumeric() || matches!(g.ch, ',' | '.' | ';' | ':' | ')' | '?') || is_minus_like(g.ch))) {
                classes[k] = WordClass::Text;
                texts[k] = format!("{MATH_OPEN}{}{MATH_CLOSE}-{}", latex_glyph(gl[0]).trim(), rest.iter().map(|g| if is_minus_like(g.ch) { '-' } else { g.ch }).collect::<String>());
                continue;
            }
        }
        if classes[k] != WordClass::Text || gl.len() < 4 || !w.iter().all(|n| matches!(n, Node::G(_))) {
            continue;
        }
        let head = gl.iter().take_while(|g| g.italic && g.ch.is_ascii_alphabetic()).count();
        let rest = &gl[head..];
        if head == 1 && matches!(rest[0].ch, '-' | '‐' | '‑' | '–') && rest.len() >= 3 && rest[1..].iter().all(|g| !g.italic && (g.ch.is_ascii_alphabetic() || matches!(g.ch, ',' | '.' | ';' | ':' | ')'))) {
            texts[k] = format!("{MATH_OPEN}{}{MATH_CLOSE}-{}", gl[0].ch, rest[1..].iter().map(|g| g.ch).collect::<String>());
        }
    }
    // Enlarged brackets (Symbol parentheses) around prose are punctuation,
    // not a delimited formula: a mark allocation "(10)" around bold digits,
    // a part label "(a)", a footer "(Total for Question 6 is 4 marks)".
    for (k, (w, _)) in words.iter().enumerate() {
        if let [Node::Delim('(', ')', inner)] = w.as_slice() {
            if let Some(t) = bracketed_prose(pg, inner) {
                classes[k] = WordClass::Text;
                texts[k] = format!("({})", t);
            }
        }
    }
    // Italic prose keeps its short words: a two-letter italic word with a
    // vowel next to an italic prose word ("(There is no need to estimate
    // …)") is a word, not a product of two variables.
    if !in_math {
        // An italic word: italic ASCII letters, with at most bracket or
        // punctuation marks at its ends ("[In", "need,").
        let italic_letters = |k: usize| -> Option<usize> {
            let gl = node_glyphs(pg, &words[k].0);
            if gl.is_empty() || !words[k].0.iter().all(|n| matches!(n, Node::G(_))) {
                return None;
            }
            let first = gl.iter().position(|g| g.ch.is_alphabetic())?;
            let last = gl.iter().rposition(|g| g.ch.is_alphabetic())?;
            let core = &gl[first..=last];
            let ends_ok = gl[..first].iter().chain(&gl[last + 1..]).all(|g| matches!(g.ch, '(' | '[' | ')' | ']' | ',' | '.' | ';' | ':' | '‘' | '’' | '“' | '”' | '\'' | '"' | '«' | '»' | '¡' | '¿' | '!' | '?'));
            // (A hyphen may join two: "Co-owner of a Lonely Heart".)
            let letters = core.iter().filter(|g| g.italic && g.ch.is_alphabetic() && !is_greek(g.ch)).count();
            (ends_ok && core.iter().all(|g| g.italic && g.ch.is_alphabetic() && !is_greek(g.ch) || matches!(g.ch, '-' | '‐') && letters >= 5)).then_some(core.len())
        };
        loop {
            let mut changed = false;
            for k in 0..words.len() {
                let Some(n) = italic_letters(k) else { continue };
                if classes[k] != WordClass::Math {
                    continue;
                }
                // ("about x = a is given by", "the formula V = …": a letter
                // beside a relation is its variable.)
                let relation = |g: Option<&&Glyph>| g.is_some_and(|g| matches!(g.ch, '=' | '≡' | '≈' | '<' | '>' | '≤' | '≥' | '⩽' | '⩾' | '+' | '−' | '×' | '∈'));
                if k > 0 && relation(node_glyphs(pg, &words[k - 1].0).last()) || k + 1 < words.len() && relation(node_glyphs(pg, &words[k + 1].0).first()) {
                    continue;
                }
                let prose = |j: usize| italic_letters(j).is_some() && classes[j] == WordClass::Text;
                let before = k > 0 && prose(k - 1);
                let after = k + 1 < words.len() && prose(k + 1);
                let letters: String = texts[k].chars().filter(|c| c.is_alphabetic()).collect();
                let mut pair = letters.chars();
                let name = matches!((pair.next(), pair.next()), (Some(a), Some(b)) if a.is_uppercase() && b.is_lowercase());
                let vowel = letters.chars().any(|c| "aeiouyAEIOUY".contains(c) || !c.is_ascii());
                // ("Dr Who", and "[To the crowd]", whoever is named next.)
                let short_word = n == 2 && (vowel || name) && (before || after || name && vowel && texts[k].starts_with('['));
                // ("in A Midsummer Night's Dream", "Henry V", "P. T. Barnum")
                let article = n == 1 && matches!(letters.as_str(), "a" | "A" | "I") && after;
                let numeral = n == 1 && matches!(letters.as_str(), "I" | "V" | "X") && before;
                let initial = n == 1 && letters.chars().all(char::is_uppercase) && texts[k].ends_with('.') && after;
                if short_word || article || numeral || initial {
                    classes[k] = WordClass::Text;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        // The italic tail of an italic sentence ("… network is 1960 m]") is
        // prose too, numbers and units included.
        let italic_tail = |k: usize| {
            let gl = node_glyphs(pg, &words[k].0);
            !gl.is_empty() && words[k].0.iter().all(|n| matches!(n, Node::G(_))) && gl.iter().all(|g| g.italic || matches!(g.ch, '(' | '[' | ')' | ']' | ',' | '.' | ';' | ':'))
        };
        if let Some(start) = (1..words.len()).find(|&k| (k..words.len()).all(|j| italic_tail(j)) && italic_letters(k - 1).is_some() && classes[k - 1] == WordClass::Text) {
            for c in classes.iter_mut().skip(start) {
                if *c == WordClass::Math {
                    *c = WordClass::Text;
                }
            }
        }
    }
    // A function name is maths before its argument ("sin x", "sin 30°",
    // "sin(", "sin θ"). Before a word of prose, or ending a sentence, it is
    // the word: English "I sin in envying", "so deep a sin."; Spanish "sin
    // duda", without doubt. (A capitalised word can be an angle's name,
    // "cos ABC", so the word after must have a lower-case letter.) Ending
    // its line, the word before decides: "las personas sin" runs on to
    // "techo", "such a sin" and Spanish "y sin" to their next line, while
    // maths sets a number or an operator before it (and never an upright
    // "a" or "I").
    if !in_math {
        let prose_word = |j: usize| {
            let letters: Vec<char> = texts[j].chars().filter(|c| c.is_alphabetic()).collect();
            classes[j] == WordClass::Text && letters.len() >= 2 && letters.iter().any(|c| c.is_lowercase())
        };
        let upright_little_word = |j: usize| {
            matches!(texts[j].as_str(), "a" | "I" | "y" | "o" | "e") && node_glyphs(pg, &words[j].0).iter().all(|g| !g.italic)
        };
        let words_of_prose: Vec<usize> = (0..words.len())
            .filter(|&k| classes[k] == WordClass::Func)
            .filter(|&k| {
                texts[k].trim_end().ends_with(['.', ',', ';', ':', '?', '!', '’', '”', '…', '—', '–'])
                    || if k + 1 < words.len() { prose_word(k + 1) } else { k > 0 && (prose_word(k - 1) || upright_little_word(k - 1)) }
            })
            .collect();
        for k in words_of_prose {
            classes[k] = WordClass::Text;
        }
    }
    // Monospace words are code: verbatim, in an inline code span, never
    // maths ("the instruction `ADD R3, R3, R0`").
    if !in_math {
        // (Prose punctuation set after a code word, "register `d`.", is not
        // part of the code.)
        let code: Vec<Option<usize>> = words
            .iter()
            .map(|(w, _)| {
                let gl = node_glyphs(pg, w);
                let tail = gl.iter().rev().take_while(|g| !g.mono && matches!(g.ch, '.' | ',' | ';' | ':' | '?' | '!' | ')')).count();
                let core = &gl[..gl.len() - tail];
                (!core.is_empty() && w.iter().all(|n| matches!(n, Node::G(_))) && core.iter().all(|g| g.mono)).then_some(tail)
            })
            .collect();
        let mut k = 0;
        while k < words.len() {
            if code[k].is_none() {
                k += 1;
                continue;
            }
            let mut j = k;
            while j + 1 < words.len() && code[j] == Some(0) && code[j + 1].is_some() && !matches!(words[j].1, Some(Node::Gap)) {
                j += 1;
            }
            for m in k..=j {
                classes[m] = WordClass::Text;
            }
            texts[k] = format!("`{}", texts[k]);
            let tail = code[j].unwrap_or(0);
            let cut = texts[j].char_indices().rev().nth(tail.saturating_sub(1)).map(|(i, _)| i).filter(|_| tail > 0).unwrap_or(texts[j].len());
            texts[j] = format!("{}`{}", &texts[j][..cut], &texts[j][cut..]);
            k = j + 1;
        }
    }
    // Line-leading labels are prose: a bold question number ("1 9", "5",
    // "12."), part labels, and a bold MCQ option letter ("A an attractive
    // force …", "A 10^20") never join the maths that follows them.
    if !in_math {
        let is_bold_glyphs = |w: &[Node]| w.iter().all(|n| matches!(n, Node::G(i) if pg.glyphs[*i].bold));
        let bold_number = |k: usize| {
            let t = texts[k].trim_end_matches('.');
            !t.is_empty() && t.len() <= 2 && t.chars().all(|c| c.is_ascii_digit()) && is_bold_glyphs(&words[k].0)
        };
        let mut k = 0;
        while k < words.len() {
            if bold_number(k) {
                classes[k] = WordClass::Text;
                k += 1;
            } else if k > 0 && texts[k] == "." && k + 1 < words.len() && bold_number(k + 1) {
                // The boxed AQA part number after the question number
                // ("0 1 . 2").
                classes[k] = WordClass::Text;
                classes[k + 1] = WordClass::Text;
                k += 2;
            } else {
                break;
            }
        }
        while k < words.len() && PART_LABEL_RE.is_match(&texts[k]) {
            k += 1;
        }
        if k + 1 < words.len() {
            let t = texts[k].as_str();
            let next_is_op = texts[k + 1].chars().next().map(|c| is_operator_char(c) || c == '=').unwrap_or(false);
            if t.len() == 1 && matches!(t, "A" | "B" | "C" | "D" | "E") && is_bold_glyphs(&words[k].0) && !next_is_op {
                classes[k] = WordClass::Text;
            }
        }
    }
    // A standalone dash between maths is a minus sign, and so is one drawn
    // in a maths font before maths (a negative value after an option letter,
    // "A −6.76 × 10^14 J").
    for k in 0..words.len() {
        let t = texts[k].as_str();
        if t.chars().count() == 1 && t.chars().all(is_minus_like) && !words[k].0.iter().any(|n| n.is_struct()) {
            let prev_m = k > 0 && matches!(classes[k - 1], WordClass::Math | WordClass::Neutral) && !matches!(words[k - 1].1, Some(Node::Gap));
            let next_m = k + 1 < words.len() && matches!(classes[k + 1], WordClass::Math | WordClass::Neutral | WordClass::Func);
            let math_font = node_glyphs(pg, &words[k].0).iter().all(|g| is_math_font(&g.font));
            // Inside a script or fraction part a dash is always a minus.
            if (prev_m || math_font) && next_m || in_math {
                classes[k] = WordClass::Math;
            } else {
                classes[k] = WordClass::Text;
            }
        }
    }
    // Math runs: maximal Math/Neutral/Func sequences containing Math or Func,
    // not crossing a Gap; neutral edge words that are not numeric are trimmed.
    let mut in_run = vec![false; words.len()];
    if in_math {
        for (k, c) in classes.iter().enumerate() {
            in_run[k] = *c != WordClass::Text;
        }
    }
    let mut k = if in_math { words.len() } else { 0 };
    while k < words.len() {
        if classes[k] == WordClass::Text {
            k += 1;
            continue;
        }
        let mut j = k;
        while j < words.len() && classes[j] != WordClass::Text {
            let gap_after = matches!(words[j].1, Some(Node::Gap));
            j += 1;
            if gap_after {
                break;
            }
        }
        // [k, j) is a candidate run.
        let has_math = (k..j).any(|m| matches!(classes[m], WordClass::Math | WordClass::Func));
        if has_math {
            let mut a = k;
            let mut b = j;
            let keep_edge = |m: usize| -> bool {
                matches!(classes[m], WordClass::Math | WordClass::Func)
                    || is_numeric_word(&texts[m])
                    || texts[m].chars().any(|c| matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '|' | '‖'))
            };
            // An operator binds the word on its other side ("2 − 3i", "−4 + 4i"),
            // and an upright i after maths is its imaginary unit ("…/9 i").
            let binary = |c: char| matches!(c, '+' | '-' | '−' | '×' | '÷' | '=' | '<' | '>' | '≤' | '≥' | '⩽' | '⩾' | '±');
            // (A bold sans letter is a label in prose: "from S to A = …".)
            let sans_label = |m: usize| {
                let gl = node_glyphs(pg, &words[m].0);
                gl.len() == 1 && gl[0].bold && is_sans_font(&gl[0].font)
            };
            let operand_after = |m: usize| m > k && !sans_label(m) && texts[m - 1].trim_end().chars().last().is_some_and(binary);
            let operand_before = |m: usize| m + 1 < j && !sans_label(m) && texts[m + 1].trim_start().chars().next().is_some_and(binary);
            let unit_i = |m: usize| m > k && texts[m].trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ':')) == "i" && matches!(classes[m - 1], WordClass::Math);
            while a < b && !keep_edge(a) && !operand_before(a) {
                a += 1;
            }
            while b > a && !keep_edge(b - 1) && !operand_after(b - 1) && !unit_i(b - 1) {
                b -= 1;
            }
            for m in a..b {
                in_run[m] = true;
            }
        }
        k = j.max(k + 1);
    }
    if !in_math {
        let mut a = 0;
        while a < words.len() {
            let mut b = a + 1;
            while b < words.len() && in_run[b] == in_run[a] && !matches!(words[b - 1].1, Some(Node::Gap)) {
                b += 1;
            }
            if in_run[a] && bold_print(pg, &words[a..b]) {
                in_run[a..b].fill(false);
            }
            a = b;
        }
    }
    let mut out = String::new();
    let mut m = 0;
    while m < words.len() {
        if in_run[m] {
            let mut j = m;
            let mut latex = String::new();
            while j < words.len() && in_run[j] {
                let piece = latex_word(pg, &words[j].0);
                // A minus opening the run is the sign of what follows it.
                let opening_minus = j == m + 1 && latex == "-";
                if j > m && !opening_minus {
                    if matches!(words[j - 1].1, Some(Node::WideSpace)) {
                        latex.push_str("\\quad ");
                    } else if DIFFERENTIAL_RE.is_match(&piece) && !latex.trim_end().ends_with(['=', '+', '-', '(', '{']) {
                        // The integrand and its differential are set apart
                        // ("ln x dx", not "ln xdx").
                        latex.push_str(" \\, ");
                    } else {
                        latex.push(' ');
                    }
                }
                latex.push_str(&piece);
                let gap_after = matches!(words[j].1, Some(Node::Gap));
                j += 1;
                if gap_after {
                    break;
                }
            }
            // Sentence punctuation after the maths stays outside it.
            let mut trail = String::new();
            while latex.ends_with('.') || latex.ends_with(',') || latex.ends_with(';') || latex.ends_with(':') || latex.ends_with('?') {
                let c = latex.pop().unwrap();
                trail.insert(0, c);
            }
            let latex = latex.trim().to_string();
            if !out.is_empty() && !out.ends_with(' ') && !out.ends_with('\t') {
                out.push(' ');
            }
            if in_math {
                out.push_str(&latex);
            } else if !latex.is_empty() {
                out.push('$');
                out.push_str(&latex);
                out.push('$');
            }
            out.push_str(&trail);
            if j < words.len() {
                out.push(if matches!(words[j - 1].1, Some(Node::Gap)) { '\t' } else { ' ' });
            }
            m = j;
        } else {
            // Text run.
            let mut j = m;
            let mut text = String::new();
            while j < words.len() && !in_run[j] {
                text.push_str(&texts[j]);
                if j + 1 < words.len() && !in_run[j + 1] {
                    text.push(if matches!(words[j].1, Some(Node::Gap)) { '\t' } else { ' ' });
                }
                j += 1;
            }
            if in_math {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
                // Maths mode ignores spaces outside the text: the words keep
                // theirs inside it ("\text{for }1 < x").
                let lead = if out.is_empty() { "" } else { " " };
                let tail = if j < words.len() { " " } else { "" };
                let text = text.replace([MATH_OPEN, MATH_CLOSE], "");
                out.push_str(&format!("\\text{{{lead}{}{tail}}}", escape_text_in_math(&text)));
            } else {
                out.push_str(&escape_prose(&text).replace([MATH_OPEN, MATH_CLOSE], "$"));
            }
            if j < words.len() {
                out.push(if matches!(words[j - 1].1, Some(Node::Gap)) { '\t' } else { ' ' });
            }
            m = j;
        }
    }
    out.trim_end().to_string()
}

/// Bold figures and words that a sign joins are a heading's print, not a
/// formula: "March 2022 (2015 = 100)", "Passage 4(a) –", "Count for 2 min".
/// (A letter by itself is a vector's or a matrix's.)
fn bold_print(pg: &PageGlyphs, words: &[(Vec<Node>, Option<Node>)]) -> bool {
    let glyphs: Vec<&Glyph> = words.iter().flat_map(|(w, _)| node_glyphs(pg, w)).collect();
    let plain = words.iter().flat_map(|(w, _)| w).all(|n| matches!(n, Node::G(_)));
    let bold = glyphs.iter().all(|g| g.bold && !g.italic || !g.ch.is_alphanumeric());
    let text: String = words.iter().map(|(w, _)| word_string(pg, w)).collect::<Vec<_>>().join(" ");
    static PRINT_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^(?:\d[\d.,]*|[a-z]{2,}|\([a-z]\)|[\s()\[\],.:;+=/%£–−-])+$").unwrap()
    });
    plain && bold && glyphs.iter().any(|g| g.ch.is_ascii_alphanumeric()) && PRINT_RE.is_match(&text)
}

/// The plain text of a bracketed group when it is prose rather than maths:
/// bold digits (a mark allocation), an upright part label, or at least two
/// upright words. Any structure (fraction, script, radical) keeps it maths.
fn bracketed_prose(pg: &PageGlyphs, inner: &[Node]) -> Option<String> {
    let mut text = String::new();
    for n in inner {
        match n {
            Node::G(i) => text.push(pg.glyphs[*i].ch),
            Node::Space | Node::WideSpace | Node::Gap => text.push(' '),
            _ => return None,
        }
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let glyphs = node_glyphs(pg, inner);
    if glyphs.is_empty() {
        return None;
    }
    let marks = glyphs.len() <= 3 && glyphs.iter().all(|g| g.ch.is_ascii_digit() && g.bold);
    let label = PART_LABEL_RE.is_match(&format!("({})", text)) && glyphs.iter().all(|g| !g.italic);
    let words = text
        .split(' ')
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2)
        .filter(|w| node_glyphs_for_word(pg, inner, w).iter().all(|g| !g.italic))
        .count();
    (marks || label || words >= 2).then_some(text)
}

/// Glyphs of the first occurrence of `word` among a node list's glyphs.
fn node_glyphs_for_word<'a>(pg: &'a PageGlyphs, nodes: &[Node], word: &str) -> Vec<&'a Glyph> {
    let gl = node_glyphs(pg, nodes);
    let chars: Vec<char> = word.chars().collect();
    (0..gl.len())
        .find(|&s| s + chars.len() <= gl.len() && (0..chars.len()).all(|k| gl[s + k].ch == chars[k]))
        .map(|s| gl[s..s + chars.len()].to_vec())
        .unwrap_or_default()
}

fn escape_text_in_math(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\backslash "),
            '{' => o.push_str("\\{"),
            '}' => o.push_str("\\}"),
            '$' => o.push_str("\\$"),
            '%' => o.push_str("\\%"),
            '&' => o.push_str("\\&"),
            '#' => o.push_str("\\#"),
            '_' => o.push_str("\\_"),
            '\t' => o.push(' '),
            _ => o.push(c),
        }
    }
    o
}

/// A differential standing as its own word: "\mathrm{d}x", "\mathrm{d}\theta".
static DIFFERENTIAL_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"^\\mathrm\{d\}(?:[A-Za-z]|\\[a-z]+)$").unwrap());

/// Marks around a maths letter inside a prose word (see [`emit_nodes`]):
/// Unicode noncharacters, which no source text contains.
const MATH_OPEN: char = '\u{FDD0}';
const MATH_CLOSE: char = '\u{FDD1}';

fn escape_prose(s: &str) -> String {
    s.replace('$', "\\$")
}

/// Units that stand side by side in a compound one.
const UNITS: &[&str] = &["m", "s", "g", "kg", "km", "cm", "mm", "dm", "N", "kN", "J", "kJ", "W", "K", "A", "C", "V", "T", "Pa", "mol", "rad", "h"];

/// LaTeX for one word (a sequence of nodes without spaces) in math mode.
fn latex_word(pg: &PageGlyphs, word: &[Node]) -> String {
    let mut out = String::new();
    let mut k = 0;
    while k < word.len() {
        // Group consecutive upright letters into one token (function names,
        // units, differentials).
        if let Node::G(i) = word[k] {
            let g = &pg.glyphs[i];
            if g.ch.is_ascii_alphabetic() && !g.italic && !g.bold && !is_math_font(&g.font) {
                let mut j = k;
                let mut run = String::new();
                let mut scripts: Option<(&Option<Vec<Node>>, &Option<Vec<Node>>)> = None;
                while j < word.len() {
                    // Units a thin space apart ("5.3 m s⁻¹", OCR Further
                    // Mechanics Jun 2023) are two, not one ("ms").
                    let next = match &word[j] {
                        Node::G(h) => Some(*h),
                        Node::Scripted { base, .. } => match base.as_ref() {
                            Node::G(h) => Some(*h),
                            _ => None,
                        },
                        _ => None,
                    };
                    let last = (j > k).then(|| match &word[j - 1] {
                        Node::G(h) => Some(&pg.glyphs[*h]),
                        _ => None,
                    });
                    if let (Some(h), Some(Some(last))) = (next, last) {
                        if pg.glyphs[h].lx0 - last.lx1 >= 0.07 * last.size && UNITS.contains(&run.as_str()) {
                            break;
                        }
                    }
                    match &word[j] {
                        Node::G(h) if pg.glyphs[*h].ch.is_ascii_alphabetic() && !pg.glyphs[*h].italic && !pg.glyphs[*h].bold => {
                            run.push(pg.glyphs[*h].ch);
                            j += 1;
                        }
                        Node::Scripted { base, sub, sup } => {
                            if let Node::G(h) = base.as_ref() {
                                let bg = &pg.glyphs[*h];
                                if bg.ch.is_ascii_alphabetic() && !bg.italic && !bg.bold {
                                    run.push(bg.ch);
                                    scripts = Some((sub, sup));
                                    j += 1;
                                }
                            }
                            break;
                        }
                        _ => break,
                    }
                }
                let mut piece = upright_run(&run);
                if let Some((sub, sup)) = scripts {
                    piece.push_str(&script_suffix(pg, sub, sup));
                }
                push_latex(&mut out, &piece);
                let parted = scripts.is_none() && UNITS.contains(&run.as_str()) && word.get(j).is_some_and(|n| {
                    let h = match n {
                        Node::G(h) => *h,
                        Node::Scripted { base, .. } => match base.as_ref() {
                            Node::G(h) => *h,
                            _ => return false,
                        },
                        _ => return false,
                    };
                    pg.glyphs[h].ch.is_ascii_alphabetic() && !pg.glyphs[h].italic
                });
                if parted {
                    out.push_str("\\,");
                }
                k = j;
                continue;
            }
        }
        let piece = latex_node(pg, &word[k]);
        push_latex(&mut out, &piece);
        k += 1;
    }
    out
}

/// Append a LaTeX fragment, separating a control word from a following letter.
fn push_latex(out: &mut String, piece: &str) {
    if piece.is_empty() {
        return;
    }
    let ends_control_word = {
        let bytes = out.as_bytes();
        let mut i = bytes.len();
        while i > 0 && bytes[i - 1].is_ascii_alphabetic() {
            i -= 1;
        }
        i > 0 && i < bytes.len() && bytes[i - 1] == b'\\'
    };
    if ends_control_word && piece.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false) {
        out.push(' ');
    }
    out.push_str(piece);
}

fn script_suffix(pg: &PageGlyphs, sub: &Option<Vec<Node>>, sup: &Option<Vec<Node>>) -> String {
    let mut s = String::new();
    if let Some(sb) = sub {
        let t = emit_nodes(pg, sb, true);
        // A one-letter subscript label ("m_e", "V_C") is written bare, as is
        // conventional; its upright style carries no meaning of its own.
        let t = match t.strip_prefix("\\mathrm{").and_then(|r| r.strip_suffix('}')) {
            Some(l) if l.chars().count() == 1 && l.chars().all(|c| c.is_ascii_alphabetic()) => l.to_string(),
            _ => t,
        };
        if t.chars().count() == 1 && t.chars().all(|c| c.is_ascii_alphanumeric()) {
            s.push('_');
            s.push_str(&t);
        } else {
            s.push_str(&format!("_{{{}}}", t));
        }
    }
    if let Some(sp) = sup {
        s.push_str(&format!("^{{{}}}", emit_nodes(pg, sp, true)));
    }
    s
}

fn upright_run(run: &str) -> String {
    if FUNCTION_NAMES.contains(&run) {
        return match run {
            "cosec" | "sech" | "cosech" | "arsinh" | "arcosh" | "artanh" => format!("\\operatorname{{{}}}", run),
            _ => format!("\\{}", run),
        };
    }
    if run.chars().count() == 1 {
        return format!("\\mathrm{{{}}}", run);
    }
    format!("\\text{{{}}}", run)
}

fn latex_node(pg: &PageGlyphs, n: &Node) -> String {
    match n {
        Node::G(i) => latex_glyph(&pg.glyphs[*i]),
        Node::Space => " ".to_string(),
        Node::WideSpace => "\\quad ".to_string(),
        Node::Gap => "\\quad ".to_string(),
        Node::Frac(a, b) => format!("\\frac{{{}}}{{{}}}", emit_nodes(pg, a, true), emit_nodes(pg, b, true)),
        Node::Sqrt(idx, body) => match idx {
            Some(ix) => format!("\\sqrt[{}]{{{}}}", emit_nodes(pg, ix, true), emit_nodes(pg, body, true)),
            None => format!("\\sqrt{{{}}}", emit_nodes(pg, body, true)),
        },
        Node::Delim(l, r, body) => format!("\\left{}{}\\right{}", delim_latex(*l), emit_nodes(pg, body, true), delim_latex(*r)),
        Node::Matrix(l, r, rows) => {
            let env = match (l, r) {
                ('(', ')') => "pmatrix",
                ('[', ']') => "bmatrix",
                ('|', '|') => "vmatrix",
                ('{', '}') => "Bmatrix",
                _ => "matrix",
            };
            let body = rows
                .iter()
                .map(|row| row.iter().map(|c| emit_nodes(pg, c, true)).collect::<Vec<_>>().join(" & "))
                .collect::<Vec<_>>()
                .join(" \\\\ ");
            if env == "matrix" {
                format!("\\left{}\\begin{{matrix}}{}\\end{{matrix}}\\right{}", delim_latex(*l), body, delim_latex(*r))
            } else {
                format!("\\begin{{{env}}}{body}\\end{{{env}}}")
            }
        }
        Node::Cases(rows) => {
            let body = rows
                .iter()
                .map(|r| {
                    // A wide gap inside a row separates the condition column.
                    let mut parts: Vec<Vec<Node>> = vec![Vec::new()];
                    for n in r {
                        if matches!(n, Node::Gap) {
                            parts.push(Vec::new());
                        } else {
                            parts.last_mut().unwrap().push(n.clone());
                        }
                    }
                    parts.iter().filter(|p| !p.is_empty()).map(|p| emit_nodes(pg, p, true)).collect::<Vec<_>>().join(" & ")
                })
                .collect::<Vec<_>>()
                .join(" \\\\ ");
            format!("\\begin{{cases}}{}\\end{{cases}}", body)
        }
        Node::Scripted { base, sub, sup } => {
            let mut s = match base.as_ref() {
                Node::G(i) => {
                    let g = &pg.glyphs[*i];
                    if g.ch.is_ascii_alphabetic() && !g.italic && !g.bold && !is_math_font(&g.font) {
                        format!("\\mathrm{{{}}}", g.ch)
                    } else {
                        latex_glyph(g)
                    }
                }
                other => latex_node(pg, other),
            };
            s.push_str(&script_suffix(pg, sub, sup));
            s
        }
        Node::Pre { sub, sup } => {
            let mut s = String::from("{}");
            if let Some(sp) = sup {
                s.push_str(&format!("^{{{}}}", emit_nodes(pg, sp, true)));
            }
            if let Some(sb) = sub {
                s.push_str(&format!("_{{{}}}", emit_nodes(pg, sb, true)));
            }
            s
        }
        Node::BigOp { op, lower, upper } => {
            let mut s = latex_glyph(&pg.glyphs[*op]);
            if let Some(lo) = lower {
                s.push_str(&format!("_{{{}}}", emit_nodes(pg, lo, true)));
            }
            if let Some(up) = upper {
                s.push_str(&format!("^{{{}}}", emit_nodes(pg, up, true)));
            }
            s
        }
        Node::Accent(kind, body) => {
            let cmd = match kind {
                AccentKind::Bar => "bar",
                AccentKind::Overline => "overline",
                AccentKind::Underline => "underline",
                AccentKind::Hat => "hat",
                AccentKind::Tilde => "tilde",
                AccentKind::Dot => "dot",
                AccentKind::DDot => "ddot",
                AccentKind::Vec => "vec",
                AccentKind::OverArrow => "overrightarrow",
            };
            format!("\\{}{{{}}}", cmd, emit_nodes(pg, body, true))
        }
    }
}

fn delim_latex(c: char) -> &'static str {
    match c {
        '(' => "(",
        ')' => ")",
        '[' => "[",
        ']' => "]",
        '{' => "\\{",
        '}' => "\\}",
        '|' => "|",
        '‖' => "\\|",
        '〈' | '⟨' => "\\langle",
        '〉' | '⟩' => "\\rangle",
        _ => ".",
    }
}

/// The Greek letters written as LaTeX commands. An answer line's label is
/// read back through the same table (`answer_space_words`).
const GREEK_LATEX: &[(char, &str)] = &[
    ('α', "\\alpha"), ('β', "\\beta"), ('γ', "\\gamma"), ('δ', "\\delta"), ('ε', "\\varepsilon"), ('ϵ', "\\varepsilon"), ('ζ', "\\zeta"),
    ('η', "\\eta"), ('θ', "\\theta"), ('ϑ', "\\vartheta"), ('ι', "\\iota"), ('κ', "\\kappa"), ('λ', "\\lambda"), ('μ', "\\mu"), ('µ', "\\mu"),
    ('ν', "\\nu"), ('ξ', "\\xi"), ('π', "\\pi"), ('ϖ', "\\varpi"), ('ρ', "\\rho"), ('σ', "\\sigma"), ('ς', "\\varsigma"), ('τ', "\\tau"),
    ('υ', "\\upsilon"), ('φ', "\\phi"), ('ϕ', "\\phi"), ('χ', "\\chi"), ('ψ', "\\psi"), ('ω', "\\omega"),
    ('Γ', "\\Gamma"), ('Δ', "\\Delta"), ('Θ', "\\Theta"), ('Λ', "\\Lambda"), ('Ξ', "\\Xi"), ('Π', "\\Pi"), ('Σ', "\\Sigma"),
    ('Υ', "\\Upsilon"), ('Φ', "\\Phi"), ('Ψ', "\\Psi"), ('Ω', "\\Omega"),
];

fn latex_glyph(g: &Glyph) -> String {
    let c = g.ch;
    if c.is_ascii_alphabetic() {
        return if g.bold && g.italic {
            format!("\\boldsymbol{{{}}}", c)
        } else if g.bold {
            format!("\\mathbf{{{}}}", c)
        } else {
            c.to_string()
        };
    }
    if c.is_ascii_digit() {
        return if g.bold { format!("\\mathbf{{{}}}", c) } else { c.to_string() };
    }
    let s: &str = match c {
        '−' | '–' | '‒' | '-' => "-",
        '×' => "\\times",
        '÷' => "\\div",
        '±' => "\\pm",
        '∓' => "\\mp",
        '≤' => "\\leq",
        '≥' => "\\geq",
        '⩽' => "\\leqslant",
        '⩾' => "\\geqslant",
        '≠' => "\\neq",
        '≈' => "\\approx",
        '≡' => "\\equiv",
        '∝' => "\\propto",
        '∼' | '~' => "\\sim",
        '≅' => "\\cong",
        '≃' => "\\simeq",
        '→' => "\\rightarrow",
        '←' => "\\leftarrow",
        '↔' => "\\leftrightarrow",
        '⇒' | '⟹' => "\\Rightarrow",
        '⇐' => "\\Leftarrow",
        '⇔' | '⟺' => "\\Leftrightarrow",
        '↦' => "\\mapsto",
        '∞' => "\\infty",
        '∑' => "\\sum",
        '∏' => "\\prod",
        '∫' | '⌠' | '⌡' | '⎮' => "\\int",
        // A bracket extension piece standing alone (never assembled with a
        // top and bottom) is drawn as a plain vertical bar ("3 ⎜ 0" key).
        '⎜' | '⎟' | '⎢' | '⎥' | '⎪' | '⏐' | '│' => "|",
        '∮' => "\\oint",
        '∂' => "\\partial",
        '∇' => "\\nabla",
        '∈' => "\\in",
        '∉' => "\\notin",
        '⊂' => "\\subset",
        '⊆' => "\\subseteq",
        '∪' => "\\cup",
        '∩' => "\\cap",
        '∅' => "\\emptyset",
        '∠' => "\\angle",
        '〈' | '⟨' => "\\langle",
        '〉' | '⟩' => "\\rangle",
        '½' => "\\frac{1}{2}",
        '¼' => "\\frac{1}{4}",
        '¾' => "\\frac{3}{4}",
        // (The increment sign, "∆H", is another character than Delta.)
        '∆' => "\\Delta",
        '∡' => "\\measuredangle",
        '⊙' => "\\odot",
        '≢' => "\\not\\equiv",
        '⊄' => "\\not\\subset",
        '°' => "^{\\circ}",
        '′' => "'",
        '″' => "''",
        '·' | '⋅' | '∙' => "\\cdot",
        '∘' => "\\circ",
        '∴' => "\\therefore",
        '∵' => "\\because",
        '⊥' => "\\perp",
        '∥' => "\\parallel",
        '∀' => "\\forall",
        '∃' => "\\exists",
        '⊗' => "\\otimes",
        '⊕' => "\\oplus",
        '≪' => "\\ll",
        '≫' => "\\gg",
        '‖' => "\\|",
        '%' => "\\%",
        '#' => "\\#",
        '&' => "\\&",
        '$' => "\\$",
        '_' => "\\_",
        '{' => "\\{",
        '}' => "\\}",
        '…' | '⋯' => "\\ldots",
        '√' => "\\sqrt{}",
        '□' => "\\square ",
        'ℝ' => "\\mathbb{R}",
        'ℍ' => "\\mathbb{H}",
        'ℙ' => "\\mathbb{P}",
        'ℕ' => "\\mathbb{N}",
        'ℤ' => "\\mathbb{Z}",
        'ℚ' => "\\mathbb{Q}",
        'ℂ' => "\\mathbb{C}",
        '⇌' => "\\rightleftharpoons",
        // The standard-state sign is typeset as a circle with a bar.
        '⦵' | 'ө' => "\\ominus",
        '✓' => "\\checkmark",
        '☉' => "\\odot",
        '∗' => "*",
        '⁄' => "/",
        '\u{203E}' => "",
        'ο' => "o",
        'Α' => "A",
        'Β' => "B",
        'Ε' => "E",
        'Ζ' => "Z",
        'Η' => "H",
        'Ι' => "I",
        'Κ' => "K",
        'Μ' => "M",
        'Ν' => "N",
        'Ο' => "O",
        'Ρ' => "P",
        'Τ' => "T",
        'Χ' => "X",
        _ => GREEK_LATEX.iter().find(|&&(g, _)| g == c).map_or("", |&(_, l)| l),
    };
    if !s.is_empty() {
        return s.to_string();
    }
    if c == UNKNOWN_GLYPH {
        return c.to_string();
    }
    if c.is_ascii() {
        return c.to_string();
    }
    format!("\\text{{{}}}", c)
}

// ── Question map from geometric headings ────────────────────────────────────
//
// A question heading is a question number printed in the page's heading
// column (the left margin): "1." (Edexcel), "1" (CIE, GCSE), boxed "0 1"
// (AQA), "Question 1" (Madas). The column is measured per document from the
// candidates themselves, so body lines that happen to start with a number
// (stem-and-leaf rows, "3 significant figures.") never qualify. A question
// owns every body line from its heading to the next question's heading (or
// an end-of-paper marker) — exact line boundaries, no page-fraction proxies.

/// One question located on the layout pages.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutQuestion {
    pub number: u32,
    /// Body lines in reading order as (page, line index in `LayoutPage::lines`).
    pub lines: Vec<(usize, usize)>,
    pub start_page: usize,
    pub end_page: usize,
    /// Heading line top (points) on the start page.
    pub start_y: f32,
    /// Top of the next question's heading when it shares the end page.
    pub end_y: Option<f32>,
    /// Index in `lines` where reference material printed elsewhere for
    /// this question (a data table "included so that you can answer …")
    /// was appended: the body ends with that material, complete as printed.
    pub reference_from: Option<usize>,
    /// Material printed for this question before an earlier heading, and
    /// where it lies, so that its figures are this question's as well: a
    /// stem it shares with the questions before it ("Questions 3 and 4
    /// refer to the following information.", opening its lines; the first
    /// question the stem names starts there instead), or reference material
    /// ("This table is included so that you can answer …", ending them).
    pub ahead: Option<AheadWindow>,
    /// The pages of a source booklet bound in after the questions that print
    /// what it asks about; their lines follow its own.
    pub attached: Vec<AheadWindow>,
    /// How many of `lines` are printed before the question's own number (a
    /// set text's title, a shared stem, the extracts it asks about).
    pub opening: usize,
    /// What the paper's front page makes it worth, where no question prints
    /// its marks ("The total mark for this paper is 50", "Answer two
    /// questions", "All questions are worth equal marks").
    pub worth: Option<u32>,
    /// A question that was not found (an allocation or a lettered part with
    /// no number of its own) was read among this one's lines.
    pub holds_missed: bool,
}

impl LayoutQuestion {
    /// Opens the question with lines printed before its number for it.
    pub(crate) fn open_with(&mut self, run: &[(usize, usize)]) {
        self.opening += run.len();
        prepend_run(self, run);
    }

    /// The first page the question is read from: its heading's, or that of
    /// material printed ahead of it for it.
    pub fn first_page(&self) -> usize {
        self.ahead.map_or(self.start_page, |w| w.start_page.min(self.start_page))
    }

    /// Every page the question is read from, those of a booklet last.
    pub fn read_pages(&self) -> impl Iterator<Item = usize> + '_ {
        (self.first_page()..=self.end_page).chain(self.attached.iter().map(|w| w.start_page))
    }
}

/// Where material printed ahead of a question for it lies: from its first
/// line to the next question's heading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AheadWindow {
    pub start_page: usize,
    pub start_y: f32,
    pub end_page: usize,
    pub end_y: f32,
    /// The material ends the question's lines (reference material, from
    /// [`LayoutQuestion::reference_from`]) rather than opening them.
    pub appended: bool,
    /// The material is shown as one picture, this part of its page (a map
    /// with its key, a page of photographs).
    pub whole: Option<[f32; 4]>,
}

impl AheadWindow {
    /// The point (page, y) lies in the material's area.
    pub(crate) fn contains(&self, page: usize, cy: f32) -> bool {
        (page > self.start_page || page == self.start_page && cy >= self.start_y - 2.0) && (page < self.end_page || page == self.end_page && cy <= self.end_y)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayoutMap {
    pub questions: Vec<LayoutQuestion>,
    pub anomalies: Vec<String>,
    /// Questions printed as alternatives of which a candidate answers one
    /// ("Answer EITHER Context 1 OR Context 2").
    pub choice_groups: Vec<ChoiceGroup>,
}

/// One printed choice: for each alternative, the questions it covers.
pub type ChoiceGroup = Vec<Vec<u32>>;

/// Parsed leading question-number token of a line.
#[derive(Debug, Clone, Copy, PartialEq)]
struct HeadToken {
    number: u32,
    /// AQA decimal part ("0 1 . 2" → 2) or a lettered part follows.
    has_part: bool,
    /// Zero-padded two-box AQA form ("0 1").
    zero_padded: bool,
    /// Two single digits in separate boxes ("1 0").
    spaced_pair: bool,
    /// A star printed before the number ("*14"), left of the column (OCR
    /// prints one after it: `HEAD_RE`'s `star`).
    star_before: bool,
    /// Nothing but the number on the line.
    alone: bool,
}

static HEAD_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(concat!(
        r"^(?:(?P<qword>Question|QUESTION|Q)\s*)?",
        // Edexcel marks one before the number "*14".
        r"(?P<star_before>\*)?",
        r"(?P<num>\d(?:[ \t]\d)?|\d{1,2})",
        r"(?P<dot>\.)?",
        // OCR marks a question assessing extended response "2*".
        r"(?P<star>\*)?",
        // (WJEC closes a part label with a bracket only: "0 1 a) Using …".)
        r"(?P<part>[ \t]*\.[ \t]*\d{1,2}|[ \t]+\(?(?:[a-h]|i{1,3}|iv|vi{0,3})\)\*?)?",
        r"(?P<rest>[ \t].*|\(.*)?$"
    ))
    .unwrap()
});

static END_MARKER_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    // ("TOTAL FOR PAPER = 90 MARKS", "END OF QUESTION PAPER")
    regex::Regex::new(r"(?i)^\**\s*(?:end of (?:the )?(?:question paper|questions?|paper|examination|test)|total for paper\s*(?:is|=|:)?\s*\d+\s*marks?|total marks for (?:this )?paper\s*[:=]?\s*\d+)\s*\**\.?$").unwrap()
});

/// A section boundary: lines from here to the next question heading (section
/// title, "Answer all questions in this section", response instructions)
/// belong to no question.
static SECTION_BREAK_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^\**\s*(?:end of section\s+[a-z0-9]{1,2}|section\s+[a-z0-9]{1,2})\s*\**\.?$").unwrap()
});

/// "This table is included so that you can answer Questions 09.1 and 09.2".
/// "Question parts 06.1 and 06.2 use …", "Questions 05.3, 05.4 and 05.5 use …".
static LEAD_IN_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^(?:for\s+)?questions?(?:\s+parts?)?\s+0?(\d{1,2})\s*\.\s*\d").unwrap());

/// A stem shared by several questions, printed before the first of them:
/// "Questions 3 and 4 refer to the following information." (edexcel '21),
/// "The following information is for use in questions 19 and 20." (OCR B
/// Physics AS Jun 2018).
static SHARED_STEM_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^(?:questions\s+(?P<a>\d{1,2})\s+and\s+(?P<b>\d{1,2})\s+refer\s+to\b|the\s+following\s+information\s+is\s+for\s+use\s+in\s+questions\s+(?P<c>\d{1,2})\s+and\s+(?P<d>\d{1,2})\b)").unwrap()
});

/// The questions a shared stem's lead-in names, in order: the two of "N and
/// M" (not those between).
fn shared_stem(text: &str) -> Option<[u32; 2]> {
    let c = SHARED_STEM_RE.captures(text)?;
    let named = |a: &str, b: &str| c.name(a).or(c.name(b)).and_then(|m| m.as_str().parse::<u32>().ok());
    let (first, second) = (named("a", "c")?, named("b", "d")?);
    (second > first).then_some([first, second])
}

/// The first of the lines set beside a bare question number ("4.") but
/// sorted before it: on its row, right of it; `li` when there are none.
fn beside_bare_label(page: &LayoutPage, li: usize, number: u32) -> usize {
    let label = &page.lines[li];
    let bare = plain_line(&label.text).trim().trim_end_matches('.') == number.to_string();
    let mut open = li;
    while bare && open > 0 {
        let o = &page.lines[open - 1];
        if o.furniture.is_some() || o.text.trim().is_empty() || o.x0 <= label.x1 || (o.baseline - label.baseline).abs() > 0.5 * label.size {
            break;
        }
        open -= 1;
    }
    open
}

static REFERENCE_FOR_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)\bthis (?:table|figure|page|insert|information|data)\b.{0,40}?\bincluded\b.{0,40}?\banswer\b.{0,20}?\bquestions?(?:\s+parts?)?\s+0?(\d{1,2})").unwrap()
});

/// The notice over extra answer space ("Additional answer space if
/// required."), on a spare page or within a question.
static EXTRA_SPACE_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^additional (?:answer space|space (?:for question|for your|to answer|if))\b").unwrap());

static TRAILING_PAGE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^(?:additional page|additional (?:answer space|space (?:for question|for your|to answer|if))\b|blank page|there are no questions printed on this page|copyright information|question number|for examiner.?s use only)").unwrap()
});

pub(crate) fn plain_line(t: &str) -> String {
    t.replace('$', "").replace("\\mathbf{", "").replace('}', "").trim().to_string()
}

fn head_token(line: &LayoutLine) -> Option<HeadToken> {
    let t = plain_line(&line.text);
    let caps = HEAD_RE.captures(&t)?;
    let num_s = caps.name("num")?.as_str();
    let digits: String = num_s.chars().filter(|c| c.is_ascii_digit()).collect();
    let spaced_pair = num_s.contains([' ', '\t']);
    let zero_padded = spaced_pair && digits.starts_with('0');
    let number: u32 = digits.parse().ok()?;
    if number == 0 || number > 99 {
        return None;
    }
    let rest = caps.name("rest").map(|m| m.as_str().trim()).unwrap_or("");
    // "3 significant figures", "1 hour 45 minutes": a bare number followed by
    // lowercase prose is a quantity, not a heading (the column check is the
    // primary guard; this only removes the obvious cases).
    // (A question opening with maths, "26  a² − b² ≡ (a + b)(a − b)", is
    // no quantity.)
    let lead = line.text.trim_start();
    let maths_lead = lead.starts_with(|c: char| c.is_ascii_digit()) && lead.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ' || c == '\t').starts_with('$');
    // (A pair of figures before a sentence is the number and the question's
    // first figure, Edexcel GCSE Jun 2018's "8 3 kg of meat costs £54"; a
    // pair before a short label, "1 5 cm", is still a quantity.)
    let pair_opens_sentence = spaced_pair && !zero_padded && rest.split_whitespace().count() >= 3;
    if caps.name("qword").is_none() && caps.name("dot").is_none() && caps.name("part").is_none() && !maths_lead && !pair_opens_sentence {
        if let Some(c) = rest.chars().next() {
            if c.is_ascii_lowercase() && !rest.starts_with("(") && rest.split_whitespace().next().map(|w| w.len() > 1).unwrap_or(false) {
                return None;
            }
        }
    }
    Some(HeadToken {
        number,
        has_part: caps.name("part").is_some() || rest.starts_with('('),
        zero_padded,
        spaced_pair,
        star_before: caps.name("star_before").is_some(),
        alone: rest.is_empty(),
    })
}

/// The alternatives of a paper that prints a choice ("Answer EITHER
/// Context 1 OR Context 2", "answer ONE essay"): a bold "EITHER" opens a
/// choice, each bold "OR" its next alternative, and a section heading (or
/// the next "EITHER", or the paper's end) closes it. Each alternative holds
/// the questions whose headings it covers. (The triage refuses alternatives
/// that carry different marks.)
fn choice_groups(pages: &[LayoutPage], heads: &[(usize, usize, u32)]) -> Vec<ChoiceGroup> {
    static INSTRUCTION_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\banswer\s+(?:either\b|one\s+(?:essay|question|context|section)\b)").unwrap());
    static SECTION_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^section\s+[a-z]$").unwrap());
    let printed = |l: &LayoutLine| INSTRUCTION_RE.is_match(&plain_line(&l.text));
    if !pages.iter().any(|p| p.lines.iter().chain(&p.furniture).any(printed)) {
        return Vec::new();
    }
    enum Cue {
        Either,
        Or,
        Section,
        Head(u32),
    }
    let mut groups = Vec::new();
    let mut open: Option<ChoiceGroup> = None;
    let close = |open: &mut Option<ChoiceGroup>, groups: &mut Vec<ChoiceGroup>| {
        if let Some(g) = open.take().filter(|g| g.len() >= 2 && g.iter().all(|a| !a.is_empty())) {
            groups.push(g);
        }
    };
    for (pi, page) in pages.iter().enumerate() {
        let mut cues: Vec<(f32, Cue)> = page
            .lines
            .iter()
            .chain(&page.furniture)
            .filter(|l| l.bold_lead)
            .filter_map(|l| match plain_line(&l.text).as_str() {
                "EITHER" => Some((l.y0, Cue::Either)),
                "OR" => Some((l.y0, Cue::Or)),
                t if SECTION_RE.is_match(t) => Some((l.y0, Cue::Section)),
                _ => None,
            })
            .collect();
        cues.extend(heads.iter().filter(|h| h.0 == pi).map(|&(_, li, n)| (page.lines[li].y0, Cue::Head(n))));
        cues.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, cue) in cues {
            match cue {
                Cue::Either => {
                    close(&mut open, &mut groups);
                    open = Some(vec![Vec::new()]);
                }
                Cue::Or => {
                    if let Some(g) = open.as_mut() {
                        g.push(Vec::new());
                    }
                }
                Cue::Section => close(&mut open, &mut groups),
                Cue::Head(n) => {
                    if let Some(alt) = open.as_mut().and_then(|g| g.last_mut()) {
                        alt.push(n);
                    }
                }
            }
        }
    }
    close(&mut open, &mut groups);
    groups
}

/// The instruction over a paper's questions.
static ANSWER_ALL_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^answer\s+all\s+(?:the\s+)?questions\.?$").unwrap());

/// "Answer all questions." over a task in lettered parts with allocations,
/// and no question number anywhere: WJEC's practical examination (Physics
/// Unit 5 Jun 2024, parts (a)-(d), 25 marks) is one question. A paper
/// without the instruction, or without two parts and two allocations after
/// it, is none (an insert, a formula sheet). The pipeline asks only when
/// neither the layout map nor the text layer finds a question: a numbered
/// paper whose map fails prints the same instruction.
pub fn unnumbered_task(pages: &[LayoutPage]) -> Option<LayoutQuestion> {
    let (sp, sl) = pages.iter().enumerate().find_map(|(p, page)| {
        page.lines.iter().position(|l| l.furniture.is_none() && ANSWER_ALL_RE.is_match(plain_line(&l.text).trim())).map(|l| (p, l + 1))
    })?;
    let mut lines = Vec::new();
    'pages: for (p, page) in pages.iter().enumerate().skip(sp) {
        for (l, line) in page.lines.iter().enumerate() {
            if p == sp && l < sl || line.furniture.is_some() || line.text.trim().is_empty() {
                continue;
            }
            let plain = plain_line(&line.text);
            if END_MARKER_RE.is_match(&plain) || TRAILING_PAGE_RE.is_match(&plain) {
                break 'pages;
            }
            lines.push((p, l));
        }
    }
    let text = |&(p, l): &(usize, usize)| plain_line(&pages[p].lines[l].text);
    let parts = lines.iter().filter(|x| text(x).starts_with("(a)") || text(x).starts_with("(b)")).count();
    let allocations = lines.iter().filter(|x| text(x).split_whitespace().any(|w| MARK_TOKEN_RE.is_match(w))).count();
    if parts < 2 || allocations < 2 {
        return None;
    }
    let (&(fp, fl), &(ep, _)) = (lines.first()?, lines.last()?);
    Some(LayoutQuestion { number: 1, start_page: fp, start_y: pages[fp].lines[fl].y0, end_page: ep, end_y: None, lines, reference_from: None, ahead: None, attached: Vec::new(), opening: 0, worth: None, holds_missed: false })
}

/// The headings of a paper that numbers its questions within its sections
/// ("A1." … "A12.", "B1.", "B2.": WJEC and Eduqas English Language). They are
/// counted on through the paper, 1 to 14, and each keeps its printed label at
/// the head of its text.
fn lettered_heads(pages: &[LayoutPage]) -> Vec<(usize, usize, u32)> {
    static LETTERED_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^([A-F])(\d{1,2})\.?[ \t]+\S+[ \t]+\S").unwrap());
    let found: Vec<(usize, usize, char, u32, f32)> = pages
        .iter()
        .enumerate()
        .flat_map(|(p, page)| page.lines.iter().enumerate().map(move |(l, line)| (p, l, line)))
        .filter(|(_, _, line)| line.furniture.is_none() && line.bold_lead)
        .filter_map(|(p, l, line)| {
            let t = plain_line(&line.text);
            let c = LETTERED_RE.captures(&t)?;
            Some((p, l, c[1].chars().next()?, c[2].parse().ok()?, line.x0))
        })
        .collect();
    let mut heads = Vec::new();
    let (mut letter, mut last) = ('@', 0u32);
    for &(p, l, c, n, x) in &found {
        let next = c == letter && n == last + 1 || n == 1 && c as u32 == letter as u32 + 1;
        if !next || (x - found[0].4).abs() > 4.0 {
            return Vec::new();
        }
        (letter, last) = (c, n);
        heads.push((p, l, heads.len() as u32 + 1));
    }
    if heads.len() >= 3 { heads } else { Vec::new() }
}

/// Build the question map from laid-out pages.
pub fn build_layout_map(pages: &[LayoutPage]) -> LayoutMap {
    let mut map = LayoutMap::default();
    // 1. Candidates with their x position.
    let mut cands: Vec<(usize, usize, HeadToken, f32, bool)> = Vec::new();
    for (pi, page) in pages.iter().enumerate() {
        for (li, line) in page.lines.iter().enumerate() {
            if let Some(h) = head_token(line) {
                cands.push((pi, li, h, line.x0, line.bold_lead));
            }
        }
    }
    // (A listing's own line numbers, "01 FUNCTION …", are none, unless the
    // whole paper is set in a typewriter face.)
    if cands.iter().filter(|c| !pages[c.0].lines[c.1].code).count() >= 2 {
        cands.retain(|c| !pages[c.0].lines[c.1].code);
    }
    let lettered = lettered_heads(pages);
    if cands.is_empty() && lettered.is_empty() {
        map.anomalies.push("layout map: no question-number candidates".to_string());
        return map;
    }
    // 2. Heading column: numbers printed in the left margin, i.e. clearly left
    // of where body text lines start on the same document (the modal line
    // start). Right-aligned two-digit numbers ("22" vs "5") both qualify.
    // "Question N" headings are recognised by their wording instead.
    let mut starts: std::collections::BTreeMap<i32, usize> = std::collections::BTreeMap::new();
    for page in pages {
        // (A bulleted line starts at its text: a cover's list of
        // instructions hangs its bullets out in the heading column.)
        for line in page.lines.iter().filter(|l| !l.text.starts_with('•')) {
            *starts.entry((line.x0 / 2.0).round() as i32).or_default() += 1;
        }
    }
    // (Of two as common, the one further left.)
    let body_x = starts.iter().rev().max_by_key(|(_, n)| **n).map(|(k, _)| *k as f32 * 2.0).unwrap_or(0.0);
    // (A star before a number sits left of the column: "*14".)
    let leftmost = |star_before: bool| cands.iter().filter(|c| c.2.star_before == star_before).map(|c| c.3).reduce(f32::min);
    let min_cand = leftmost(false).or(leftmost(true)).unwrap_or(f32::MAX);
    let margin_limit = if body_x > min_cand + 12.0 { body_x - 8.0 } else { min_cand + 4.0 };
    let in_col: Vec<&(usize, usize, HeadToken, f32, bool)> = cands
        .iter()
        .filter(|c| c.3 <= margin_limit || plain_line(&pages[c.0].lines[c.1].text).to_ascii_lowercase().starts_with("question"))
        .collect();
    if in_col.is_empty() && lettered.is_empty() {
        map.anomalies.push("layout map: no heading column".to_string());
        return map;
    }
    // ("Question 3 (River Landscapes) and" in the instructions of a paper
    // whose questions open with a bare number is no heading.)
    // (Alone on its line it is one: "Question 6" over a set of extracts.)
    let worded = |c: &(usize, usize, HeadToken, f32, bool)| !c.2.alone && plain_line(&pages[c.0].lines[c.1].text).to_ascii_lowercase().starts_with("question");
    let distinct = |by_word: bool| in_col.iter().filter(|c| worded(c) == by_word).map(|c| c.2.number).collect::<std::collections::HashSet<u32>>();
    let (words_only, bare) = (distinct(true), distinct(false));
    let in_col: Vec<&(usize, usize, HeadToken, f32, bool)> = if bare.len() >= 3 && bare.contains(&1) && words_only.len() < bare.len() && words_only.iter().all(|n| bare.contains(n)) {
        in_col.into_iter().filter(|c| !worded(c)).collect()
    } else {
        in_col
    };
    // The questions' titles listed before them ("CONTENTS: 1 The French
    // Revolution, c1780–99 …", Edexcel IGCSE History) open none: each is
    // printed again over its question.
    let entry = |c: &(usize, usize, HeadToken, f32, bool)| plain_line(&pages[c.0].lines[c.1].text).split_whitespace().collect::<Vec<_>>().join(" ");
    let listed: std::collections::HashSet<usize> = (0..pages.len())
        .filter(|&p| {
            let own: Vec<_> = in_col.iter().filter(|c| c.0 == p).collect();
            own.len() >= 3
                && !pages[p].lines.iter().any(|l| plain_line(&l.text).split_whitespace().any(|w| MARK_TOKEN_RE.is_match(w)))
                && own.iter().all(|c| !c.2.alone && in_col.iter().any(|o| o.0 > p && o.2.number == c.2.number && entry(o) == entry(c)))
        })
        .collect();
    let in_col: Vec<&(usize, usize, HeadToken, f32, bool)> = in_col.into_iter().filter(|c| !listed.contains(&c.0)).collect();
    let bold_share = in_col.iter().filter(|c| c.4).count() as f32 / in_col.len().max(1) as f32;
    let aqa_boxed = in_col.iter().filter(|c| c.2.zero_padded).count() >= 2;
    // Pairs that count on past a ten ("1 8", "1 9", "2 0": WJEC-Wales English
    // Literature) are the questions' numbers. ("1 1", "1 2", "2 1" are a
    // text's number and its part's.)
    let mut pairs: Vec<u32> = in_col.iter().filter(|c| c.2.spaced_pair && !c.2.has_part && c.4).map(|c| c.2.number).collect();
    pairs.dedup();
    let counted = !aqa_boxed && pairs.len() >= 4 && pairs.windows(2).all(|w| w[1] == w[0] + 1) && pairs[0] / 10 != pairs[pairs.len() - 1] / 10;
    // 3. Walk candidates in reading order, keeping the running sequence.
    let mut heads: Vec<(usize, usize, u32)> = Vec::new();
    let mut end_marker: Option<(usize, usize)> = None;
    'pages: for (pi, page) in pages.iter().enumerate() {
        for (li, line) in page.lines.iter().enumerate() {
            let t = plain_line(&line.text);
            // A bare "END" closes the paper only as its last text (never a
            // line of code: pseudocode ends blocks with "END").
            let last_text = || {
                page.lines.iter().all(|o| o.y0 <= line.y1 || o.furniture.is_some() || o.text.trim().is_empty())
                    && pages[pi + 1..].iter().all(|p| p.lines.iter().all(|o| o.furniture.is_some() || o.text.trim().is_empty()))
            };
            let bare_end = t.eq_ignore_ascii_case("end") && !line.code && line.furniture.is_none() && last_text();
            if (END_MARKER_RE.is_match(&t) || bare_end) && !heads.is_empty() {
                end_marker = Some((pi, li));
                break 'pages;
            }
            if !lettered.is_empty() {
                heads.extend(lettered.iter().filter(|h| (h.0, h.1) == (pi, li)));
                continue;
            }
            let Some(&&(_, _, h, x0, bold)) = in_col.iter().find(|c| c.0 == pi && c.1 == li) else { continue };
            if bold_share >= 0.6 && !bold {
                continue;
            }
            // Spaced digit pairs are two-digit numbers only in AQA's boxed
            // style; elsewhere the first digit is the number.
            let number = if h.spaced_pair && !aqa_boxed && !counted {
                t.chars().next().and_then(|c| c.to_digit(10)).unwrap_or(h.number)
            } else {
                h.number
            };
            let current = heads.last().map(|x| x.2).unwrap_or(0);
            if number == current {
                continue; // a part of the running question
            }
            // (Such a paper's first number is whatever its boxes say.)
            let opens_count = counted && heads.is_empty() && h.spaced_pair;
            if number > current && number <= current + 3 || opens_count {
                // (One set a little off the column: "1." indented under its
                // section's instructions, Eduqas English Language.)
                if number == current + 2 {
                    let from = heads.last().map(|h| (h.0, h.1)).unwrap_or((0, 0));
                    let dotted = |l: &LayoutLine| plain_line(&l.text).trim_start_matches(|c: char| c.is_ascii_digit()).starts_with(". ");
                    let missed: Vec<(usize, usize)> = cands.iter().filter(|c| c.2.number == current + 1 && !c.2.spaced_pair && c.4 == bold && (c.3 - x0).abs() <= 12.0 && (c.0, c.1) > from && (c.0, c.1) < (pi, li) && dotted(&pages[c.0].lines[c.1]) == dotted(line)).map(|c| (c.0, c.1)).collect();
                    if let ([at], true) = (&missed[..], bold) {
                        heads.push((at.0, at.1, current + 1));
                    }
                }
                let current = heads.last().map(|x| x.2).unwrap_or(0);
                if number > current + 1 && !opens_count {
                    map.anomalies.push(format!("layout map: question numbers jump from {} to {}", current, number));
                }
                heads.push((pi, li, number));
            } else if !heads.is_empty() && number < current {
                // A restarted sequence (answer booklet) ends the paper.
                if number == 1 {
                    end_marker = Some((pi, li));
                    break 'pages;
                }
                map.anomalies.push(format!("layout map: out-of-sequence number {} after {} on page {}", number, current, pi + 1));
            }
        }
    }
    map.choice_groups = choice_groups(pages, &heads);
    // Running text: a line repeated at the top or bottom edge of many pages
    // ("Created by T. Madas", a publisher banner) is furniture of no question.
    let running: std::collections::HashSet<String> = {
        let mut seen: std::collections::HashMap<String, std::collections::HashSet<usize>> = std::collections::HashMap::new();
        for (pi, page) in pages.iter().enumerate() {
            let h = page.height.max(1.0);
            for line in &page.lines {
                let t = plain_line(&line.text);
                if (line.y1 < 0.12 * h || line.y0 > 0.88 * h) && t.chars().filter(|c| c.is_alphabetic()).count() >= 4 {
                    seen.entry(t).or_default().insert(pi);
                }
            }
        }
        seen.into_iter().filter(|(_, ps)| ps.len() >= 3 && ps.len() * 3 >= pages.len()).map(|(t, _)| t).collect()
    };
    // 4. Trailing non-question pages end the last question; the same page
    // between two questions ("There are no questions printed on this page"
    // before a reference table) is skipped instead.
    let last_heading_page = heads.iter().map(|h| h.0).max().unwrap_or(0);
    // (A page opening with extra answer space for the part before can go
    // on with the question's next parts: OCR's "Additional answer space if
    // required." above "(b) …".)
    static PART_OPENING_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(&format!(r"^\({PART_LABEL}\)\s")).unwrap());
    let non_question_page = |pi: usize| {
        let first = pages[pi].lines.first().map(|l| plain_line(&l.text)).unwrap_or_default();
        let parts_follow = pages[pi].lines.iter().skip(1).any(|l| PART_OPENING_RE.is_match(&plain_line(&l.text)));
        TRAILING_PAGE_RE.is_match(&first) && !(EXTRA_SPACE_RE.is_match(&first) && parts_follow)
    };
    let stop_at = |pi: usize, li: usize| -> bool {
        if let Some((ep, el)) = end_marker {
            if pi > ep || (pi == ep && li >= el) {
                return true;
            }
        }
        non_question_page(pi) && pi > last_heading_page
    };
    let skip_page = |pi: usize| non_question_page(pi) && pi <= last_heading_page;
    // Reference material printed ahead of the question it serves ("This table
    // is included so that you can answer Questions 09.1 and 09.2"): it ends
    // the question before it and is appended to the referenced question.
    let mut reference_runs: Vec<(u32, Vec<(usize, usize)>, AheadWindow)> = Vec::new();
    let mut lead_in_runs: Vec<(u32, Vec<(usize, usize)>)> = Vec::new();
    // A stem shared by the questions it names (the first opens with it).
    let mut stem_runs: Vec<([u32; 2], Vec<(usize, usize)>, AheadWindow)> = Vec::new();
    // Questions one of those runs has ended.
    let mut stopped: std::collections::HashSet<u32> = std::collections::HashSet::new();
    // A bare number ("4.") whose first line is set beside it but a little
    // higher, so that the line sorts first (an equation object 2.9 pt above
    // the label's baseline, Edexcel Further Jun 2025 Q4): the question opens
    // at that line, and the question before ends above it.
    let opens: Vec<usize> = heads.iter().map(|&(pi, li, number)| beside_bare_label(&pages[pi], li, number)).collect();
    // The top of question k's first row: its number and the lines set beside
    // it.
    let top = |k: usize| {
        let (pi, li, _) = heads[k];
        pages[pi].lines[opens[k]..=li].iter().map(|x| x.y0).fold(f32::MAX, f32::min)
    };
    for (k, &(pi, li, number)) in heads.iter().enumerate() {
        let next = heads.get(k + 1).map(|&(np, _, nn)| (np, opens[k + 1], nn));
        // The lines from (rp, rl) to the next heading: material printed for
        // a question further on.
        let run_to_next = |mut rp: usize, mut rl: usize| {
            let mut run = Vec::new();
            'run: while rp < pages.len() {
                while rl < pages[rp].lines.len() {
                    if next.is_some_and(|(np, nl, _)| rp == np && rl == nl) || stop_at(rp, rl) {
                        break 'run;
                    }
                    if !running.contains(&plain_line(&pages[rp].lines[rl].text)) {
                        run.push((rp, rl));
                    }
                    rl += 1;
                }
                rp += 1;
                rl = 0;
            }
            run
        };
        // Where material printed from (p, l) for a question further on lies
        // (one follows: the next heading ends it).
        let ahead = |p: usize, l: usize, appended: bool| AheadWindow { start_page: p, start_y: pages[p].lines[l].y0, end_page: heads[k + 1].0, end_y: top(k + 1), appended, whole: None };
        let mut lines = Vec::new();
        // Reference material for this question's own parts printed at its
        // end ("This table is included so that you can answer question parts
        // 07.1, 07.2 and 07.3"), after its last mark allocation.
        let mut own_reference: Option<usize> = None;
        let mut end_page = pi;
        // Where a run printed for a question further on stopped this one:
        // the question, and its figures, end there.
        let mut stopped_at: Option<(usize, usize)> = None;
        let mut p = pi;
        let mut l = opens[k];
        'collect: loop {
            if p >= pages.len() {
                break;
            }
            if skip_page(p) && !next.is_some_and(|(np, _, _)| np == p) {
                l = pages[p].lines.len();
            }
            while l < pages[p].lines.len() {
                if let Some((np, nl, _)) = next {
                    if p == np && l == nl {
                        break 'collect;
                    }
                }
                if stop_at(p, l) {
                    break 'collect;
                }
                if (p, l) != (pi, li) && SECTION_BREAK_RE.is_match(&plain_line(&pages[p].lines[l].text)) {
                    break 'collect;
                }
                if running.contains(&plain_line(&pages[p].lines[l].text)) {
                    l += 1;
                    continue;
                }
                if let Some(target) = REFERENCE_FOR_RE
                    .captures(&plain_line(&pages[p].lines[l].text))
                    .and_then(|c| c[1].parse::<u32>().ok())
                    .filter(|&t| t > number && heads.iter().any(|h| h.2 == t))
                {
                    // Everything from here to the next heading belongs to
                    // the referenced question.
                    reference_runs.push((target, run_to_next(p, l), ahead(p, l, true)));
                    stopped_at = Some((p, l));
                    break 'collect;
                }
                // A lead-in for the next question's parts ("Question parts
                // 06.1 and 06.2 use a normalised floating point
                // representation ...") opens that question.
                if let Some(target) = LEAD_IN_RE
                    .captures(&plain_line(&pages[p].lines[l].text))
                    .and_then(|c| c[1].parse::<u32>().ok())
                    .filter(|&t| t > number && next.is_some_and(|(_, _, nn)| nn == t))
                {
                    lead_in_runs.push((target, run_to_next(p, l)));
                    stopped_at = Some((p, l));
                    break 'collect;
                }
                // A stem shared by the next question and others after it
                // ("Questions 3 and 4 refer to the following information.")
                // opens each of them.
                if let Some(targets) = shared_stem(&plain_line(&pages[p].lines[l].text))
                    .filter(|t| t[0] > number && next.is_some_and(|(_, _, nn)| nn == t[0]))
                {
                    stem_runs.push((targets, run_to_next(p, l), ahead(p, l, false)));
                    stopped_at = Some((p, l));
                    break 'collect;
                }
                if own_reference.is_none()
                    && REFERENCE_FOR_RE.captures(&plain_line(&pages[p].lines[l].text)).and_then(|c| c[1].parse::<u32>().ok()) == Some(number)
                {
                    own_reference = Some(lines.len());
                }
                lines.push((p, l));
                end_page = p;
                l += 1;
            }
            p += 1;
            l = 0;
            if let Some((np, _, _)) = next {
                if p > np {
                    break;
                }
            }
        }
        // A question ends where the next one starts; the last ends where the
        // questions end (the paper's end marker, or numbering that restarts
        // in an answer booklet). Below it the page prints no question: OCR
        // MEI Further Jun 2019 sets its logo and copyright notice under Q5's
        // "END OF QUESTION PAPER".
        let end_y = stopped_at
            .or(next.map(|(np, nl, _)| (np, nl)))
            .or(end_marker)
            .and_then(|(bp, bl)| if bp == end_page { pages[bp].lines.get(bl).map(|x| x.y0) } else { None });
        let marked = |&(p, l): &(usize, usize)| plain_line(&pages[p].lines[l].text).split_whitespace().any(|w| MARK_TOKEN_RE.is_match(w));
        let reference_from = own_reference.filter(|&i| i > 0 && lines[..i].iter().any(marked) && !lines[i..].iter().any(marked));
        // (The number first, then the lines set beside it.)
        if let Some(at) = lines.iter().position(|&x| x == (pi, li)) {
            lines[..=at].rotate_right(1);
        }
        map.questions.push(LayoutQuestion {
            number,
            start_y: top(k),
            lines,
            start_page: pi,
            end_page,
            end_y,
            reference_from,
            ahead: None,
            attached: Vec::new(),
            opening: 0,
            worth: None,
            holds_missed: false,
        });
        if stopped_at.is_some() {
            stopped.insert(number);
        }
    }
    for (target, run, window) in reference_runs {
        if let Some(q) = map.questions.iter_mut().find(|q| q.number == target) {
            if !run.is_empty() {
                q.reference_from = Some(q.lines.len());
                q.ahead = Some(window);
            }
            q.lines.extend(run);
        }
    }
    for (target, run) in lead_in_runs {
        if let (Some(q), Some(&(fp, fl))) = (map.questions.iter_mut().find(|q| q.number == target), run.first()) {
            if fp < q.start_page || fp == q.start_page && pages[fp].lines[fl].y0 < q.start_y {
                q.start_page = fp;
                q.start_y = pages[fp].lines[fl].y0;
            }
            q.open_with(&run);
        }
    }
    for (targets, run, window) in stem_runs {
        if run.is_empty() {
            continue;
        }
        for q in map.questions.iter_mut().filter(|q| targets.contains(&q.number)) {
            if q.number == targets[0] {
                // The first question it names starts there, as with a lead-in.
                q.start_page = window.start_page;
                q.start_y = window.start_y;
            } else {
                q.ahead = Some(window);
            }
            q.open_with(&run);
        }
    }
    let placed: Vec<crate::openings::Head> = heads
        .iter()
        .enumerate()
        .map(|(k, &(page, _, number))| crate::openings::Head { page, opens: opens[k], number, top: top(k) })
        .collect();
    let of_no_question = |p: usize, l: usize| skip_page(p) || running.contains(&plain_line(&pages[p].lines[l].text));
    crate::openings::assign(pages, &placed, &mut map, &stopped, &of_no_question);
    crate::openings::share_marks(pages, &mut map);
    crate::openings::give_facing_pages(pages, &mut map);
    if let Some((ep, _)) = end_marker {
        crate::openings::attach_booklet(pages, &mut map, ep + 1);
    }
    map
}

/// Opens a question with lines printed before its heading for it (a lead-in,
/// a shared stem); an index into its lines moves with them.
fn prepend_run(q: &mut LayoutQuestion, run: &[(usize, usize)]) {
    q.reference_from = q.reference_from.map(|r| r + run.len());
    let mut lines = run.to_vec();
    lines.extend(std::mem::take(&mut q.lines));
    q.lines = lines;
}

/// The body text of one mapped question (lines joined with newlines; a page
/// turn is just another line break).
pub fn question_text(pages: &[LayoutPage], q: &LayoutQuestion) -> String {
    q.lines.iter().map(|&(p, l)| pages[p].lines[l].text.as_str()).collect::<Vec<_>>().join("\n")
}

static QUESTION_FOOTER_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    // The question number may be omitted ("Total for question = 11 marks").
    // CIE prints it in the allocations' brackets: "[Total: 8]".
    regex::Regex::new(&[r"(?i)^(?:\(?\s*total\s+for\s+question\s*(\d{1,3})?\s*(?:is|=)\s*(\d{1,3})\s*marks?\s*\)?\.?|\[\s*", crate::openings::TOTAL_WORD, r"\s*:\s*(\d{1,3})\s*(?:marks?)?\s*\])$"].concat()).unwrap()
});

/// The notice closing a question, "End of Question 3".
static QUESTION_END_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^end of question \d{1,2}\.?$").unwrap());

static TRAILING_TOTAL_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)[ \t]*\(\s*total\s+(\d{1,3})\s*marks?\s*\)\.?\s*$").unwrap());

/// A question's printed total line ("(Total for Question 3 is 1 mark)"):
/// whether it is question `number`'s own (an unnumbered total is), and its
/// marks.
fn printed_total(text: &str, number: u32) -> Option<(bool, Option<u32>)> {
    let plain = plain_line(text);
    let c = QUESTION_FOOTER_RE.captures(&plain)?;
    Some((c.get(1).map_or(true, |n| n.as_str().parse::<u32>().ok() == Some(number)), c.get(2).or(c.get(3)).and_then(|m| m.as_str().parse().ok())))
}

/// The body of one mapped question, ready for normalisation: the question's
/// own lines with its printed "(Total for Question N is M marks)" footer
/// removed and recorded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuestionBody {
    pub text: String,
    pub footer_marks: Option<u32>,
    /// Pages the body spans (first, last).
    pub pages: (usize, usize),
    /// The figures the body was given, in the order of its placeholders.
    pub figure_order: Vec<usize>,
    /// "Figure N" captions beside an empty drawing space with no figure
    /// found in it: a diagram the figure detection missed.
    pub undetected_figures: usize,
    /// The body closes with appended reference material (see
    /// [`LayoutQuestion::reference_from`]), whose last line may carry no
    /// closing punctuation.
    pub ends_with_reference: bool,
    /// The body closes on the question's own printed total ("(Total for
    /// Question 3 is 1 mark)", "(Total 7 marks)"): the paper fixes its end,
    /// punctuated or not ("Write down two factors of 12").
    pub ends_at_footer: bool,
    /// The body closes on a column of options beside drawn tick boxes
    /// (`tick_box_options`): the boxes fix its end.
    pub ends_on_tick_options: bool,
    /// Some of the body was read from a scan by OCR: never a clean import.
    pub ocr: bool,
    /// See [`LayoutQuestion::holds_missed`].
    pub holds_missed: bool,
}

impl QuestionBody {
    /// The paper fixes where the body ends, punctuated or not: appended
    /// reference material, the question's own printed total, or its tick
    /// boxes.
    pub fn end_is_printed(&self) -> bool {
        self.ends_with_reference || self.ends_at_footer || self.ends_on_tick_options
    }
}

static OPTION_HEAD_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^([A-E])[ \t]+\S").unwrap());

/// The empty, roughly square box drawn to the right of `line` and spanning
/// it, left of the margin strip: a tick box. AQA draws it as four strokes,
/// 28 pt square; the size range (12–45 pt) admits other boards' boxes but
/// no answer field, which is wider than it is tall.
fn tick_box_beside(page: &LayoutPage, line: &LayoutLine) -> Option<[f32; 4]> {
    let thin = |d: &[f32; 4]| (d[3] - d[1]).min(d[2] - d[0]) <= 1.5;
    let cy = (line.y0 + line.y1) * 0.5;
    let empty = |b: [f32; 4]| {
        !page.lines.iter().chain(&page.furniture).any(|o| {
            let (ox, oy) = ((o.x0 + o.x1) * 0.5, (o.y0 + o.y1) * 0.5);
            ox > b[0] && ox < b[2] && oy > b[1] && oy < b[3]
        })
    };
    let fits = |b: [f32; 4]| {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        (12.0..=45.0).contains(&w) && h >= 0.6 * w && h <= 1.5 * w && b[0] >= line.x1 && b[2] <= 0.84 * page.width && cy > b[1] && cy < b[3] && empty(b)
    };
    // One drawn square, or a square of four strokes.
    let tops: Vec<&[f32; 4]> = page.drawings.iter().filter(|d| thin(d) && d[2] - d[0] > d[3] - d[1]).collect();
    let side = |x: f32, y0: f32, y1: f32| page.drawings.iter().any(|d| thin(d) && d[3] - d[1] > d[2] - d[0] && ((d[0] + d[2]) * 0.5 - x).abs() <= 2.0 && d[1] <= y0 + 2.0 && d[3] >= y1 - 2.0);
    page.drawings.iter().find(|d| !thin(d) && fits(**d)).copied().or_else(|| {
        tops.iter().find_map(|t| {
            tops.iter()
                .find(|b| b[1] > t[1] && (t[0] - b[0]).abs() <= 1.5 && (t[2] - b[2]).abs() <= 1.5 && side(t[0], t[3], b[1]) && side(t[2], t[3], b[1]) && fits([t[0], t[1], t[2], b[3]]))
                .map(|b| [t[0], t[1], t[2], b[3]])
        })
    })
}

/// A one- or two-word label heading the answer space beneath it: answer
/// space, not question text, as a label beside its rule is
/// (`is_answer_prompt`). AQA Chemistry Jun 2017 prints "Mechanism" over an
/// empty space to draw in and "Justification" over ruled lines. The ruled
/// lines are at least two, stacked, with nothing printed between them (a
/// table's borders and a box's edge are not answer lines). A command
/// ("Explain why"), a tick-box option, or one of a column of such words (a
/// list) is never one.
fn answer_space_label(page: &LayoutPage, line: &LayoutLine) -> bool {
    let plain = plain_line(&line.text);
    let words: Vec<&str> = plain.split_whitespace().collect();
    let label_like = |words: &[&str]| {
        (1..=2).contains(&words.len())
            && words.iter().all(|w| w.chars().all(|c| c.is_alphabetic() || c == '-'))
            && words[0].chars().next().is_some_and(char::is_uppercase)
    };
    if !label_like(&words) || COMMAND_VERBS.contains(&words[0].to_lowercase().as_str()) || line.code || tick_box_beside(page, line).is_some() {
        return false;
    }
    let s = line.size.max(4.0);
    let right = 0.84 * page.width;
    // One of a column of words ("Carbon / Oxygen / Nitrogen").
    let in_list = page.lines.iter().any(|o| {
        let gap = (o.y0 - line.y1).max(line.y0 - o.y1);
        !std::ptr::eq(o, line) && (o.x0 - line.x0).abs() <= 2.0 && gap >= 0.0 && gap <= 2.5 * s && label_like(&plain_line(&o.text).split_whitespace().collect::<Vec<_>>())
    });
    if in_list {
        return false;
    }
    // Ruled answer lines starting just beneath it, from its own left edge.
    let rule_under = |d: &&[f32; 4]| d[3] - d[1] <= 1.5 && d[2] - d[0] >= 8.0 * s && d[0] >= line.x0 - 2.0 * s && d[0] <= line.x0 + 3.0 * s && d[1] > line.y1;
    let mut rules: Vec<&[f32; 4]> = page.drawings.iter().filter(rule_under).collect();
    rules.sort_by(|a, b| a[1].total_cmp(&b[1]));
    let ruled = rules.len() >= 2 && rules[0][1] <= line.y1 + 3.0 * s && rules[1][1] - rules[0][1] <= 3.0 * s && {
        let (top, bottom) = (rules[0][1], rules[1][1]);
        !page.lines.iter().any(|o| o.y0 > top && o.y1 < bottom && o.x1 > rules[0][0] && o.x0 < rules[0][2])
    };
    // Or an empty space below it, down to the next line printed in its
    // column (an answer prompt included; the page foot and margin not).
    let foot = 0.915 * page.height;
    let next = page.lines.iter().chain(&page.furniture).filter(|o| o.y0 > line.y1 && o.y0 < foot && o.x0 < right && o.x1 > line.x0 - 2.0 * s).map(|o| o.y0).fold(foot, f32::min);
    let empty = next - line.y1 >= 6.0 * s
        && !page.drawings.iter().chain(&page.figures).any(|d| d[0] < right && d[2] > line.x0 - 2.0 * s && d[3] > line.y1 && d[1] < next);
    ruled || empty
}

/// Options answered by ticking a box: after "Tick (✓) one box.", a column
/// of two to five lines, each with its own tick box and not a row of
/// choices (a tabbed line). Two lines beside one box, or a line set at the
/// options' indent just after them without a box (an option that wraps,
/// or one printed unboxed), are no such column. Returns the option lines'
/// positions in `lines`. (They stay as printed: the paper letters none of
/// them, and a question may tick one of three or five.)
fn tick_box_options(pages: &[LayoutPage], lines: &[(usize, usize)]) -> std::collections::HashSet<usize> {
    static TICK_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^tick\s*\(?\s*✓?\s*\)?\s*(?:one|two|three) box(?:es)?\.?$").unwrap());
    let mut options = std::collections::HashSet::new();
    for (k, &(p, l)) in lines.iter().enumerate() {
        if !TICK_RE.is_match(plain_line(&pages[p].lines[l].text).trim()) {
            continue;
        }
        let line_at = |j: usize| &pages[lines[j].0].lines[lines[j].1];
        let boxed: Vec<(usize, [f32; 4])> = (k + 1..lines.len())
            .map_while(|j| (!line_at(j).text.contains('\t')).then(|| tick_box_beside(&pages[lines[j].0], line_at(j)).map(|b| (j, b))).flatten())
            .collect();
        let shared_box = boxed.windows(2).any(|w| w[0].1 == w[1].1);
        let run: Vec<usize> = boxed.iter().map(|&(j, _)| j).collect();
        let (Some(&first), Some(&last)) = (run.first(), run.last()) else { continue };
        let pitch = if run.len() > 1 { (line_at(last).y0 - line_at(first).y0) / (run.len() - 1) as f32 } else { 0.0 };
        let unboxed_after = lines.get(last + 1).is_some_and(|&(np, _)| {
            let next = line_at(last + 1);
            np == lines[last].0 && (next.x0 - line_at(first).x0).abs() <= 2.0 && next.y0 - line_at(last).y0 <= 1.6 * pitch.max(line_at(last).size)
        });
        if (2..=5).contains(&run.len()) && !shared_box && !unboxed_after {
            options.extend(run);
        }
    }
    options
}

/// Lines that wrap a multiple-choice option: for each bold option head
/// ("B the charge stored on …"), the following lines set at the option's
/// text indent and line spacing continue that option, up to the next head.
/// Requires the A–D heads in order, so a stem sentence starting "A planet"
/// is never mistaken for an option.
fn option_continuations(pages: &[LayoutPage], lines: &[(usize, usize)]) -> std::collections::HashSet<usize> {
    let mut joined = std::collections::HashSet::new();
    let heads: Vec<(usize, char)> = lines
        .iter()
        .enumerate()
        .filter_map(|(k, &(p, l))| {
            let line = &pages[p].lines[l];
            let c = OPTION_HEAD_RE.captures(&line.text)?;
            line.bold_lead.then(|| (k, c[1].chars().next().unwrap()))
        })
        .collect();
    let Some(start) = heads.iter().rposition(|h| h.1 == 'A') else { return joined };
    let run: Vec<(usize, char)> = heads[start..].to_vec();
    if run.len() < 4 || !run.iter().enumerate().all(|(i, h)| h.1 == (b'A' + i as u8) as char) {
        return joined;
    }
    for (i, &(hk, _)) in run.iter().enumerate() {
        let (hp, hl) = lines[hk];
        let head = &pages[hp].lines[hl];
        let stop = run.get(i + 1).map(|h| h.0).unwrap_or(lines.len());
        let s = head.size.max(4.0);
        let mut prev = head;
        for k in (hk + 1)..stop {
            let (p, l) = lines[k];
            let line = &pages[p].lines[l];
            let indented = p == hp && line.x0 > head.x0 + 0.5 * s && line.x0 < head.x0 + 8.0 * s;
            let step = line.baseline - prev.baseline;
            if !indented || step <= 0.0 || step > 1.7 * s || line.text.starts_with('[') {
                break;
            }
            joined.insert(k);
            prev = line;
        }
    }
    joined
}

/// Opens a kept line that runs on from the one before it (a Unicode
/// noncharacter, which no source text contains).
const RUNS_ON: char = '\u{FDD4}';

/// Where a figure is spliced into a question body.
pub const FIGURE_PLACEHOLDER: &str = "[DIAGRAM_PLACEHOLDER]";

/// Before a line of a card's text that the page sets apart from the one above
/// it, as a new paragraph or stanza.
const APART: char = '\u{FDD6}';

/// Whether `line` opens a paragraph, set further below the line above it than
/// the lines of a paragraph are from each other; or a stanza, among lines of
/// one pitch. (A part, an option, an entry of a list has a place of its own.)
fn set_apart(lp: &LayoutPage, above: usize, line: usize, next: Option<usize>) -> bool {
    static OWN_PLACE_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^\**(?:\(?[a-z]{1,4}\)|\(?\d{1,2}[.)]|\d{1,2}(?:\s|$)|[A-Z][.)]?\s*(?:\t|\s\S+$)|[A-Z]$|[•●▪■◦○▸►–−-]|\[\d|\|)").unwrap());
    let (a, b) = (&lp.lines[above], &lp.lines[line]);
    let words = |l: &LayoutLine| l.text.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).count();
    let prose = |l: &LayoutLine| !l.code && !l.text.contains(['\t', '|', '\n', INLINE_IMAGE]) && words(l) >= 2;
    if !prose(a) || !prose(b) || OWN_PLACE_RE.is_match(&plain_line(&b.text)) || a.text.trim_end().ends_with(']') {
        return false;
    }
    let s = b.size.max(4.0);
    let gap = b.baseline - a.baseline;
    let over = lp.flow.get(&above).map(|&u| (a.baseline - lp.lines[u].baseline, a.size));
    let under = lp.flow.iter().find(|(_, &u)| u == line).map(|(&d, _)| (lp.lines[d].baseline - b.baseline, b.size));
    let pitch = [over, under].into_iter().flatten().filter(|(p, _)| *p >= 0.8 * s).map(|(p, _)| p).fold(f32::MAX, f32::min);
    if gap >= 1.4 * pitch {
        return true;
    }
    // (A stanza: the lines on either side of the gap stand at one pitch.)
    let before = above.checked_sub(1).map(|u| &lp.lines[u]).filter(|u| prose(u) && (u.size - a.size).abs() <= 0.3).map(|u| a.baseline - u.baseline);
    let after = next.map(|d| &lp.lines[d]).filter(|d| prose(d) && (d.size - b.size).abs() <= 0.3).map(|d| d.baseline - b.baseline);
    matches!((before, after), (Some(u), Some(d)) if (a.size - b.size).abs() <= 0.3 && (u - d).abs() <= 0.06 * s && (0.9 * s..=1.8 * s).contains(&u) && gap >= 1.5 * u && gap <= 3.5 * u && words(a) >= 3 && words(b) >= 3)
}

static FIGURE_LABEL_KEEP_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^(?:fig(?:ure|\.)?\s*\d+|table\s+\d+|\[?\(?\d{1,2}\s*marks?\)?\]?|\(\d{1,2}\)|\(?[a-h]\)|\(?(?:i|ii|iii|iv|v|vi)\))").unwrap()
});

static BRACKETED_MARK_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^\[\d{1,2}\]$").unwrap());

/// A line kept as question text beside a figure, never one of its labels: a
/// caption, a part label or an allocation. A bracketed number alone is an
/// allocation in the allocation column at the page's right ("[3]" under OCR
/// A Chemistry Jun 2017 Q18's flowchart); elsewhere it may be a drawing's
/// own label, an array's index ("[7]").
fn kept_beside_figure(page_width: f32, line: &LayoutLine) -> bool {
    let plain = plain_line(&line.text);
    let t = plain.trim();
    FIGURE_LABEL_KEEP_RE.is_match(t) || line.x0 >= 0.8 * page_width && BRACKETED_MARK_RE.is_match(t)
}

/// Where the material appended to a question belongs, when it sends the reader
/// there before its parts ("look at Figure 3 and read Extract B, then answer
/// Question 7."): the index in its lines of what follows that instruction.
/// (After a question of one part it stands as well at the end.)
pub(crate) fn sources_first(pages: &[LayoutPage], q: &LayoutQuestion) -> Option<usize> {
    static SENDS_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\b(?:look at|read|study|refer to|use)\b.{0,120}\b(?:then answer|before answering)\b").unwrap());
    static PART_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(&format!(r"^(?:\d{{1,2}}\s+)?\({PART_LABEL}\)\s")).unwrap());
    let from = q.reference_from.filter(|_| !q.attached.is_empty())?;
    let own = q.lines.get(..from)?;
    let plain = |&(p, l): &(usize, usize)| plain_line(&pages[p].lines[l].text);
    let first = own.iter().position(|x| PART_RE.is_match(&plain(x)))?;
    if own.iter().filter(|x| PART_RE.is_match(&plain(x))).count() < 2 {
        return None;
    }
    // (The instruction may run over two lines.)
    (0..first).find_map(|k| {
        let next = own.get(k + 1).filter(|n| n.0 == own[k].0 && pages[n.0].flow.get(&n.1) == Some(&own[k].1));
        let text = [Some(plain(&own[k])), next.map(plain)].into_iter().flatten().collect::<Vec<_>>().join(" ");
        SENDS_RE.is_match(&text).then_some(k + 1 + usize::from(next.is_some()))
    })
}

pub fn question_body(pages: &[LayoutPage], q: &LayoutQuestion) -> QuestionBody {
    question_body_with_figures(pages, q, &[])
}

/// The question's text with a [`FIGURE_PLACEHOLDER`] line where each of
/// `figures` — (page, `[x0, y0, x1, y1]` in points), in reading order — is
/// drawn: before the first line below the figure's top. A short line lying
/// wholly inside a figure is one of its labels and stays in the figure.
pub fn question_body_with_figures(pages: &[LayoutPage], q: &LayoutQuestion, figures: &[(usize, [f32; 4])]) -> QuestionBody {
    // Figures of reference material printed ahead of the question and
    // appended to its lines go among those lines, after its own figures.
    let appended = |&(fp, r): &(usize, [f32; 4])| q.ahead.iter().chain(&q.attached).any(|w| w.appended && w.contains(fp, (r[1] + r[3]) * 0.5));
    let (own, others): (Vec<usize>, Vec<usize>) = (0..figures.len()).partition(|&i| !appended(&figures[i]));
    let own_figures = own.len();
    let mut figure_order = [own, others].concat();
    let ordered: Vec<(usize, [f32; 4])> = figure_order.iter().map(|&i| figures[i]).collect();
    let figures = &ordered[..];
    let mut kept: Vec<String> = Vec::new();
    // The line whose text was kept last, with nothing after it.
    let mut under: Option<(usize, usize)> = None;
    let mut kept_under = 0;
    let mut footer_marks = None;
    let continuations = option_continuations(pages, &q.lines);
    let mut next_figure = 0usize;
    let inline = |p: usize, r: &[f32; 4]| pages[p].inline_images.iter().any(|im| (im[0] - r[0]).abs() < 0.5 && (im[1] - r[1]).abs() < 0.5);
    let in_figure = |p: usize, line: &LayoutLine| {
        let plain = plain_line(&line.text);
        let held = |b: &[f32; 4]| figures.iter().any(|&(fp, r)| fp == p && b[0] >= r[0] - 1.0 && b[2] <= r[2] + 1.0 && b[1] >= r[1] - 1.0 && b[3] <= r[3] + 1.0);
        // (Or every run of it in one or another: the ends of the formulas in
        // a row, "HO    OH    HO".)
        let index = pages[p].lines.iter().position(|l| std::ptr::eq(l, line));
        let runs: Vec<&TextRun> = pages[p].runs.iter().filter(|r| r.line.is_some() && r.line == index).collect();
        // (Or it is the first line of a label of two: "Savills (estate agent)
        // assuming Brexit deal / +8% over three years", Eduqas Economics Jun
        // 2022 C2 Figure 2.)
        let goes_on = |l: &LayoutLine| {
            plain.chars().count() <= 60 && !plain.trim_end().ends_with(['.', '?', ':']) && pages[p].furniture.iter().chain(&pages[p].lines).any(|o| matches!(o.furniture, None | Some(FurnitureKind::Figure)) && (o.x0 - l.x0).abs() <= 2.0 && (0.6 * l.size..=1.6 * l.size).contains(&(o.baseline - l.baseline)) && plain_line(&o.text).chars().count() <= 40 && held(&[o.x0, o.y0, o.x1, o.y1]))
        };
        (!line.code || line.glyphs.len() <= 8)
            && !kept_beside_figure(pages[p].width, line)
            && ((plain.chars().count() <= 40 || goes_on(line)) && held(&[line.x0, line.y0, line.x1, line.y1]) || runs.len() >= 2 && runs.iter().all(|r| !r.prose && r.chars <= 24 && held(&r.rect)))
    };
    let tick_options = tick_box_options(pages, &q.lines);
    // Parts numbered in boxes beside the question's own number ("6 1 Read
    // the extract …", "6 2 …", WJEC English Literature) are its (a) and (b),
    // as "0 6 . 1" is.
    static BOXED_PART_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(\d{1,2})[ \t]+([1-9])[ \t]+(\S+[ \t]+\S+[ \t]+\S.*)$").unwrap());
    // (A star before the boxes, "* 2 2 Guilt is …", is the text's.)
    let stars_text = |t: &str| t.trim().strip_prefix('*').map(str::trim_start).filter(|r| r.starts_with(|c: char| c.is_ascii_digit())).map_or(t.trim().to_string(), |r| BOXED_PART_RE.replace(r, "$1 $2 *$3").into_owned());
    let boxed_part = |t: &str| BOXED_PART_RE.captures(&stars_text(t)).filter(|c| c[1].parse() == Ok(q.number) && c[3].starts_with(|x: char| x.is_alphabetic() || "‘“\"'*".contains(x))).and_then(|c| Some((c[2].parse::<u8>().ok()?, c[3].to_string())));
    let boxed: Vec<u8> = q.lines.iter().filter_map(|&(p, l)| boxed_part(&pages[p].lines[l].text)).map(|(n, _)| n).collect();
    let boxed_parts = boxed.len() >= 2 && boxed.iter().enumerate().all(|(i, &n)| n == i as u8 + 1);
    // Consecutive code lines become one fenced block, indented from the
    // block's own left edge in the font's advance.
    let mut code_run: Vec<&LayoutLine> = Vec::new();
    // The line holding the question's own printed total, and the last line
    // that gave the body text: the total closes the body when nothing
    // follows it.
    let mut footer_line: Option<usize> = None;
    let mut last_text_line: Option<usize> = None;
    // A question ends at its own printed total ("(Total for Question 8 = 25
    // marks)"): what follows it on the page, such as an answer booklet's
    // "Indicate which question you are answering…" (Edexcel A Economics Jun
    // 2021), is no part of it, figures included. Unless another question's
    // total follows: a heading was missed, and the merged text stays for the
    // gates to see. (Reference material appended to the question is kept.)
    let line_at = |k: usize| &pages[q.lines[k].0].lines[q.lines[k].1];
    let ends_at = (0..q.lines.len())
        .rev()
        .find_map(|k| printed_total(&line_at(k).text, q.number).map(|(own, _)| (k, own)))
        .filter(|&(k, own)| own && q.reference_from.map_or(true, |r| k >= r))
        .map(|(k, _)| k);
    let after_total = |fp: usize, r: &[f32; 4]| ends_at.is_some_and(|f| fp > q.lines[f].0 || fp == q.lines[f].0 && r[1] >= line_at(f).y1);
    fn flush_code(kept: &mut Vec<String>, run: &mut Vec<&LayoutLine>) {
        if run.is_empty() {
            return;
        }
        let left = run.iter().map(|l| l.x0).fold(f32::MAX, f32::min);
        // A gap of an extra line or more separates groups (blank lines in
        // the listing); a page turn (baseline going back up) does not.
        let pitch = run.windows(2).map(|w| w[1].baseline - w[0].baseline).filter(|d| *d > 0.0).fold(f32::MAX, f32::min);
        let mut block = String::from("```");
        for (i, l) in run.iter().enumerate() {
            if i > 0 && l.baseline - run[i - 1].baseline > (1.9 * l.size).max(1.5 * pitch) {
                block.push('\n');
            }
            let indent = ((l.x0 - left) / l.char_width.max(1.0)).round().max(0.0) as usize;
            block.push('\n');
            block.push_str(&" ".repeat(indent));
            block.push_str(&l.text);
        }
        block.push_str("\n```");
        kept.push(block);
        run.clear();
    }
    // Where appended material belongs in `kept`, the figures placed before
    // that, and where it starts.
    let sources_at = sources_first(pages, q);
    let (mut sources_go, mut sources_from) = (None, None);
    for (k, &(p, l)) in q.lines.iter().enumerate() {
        if ends_at.is_some_and(|f| k > f) {
            break;
        }
        let line = &pages[p].lines[l];
        if sources_at == Some(k) {
            flush_code(&mut kept, &mut code_run);
            sources_go = Some((kept.len(), next_figure));
        }
        // The question's own figures come before the material appended to
        // it, whose own figures follow among its lines.
        let appended_from = q.reference_from.filter(|_| own_figures < figures.len());
        if appended_from == Some(k) {
            for &(fp, r) in &figures[next_figure.min(own_figures)..own_figures] {
                if !inline(fp, &r) {
                    flush_code(&mut kept, &mut code_run);
                    kept.push(FIGURE_PLACEHOLDER.to_string());
                }
            }
            next_figure = next_figure.max(own_figures);
        }
        if sources_go.is_some() && q.reference_from == Some(k) {
            flush_code(&mut kept, &mut code_run);
            sources_from = Some(kept.len());
        }
        let placed = if appended_from.is_some_and(|r| k < r) { own_figures } else { figures.len() };
        // Figures drawn above this line come first (never ahead of the
        // heading: a figure beside "5." follows it).
        // (Nor in the middle of a sentence it stands beside: "… how many moths
        // there were in a small / woodland.", WJEC Maths Jun 2022 C1H Q8.)
        let cy = (line.y0 + line.y1) * 0.5;
        let goes_on = pages[p].flow.get(&l).is_some_and(|&ul| under == Some((p, ul)) && kept.len() == kept_under);
        while let Some(&(fp, r)) = figures[..placed].get(next_figure).filter(|_| k > 0) {
            if fp > p || fp == p && r[1] >= cy || goes_on && fp == p && r[3] > line.y1 && (r[0] >= line.x1 || r[2] <= line.x0) {
                break;
            }
            next_figure += 1;
            if inline(fp, &r) {
                continue; // spliced at its character below
            }
            flush_code(&mut kept, &mut code_run);
            kept.push(FIGURE_PLACEHOLDER.to_string());
        }
        if in_figure(p, line) || answer_space_label(&pages[p], line) {
            continue;
        }
        let mut t = line.text.as_str();
        // Labels set level with a line of text ("12 cm    Q    Diagram NOT
        // accurately drawn") stay in the picture that shows them.
        let index = pages[p].lines.iter().position(|o| std::ptr::eq(o, line));
        let runs: Vec<&TextRun> = pages[p].runs.iter().filter(|r| r.line.is_some() && r.line == index).collect();
        let cells: Vec<&str> = t.split('\t').filter(|c| !c.trim().is_empty()).collect();
        let pictured = |r: &TextRun| {
            let b = &r.rect;
            r.chars <= 24 && figures.iter().any(|&(fp, f)| fp == p && b[0] >= f[0] - 1.0 && b[2] <= f[2] + 1.0 && b[1] >= f[1] - 1.0 && b[3] <= f[3] + 1.0)
        };
        let shown = |r: &TextRun| !r.prose && pictured(r);
        // (The captions of drawings side by side, each inside its own.)
        if runs.len() >= 2 && cells.len() == runs.len() && runs.iter().all(|r| pictured(r)) && cells.iter().all(|c| FIGURE_LABEL_KEEP_RE.is_match(&plain_line(c))) {
            continue;
        }
        let rest;
        if !line.code && runs.len() >= 2 && cells.len() == runs.len() && runs.iter().any(|r| shown(r)) {
            rest = cells.iter().zip(&runs).filter(|(_, r)| !shown(r)).map(|(c, _)| c.trim()).collect::<Vec<_>>().join("\t");
            t = rest.as_str();
        }
        let boxed;
        if let Some((n, rest)) = boxed_part(t).filter(|_| boxed_parts) {
            boxed = format!("({}) {rest}", (b'a' + n - 1) as char);
            t = boxed.as_str();
        }
        // (The number of a question that opens with lines printed before it.)
        let unnumbered;
        if k == q.opening && k > 0 {
            unnumbered = crate::sanitize::strip_question_heading(&format!("{t}\n"), q.number);
            t = unnumbered.trim_end();
            if t.is_empty() {
                continue;
            }
        }
        // Old Edexcel papers label the foot of a question with its number
        // ("Q7" beside its total).
        if plain_line(t) == format!("Q{}", q.number) {
            continue;
        }
        // (The notice heading extra answer space within a question.)
        if EXTRA_SPACE_RE.is_match(&plain_line(t)) || QUESTION_END_RE.is_match(&plain_line(t)) {
            continue;
        }
        if let Some((true, marks)) = printed_total(t, q.number) {
            footer_marks = marks;
            footer_line = Some(k);
            continue;
        }
        // Older Edexcel papers close a question with "(Total 7 marks)" set
        // after its text or its last part's allocation ("(7)(Total 7 marks)").
        // (Only on its last line: a total inside the body is evidence of
        // another question merged in, and stays.)
        if footer_marks.is_none() && k + 1 == q.lines.len() {
            if let Some(c) = TRAILING_TOTAL_RE.captures(t) {
                footer_marks = c[1].parse().ok();
                footer_line = Some(k);
                t = t[..c.get(0).unwrap().start()].trim_end();
                if t.is_empty() {
                    continue;
                }
            }
        }
        // A lone punctuation mark on its own line is typesetting debris.
        let bare = t.replace('$', "");
        let bare = bare.trim();
        // (So is the star that says a question's writing is assessed.)
        if bare.chars().count() == 1 && bare.chars().all(|c| matches!(c, ',' | '.' | ';' | ':' | '*')) {
            continue;
        }
        static STARRED_TAG_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(\[\d{1,2}\])\s*\\?\*\s*$").unwrap());
        let unstarred;
        if !line.code && STARRED_TAG_RE.is_match(t) {
            unstarred = STARRED_TAG_RE.replace(t, "$1").into_owned();
            t = unstarred.as_str();
        }
        last_text_line = Some(k);
        if line.code {
            code_run.push(line);
            continue;
        }
        flush_code(&mut kept, &mut code_run);
        // (The number a source counts this line with stands beside it.)
        let counted;
        if let Some(n) = pages[p].line_numbers.get(&l) {
            counted = format!("{n} │ {t}");
            t = counted.as_str();
        }
        // The options of a question set in one row stand one to a line, its
        // number before them and its allocation after them.
        let mut cells: Vec<&str> = t.split('\t').map(str::trim).filter(|c| !c.is_empty()).collect();
        let tag = cells.last().copied().filter(|c| cells.len() > 3 && c.starts_with('[') && MARK_TOKEN_RE.is_match(c));
        if tag.is_some() {
            cells.pop();
        }
        let number = q.number.to_string();
        let numbered = (k == 0).then(|| cells.first().and_then(|c| c.strip_prefix(number.as_str())).map(|c| c.trim_start_matches('.')).filter(|c| c.starts_with(' '))).flatten();
        if let Some(rest) = numbered {
            cells[0] = rest.trim_start();
        }
        let lettered = |(i, c): (usize, &&str)| {
            let plain = plain_line(c);
            let letter = (b'A' + i as u8) as char;
            plain.starts_with(letter) && plain[1..].starts_with([' ', '.', ')']) && plain[1..].trim_start_matches([' ', '.', ')']).chars().any(|c| !c.is_whitespace())
        };
        if (3..=6).contains(&cells.len()) && cells.iter().enumerate().all(lettered) {
            kept.extend(numbered.map(|_| number.clone()));
            kept.extend(cells.iter().map(|c| c.to_string()));
            kept.extend(tag.map(str::to_string));
            continue;
        }
        let runs_on = under.is_some_and(|(up, ul)| {
            let above = &pages[up].lines[ul];
            pages[p].flow.get(&l) == Some(&ul) && up == p || (up + 1 == p || up == p && above.baseline > line.baseline) && crate::flow::runs_over(above, line)
        });
        let runs_on = runs_on && kept.len() == kept_under;
        let next = q.lines.get(k + 1).filter(|n| n.0 == p).map(|n| n.1);
        let apart = !runs_on && kept.len() == kept_under && under.is_some_and(|(up, ul)| up == p && set_apart(&pages[p], ul, l, next));
        match kept.last_mut() {
            Some(last) if continuations.contains(&k) && last != FIGURE_PLACEHOLDER => {
                last.push(' ');
                last.push_str(t);
            }
            _ if runs_on => kept.push(format!("{RUNS_ON}{t}")),
            _ if apart => kept.push(format!("{APART}{t}")),
            _ => kept.push(t.to_string()),
        }
        under = Some((p, l));
        kept_under = kept.len();
    }
    flush_code(&mut kept, &mut code_run);
    for &(fp, r) in &figures[next_figure.min(figures.len())..] {
        if !inline(fp, &r) && !after_total(fp, &r) {
            kept.push(FIGURE_PLACEHOLDER.to_string());
        }
    }
    if let (Some((at, placed)), Some(from)) = (sources_go, sources_from.or((q.reference_from == Some(q.lines.len())).then(|| kept.len() - (figures.len() - own_figures).min(kept.len())))) {
        let sources = kept.split_off(from);
        kept.splice(at..at, sources);
        let others = figure_order.split_off(own_figures);
        figure_order.splice(placed..placed, others);
    }
    // Inline pictures become placeholders where they stand in the text.
    for k in kept.iter_mut() {
        if k.contains(INLINE_IMAGE) {
            *k = k.replace(INLINE_IMAGE, FIGURE_PLACEHOLDER);
        }
    }
    // Edexcel prints a data-response question's parts twice: as a list
    // after its extracts, then each part above its answer space, word for
    // word. From where the first part's line recurs, when every part printed
    // there was printed before, a line already kept is not kept again
    // (figures always are). A part of its own makes it no reprint.
    static FIRST_PART_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:\d{1,2}\s+)?\(a\)\s").unwrap());
    static PART_LINE_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(&format!(r"^(?:\d{{1,2}}\s+)?\({PART_LABEL}\)\s")).unwrap());
    if let Some(first) = kept.iter().position(|l| FIRST_PART_RE.is_match(l)) {
        if let Some(again) = kept.iter().skip(first + 1).position(|l| *l == kept[first]).map(|i| i + first + 1) {
            let bare = |l: &String| l.trim_start_matches(APART).to_string();
            let seen: std::collections::HashSet<String> = kept[..again].iter().map(bare).collect();
            if kept[again..].iter().filter(|l| PART_LINE_RE.is_match(l)).all(|l| seen.contains(l)) {
                let repeated = kept.split_off(again);
                kept.extend(repeated.into_iter().filter(|l| l == FIGURE_PLACEHOLDER || !seen.contains(&bare(l))));
            }
        }
    }
    // One allocation, then the answers to choose from: it closes the card.
    static OPTION_LINE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^([A-Z])[.)]?[ \t]+\S").unwrap());
    static CLOSING_TAG_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"[ \t]*(\[\d{1,2}\])$").unwrap());
    let tags: Vec<usize> = (0..kept.len()).filter(|&i| CLOSING_TAG_RE.is_match(&kept[i])).collect();
    if let [at] = tags[..] {
        let after = &kept[at + 1..];
        let letters: Vec<char> = after.iter().filter_map(|l| OPTION_LINE_RE.captures(l)?[1].chars().next()).collect();
        if letters.len() >= 3 && OPTION_LINE_RE.is_match(&after[0]) && letters.iter().enumerate().all(|(i, c)| *c == (b'A' + i.min(25) as u8) as char) && !after.iter().any(|l| l == FIGURE_PLACEHOLDER || l.trim_start().starts_with(['(', '|'])) {
            let tag = CLOSING_TAG_RE.captures(&kept[at]).map(|c| c[1].to_string()).unwrap_or_default();
            kept[at] = CLOSING_TAG_RE.replace(&kept[at], "").into_owned();
            if kept[at].trim().is_empty() {
                kept.remove(at);
            }
            kept.push(tag);
        }
    }
    let footer_marks = footer_marks.or(q.worth);
    let undetected_figures = undetected_figure_captions(pages, q, figures);
    let ocr = q.lines.iter().any(|&(p, _)| pages[p].ocr);
    let ends_at_footer = footer_line.is_some_and(|f| last_text_line.is_some_and(|l| l <= f));
    let ends_on_tick_options = last_text_line.is_some_and(|l| tick_options.contains(&l));
    let read: std::collections::BTreeSet<usize> = q.lines.iter().map(|l| l.0).collect();
    let differences: Vec<&str> = read.iter().flat_map(|&p| &pages[p].differences).map(String::as_str).collect();
    for line in &mut kept {
        if let Some(plain) = amounts_as_text(line) {
            *line = plain;
        }
        if let Some(plain) = hyphens_as_text(line, &differences) {
            *line = plain;
        }
        if let Some(spaced) = space_digits(line) {
            *line = spaced;
        }
    }
    // Lines that run on are one line of the card.
    let mut text = String::new();
    for (i, line) in kept.iter().enumerate() {
        match line.strip_prefix(RUNS_ON) {
            Some(rest) if i > 0 => {
                let last = text.rsplit('\n').next().unwrap_or_default();
                if !crate::flow::runs_tight(last, rest) {
                    text.push(' ');
                }
                text.push_str(rest);
            }
            rest => {
                let rest = rest.unwrap_or(line);
                if i > 0 {
                    text.push_str(if rest.starts_with(APART) { "\n\n" } else { "\n" });
                }
                text.push_str(rest.trim_start_matches(APART));
            }
        }
    }
    QuestionBody { text, footer_marks, figure_order, pages: (q.first_page(), q.end_page), undetected_figures, ends_with_reference: q.reference_from.is_some() && sources_go.is_none(), ends_at_footer, ends_on_tick_options, ocr, holds_missed: q.holds_missed }
}

/// The pieces of a line between its maths delimiters: every other one is
/// maths. `None` for a program's fence, displayed maths, or a delimiter left
/// open. (A dollar in `code` is no delimiter.)
fn maths_pieces(line: &str) -> Option<Vec<String>> {
    if !line.contains('$') || line.contains("$$") || line.starts_with("```") {
        return None;
    }
    let mut pieces = vec![String::new()];
    let mut chars = line.chars().peekable();
    let mut code = false;
    while let Some(c) = chars.next() {
        code ^= c == '`';
        match c {
            c if code => pieces.last_mut()?.push(c),
            '\\' if chars.peek().is_some_and(|n| matches!(n, '$' | '\\')) => pieces.last_mut()?.extend([Some(c), chars.next()].into_iter().flatten()),
            '$' => pieces.push(String::new()),
            c => pieces.last_mut()?.push(c),
        }
    }
    (pieces.len() % 2 == 1).then_some(pieces)
}

/// The line with each piece of maths `rewrite` has something for replaced by
/// it, delimiters and all. `None` where nothing changes.
fn rewrite_maths(line: &str, rewrite: impl Fn(&str) -> Option<String>) -> Option<String> {
    let pieces = maths_pieces(line)?;
    let new: Vec<Option<String>> = pieces.iter().enumerate().map(|(i, p)| if i % 2 == 1 { rewrite(p) } else { None }).collect();
    if new.iter().all(Option::is_none) {
        return None;
    }
    let put = |(i, (p, new)): (usize, (String, Option<String>))| new.unwrap_or_else(|| if i % 2 == 1 { format!("${p}$") } else { p });
    Some(pieces.into_iter().zip(new).enumerate().map(put).collect())
}

/// The space between two groups of digits is printed in maths too, where a
/// plain one shows nothing: "10 000 m²", and the mantissa and exponent of
/// "0.1101001 0101₂".
fn space_digits(line: &str) -> Option<String> {
    static GROUPS_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(^|[^_^\d.])([\d.]*\d) (\d+)").unwrap());
    rewrite_maths(line, |formula| {
        let mut spaced = formula.to_string();
        // (Again for each group: a number has several.)
        while GROUPS_RE.is_match(&spaced) {
            spaced = GROUPS_RE
                .replace_all(&spaced, |c: &regex::Captures| {
                    let space = if c[3].len() == 3 { "\\," } else { "\\ " };
                    format!("{}{}{space}{}", &c[1], &c[2], &c[3])
                })
                .into_owned();
        }
        (spaced != formula).then(|| format!("${spaced}$"))
    })
}

/// The numbers of a line with a minus sign between them, "4−9".
fn printed_differences(pg: &PageGlyphs, l: &LayoutLine) -> Vec<String> {
    static DIFFERENCE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\d+(?:\.\d+)?−\d+(?:\.\d+)?").unwrap());
    let ink: String = l.glyphs.iter().map(|&g| pg.glyphs[g].ch).filter(|c| !is_space_char(*c)).collect();
    if !ink.contains('−') {
        return Vec::new();
    }
    DIFFERENCE_RE.find_iter(&ink).map(|m| m.as_str().to_string()).collect()
}

/// A hyphen or a dash set as a minus: the bounds of a range, in a sentence or
/// a table's cell ("the 0 – 6 N part", "16 – 20"), and "the y-axis". (A sum
/// to work out stands alone or after its instruction.)
fn hyphens_as_text(line: &str, differences: &[&str]) -> Option<String> {
    static RANGE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(\d+(?:\.\d+)?)( ?)-( ?)(\d+(?:\.\d+)?)$").unwrap());
    static NAMED_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^([A-Za-z]) ?- ?\\(?:text|mathrm)\{([a-z]{2,})\}$").unwrap());
    static SPOKEN_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^-\\text\{(\p{Lu}?\p{Ll}{2,})\}$").unwrap());
    static TASK_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)(?:\b(?:out|calculate|find|evaluate|simplify|of|is|are|and|equals|sum|value|expression|product|difference|calculation)|[=:(+×÷])\s*$|^\W*(?:\([a-z]+\)\s*)*$").unwrap());
    if !line.contains('-') {
        return None;
    }
    let pieces = maths_pieces(line)?;
    let words = pieces.iter().step_by(2).flat_map(|p| p.split_whitespace()).filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2).count();
    let mut changed = false;
    let mut out = String::new();
    for (i, p) in pieces.iter().enumerate() {
        if i % 2 == 0 {
            out.push_str(p);
            continue;
        }
        let before = pieces[i - 1].as_str();
        let after = pieces.get(i + 1).map_or("", String::as_str);
        let cell = line.trim_start().starts_with('|') && before.trim_end().ends_with('|') && after.trim_start().starts_with('|');
        let range = RANGE_RE.captures(p).filter(|c| !differences.contains(&format!("{}−{}", &c[1], &c[4]).as_str())).filter(|c| c[2] == c[3] && c[1].parse::<f64>().unwrap_or(0.0) < c[4].parse::<f64>().unwrap_or(0.0) && (cell || words >= 4 && !line.trim_start().starts_with('|') && (!TASK_RE.is_match(before) || before.trim_end().ends_with("range of"))));
        if let Some(c) = range {
            // (With spaces it would read as a sum again.)
            out.push_str(&format!("{}–{}", &c[1], &c[4]));
        } else if let Some(c) = NAMED_RE.captures(p) {
            out.push_str(&format!("${}$-{}", &c[1], &c[2]));
        } else if let Some(c) = SPOKEN_RE.captures(p).filter(|c| &c[1] != "ve") {
            // (What somebody says: "–Come on! I yelled".)
            out.push_str(&format!("–{}", &c[1]));
        } else {
            out.push_str(&format!("${p}$"));
            continue;
        }
        changed = true;
    }
    changed.then_some(out)
}

/// A sum of money is text, not maths: "£0.80 = \\$1". (In maths a dollar
/// closes the formula, for the app's Markdown, wherever it stands.)
fn amounts_as_text(line: &str) -> Option<String> {
    static MONEY_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:\\text\{[£€¥]\}|\\\$|\\times|\\div|\\%|[0-9.,+\-=/()\s])+$").unwrap());
    if !line.contains("\\$") {
        return None;
    }
    rewrite_maths(line, |formula| {
        let money = formula.contains("\\$") || formula.contains(['£', '€', '¥']);
        // (Text that starts with a sign would open a list in the app.)
        if money && MONEY_RE.is_match(formula) && !formula.trim_start().starts_with(['+', '-']) {
            return Some(formula.replace("\\text{", "").replace('}', "").replace("\\times", "×").replace("\\div", "÷").replace('-', "−").replace("\\%", "%"));
        }
        formula.contains("\\$").then(|| format!("${}$", formula.replace("\\$", "\\text{\\textdollar}")))
    })
}

static FIGURE_CAPTION_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^(?:figure|fig\.?)\s*\d+[a-z]?$").unwrap());

/// Captions ("Figure 3") with no figure next to them and a drawing-sized
/// empty space above or below them on the page: the space holds a diagram
/// that was not found (a figure printed as text - a program, relations, a
/// table - sits close under its caption instead).
fn undetected_figure_captions(pages: &[LayoutPage], q: &LayoutQuestion, figures: &[(usize, [f32; 4])]) -> usize {
    let mut missing = 0;
    for &(p, l) in &q.lines {
        let cap = &pages[p].lines[l];
        if !FIGURE_CAPTION_RE.is_match(plain_line(&cap.text).trim()) {
            continue;
        }
        let s = cap.size.max(6.0);
        let near_figure = figures.iter().any(|&(fp, r)| fp == p && r[1] <= cap.y1 + 3.0 * s && r[3] >= cap.y0 - 3.0 * s);
        if near_figure {
            continue;
        }
        // Text or a table directly above / below on the page.
        let lp = &pages[p];
        let below = lp.lines.iter().filter(|o| o.y0 >= cap.y1 - 0.5).map(|o| o.y0 - cap.y1).fold(f32::MAX, f32::min);
        let above = lp.lines.iter().filter(|o| o.y1 <= cap.y0 + 0.5).map(|o| cap.y0 - o.y1).fold(f32::MAX, f32::min);
        let bottom_room = lp.height - cap.y1;
        if below > 3.0 * s && bottom_room > 3.0 * s || above > 3.0 * s && cap.y0 > 0.15 * lp.height {
            missing += 1;
        }
    }
    missing
}

/// The figures a layout question owns: on its pages, with their centre
/// between its heading and the next question's heading.
pub fn question_figure_window(pages: &[LayoutPage], q: &LayoutQuestion, page: usize, cy: f32) -> bool {
    // (Material printed ahead of it for it is its own too.)
    if q.ahead.iter().chain(&q.attached).any(|w| w.contains(page, cy)) {
        return true;
    }
    if page < q.start_page || page > q.end_page {
        return false;
    }
    let h = pages.get(page).map(|lp| lp.height).unwrap_or(f32::MAX);
    let top = if page == q.start_page { q.start_y - 2.0 } else { 0.0 };
    let bottom = if page == q.end_page { q.end_y.unwrap_or(h) } else { h };
    cy >= top && cy <= bottom
}

/// Whether a question asks for something to be drawn: graph paper or axes
/// printed blank in it are then part of the task.
pub fn asks_for_drawing(text: &str) -> bool {
    static DRAW_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:plot|draw|sketch|shade|construct|complete|label|mark|show)\w*\b[^?]*?\b(?:grid|ax[ei]s|graph|chart|diagram|histogram|polygon|figure\s+\d|fig\.?\s*\d|curve|line|elevation|plan|shape|region|triangle|rectangle|enlargement|reflection)\b|\b(?:on|use|using)\s+(?:the|this|these)\s+(?:[\w-]+\s+){0,3}(?:grid|axes|graph\s+paper|chart)\b|\b(?:plot|sketch)\b").unwrap()
    });
    DRAW_RE.is_match(&text.replace('\n', " "))
}

/// Whether a question asks for boxes it prints to be filled in: the eight
/// bits of a register, the nodes of a linked list, the letters in order.
pub fn asks_to_fill_boxes(text: &str) -> bool {
    static FILL_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:complete|fill\s+in|show|write)\b[^.?]{0,80}?\b(?:registers?|linked\s+lists?|stack|queue|(?:in|using)\s+(?:the|each)\s+(?:empty\s+|blank\s+)?box(?:es)?)\b").unwrap()
    });
    FILL_RE.is_match(&text.replace('\n', " "))
}

/// Whether a question speaks of a drawing it prints ("The diagram shows…",
/// "shown in the figure below"), not of one to make.
pub fn names_drawing(text: &str) -> bool {
    const KIND: &str = r"(?:diagram|graph|chart|histogram|map|picture|photograph|photo|drawing|sketch|plan|fig(?:ure|\.)\s*\d[\d.]*)s?";
    static NAMED_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(&format!(r"(?i)\b{KIND}(?:\s+[\w-]+){{0,4}}\s+(?:below|above|opposite|shows?|represents?|illustrates?|gives?)\b|\b(?:shown|given|drawn|labelled|illustrated|seen)\s+(?:in|on|by)\s+(?:(?:the|this)\s+)?(?:[\w-]+\s+)?{KIND}\b|\b(?:following|this|these)\s+(?:[\w-]+\s+)?{KIND}\b")).unwrap()
    });
    NAMED_RE.is_match(&text.replace('\n', " "))
}

/// Whether a line read off the page's picture lies over `r`: words drawn as
/// outlines, no drawing.
pub fn written_over(lp: &LayoutPage, r: &[f32; 4]) -> bool {
    let area = |b: &[f32; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    lp.lines.iter().any(|l| l.glyphs.is_empty() && area(&common_box(&[l.x0, l.y0, l.x1, l.y1], r)) >= 0.2 * area(r))
}

/// The drawings `rects` as sets to show in one picture: those with nothing
/// but labels between them ("X" and "Y" on a scale drawing, each at its
/// arrow to the north).
pub fn drawing_sets(lp: &LayoutPage, rects: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let mut sets: Vec<[f32; 4]> = rects.to_vec();
    let letter = |l: &LayoutLine| {
        let plain = plain_line(&l.text);
        let mut c = plain.trim().chars();
        matches!((c.next(), c.next()), (Some('A'..='H'), None | Some(' ' | '\t')))
    };
    loop {
        let pair = (0..sets.len()).flat_map(|i| (i + 1..sets.len()).map(move |j| (i, j))).find_map(|(i, j)| {
            let (a, b) = (&sets[i], &sets[j]);
            let u = both_boxes(a, b);
            let gap = (a[1] - b[3]).max(b[1] - a[3]);
            let text = lp.runs.iter().any(|t| (t.prose || matches!(t.furniture, Some(FurnitureKind::AnswerLine | FurnitureKind::AnswerPrompt))) && t.rect[1] < u[3] && t.rect[3] > u[1] && t.rect[0] < u[2] && t.rect[2] > u[0]);
            // (Each option's drawing is its own.)
            let options: Vec<f32> = lp.lines.iter().filter(|l| l.y1 > u[1] - 6.0 && l.y0 < u[3] + 6.0 && l.x0 < a[0].max(b[0]) && letter(l)).map(|l| l.x0).collect();
            let listed = options.iter().any(|x| options.iter().filter(|o| (*o - x).abs() <= 3.0).count() >= 2);
            (gap <= 30.0 && !text && !listed && u[3] - u[1] <= 0.5 * lp.height).then_some((i, j, u))
        });
        let Some((i, j, u)) = pair else { break };
        sets[i] = u;
        sets.remove(j);
    }
    sets
}

/// The picture of a blank grid: its frame with the scales and titles set
/// round it.
pub fn blank_grid_rect(lp: &LayoutPage, r: [f32; 4]) -> [f32; 4] {
    let mut out = r;
    let answer_line = |t: &TextRun| t.furniture == Some(FurnitureKind::AnswerLine) && lp.furniture.iter().any(|f| f.furniture == t.furniture && box_gap(&[f.x0, f.y0, f.x1, f.y1], &t.rect) <= 0.0 && is_answer_line_text(&f.text));
    let mut labels: Vec<&TextRun> = lp
        .runs
        .iter()
        .filter(|t| {
            let margin_strip = t.rect[2] < 0.08 * lp.width || t.rect[0] > 0.92 * lp.width;
            t.furniture == Some(FurnitureKind::AnswerLine) && !answer_line(t) || t.furniture == Some(FurnitureKind::Figure) || t.furniture == Some(FurnitureKind::Rotated) && !margin_strip
        })
        .collect();
    for _ in 0..4 {
        let reached = out;
        labels.retain(|t| {
            let take = box_gap(&t.rect, &reached) <= 18.0;
            if take {
                out = both_boxes(out, t.rect);
            }
            !take
        });
        if out == reached {
            break;
        }
    }
    with_margin(lp, out)
}

/// The margin a picture is given round what it shows, in points.
const CROP_MARGIN: f32 = 5.0;

/// What a picture shows, `out`, with its margin, kept clear of the print
/// round it.
fn with_margin(lp: &LayoutPage, out: [f32; 4]) -> [f32; 4] {
    let mut c = [(out[0] - CROP_MARGIN).max(0.0), (out[1] - CROP_MARGIN).max(0.0), (out[2] + CROP_MARGIN).min(lp.width), (out[3] + CROP_MARGIN).min(lp.height)];
    let clear = |b: &[f32; 4], c: &[f32; 4]| b[0] >= c[2] || b[2] <= c[0] || b[1] >= c[3] || b[3] <= c[1];
    let mut cut: Vec<&TextRun> = Vec::new();
    for run in &lp.runs {
        let b = run.rect;
        if clear(&b, &c) {
            continue;
        }
        // (Whichever margin it stands in, as far as that is one.)
        if b[3] <= out[1] + 1.0 {
            c[1] = c[1].max(b[3] + 0.4).min(out[1]);
        } else if b[1] >= out[3] - 1.0 {
            c[3] = c[3].min(b[1] - 0.4).max(out[3]);
        } else if b[2] <= out[0] + 1.0 {
            c[0] = c[0].max(b[2] + 0.4).min(out[0]);
        } else if b[0] >= out[2] - 1.0 {
            c[2] = c[2].min(b[0] - 0.4).max(out[2]);
        } else {
            cut.push(run);
        }
    }
    // Print the picture's edge would run through stands wholly in it: a
    // label (an option's letter at the corner of its circuit), or words most
    // of which it holds.
    for run in cut {
        let b = run.rect;
        let held = ((b[2].min(c[2]) - b[0].max(c[0])) * (b[3].min(c[3]) - b[1].max(c[1]))) / ((b[2] - b[0]) * (b[3] - b[1])).max(0.1);
        if !clear(&b, &c) && held < 0.999 && (run.chars <= 3 || held >= 0.5) {
            c = [c[0].min(b[0] - 1.0).max(0.0), c[1].min(b[1] - 1.0).max(0.0), c[2].max(b[2] + 1.0).min(lp.width), c[3].max(b[3] + 1.0).min(lp.height)];
        }
    }
    c
}

/// A layout figure region widened to take in what belongs to it, plus a
/// small margin: the strokes that run out of it (the pointers of a
/// photograph's labels), and the labels set just outside it (axis names,
/// vertex letters).
pub fn figure_crop_rect(lp: &LayoutPage, r: [f32; 4]) -> [f32; 4] {
    let others: Vec<[f32; 4]> = lp.figures.iter().copied().filter(|o| *o != r).collect();
    let join = |a: [f32; 4], b: &[f32; 4]| both_boxes(a, b);
    let inside = |b: &[f32; 4], o: &[f32; 4]| b[0] >= o[0] - 0.5 && b[1] >= o[1] - 0.5 && b[2] <= o[2] + 0.5 && b[3] <= o[3] + 0.5;
    let r = clear_of_text(lp, r);
    // (What is nearer another figure on the page is that one's.)
    let theirs = |b: &[f32; 4]| others.iter().any(|o| box_gap(b, o) < box_gap(b, &r));
    let arrow = |b: &[f32; 4]| {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        w.min(h) <= 14.5 && w.max(h) >= 1.5 * w.min(h)
    };
    let mut out = r;
    let mut parts: Vec<&DrawnPart> = lp
        .parts
        .iter()
        .filter(|p| !(p.rect[2] < 0.08 * lp.width || p.rect[0] > 0.92 * lp.width))
        .filter(|p| {
            let (w, h) = (p.rect[2] - p.rect[0], p.rect[3] - p.rect[1]);
            w * h < 0.45 * lp.width * lp.height && w <= if p.kind == PartKind::Drawing { 0.92 } else { 0.7 } * lp.width && h <= 0.75 * lp.height
        })
        .filter(|p| {
            // (A border drawn round the question's text and its picture is
            // the text's.)
            let prose = lp.runs.iter().filter(|t| t.prose && t.line.is_some() && inside(&t.rect, &p.rect)).count();
            inside(&p.rect, &r) || prose <= if p.rect[2] - p.rect[0] > 0.7 * lp.width { 0 } else { 1 }
        })
        .collect();
    // The dots of one row (oil drops on a road, a trail of positions).
    let dot = |b: &[f32; 4]| b[2] - b[0] <= 8.0 && b[3] - b[1] <= 8.0;
    let dots: Vec<[f32; 4]> = parts.iter().map(|p| p.rect).filter(dot).collect();
    let in_row = |b: &[f32; 4], out: &[f32; 4]| {
        dot(b)
            && dots.iter().any(|o| {
                let level = ((o[1] + o[3]) - (b[1] + b[3])).abs() <= 3.0 || ((o[0] + o[2]) - (b[0] + b[2])).abs() <= 3.0;
                inside(o, out) && level && box_gap(o, b) <= 24.0
            })
    };
    // A box with nothing but a label in it.
    let named_box = |b: &[f32; 4]| {
        let mut within = lp.runs.iter().filter(|t| box_gap(&t.rect, b) <= 0.0 && inside(&t.rect, b)).peekable();
        within.peek().is_some() && within.all(|t| t.furniture == Some(FurnitureKind::Figure) || t.furniture.is_none() && !t.prose)
    };
    let arrows: Vec<[f32; 4]> = parts.iter().filter(|p| p.kind == PartKind::Drawing && arrow(&p.rect)).map(|p| p.rect).collect();
    let mut labels: Vec<&TextRun> = lp.runs.iter().collect();
    // A key beside a chart: names one under another, each after its sample
    // (a stretch of dashes, a tinted square).
    let entries: Vec<([f32; 4], f32)> = lp
        .runs
        .iter()
        .filter(|t| !t.prose && t.chars <= 40)
        .filter_map(|t| {
            let b = &t.rect;
            let sample = lp.parts.iter().map(|p| p.rect).filter(|p| p[2] - p[0] <= 45.0 && p[3] - p[1] <= 18.0 && p[1] < b[3] && p[3] > b[1] && p[2] <= b[0] + 1.0 && b[0] - p[2] <= 45.0).reduce(|a, p| join(a, &p))?;
            (b[0] - sample[2] <= 16.0 && b[0] - sample[0] <= 60.0).then(|| (join(sample, b), b[0]))
        })
        .collect();
    let mut keys: Vec<[f32; 4]> = Vec::new();
    for (e, x) in &entries {
        let set: Vec<&([f32; 4], f32)> = entries.iter().filter(|(_, o)| (o - x).abs() <= 2.0).collect();
        let near = set.iter().filter(|(o, _)| o != e && box_gap(o, e) <= 1.5 * (e[3] - e[1]).max(8.0)).count();
        if near > 0 && !keys.iter().any(|k| inside(e, k)) {
            // (As far as the entries follow each other.)
            let mut k = *e;
            while let Some((o, _)) = set.iter().find(|(o, _)| !inside(o, &k) && box_gap(o, &k) <= 1.5 * (o[3] - o[1]).max(8.0)) {
                k = join(k, o);
            }
            keys.push(k);
        }
    }
    let mut named_by: Vec<[f32; 4]> = Vec::new();
    // Labels reach out from the drawing in steps (an axis title beyond its
    // tick values).
    for step in 0..6 {
        let before = out;
        while let Some(i) = parts.iter().position(|p| {
            let gap = box_gap(&p.rect, &out);
            // (A box an arrow of the drawing leads to is part of it.)
            let reach = match p.kind {
                // (Or it stands in one row with the drawing.)
                PartKind::Drawing => gap <= 8.0 || gap <= 14.0 && (p.rect[1] - out[1]).abs().min((p.rect[3] - out[3]).abs()) <= 2.5 && p.rect[1] < out[3] && p.rect[3] > out[1],
                PartKind::Rule => gap <= if (p.rect[2] - p.rect[0]).max(p.rect[3] - p.rect[1]) <= 40.0 { 4.0 } else { 0.5 } || gap <= 24.0 && in_row(&p.rect, &out),
                PartKind::Frame => arrows.iter().any(|a| inside(a, &out) && box_gap(a, &p.rect) <= 4.0) || gap <= 2.0 && named_box(&p.rect),
            };
            reach && !inside(&p.rect, &out) && !theirs(&p.rect)
        }) {
            out = join(out, &parts.swap_remove(i).rect);
        }
        // The strip a drawing stands on (the road under its layers of air), a
        // little below it with nothing between them.
        while let Some(i) = parts.iter().position(|p| {
            let (b, gap) = (&p.rect, box_gap(&p.rect, &out));
            p.kind != PartKind::Rule
                && b[3] - b[1] <= 12.0
                && b[2].min(out[2]) - b[0].max(out[0]) >= 0.6 * (out[2] - out[0])
                && (0.1..=40.0).contains(&gap)
                && !theirs(b)
                && !lp.runs.iter().any(|t| t.prose && t.rect[1] < b[1].max(out[1]) && t.rect[3] > b[3].min(out[3]) && t.rect[0] < out[2] && t.rect[2] > out[0])
        }) {
            out = join(out, &parts.swap_remove(i).rect);
        }
        for k in &keys {
            if !inside(k, &out) && box_gap(k, &out) <= 30.0 && k[1] < out[3] && k[3] > out[1] && !theirs(k) {
                out = join(out, k);
            }
        }
        let reached = out;
        labels.retain(|t| {
            let b = &t.rect;
            let margin_strip = b[2] < 0.08 * lp.width || b[0] > 0.92 * lp.width;
            let gap = box_gap(b, &reached);
            let level = (b[1] + b[3]) * 0.5 > reached[1] && (b[1] + b[3]) * 0.5 < reached[3];
            // (An axis title set upright along its axis is rotated text; the
            // page's outer margin strips are no titles.)
            let named = step < 4 && gap <= if level { 24.0 } else { 18.0 } && (t.furniture == Some(FurnitureKind::Figure) || t.furniture == Some(FurnitureKind::Rotated) && !margin_strip);
            // (A heading over the text that follows is that text's: "Fact
            // File" under a photograph.)
            let heads = t.line.is_some()
                && b[1] >= reached[3] - 1.0
                && lp.runs.iter().any(|o| (o.prose || o.rect[2] - o.rect[0] <= 8.0) && o.line.is_some() && o.rect[1] >= b[3] - 1.0 && o.rect[1] - b[3] <= 1.4 * (b[3] - b[1]) && (-3.0..=30.0).contains(&(o.rect[0] - b[0])) && o.rect[3] - o.rect[1] >= 0.2 * (b[3] - b[1]));
            // (So is the name over what somebody says, beside their picture.)
            let speaks = t.line.is_some_and(|l| lp.lines[l].bold_lead)
                && (b[0] >= reached[2] - 1.0 || b[2] <= reached[0] + 1.0)
                && lp.runs.iter().any(|o| o.prose && o.line.is_some() && (o.rect[0] - b[0]).abs() <= 1.5 && (-1.0..=0.8 * (b[3] - b[1])).contains(&(o.rect[1] - b[3])));
            let text = matches!(t.furniture, None | Some(FurnitureKind::AnswerLine | FurnitureKind::AnswerPrompt)) && b[2] - b[0] <= 200.0 && t.chars <= 60 && !heads && !speaks;
            // A line of the text, or a dotted one to write a label on, is a
            // label where the drawing runs into it or a pointer leads to it.
            // (The title of an upright axis is set level with the drawing,
            // beyond its values, with no text over or under it.)
            // (Not an option or a part of the question beside it.)
            let titled = level
                && gap <= if t.chars <= 16 { 60.0 } else { 24.0 }
                && t.furniture.is_none()
                && t.line.is_some_and(|l| !leads_entry(&lp.lines[l]))
                && !lp.runs.iter().any(|o| o.prose && o.rect[0] < b[2] && o.rect[2] > b[0] && (o.rect[1] - b[3]).max(b[1] - o.rect[3]) <= 1.2 * (b[3] - b[1]));
            let met = text && (gap <= 0.0 && t.chars <= 40 || !t.prose && (titled || gap <= if t.furniture.is_none() { 6.0 } else { 1.5 }) || level && gap <= 8.0 && t.line.is_some_and(|l| lp.lines[l].glyphs.len() == t.chars && pointed_label(&lp.lines[l].text)));
            // (The next line of a label the card's text leaves out.)
            let goes_on = matches!(t.furniture, Some(FurnitureKind::Figure | FurnitureKind::AnswerPrompt))
                && t.chars <= 40
                && named_by.iter().any(|o| (o[0] - b[0]).abs().min(((o[0] + o[2]) - (b[0] + b[2])).abs() * 0.5) <= 3.0 && b[1] - o[3] >= -2.0 && b[1] - o[3] <= 6.5);
            // (Under what this one shows, and nearer to that than to the
            // figure below: "A" and "B" between two rows of graphs, Edexcel
            // Physics 2020 Q9.)
            let own = b[1] >= reached[3] - 1.0 && b[0] >= reached[0] && b[2] <= reached[2] && others.iter().all(|o| gap <= 0.6 * box_gap(b, o));
            let take = gap > 0.0 && (named || met || goes_on) && (own || !theirs(b)) || gap <= 0.0 && !inside(b, &reached) && (named || met || goes_on);
            if take {
                out = join(out, b);
            }
            if take || inside(b, &reached) && t.furniture == Some(FurnitureKind::Figure) {
                named_by.push(*b);
            }
            !take
        });
        if out == before {
            break;
        }
    }
    with_margin(lp, out)
}

/// A line that opens an option ("A   12 cm") or a part ("(b)").
fn leads_entry(line: &LayoutLine) -> bool {
    let plain = plain_line(&line.text);
    let first = plain.split_whitespace().find(|w| w.chars().any(char::is_alphanumeric)).unwrap_or_default();
    let bare = first.trim_matches(|c| matches!(c, '(' | ')' | '.'));
    line.bold_lead && !bare.is_empty() && bare.trim_start_matches('*').chars().all(|c| c.is_ascii_digit()) || matches!(bare, "A" | "B" | "C" | "D" | "E") && plain.split_whitespace().any(|w| w.chars().count() >= 2) || first.starts_with('(') && first.ends_with(')') && bare.len() <= 4
}

/// A label too long for one by its length ("Mixture of sugar beet and yeast
/// cells" at a pointer's end): a phrase, no sentence.
fn pointed_label(text: &str) -> bool {
    let plain = plain_line(text);
    let t = plain.trim();
    t.chars().count() <= 48 && !t.ends_with(['.', '?', ':', ';']) && !t.starts_with(|c: char| c == '(' || c.is_ascii_digit()) && t.split_whitespace().count() <= 8
}

/// A picture without the text printed over its blank edges: scans are often
/// placed with a border as white as the page.
fn clear_of_text(lp: &LayoutPage, r: [f32; 4]) -> [f32; 4] {
    if !lp.pictures.iter().any(|im| (0..4).all(|k| (im[k] - r[k]).abs() <= 1.0)) {
        return r;
    }
    let mut c = [r[0].max(0.0), r[1].max(0.0), r[2].min(lp.width), r[3].min(lp.height)];
    let mut over: Vec<[f32; 4]> = lp
        .runs
        .iter()
        .filter(|t| t.prose && t.chars >= 12 || matches!(t.furniture, Some(FurnitureKind::Header | FurnitureKind::Footer | FurnitureKind::Navigation | FurnitureKind::Barcode)))
        .map(|t| t.rect)
        .filter(|b| b[0] < c[2] && b[2] > c[0] && b[1] < c[3] && b[3] > c[1])
        .collect();
    let mid = (c[1] + c[3]) * 0.5;
    over.sort_by(|a, b| ((b[1] + b[3]) * 0.5 - mid).abs().total_cmp(&((a[1] + a[3]) * 0.5 - mid).abs()));
    for b in over {
        if (b[1] + b[3]) * 0.5 < mid {
            c[1] = c[1].max(b[3] + 1.0);
        } else {
            c[3] = c[3].min(b[1] - 1.0);
        }
    }
    if c[3] - c[1] >= 0.4 * (r[3] - r[1]) { c } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Laid-out pages of a corpus paper; `None` when the fixture or PDFium is
    /// unavailable on this machine (see `test_support`).
    fn corpus_pages(rel: &str) -> Option<Vec<LayoutPage>> {
        let path = crate::test_support::corpus_paper(rel)?;
        crate::pdf_render::load_layout_pages(&path).or_else(|| crate::test_support::unavailable(&format!("PDFium could not lay out {rel}")))
    }

    /// The allocations printed in a body ("[2]").
    fn printed_allocations(body: &str) -> u32 {
        regex::Regex::new(r"\[(\d{1,2})\]").unwrap().captures_iter(body).map(|c| c[1].parse::<u32>().unwrap()).sum()
    }

    fn body(pages: &[LayoutPage], map: &LayoutMap, n: u32) -> String {
        let q = map.questions.iter().find(|q| q.number == n).unwrap_or_else(|| panic!("Q{n} not mapped"));
        question_body(pages, q).text
    }

    /// AQA's "Turn over ►" is page furniture. Its pointer is "U" in an
    /// Arrows1 font (the rendered outline is ►, in every corpus paper that
    /// uses the font), read as a subscript that set the line as maths:
    /// "Turn $\mathbf{o}\mathbf{v}\mathbf{e}\mathbf{r}_U$", on the strict cards
    /// of AQA Further Jun 2023 (holdout). Here on Jun 2025's pages.
    #[test]
    fn aqas_turn_over_pointer_is_furniture() {
        assert_eq!(resolve_identity(0x55, "Arrows1-Regular"), '►');
        assert_eq!(resolve_identity(0xF055, "Arrows1-Regular"), '►');
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_AQA-Further__June_2025_QP.pdf") else { return };
        let left: Vec<&str> = pages.iter().flat_map(|p| p.lines.iter()).map(|l| l.text.as_str()).filter(|t| t.starts_with("Turn")).collect();
        assert!(left.is_empty(), "{left:?}");
        let furniture: Vec<(usize, &str, Option<FurnitureKind>)> = pages.iter().flat_map(|p| p.furniture.iter().map(move |l| (p.page, l.text.as_str(), l.furniture))).filter(|(_, t, _)| t.contains("Turn")).collect();
        assert!(furniture.iter().any(|(_, t, _)| *t == "Turn over ►"), "{furniture:?}");
    }

    /// The navigation and footer lines a paper prints among its questions
    /// are not their text: Edexcel S1 Nov 2003's "N16611A 3 Turn over"
    /// (the paper's reference, the page number), OCR A Chemistry Jun 2022's
    /// "TURN OVER FOR QUESTION 22(c)", Edexcel IGCSE Jun 2022's "Question 19
    /// continued." and AQA Spanish Jun 2023's "Turn over for Section B".
    #[test]
    fn navigation_printed_among_the_questions_is_furniture() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        for (paper, n, line, kept) in [
            ("papers/used/Maths_A-level_S1_Papers-Edexcel__November_2003_QP.pdf", 3, "Turn over", "Find"),
            ("papers/used/Chemistry_A-level_Past-Papers_OCR-A__June_2022_QP.pdf", 22, "TURN OVER", "(c)"),
            ("papers/used/Maths_GCSE_Past-Papers_Edexcel-IGCSE-A__June_2022_QP.pdf", 19, "continued", "19"),
            ("papers/used/Spanish_GCSE__AQA-8698RH-QP-JUN23.pdf", 9, "Turn over", "tuna fish"),
        ] {
            let Some(pages) = corpus_pages(paper) else { return };
            let map = build_layout_map(&pages);
            let text = body(&pages, &map, n);
            assert!(!text.contains(line) && text.contains(kept), "{paper} Q{n}: {text}");
        }
    }

    /// CIE S1 Jun 2019 Q6's dollars reach its card ("Amy pays $1", "Amy's
    /// gain ($)"): the card read "Amy pays \1".
    #[test]
    fn cie_s1_2019_dollars_reach_the_card() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_CIE__June_2019_(v1)_QP_-_S1.pdf") else { return };
        let map = build_layout_map(&pages);
        let card = crate::sanitize::sanitize_question_content(&body(&pages, &map, 6), 6);
        assert!(card.contains(r"Amy pays \$1 for two attempts"), "{card}");
        assert!(card.contains(r"gain (\$)"), "{card}");
    }

    #[test]
    fn aqa_gcse_further_maths_2024_bodies_are_isolated_and_source_faithful() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/aqa gcse further maths '24.pdf") else { return };
        let map = build_layout_map(&pages);
        assert_eq!(map.questions.iter().map(|q| q.number).collect::<Vec<_>>(), (1..=23).collect::<Vec<_>>());
        // Q5's heading "5  y = …" has no capitalised word after the number.
        let q5 = body(&pages, &map, 5);
        assert!(q5.contains(r"$y = \frac{4x^{3} + x^{7}}{x^{4}}$"), "{q5}");
        assert!(q5.contains(r"Work out $\frac{\mathrm{d}y}{\mathrm{d}x}$"), "{q5}");
        assert!(q5.contains("[3 marks]"), "{q5}");
        assert!(!q5.contains("lie on a circle"), "Q6 leaked into Q5: {q5}");
        let q22 = body(&pages, &map, 22);
        assert!(q22.contains(r"\frac{3 \sin x \cos x + \sin^{2}x}{12\cos^{2}x + 4 \sin x \cos x}"), "{q22}");
        assert!(q22.contains(r"- \frac{\sqrt{3}}{4}"), "{q22}");
        assert!(q22.contains("[4 marks]"), "{q22}");
    }

    #[test]
    fn cie_2022_bodies_rebuild_maths_from_font_identities() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/04_cie_maths_9709_p1_qp.pdf") else { return };
        let map = build_layout_map(&pages);
        assert_eq!(map.questions.len(), 10);
        // The "ffi" ligature is one glyph expanded into three chars.
        assert!(body(&pages, &map, 3).contains("The coefficient of"));
        // NewMathSymb/NewMathExtn glyphs carry no usable unicode.
        let q4 = body(&pages, &map, 4);
        assert!(
            q4.contains(r"\frac{\sin^{3} \theta}{\sin \theta - 1} - \frac{\sin^{2} \theta}{1 + \sin \theta} \equiv - \tan^{2} \theta(1 + \sin^{2} \theta)"),
            "{q4}"
        );
        // The strict signs are the font's own "<"/">" codes; only its
        // U+2264 code is printed as ⩽.
        assert!(q4.contains(r"for $0 < \theta < 2\pi$."), "{q4}");
        let q6 = body(&pages, &map, 6);
        assert!(q6.contains(r"for $x > 2$."), "{q6}");
        let q8 = body(&pages, &map, 8);
        assert!(q8.contains(r"for $0^{\circ} \leqslant x \leqslant 360^{\circ}$."), "{q8}");
        assert!(!q4.contains(UNKNOWN_GLYPH) && !q4.chars().any(|c| c.is_control() && c != '\n' && c != '\t'), "{q4:?}");
        let q5 = body(&pages, &map, 5);
        assert!(q5.contains(r"(a) Given that $\theta = \frac{1}{6}\pi$"), "{q5}");
        assert!(q5.contains(r"(b) Given instead that the length of $BD$ is $\frac{\sqrt{3}}{2} r$"), "{q5}");
        assert!(!q5.contains("The function f is defined"), "Q6 leaked into Q5: {q5}");
    }

    #[test]
    fn physics_2024_nuclides_options_and_section_breaks() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/physics '24.pdf") else { return };
        let map = build_layout_map(&pages);
        assert_eq!(map.questions.len(), 32);
        // Full-size stacked numbers before a symbol are its prescripts.
        let q18 = body(&pages, &map, 18);
        assert!(q18.contains(r"{}^{235}_{92}\mathrm{U}"), "{q18}");
        assert!(q18.contains(r"{}^{146}_{57}\text{La}"), "{q18}");
        // Section B's instructions belong to no question.
        let q7 = body(&pages, &map, 7);
        assert!(q7.contains("Suggest why."), "{q7}");
        assert!(!q7.contains("END OF SECTION") && !q7.contains("best response"), "{q7}");
        // Wrapped option text stays on its option's line.
        let q24 = body(&pages, &map, 24);
        assert!(q24.lines().any(|l| l.starts_with("B the charge stored") && l.ends_with("between the plates is 1 V")), "{q24}");
        // An option letter beside a tall fraction shares its line.
        let q21 = body(&pages, &map, 21);
        assert!(q21.contains(r"A $\frac{R}{\sqrt[3]{2}}$"), "{q21}");
    }

    #[test]
    fn a_small_fraction_under_a_line_of_text_is_still_a_fraction() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_OCR-Further__June_2023_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        assert_eq!(map.questions.iter().map(|q| q.number).collect::<Vec<_>>(), (1..=8).collect::<Vec<_>>());
        // Q7 prints "cos θ = 4/5" with "portion" on the line just above the
        // 4: the letters of that line are not part of the numerator.
        let q7 = body(&pages, &map, 7);
        assert!(q7.contains(r"where $\cos \theta = \frac{4}{5}$ (see diagram)."), "{q7}");
        assert!(q7.contains("the portion of string below"), "{q7}");
        // Q8's "sin θ = 3/5" ends its line and was already read.
        let q8 = body(&pages, &map, 8);
        assert!(q8.contains(r"is $\theta$ where $\sin \theta = \frac{3}{5}$."), "{q8}");

        // CIE P2 Jun 2017 Q7: a body-size dy/dx with "constants" on the next
        // line, 13pt under the bar: that line is no part of the denominator.
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_CIE__June_2017_(v1)_QP_-_P2.pdf") else { return };
        let map = build_layout_map(&pages);
        assert_eq!(map.questions.iter().map(|q| q.number).collect::<Vec<_>>(), (1..=8).collect::<Vec<_>>());
        let q7 = body(&pages, &map, 7);
        assert!(q7.contains(r"(i) Find $\frac{\mathrm{d}y}{\mathrm{d}x}$ and use division to show that $\frac{\mathrm{d}y}{\mathrm{d}x}$ can be written"), "{q7}");
        assert!(q7.contains("constants to be found."), "{q7}");
    }

    #[test]
    fn a_dropped_line_takes_its_raised_glyphs_with_it() {
        // OCR Further Jun 2023 Q7's geometry: a 4/5 set small in a 12 pt
        // line, the line above reaching into the numerator's band. Here that
        // line's word also carries a superscript over the bar ("eli²th"):
        // the 2 goes with its line, never into the numerator.
        let mut idx = 0;
        let mut glyph = |ch: char, x0: f32, w: f32, size: f32, oy: f32| {
            idx += 1;
            Glyph { idx, ch, raw: ch as u32, font: "TimesNewRomanPSMT".into(), italic: false, bold: false, mono: false, size, x0, x1: x0 + w, y0: oy - 0.7 * size, y1: oy, ox: x0, oy, lx0: x0, lx1: x0 + w, angle: 0.0 }
        };
        let glyphs = vec![
            glyph('e', 428.0, 5.0, 12.0, 113.3),
            glyph('l', 433.0, 3.0, 12.0, 113.3),
            glyph('i', 436.0, 3.0, 12.0, 113.3),
            glyph('2', 439.0, 3.0, 8.0, 108.0),
            glyph('t', 442.0, 3.0, 12.0, 113.3),
            glyph('h', 445.0, 6.0, 12.0, 113.3),
            glyph('=', 425.0, 7.0, 12.0, 127.3),
            glyph('4', 438.0, 4.0, 8.2, 121.7),
            glyph('5', 438.0, 4.0, 8.2, 131.2),
            glyph('(', 447.0, 3.0, 12.0, 127.3),
        ];
        let rules = vec![Rule { x0: 435.0, x1: 445.0, y0: 123.5, y1: 123.9 }];
        let lp = layout_page(&PageGlyphs { page: 0, width: 595.0, height: 842.0, glyphs, rules, ..Default::default() });
        let text: Vec<&str> = lp.lines.iter().map(|l| l.text.as_str()).collect();
        assert!(text.iter().any(|t| t.contains(r"= \frac{4}{5}")), "{text:?}");
    }

    #[test]
    fn a_shape_drawn_on_graph_paper_is_cropped_with_the_grid_and_its_axes() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_Edexcel-A-Old__June_2016_QP_-_Paper_1_(F)_Edexcel_(A)_Maths_GCSE.pdf") else { return };
        // Q22 draws shape P on a coordinate grid (x from -8 to 8, y from -9
        // to 9), once for each part, on pages 28 and 29. "Reflect shape P in
        // the line x = −1" needs the grid and its axes, not P alone. The grid
        // is one path spanning x 62.3-515.8, and y 108.8-619.0 on the first
        // page and 105.1-615.4 on the second; the axes reach past it.
        for (index, top, foot) in [(27, 108.8, 619.0), (28, 105.1, 615.35)] {
            let figures = &pages[index].figures;
            assert!(
                figures.iter().any(|r| r[0] < 63.0 && r[2] > 515.0 && r[1] < top && r[3] > foot),
                "page {}: the figure must hold the whole grid: {figures:?}", index + 1
            );
        }
        // The axis numbers are part of the figure, not lines of the card.
        let map = build_layout_map(&pages);
        let q22 = body(&pages, &map, 22);
        assert!(q22.contains(r"(a) Reflect shape $\mathbf{P}$ in the line $x = -1$"), "{q22}");
        assert!(!q22.contains("-8") && !q22.contains('−'), "{q22}");
        assert!(!q22.lines().any(|l| l.trim() == "9"), "{q22}");
    }

    #[test]
    fn a_shape_on_graph_paper_most_of_a_page_keeps_its_figure() {
        // Graph paper a little larger than Jun 2016 Q22's: 30 pt squares over
        // 480 × 660 pt (63% of the page), a shaded parallelogram drawn on it.
        // The sheet is the figure, however much of the page it covers.
        let mut pts = vec![(true, [50.0, 60.0]), (false, [530.0, 60.0]), (false, [530.0, 720.0]), (false, [50.0, 720.0]), (false, [50.0, 60.0])];
        for k in 1..16 {
            let x = 50.0 + 30.0 * k as f32;
            pts.extend([(true, [x, 60.0]), (false, [x, 720.0])]);
        }
        for k in 1..22 {
            let y = 60.0 + 30.0 * k as f32;
            pts.extend([(true, [50.0, y]), (false, [530.0, y])]);
        }
        let sheet = VPath { x0: 50.0, x1: 530.0, y0: 60.0, y1: 720.0, pts, filled: false, stroked: true };
        let shape_pts = vec![(true, [300.0, 300.0]), (false, [360.0, 330.0]), (false, [360.0, 400.0]), (false, [300.0, 370.0]), (false, [300.0, 300.0])];
        let shape = VPath { x0: 300.0, x1: 360.0, y0: 300.0, y1: 400.0, pts: shape_pts, filled: true, stroked: true };
        let pg = PageGlyphs { page: 0, width: 595.0, height: 842.0, paths: vec![sheet, shape], ..Default::default() };
        let regions = figure_regions(&pg, &[], &[]);
        assert!(regions.iter().any(|r| r[0] <= 50.5 && r[2] >= 529.5 && r[1] <= 60.5 && r[3] >= 719.5), "{regions:?}");
    }

    #[test]
    fn display_integral_limits_never_take_neighbouring_prose() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/core pure 1 '21.pdf") else { return };
        let map = build_layout_map(&pages);
        let q2 = body(&pages, &map, 2);
        assert!(q2.contains("(c) Use the integration function on your calculator to evaluate\n"), "{q2}");
        assert!(q2.contains(r"$\int_{\frac{\pi}{6}}^{\frac{\pi}{2}} \left(\frac{1}{x} \cos^{2} \left(\frac{x}{3}\right)\right) \, \mathrm{d}x$"), "{q2}");
        assert!(q2.contains("Give your answer to 5 decimal places."), "{q2}");
    }

    #[test]
    fn cs_options_bit_patterns_arrows_and_labelled_tables_are_source_faithful() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/computer science 2 '22.pdf") else { return };
        let map = build_layout_map(&pages);
        // A letter centred on its two-line option heads the option.
        let q2 = body(&pages, &map, 2);
        assert!(q2.contains("A For a particular communications channel, the bit rate can be higher than the baud rate."), "{q2}");
        assert!(q2.contains("C The bandwidth of a transmission medium is the range of signal frequencies"), "{q2}");
        // The binary point is a drawn dot between the bits.
        let q5 = body(&pages, &map, 5);
        assert!(q5.contains("1  0  1  1  0  0 ● 1  0  1  1"), "{q5}");
        // "Answer" beside its answer boxes is answer space.
        assert!(!q5.lines().any(|l| l.trim() == "Answer"), "{q5}");
        // Code words keep their code span before prose punctuation, and an
        // en dash between numbers is a range, not a minus.
        let q9_table = body(&pages, &map, 9);
        assert!(q9_table.contains("into register `d`."), "{q9_table}");
        assert!(q9_table.contains("are numbered 0–12"), "{q9_table}");
        // A program listing keeps its indentation and its blank lines.
        let q9 = body(&pages, &map, 9);
        assert!(q9.contains("```\n  LDR R0, 120\n  LDR R1, 121\n  MOV R3, #0\nloop:\n"), "{q9}");
        let q12 = body(&pages, &map, 12);
        assert!(q12.contains("temps = [50, 68, 95, 86]\n\nfu a = (a - 32) * 5 / 9\n"), "{q12}");

        let Some(pages) = corpus_pages("papers/used/computer science 2 '23.pdf") else { return };
        let map = build_layout_map(&pages);
        // Word's "-->" arrows are Wingdings glyphs.
        let q5 = body(&pages, &map, 5);
        assert!(q5.contains(r"\text{GET}\rightarrow\text{FETCH}"), "{q5}");
        // Question 6's lead-in opens Question 6, not the end of Question 5.
        assert!(!q5.contains("Question parts 06.1"), "{q5}");
        assert!(body(&pages, &map, 6).starts_with("Question parts 06.1 and 06.2 use"), "{}", body(&pages, &map, 6));
        // Row labels left of a grid are its first column.
        let q7 = body(&pages, &map, 7);
        assert!(q7.contains("| `R1` | `0` | `1` | `0` | `0` | `0` | `1` | `1` | `0` |"), "{q7}");
        assert!(q7.contains("| `15` | `0` | `0` | `0` | `0` | `1` | `1` | `1` | `1` |"), "{q7}");

        let Some(pages) = corpus_pages("papers/used/computer science 2 '24.pdf") else { return };
        let map = build_layout_map(&pages);
        // The examiner's page total in the margin is not option text.
        let q7 = body(&pages, &map, 7);
        assert!(q7.contains("E The protocol operates at the network layer of the TCP/IP stack.") && !q7.contains("stack.\t15") && !q7.ends_with("15"), "{q7}");
    }

    #[test]
    fn word_subscripts_of_several_characters_stay_one_subscript() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Chemistry_GCSE_Past-Papers_AQA__June_2024_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        // Word sets "14" of C6H14 at 7 pt, 0.6 pt below the line, each glyph
        // advancing from the one before; the "1" inks well inside its advance.
        let q1 = body(&pages, &map, 1);
        assert!(q1.contains(r"$\mathrm{C}_6\mathrm{H}_{14}$") && !q1.contains(r"\mathrm{H}14"), "{q1}");
        assert!(q1.contains(r"$(\mathrm{C}_{12}\mathrm{H}_{26})$"), "{q1}");
        for option in [r"$\mathrm{C}_n\mathrm{H}_{2\mathrm{n}-2}$", r"$\mathrm{C}_n\mathrm{H}_{2\mathrm{n}}$", r"$\mathrm{C}_n\mathrm{H}_{2\mathrm{n}+2}$"] {
            assert!(q1.contains(option), "{option}: {q1}");
        }
    }

    #[test]
    fn a_page_number_needs_half_a_line_clear_of_the_text() {
        // Page 25's own number centred at the head of the page: 9 pt above
        // the first line it is the page's number (OCR A); a line touching it
        // makes it text.
        let page = |gap: f32| {
            let mut idx = 0;
            let mut glyph = |ch: char, x0: f32, oy: f32| {
                idx += 1;
                Glyph { idx, ch, raw: ch as u32, font: "ArialMT".into(), italic: false, bold: false, mono: false, size: 11.0, x0, x1: x0 + 6.0, y0: oy - 8.0, y1: oy, ox: x0, oy, lx0: x0, lx1: x0 + 6.0, angle: 0.0 }
            };
            let mut glyphs = vec![glyph('2', 291.6, 54.5), glyph('5', 297.6, 54.5)];
            glyphs.extend("Find the area of the shaded region in the diagram".chars().enumerate().filter(|(_, c)| *c != ' ').map(|(i, c)| glyph(c, 90.0 + 6.0 * i as f32, 54.5 + gap + 8.0)).collect::<Vec<_>>());
            layout_page(&PageGlyphs { page: 24, width: 595.0, height: 842.0, glyphs, ..Default::default() })
        };
        assert!(!page(9.0).lines.iter().any(|l| l.text.trim() == "25"), "{:?}", page(9.0).lines.iter().map(|l| &l.text).collect::<Vec<_>>());
        assert!(page(2.0).lines.iter().any(|l| l.text.trim() == "25"), "{:?}", page(2.0).lines.iter().map(|l| &l.text).collect::<Vec<_>>());
    }

    #[test]
    fn a_decimal_point_inside_a_word_subscript_stays_in_it() {
        // A Word subscript is set at 7 pt, 0.6 pt below the 12 pt line,
        // each character advancing from the one before: "t₀.₅". A run of
        // stops after a word is an answer line's leader instead.
        let mut idx = 0;
        let mut glyph = |ch: char, x0: f32, w: f32, size: f32, oy: f32| {
            idx += 1;
            Glyph { idx, ch, raw: ch as u32, font: "TimesNewRomanPSMT".into(), italic: false, bold: false, mono: false, size, x0, x1: x0 + w, y0: oy - 0.7 * size, y1: oy, ox: x0, oy, lx0: x0, lx1: x0 + w, angle: 0.0 }
        };
        let glyphs = vec![glyph('t', 100.0, 3.3, 12.0, 200.0), glyph('0', 103.3, 3.5, 7.0, 200.6), glyph('.', 106.8, 1.75, 7.0, 200.6), glyph('5', 108.55, 3.5, 7.0, 200.6)];
        let lp = layout_page(&PageGlyphs { page: 0, width: 595.0, height: 842.0, glyphs, ..Default::default() });
        let text: Vec<&str> = lp.lines.iter().map(|l| l.text.as_str()).collect();
        assert!(text.iter().any(|t| t.contains(r"\mathrm{t}_{0.5}")), "{text:?}");
    }

    #[test]
    fn leader_dots_set_small_after_a_word_are_no_subscript() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel A Biology Jun 2021 sets the dots of its answer lines at
        // 6 pt on the baseline, tight after the word ("Answer ………").
        let Some(pages) = corpus_pages("papers/used/Biology_A-level_Past-Papers_Edexcel-A__June_2021_QP_-_Paper_1_Edexcel_(A)_Biology_AS-level.pdf") else { return };
        let map = build_layout_map(&pages);
        for (n, word) in [(7, "Answer"), (8, "shrimps")] {
            let b = body(&pages, &map, n);
            assert!(!b.contains(&format!("{word}}}_")), "Q{n}: {b}");
        }
    }

    #[test]
    fn subscripts_brackets_and_outlined_symbols_follow_the_source() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/physics '21.pdf") else { return };
        let map = build_layout_map(&pages);
        // A reduced k set on E's baseline is its subscript, then raised.
        let q5 = body(&pages, &map, 5);
        assert!(q5.contains(r"$E_k^{1.5}$") && !q5.contains(r"E\mathrm{k}"), "{q5}");
        assert!(body(&pages, &map, 19).contains(r"a distance $r_2$ from O."));
        // ω is drawn as outlines, and read from their shape.
        let q2 = body(&pages, &map, 2);
        assert_eq!((q2.matches(r"\omega").count(), q2.matches(UNKNOWN_GLYPH).count()), (2, 0), "{q2}");

        let Some(pages) = corpus_pages("papers/used/core pure 1 '23.pdf") else { return };
        let map = build_layout_map(&pages);
        // SymbolMT pieces under control codes assemble the matrix brackets.
        let q8 = body(&pages, &map, 8);
        assert!(q8.contains(r"\end{pmatrix}^{-1}") && !q8.contains(UNKNOWN_GLYPH) && !q8.contains('⎝'), "{q8}");
        // Italic prose keeps its short words as words.
        assert!(q8.contains("(There is no need to estimate"), "{q8}");
        // Enlarged parentheses do not set the line's size.
        let q6 = body(&pages, &map, 6);
        assert!(q6.contains(r"$\frac{\mathrm{d}}{\mathrm{d}t} (\arctan \mathrm{e}^{0.4t})$"), "{q6}");
        // "i sin" is two words though set only a thin space apart.
        let q3 = body(&pages, &map, 3);
        assert!(q3.contains(r"+ \mathrm{i} \sin \frac{17\pi}{12}\right)$"), "{q3}");

        let Some(pages) = corpus_pages("papers/used/core pure 1 '21.pdf") else { return };
        let map = build_layout_map(&pages);
        // A short bracket's bottom piece overlapping its extension is one bracket.
        let q9 = body(&pages, &map, 9);
        assert!(q9.contains(r"\frac{1}{2} \left[x\sqrt{x^{2} - 1} + \operatorname{arcosh} x\right] + k"), "{q9}");
    }

    #[test]
    fn legacy_cie_word_breaks_vector_arrows_and_small_print() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/07_legacy_c3_or_c4_qp.pdf") else { return };
        let map = build_layout_map(&pages);
        // Words positioned apart with no space character are still words.
        assert!(body(&pages, &map, 1).contains(r"graph of $y = a + b \sin x$"), "{}", body(&pages, &map, 1));
        // "−−→" typed over OA is the vector's arrow.
        let q8 = body(&pages, &map, 8);
        assert!(q8.contains(r"$\overrightarrow{OA} = ") && q8.contains(r"$\overrightarrow{BA}$"), "{q8}");
        assert!(!q8.lines().any(|l| l.trim().chars().all(|c| matches!(c, '−' | '-' | '\t' | ' '))), "{q8}");
        // Navigation and the publisher's small print are page furniture.
        assert!(!body(&pages, &map, 9).contains("printed on the next page"));
        assert!(!body(&pages, &map, 12).contains("Permission to reproduce"));
        // A sign printed without a bar roots the bracketed group after it.
        let q7 = body(&pages, &map, 7);
        assert!(q7.contains(r"distance $AB$ is $\sqrt{(125)}$ units"), "{q7}");
        // Both rows' conditions start in one column, the first row's gap
        // being narrower; the words keep their spaces in maths mode.
        let q10 = body(&pages, &map, 10);
        assert!(
            q10.contains(r"\begin{cases}3x - 2 & \text{for } -1 \leqslant x \leqslant 1, \\ \frac{4}{5 - x} & \text{for } 1 < x \leqslant 4.\end{cases}"),
            "{q10}"
        );
    }

    #[test]
    fn spacing_and_vector_terms_follow_the_print() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // A generated space spanning glyphs drawn inside it is no gap.
        if let Some(pages) = corpus_pages("papers/used/further mechanics 1 '23.pdf") {
            let map = build_layout_map(&pages);
            assert!(body(&pages, &map, 3).contains(r"$\frac{(4 + 10e)u}{3}$"), "{}", body(&pages, &map, 3));
        }
        // A number set a clear gap before its unit; a bold vector before a
        // full stop or comma.
        if let Some(pages) = corpus_pages("papers/used/further mechanics 1 '22.pdf") {
            let map = build_layout_map(&pages);
            let q2 = body(&pages, &map, 2);
            assert!(q2.contains("constant force of magnitude 200 N."), "{q2}");
            let q8 = body(&pages, &map, 8);
            assert!(q8.contains(r"in terms of $\mathbf{i}$ and $\mathbf{j}$, the velocity"), "{q8}");
        }
        // An operator binds its operand; an upright i after maths is the
        // imaginary unit.
        if let Some(pages) = corpus_pages("papers/used/core pure 1 '23.pdf") {
            let map = build_layout_map(&pages);
            assert!(body(&pages, &map, 3).contains(r"$z_1 = -4 + 4\mathrm{i}$"), "{}", body(&pages, &map, 3));
        }
        // The typed space under an italic f's swash is a word space.
        if let Some(pages) = corpus_pages("papers/used/03_aqa_physics_p1_qp.pdf") {
            let map = build_layout_map(&pages);
            assert!(body(&pages, &map, 19).contains("on a string is $f$."), "{}", body(&pages, &map, 19));
        }
    }

    #[test]
    fn axis_titles_beyond_the_tick_values_are_in_the_figure_crop() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Nov 2024 QP.pdf") else { return };
        // Q22's velocity-time graph: "Velocity (m/s)" left of the speed
        // values and "Time (s)" under the time values.
        let lp = &pages[19];
        assert_eq!(lp.figures.len(), 1, "{:?}", lp.figures);
        let crop = figure_crop_rect(lp, lp.figures[0]);
        let title = |t: &str| lp.furniture.iter().find(|l| l.text == t).unwrap_or_else(|| panic!("{t} not found"));
        for t in ["Velocity (m/s)", "Time (s)"] {
            let l = title(t);
            assert!(l.x0 >= crop[0] && l.x1 <= crop[2] && l.y0 >= crop[1] && l.y1 <= crop[3], "{t} {:?} outside {crop:?}", [l.x0, l.y0, l.x1, l.y1]);
        }
    }

    #[test]
    fn a_question_closing_on_its_own_reference_table_ends_there() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/computer science 2 '23.pdf") else { return };
        let map = build_layout_map(&pages);
        // Table 3 "is included so that you can answer question parts 07.1,
        // 07.2 and 07.3" after 07.3's marks; its last line ends unpunctuated.
        let q7 = map.questions.iter().find(|q| q.number == 7).unwrap();
        let b7 = question_body(&pages, q7);
        assert!(b7.ends_with_reference && b7.text.trim_end().ends_with("are numbered 0–12"), "{}", b7.text);
        // A question without such material does not.
        let q8 = map.questions.iter().find(|q| q.number == 8).unwrap();
        assert!(!question_body(&pages, q8).ends_with_reference);
    }

    #[test]
    fn page_qr_codes_are_furniture_not_figures() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/aea2024.pdf") else { return };
        // Each question's first page carries a QR code (an image inside
        // nested forms) at the top right, a point or two from the others.
        let qr = |lp: &LayoutPage| lp.furniture_images.iter().copied().find(|r| r[0] > 480.0 && r[3] < 100.0 && (r[2] - r[0] - 50.0).abs() < 5.0);
        for p in [1usize, 3, 5, 9, 13, 19, 25] {
            assert!(qr(&pages[p]).is_some(), "page {} QR: {:?}", p + 1, pages[p].furniture_images);
        }
        // Figure 1 is the only figure on its page; Figure 4's region does not
        // grow to the code above its right end.
        assert_eq!(pages[3].figures.len(), 1, "{:?}", pages[3].figures);
        assert!(pages[25].figures.iter().all(|r| r[1] > 70.0), "{:?}", pages[25].figures);
    }

    #[test]
    fn big_operators_stay_in_the_sentence_they_are_printed_in() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/01_edexcel_maths_p1_qp.pdf") else { return };
        let map = build_layout_map(&pages);
        // The enlarged Σ (with "lim" over "δx→0" before it) is set inside
        // the heading line of Q4, not on a line of its own above it.
        let q4 = body(&pages, &map, 4);
        assert!(q4.contains(r"(a) Express $\lim_{\delta x\rightarrow0}\sum_{x = 2.1}^{6.3} \frac{2}{x} \delta x$ as an integral."), "{q4}");
        let q3 = body(&pages, &map, 3);
        assert!(!q3.contains(r"\sum"), "Q4's formula leaked into Q3: {q3}");
        // The differential is set apart from its integrand.
        let q12 = body(&pages, &map, 12);
        assert!(q12.contains(r"x^{3} \ln x \, \mathrm{d}x = a\mathrm{e}^{8} + b$"), "{q12}");
    }

    #[test]
    fn formula_pictures_stay_where_they_are_printed() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/naikermaths_paper_m16_pure.pdf") else { return };
        let map = build_layout_map(&pages);
        let q3 = body(&pages, &map, 3);
        assert!(q3.contains(&format!("(a) Find {}, writing your answer", FIGURE_PLACEHOLDER)), "{q3}");
        let q5 = body(&pages, &map, 5);
        assert!(q5.contains(&format!("The point $P$ with coordinates {} lies on $C$.", FIGURE_PLACEHOLDER)), "{q5}");
    }

    #[test]
    fn sheared_greek_and_stroked_bars_are_source_text() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/madas_paper_2_t.pdf") else { return };
        let map = build_layout_map(&pages);
        let q3 = body(&pages, &map, 3);
        // α is drawn with a slant matrix (reported as an 18.9° "angle").
        assert!(q3.contains(r"has a solution $\alpha$, which is numerically small."), "{q3}");
        // |x| is two vector strokes around the x.
        assert!(q3.contains("|x|"), "{q3}");
        // The running banner is page furniture.
        assert!(!q3.contains("Created by T. Madas"), "{q3}");
    }

    #[test]
    fn to_unicode_maps_parse_chars_ranges_and_packed_strings() {
        let cmap = b"2 beginbfchar\n<0003><0020>\n<0044> <0061>\nendbfchar\n1 beginbfrange\n<0010> <0012> <0041>\n<0020> <0021> [<00E9> <D835DC00>]\nendbfrange\n1 beginbfchar <0050> <D800> endbfchar";
        let e = to_unicode_entries(cmap);
        for pair in [(0x03, 0x20), (0x44, 0x61), (0x10, 0x41), (0x11, 0x42), (0x12, 0x43), (0x20, 0xE9), (0x21, 0x1D400)] {
            assert!(e.contains(&pair), "{pair:x?} in {e:x?}");
        }
        // A lone high surrogate is no character.
        assert!(!e.iter().any(|(c, _)| *c == 0x50), "{e:x?}");
    }

    #[test]
    fn glyph_ids_resolve_only_on_the_source_evidence() {
        // Times New Roman's glyph 237 at its own advance is the minus; a
        // wrong advance, or none stated, does not establish it.
        assert_eq!(original_glyph("TimesNewRomanPSMT", 237, 564.0), Some('−'));
        assert_eq!(original_glyph("TimesNewRomanPS-ItalicMT", 237, 564.0), None);
        assert_eq!(original_glyph("TimesNewRomanPSMT", 17, 300.0), None);
        assert_eq!(original_glyph("TimesNewRomanPSMT", 9999, 500.0), None);
        assert_eq!(original_glyph("ArialMT", 20, 556.0), None);
        // Euclid Math Two's ⩽ and ⩾ at their own advance; no other id.
        assert_eq!(original_glyph("EuclidMathTwo", 45, 778.0), Some('⩽'));
        assert_eq!(original_glyph("EuclidMathTwo", 46, 600.0), None);
        assert_eq!(original_glyph("EuclidMathTwo", 47, 778.0), None);
        // Monotype Symbol's glyph order is its encoding's from id 3 to 191:
        // ≠ at 549; nothing before the space or after the last code.
        assert_eq!(original_glyph("SymbolMT", 122, 549.0), Some('≠'));
        assert_eq!(original_glyph("SymbolMT", 122, 600.0), None);
        assert_eq!(original_glyph("SymbolMT", 1, 549.0), None);
        assert_eq!(original_glyph("SymbolMT", 192, 549.0), None);
        // Glyphs named by id: Times New Roman's g153 is ∑ at 713, and Euclid
        // Math Two's g45 is ⩽ at 778; no other advance establishes them.
        assert_eq!(glyph_name_to_char("g153", "TimesNewRomanPSMT", 713.0), Some('∑'));
        assert_eq!(glyph_name_to_char("g153", "TimesNewRomanPSMT", 500.0), None);
        assert_eq!(glyph_name_to_char("g45", "EuclidMathTwo", 778.0), Some('⩽'));
        assert_eq!(glyph_name_to_char("g45", "EuclidMathTwo", 600.0), None);
        assert_eq!(glyph_name_to_char("g45", "ArialMT", 778.0), None);
        // A name that says what it draws needs no advance.
        assert_eq!(glyph_name_to_char("greaterthanorequalangled", "EuclidMathTwo", 778.0), Some('⩾'));
        // On a page: an id another font of the family could also give ("a",
        // a simple font's code) is not established either.
        let font = "TimesNewRomanPSMT";
        let mut cat = PageFontCatalog::default();
        cat.unnamed_glyph_ids.insert(font.into(), [(237, Some(564.0)), (17, Some(300.0)), (25, None), (0x61, Some(444.0))].into_iter().collect());
        cat.producible.insert(font.into(), [(0x61, vec![444.0])].into_iter().collect());
        let glyph = |raw: u32| Glyph { idx: 0, ch: resolve_identity(raw, font), raw, font: font.into(), italic: false, bold: false, mono: false, size: 7.0, x0: 0.0, x1: 1.0, y0: 0.0, y1: 1.0, ox: 0.0, oy: 1.0, lx0: 0.0, lx1: 1.0, angle: 0.0 };
        let mut g = vec![glyph(237), glyph(17), glyph(25), glyph(0x61), glyph(0x62)];
        resolve_glyph_ids(&mut g, &cat);
        let u = UNKNOWN_GLYPH;
        assert_eq!(g.iter().map(|g| g.ch).collect::<String>(), format!("−{u}{u}{u}b"));
        // The advance a glyph is set with tells the two apart when it fits
        // one only: TNR glyph 97 ("~", 541) against a simple font's "a" (444).
        cat.unnamed_glyph_ids.get_mut(font).unwrap().insert(0x61, Some(541.0));
        let set_at = |advance: f32| Glyph { lx1: advance * 7.0 / 1000.0, ..glyph(0x61) };
        let mut g = vec![set_at(541.0), set_at(444.0), set_at(700.0)];
        resolve_glyph_ids(&mut g, &cat);
        assert_eq!(g.iter().map(|g| g.ch).collect::<String>(), format!("~a{u}"));
    }

    #[test]
    fn glyphs_set_at_the_tab_and_line_feed_codes_are_read() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel S1 Jun 2012's Times New Roman subset numbers its glyphs in
        // order of use, so "2" and "4" sit at codes 9 and 10, which the text
        // layer reports as a tab and a line feed. Q2 prints
        // "Σx = 477  Sxx = 5606.25  Σy = 480  Syy = 4244  Σxy = 23 070".
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_S1_Papers-Edexcel__June_2012_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q2 = body(&pages, &map, 2);
        assert!(q2.contains("5606.25") && q2.contains("4244"), "{q2}");
    }

    #[test]
    fn symbol_font_codes_not_established_stay_unknown() {
        assert_eq!(resolve_identity(0x27, "MMBinary"), '÷');
        assert_eq!(resolve_identity(0x26, "MMBinary"), UNKNOWN_GLYPH);
        assert_eq!(resolve_identity(0x41, "MMaScript-Regular"), UNKNOWN_GLYPH);
        assert_eq!(resolve_identity(0x41, "MMTimesRoman"), 'A');
        assert_eq!(resolve_identity(0xBC, "AdvP4C4E74"), '=');
        assert_eq!(resolve_identity(0xBC, "AdvP4C4E99"), UNKNOWN_GLYPH);
        assert_eq!(resolve_identity(0x70, "AdvPi10"), UNKNOWN_GLYPH);
        assert_eq!(resolve_identity(0x61, "AdvPS2B42"), 'a');
        assert_eq!(resolve_identity(0x48, "MMRelation"), '⩾');
        assert_eq!(resolve_identity(0x49, "MMRelation"), UNKNOWN_GLYPH);
        assert_eq!(resolve_identity(0x6D, "MMGreekItalic"), 'λ');
        assert_eq!(resolve_identity(0x64, "MMGreekItalic"), UNKNOWN_GLYPH);
    }

    #[test]
    fn symbol_fonts_read_as_the_symbols_they_draw() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // MathMagic (OCR): "÷" is "'", "×" is "#", "<" is "1" in the text layer.
        if let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_OCR__June_2024_QP.pdf") {
            let map = build_layout_map(&pages);
            assert!(body(&pages, &map, 2).contains("(b) $-42 \\div 6$"), "{}", body(&pages, &map, 2));
            assert!(body(&pages, &map, 8).contains("symbols $<, >$ or $=$"), "{}", body(&pages, &map, 8));
            assert!(body(&pages, &map, 10).contains("(b) $5a \\times 6b$"), "{}", body(&pages, &map, 10));
        }
        // MathMagic sized parentheses around a column vector, and its π (CIE).
        if let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_CIE__November_2022_(v1)_QP.pdf") {
            let map = build_layout_map(&pages);
            assert!(body(&pages, &map, 2).contains("by the vector $\\begin{pmatrix}-7 \\\\ 1\\end{pmatrix}$."), "{}", body(&pages, &map, 2));
            assert!(pages[0].lines.iter().chain(pages[0].furniture.iter()).any(|l| l.text.contains("For $\\pi$, use either")));
        }
        if let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_OCR-MEI__June_2025_QP.pdf") {
            let map = build_layout_map(&pages);
            assert!(body(&pages, &map, 6).contains("the interval $0^{\\circ} < x < 360^{\\circ}$."), "{}", body(&pages, &map, 6));
        }
        // Advent 3B2 (AQA): "¼" is "=", "þ" is "+", "X" is a hanging Σ set
        // inside the sentence.
        if let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_AQA__June_2019_QP.pdf") {
            let map = build_layout_map(&pages);
            let q8 = body(&pages, &map, 8);
            assert!(q8.contains(r"$\mathrm{P}(n) = \sum_{k=0}^{n} k^{3} - \sum_{k=0}^{n-1} k^{3}$ where"), "{q8}");
            assert!(q8.contains(r"$\mathrm{P}(n) = 1.25 \times 10^{8}$"), "{q8}");
            assert!(!body(&pages, &map, 7).contains(r"\sum"), "{}", body(&pages, &map, 7));
        }
        // Euclid Extra (Edexcel chemistry): equilibrium arrows, standard state.
        if let Some(pages) = corpus_pages("papers/used/Chemistry_A-level_Past-Papers_Edexcel__June_2022_QP_-_Paper_1_Edexcel_Chemistry_A-level.pdf") {
            let map = build_layout_map(&pages);
            let q3 = body(&pages, &map, 3);
            assert!(q3.contains(concat!(r"2\mathrm{e}^{-} \rightleftharpoons 2\text{Br}^{-}(\text{aq})$", "\t", r"$E^{\ominus} = +1.09$ V")), "{q3}");
        }
        // Times New Roman glyph ids the text layer reports as characters
        // ("í" for the minus), and the sun sign drawn as a ring and a dot.
        if let Some(pages) = corpus_pages("papers/used/edexcel '18 edexcel.pdf") {
            let map = build_layout_map(&pages);
            let q19 = body(&pages, &map, 19);
            assert!(q19.contains(r"$3.25 \times 10^{-11} \mathrm{W} \mathrm{m}^{-2}$"), "{q19}");
            assert!(q19.contains(r"The luminosity of the Sun is $L_{\odot}$."), "{q19}");
        }
        // Wingdings' tick.
        if let Some(pages) = corpus_pages("papers/used/Biology_GCSE_Past-Papers_AQA__June_2022_QP.pdf") {
            let map = build_layout_map(&pages);
            assert!(body(&pages, &map, 1).contains("Tick (✓) one box."), "{}", body(&pages, &map, 1));
        }
        // Every glyph of the paper identified, and each symbol in its question.
        let read_as_printed = |file: &str, printed: &[(u32, &str)]| {
            let Some(pages) = corpus_pages(file) else { return };
            let map = build_layout_map(&pages);
            for q in &map.questions {
                let b = question_body(&pages, q).text;
                assert!(!b.contains(UNKNOWN_GLYPH), "{file} Q{}: {b}", q.number);
            }
            for &(n, p) in printed {
                assert!(body(&pages, &map, n).contains(p), "{file} Q{n} lacks {p}: {}", body(&pages, &map, n));
            }
        };
        // MathMagic MMRelation and MMGreekItalic (OCR).
        read_as_printed("papers/used/Maths_A-level_Papers_OCR-Further__Nov_2021_QP.pdf", &[
            (3, r"$\alpha, \beta$ and $\gamma"),
            (5, r"\sin^{5}\theta \equiv A \sin \theta"),
            (10, r"\geqslant 0.49"),
            (11, r"+ \lambda\frac"),
        ]);
        // Euclid Math Two as a TrueType subset, glyph ids 45 and 46 (Edexcel).
        read_as_printed("papers/used/Maths_A-level_C4_Papers-Edexcel__January_2006_QP.pdf", &[(7, r"t \geqslant 0"), (8, r"0 \leqslant t \leqslant 2\pi")]);
        // Euclid Math Two as CFF ("lessthanorequalangled"), and Monotype
        // Symbol as a TrueType subset, glyph ids 122, 123 and 151.
        read_as_printed("papers/used/Maths_A-level_FP2_Papers-Edexcel__June_2014_(R)_QP.pdf", &[
            (4, r"0 \leqslant \theta \leqslant"),
            (6, r"z \neq \mathrm{i}"),
            (7, r"\sin 5\theta \equiv 16 \sin^{5} \theta"),
            (7, r"a\sqrt{2} + b"),
        ]);
        // Times New Roman converted to CFF, its glyphs named by id ("g153").
        read_as_printed("papers/used/Maths_A-level_S1_Papers-Edexcel__June_2012_QP.pdf", &[(2, r"\sum x = 477"), (3, r"\sum p^{2} = 1967")]);
    }

    #[test]
    fn scanned_pages_are_read_by_local_ocr_and_never_clean() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let rel = "papers/used/Maths_A-level_M3_Papers-Edexcel__June_2004_QP.pdf";
        let Some(pages) = corpus_pages(rel) else { return };
        if !crate::ocr::available() {
            // Reported, never guessed.
            assert!(pages.iter().all(|p| p.scan_unread && p.lines.is_empty()));
            return;
        }
        assert!(pages.iter().all(|p| p.ocr));
        let map = build_layout_map(&pages);
        // Engines differ by machine: on failure, the short lines this one
        // read, question numbers among them (never the paper's text, which
        // a public CI log would publish).
        let short = || pages.iter().flat_map(|p| p.lines.iter().chain(&p.furniture).filter(|l| l.text.chars().count() <= 4).map(move |l| {
            format!("p{} {:.0},{:.0}{} {}", p.page, l.x0, l.y0, if l.furniture.is_some() { " furniture" } else { "" }, l.text)
        })).collect::<Vec<_>>().join("\n");
        assert_eq!(map.questions.iter().map(|q| q.number).collect::<Vec<_>>(), (1..=7).collect::<Vec<_>>(), "short lines read by OCR:\n{}", short());
        let q1 = question_body(&pages, &map.questions[0]);
        assert!(q1.ocr && q1.text.contains("circular flywheel"), "{}", q1.text);
        // The text layer the import is classified by comes from OCR too.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(rel);
        let inputs = crate::pdf_render::render_pdf_pages(&path).unwrap();
        assert!(inputs.iter().all(|p| !p.text.trim().is_empty()));
    }

    #[test]
    fn headings_marked_for_extended_response_open_questions() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Economics_A-level_Past-Papers_OCR__June_2024_QP_-_Paper_1_OCR_Economics_A-level.pdf") else { return };
        let map = build_layout_map(&pages);
        // OCR's "2*" marks a question whose quality of extended response
        // is assessed; Section A's question 1 has parts (a)-(e) only.
        assert_eq!(map.questions.iter().map(|q| q.number).collect::<Vec<_>>(), vec![1, 2, 3, 4, 5]);
        let q1 = body(&pages, &map, 1);
        assert!(q1.contains("(e)* Evaluate") && !q1.contains("dog walkers"), "{q1}");
        assert!(body(&pages, &map, 2).starts_with("2* There are more than 10 million dogs"), "{}", body(&pages, &map, 2));
        // Section navigation, the "OR" between alternatives, the box for the
        // chosen question's number and the footer under the answer lines
        // belong to no question.
        for n in [1, 2, 3] {
            let b = body(&pages, &map, n);
            for furniture in ["starts on the next page", "\nOR", "Question No.", "© OCR"] {
                assert!(!b.contains(furniture), "Q{n} has {furniture:?}: {b}");
            }
        }
    }

    #[test]
    fn an_axis_title_printed_upright_along_the_axis_is_in_the_figure_crop() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/edexcel '18 edexcel.pdf") else { return };
        // Q19's H-R diagram: "Luminosity / L☉" runs up the y-axis, left of
        // the tick values; the page's margin strip stays out.
        let lp = &pages[24];
        let r = lp.figures.iter().copied().find(|r| r[0] > 170.0 && r[0] < 180.0).expect("H-R diagram region");
        let crop = figure_crop_rect(lp, r);
        assert!(crop[0] <= 127.0 && crop[0] > 30.0, "{crop:?}");
    }

    #[test]
    fn a_limit_printed_as_several_glyphs_stays_one_limit() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel Further Jun 2025 Q1: the upper limit "2.5" of both
        // integrals is three glyphs, and its "5" starts beyond the space
        // beside the sign where a limit begins.
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_Edexcel-Further__June_2025_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q1 = body(&pages, &map, 1);
        assert_eq!(q1.matches(r"\int_{1.5}^{2.5}").count(), 2, "{q1}");
    }

    #[test]
    fn a_limit_letter_in_a_font_set_larger_than_the_text_stays_in_the_limit() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // AQA Further Jun 2025 Q8(c): the lower limit "r = c" sets its "c"
        // at 9.6 pt, the script size of the italic maths font, which this
        // paper sets at 12 pt beside 11 pt text.
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_AQA-Further__June_2025_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q8 = body(&pages, &map, 8);
        assert!(q8.contains(r"\sum_{r=c}^{2c}"), "{q8}");
        assert!(q8.contains(r"\sum_{r=1}^{n}"), "{q8}");
    }

    #[test]
    fn a_minus_drawn_in_a_maths_font_after_an_option_letter_is_maths() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // AQA Physics 2018 Q17 and Q22: options A and B open with a minus
        // sign set in Cambria Math (the text layer calls it an en dash),
        // after the option letter.
        let Some(pages) = corpus_pages("papers/used/physics '18.pdf") else { return };
        let map = build_layout_map(&pages);
        let q17 = body(&pages, &map, 17);
        assert!(q17.contains("A $-6.76 \\times 10^{14}$ J") && q17.contains("B $-3.38 \\times 10^{14}$ J"), "{q17}");
        assert!(q17.contains("C $3.38 \\times 10^{14}$ J"), "{q17}");
        let q22 = body(&pages, &map, 22);
        assert!(q22.contains("A $-\\frac{7Q}{4}$"), "{q22}");
    }

    #[test]
    fn a_dotted_answer_line_under_a_short_label_is_answer_space() {
        // Lines printed in the fixtures below and in calibration fixtures
        // (Edexcel Chemistry Jun 2022, OCR A Physics Jun 2017).
        for space in [
            "Total resistance $=$......................................................",
            "Distance $=$...................................................... m",
            "C–H bond enthalpy $=$........................................... kJ $\\text{mol}^{-1}$",
            "Resistance $= ..................................................... \\text{Ω}$",
            "Explanation ......................................................................................................",
            "Mistake 1: ..........................................................................................................",
            "Green solution ......................................................................................",
            "$R_f =$...................",
            "........................................ kilometres per hour",
            // CIE Nov 2016 (v1) Q5: the currency is printed before the blank.
            "Bills $= \\$$ ................................................",
            "Colour in region E ......................................................................",
            "work done $=$....................................................... J",
            "$K_w$ at $45 ^{\\circ}\\mathrm{C} =$..............................................................",
        ] {
            assert_eq!(dotted_answer_prompt(space), Some(None), "{space}");
        }
        assert_eq!(dotted_answer_prompt("Energy $=$ ........................................ J [2]"), Some(Some("[2]".to_string())));
        for question in [
            "An atom has a ...................................... charged nucleus surrounded by .................................",
            "The nucleus contains protons and ....................................... .",
            "The nucleus contains protons and .......................................",
            "........ $\\text{AgNO}_3 + ........ \\text{PH}_3$",
            "Name the gas .............................................. [1]",
            "Explain why the reading falls. ...................................................",
            // OCR J560 Jun 24 Q13: the terms of a sequence beside its blank.
            "1\t3\t6\t10\t...............\t[1]",
            // Maths beside the blank, commands, a cloze, a nuclide to complete.
            "$\\sqrt{x} =$ ........................................ [1]",
            "Work out 3.5 $\\times$ 4 $=$ ........................................",
            "Calculate 15% of 80 $=$ ........................................",
            "The process is called ........................................",
            "Energy is transferred ........................................",
            "${}^{.....}_{.....}\\mathrm{K}$",
        ] {
            assert_eq!(dotted_answer_prompt(question), None, "{question}");
        }
    }

    #[test]
    fn dotted_answer_lines_leave_the_card_and_cloze_blanks_stay() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel Physics AS Jun 2022 P1: "Total resistance = ……" closes Q9,
        // "Light intensity = …… lux" closes Q11 after its allocation.
        if let Some(pages) = corpus_pages("papers/used/Physics_A-level_Past-Papers_Edexcel__June_2022_QP_-_Paper_1_Edexcel_Physics_AS-level.pdf") {
            let map = build_layout_map(&pages);
            let q9 = body(&pages, &map, 9);
            assert!(q9.ends_with("Calculate the total resistance of the resistors in the circuit."), "{q9}");
            let q11 = body(&pages, &map, 11);
            assert!(q11.ends_with("(3)") && !q11.contains("Light intensity $=$"), "{q11}");
        }
        // OCR A Chemistry Jun 2024: labelled lines go, the blanks of an
        // equation to balance stay.
        if let Some(pages) = corpus_pages("papers/used/Chemistry_A-level_Past-Papers_OCR-A__June_2024_QP.pdf") {
            let map = build_layout_map(&pages);
            let all: String = map.questions.iter().map(|q| question_body(&pages, q).text).collect::<Vec<_>>().join("\n");
            assert!(!all.contains("bond enthalpy $=$....") && !all.contains("Explanation ...."), "{all}");
            assert!(all.contains("........ $\\text{AgNO}_3"), "{all}");
        }
        // OCR A Physics GCSE Nov 2020: the cloze sentences stay.
        if let Some(pages) = corpus_pages("papers/used/Physics_GCSE_Past-Papers_OCR-A__November_2020_QP_-_Paper_1_OCR_(A)_Physics_GCSE.pdf") {
            let map = build_layout_map(&pages);
            let q16 = body(&pages, &map, 16);
            assert!(q16.contains("charged nucleus surrounded by") && q16.contains("The nucleus contains protons and"), "{q16}");
            assert!(!q16.contains("Density $=$...."), "{q16}");
        }
        // CIE Nov 2016 (v1) Q5: "Bills = $ ……", "Leisure = $ ……" and
        // "Other = $ …… [3]" go; their allocation stays.
        if let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_CIE__November_2016_(v1)_QP.pdf") {
            let map = build_layout_map(&pages);
            let q5 = body(&pages, &map, 5);
            assert!(q5.contains("Work out how much she spends on each.\n[3]\n(c)"), "{q5}");
        }
    }

    #[test]
    fn a_heading_starred_for_extended_response_opens_its_question() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel Physics AS Jun 2022 P1 prints Q14 as "*14": the star marks
        // a question assessing extended response.
        let Some(pages) = corpus_pages("papers/used/Physics_A-level_Past-Papers_Edexcel__June_2022_QP_-_Paper_1_Edexcel_Physics_AS-level.pdf") else { return };
        let map = build_layout_map(&pages);
        assert!(!body(&pages, &map, 13).contains("skateboard"), "{}", body(&pages, &map, 13));
        assert!(body(&pages, &map, 14).starts_with("*14 A student is travelling forwards"), "{}", body(&pages, &map, 14));
    }

    #[test]
    fn a_page_number_printed_below_the_header_zone_is_page_furniture() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // WJEC Further Unit 2 Jun 2024 prints each page's own number centred
        // 72 pt from the top, below the running-header zone; Q1 runs to the
        // foot of page 4, so pages 5 and 6 opened with "5" and "6".
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_WJEC-Further__June_2024_QP_-_Unit_2_WJEC_Further_Maths_AS-level.pdf") else { return };
        let map = build_layout_map(&pages);
        let q1 = body(&pages, &map, 1);
        assert!(q1.ends_with("the distribution used in part (c).\t[2]"), "{q1}");
        let q5 = body(&pages, &map, 5);
        assert!(!q5.contains("\n19\n") && !q5.ends_with("20"), "{q5}");
    }

    #[test]
    fn a_page_number_set_close_above_the_first_line_is_page_furniture() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // OCR A sets each page's own number centred at the head of the page,
        // 9 pt above the first line, whose exponent rises towards it
        // (Chemistry Jun 2022 page 25 over "(ii) 10 cm³ of dilute sulfuric
        // acid"; Physics Jun 2019 page 18, the end of Q18, over "19 (a) A car
        // is travelling … at 18 m s⁻¹").
        for (file, n, page) in [
            ("papers/used/Chemistry_A-level_Past-Papers_OCR-A__June_2022_QP.pdf", 21, "25"),
            ("papers/used/Physics_A-level_Past-Papers_OCR-A__June_2019_QP.pdf", 18, "18"),
        ] {
            let Some(pages) = corpus_pages(file) else { continue };
            let map = build_layout_map(&pages);
            let b = body(&pages, &map, n);
            assert!(!b.lines().any(|l| l.trim() == page), "{file} Q{n}: {b}");
        }
    }

    #[test]
    fn a_decimal_point_printed_raised_stays_in_its_number() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // WJEC Further Unit 2 Jun 2024 sets its decimal point as a full stop
        // raised 3 pt above the digits' baseline ("2·5").
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_WJEC-Further__June_2024_QP_-_Unit_2_WJEC_Further_Maths_AS-level.pdf") else { return };
        let map = build_layout_map(&pages);
        let q1 = body(&pages, &map, 1);
        assert!(q1.contains("Dave catches 4.3 fish per") && q1.contains("Llinos catches 3.8 fish per day"), "{q1}");
        let q3 = body(&pages, &map, 3);
        assert!(q3.contains("Poisson distribution with mean 2.5 is"), "{q3}");
        // The point's digits are those of its row, not a digit of another
        // line at the same x (WJEC Maths Unit 1 Jun 2023 Q14).
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_WJEC__June_2023_QP_-_Unit_1_WJEC_Maths_AS-level.pdf") else { return };
        let map = build_layout_map(&pages);
        let q14 = body(&pages, &map, 14);
        assert!(q14.contains("dropped to 1.25 units") && q14.contains("drug is 0.6 units"), "{q14}");
    }

    #[test]
    fn a_body_closed_by_its_printed_total_ends_there() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel GCSE Jun 2022: "Write down two factors of 12" has no full
        // stop; "(Total for Question 3 is 1 mark)" follows it (Q21 likewise).
        let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_Edexcel__June_2022_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        for n in [2, 3, 21] {
            let q = map.questions.iter().find(|q| q.number == n).unwrap();
            assert!(question_body(&pages, q).ends_at_footer, "Q{n}");
        }
    }

    #[test]
    fn printed_instructions_and_section_totals_are_page_furniture() {
        // Lines the papers print around their questions.
        for line in [
            "TOTAL FOR SECTION A $= \\mathbf{2}\\mathbf{0}$ MARKS",
            "TOTAL FOR SECTION $\\mathbf{B} = \\mathbf{2}\\mathbf{0}$ MARKS",
            "TOTAL FOR SECTION $\\mathbf{B}$ IS 50 MARKS",
            "TOTAL FOR STATISTICS IS 50 MARKS",
            "Turn over for the next section",
            "© OCR 2018",
            "© WJEC CBAC Ltd. (2300U10-1)",
            "© WJEC CBAC Ltd. (B500U20-1) Turn over.",
            "Source: News reports, 2019",
            "Your answer",
            "Start your answer here",
            "Save your work for Question 1 as a word processed document named Answers.",
            "Save your work for Question 2 in the word processed document named Answers.",
            "Extra space is available on the next page if needed",
            "QUESTION 20 IS THE",
            "LAST QUESTION IN SECTION A",
        ] {
            assert!(NAVIGATION_RE.is_match(&plain_line(line)), "{line}");
        }
        for line in [
            "Your answer should refer to the data in Figure 2.",
            "The total for section A of the survey is 58.",
            "Source: Table 1 shows the results.",
            "Turn over the card and record its colour.",
            "Question 20 is the hardest on the paper.",
            "your answer",
        ] {
            assert!(!NAVIGATION_RE.is_match(&plain_line(line)), "{line}");
        }
        assert!(HEADER_FOOTER_RE.is_match("Typesetter code"));
    }

    #[test]
    fn section_totals_and_typesetter_codes_leave_the_question() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel A Economics Jun 2018: Q5 is followed by "TOTAL FOR SECTION
        // A = 20 MARKS" after its own total.
        if let Some(pages) = corpus_pages("papers/used/Economics_A-level_Past-Papers_Edexcel-A__June_2018_QP_-_Paper_2_Edexcel_(A)_Economics_AS-level.pdf") {
            let map = build_layout_map(&pages);
            let q5 = map.questions.iter().find(|q| q.number == 5).unwrap();
            let b = question_body(&pages, q5);
            assert!(!b.text.contains("TOTAL FOR SECTION") && b.ends_at_footer, "{}", b.text);
        }
        // AQA Chemistry Jun 2017 prints "Typesetter code" at the foot of a page.
        if let Some(pages) = corpus_pages("papers/used/Chemistry_A-level_Past-Papers_AQA__June_2017_QP.pdf") {
            let map = build_layout_map(&pages);
            let all: String = map.questions.iter().map(|q| question_body(&pages, q).text).collect::<Vec<_>>().join("\n");
            assert!(!all.contains("Typesetter code"), "{all}");
        }
    }

    #[test]
    fn a_closing_end_and_a_question_label_leave_the_question() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel S1 Nov 2003 closes with "END", centred under Q6.
        if let Some(pages) = corpus_pages("papers/used/Maths_A-level_S1_Papers-Edexcel__November_2003_QP.pdf") {
            let map = build_layout_map(&pages);
            assert!(body(&pages, &map, 6).ends_with("sales from the website.\n(2)"), "{}", body(&pages, &map, 6));
        }
        // Edexcel C4 Jan 2011 labels the foot of Q7 "Q7" beside its total.
        if let Some(pages) = corpus_pages("papers/used/Maths_A-level_C4_Papers-Edexcel__January_2011_QP.pdf") {
            let map = build_layout_map(&pages);
            let q7 = body(&pages, &map, 7);
            assert!(q7.ends_with("value of $I$.\n(8)"), "{q7}");
        }
    }

    #[test]
    fn options_beside_tick_boxes_fix_the_end_of_their_question() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // AQA Chemistry GCSE Jun 2022 Q3 ends on "Tick (✓) one box." over four
        // options, each with an empty box drawn to its right; they stay as
        // printed.
        let question = |pages: &[LayoutPage], map: &LayoutMap, n: u32| question_body(pages, map.questions.iter().find(|q| q.number == n).unwrap());
        if let Some(pages) = corpus_pages("papers/used/Chemistry_GCSE_Past-Papers_AQA__June_2022_QP.pdf") {
            let map = build_layout_map(&pages);
            let q3 = question(&pages, &map, 3);
            assert!(q3.text.ends_with("Tick (✓) one box.\nBurette\nPipette\nSyringe\nTube") && q3.ends_on_tick_options, "{}", q3.text);
        }
        // AQA Biology GCSE Jun 2022 Q1 ends on such a list; a row of choices
        // across the page ("25%  50%  75%  100%") is no column of options.
        if let Some(pages) = corpus_pages("papers/used/Biology_GCSE_Past-Papers_AQA__June_2022_QP.pdf") {
            let map = build_layout_map(&pages);
            let q1 = question(&pages, &map, 1);
            assert!(q1.text.ends_with("Carbohydrates\nMinerals\nProteins") && q1.ends_on_tick_options, "{}", q1.text);
            assert!(q1.text.contains("Tick (✓) one box.\n25%\t50%\t75%\t100%"), "{}", q1.text);
            assert!(!q1.text.contains("[MCQ:"), "{}", q1.text);
        }
    }

    #[test]
    fn a_label_over_answer_space_is_part_of_that_space() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // AQA Chemistry Jun 2017: "Mechanism" heads an empty space to draw
        // in, "Justification" the ruled lines beneath it.
        let Some(pages) = corpus_pages("papers/used/Chemistry_A-level_Past-Papers_AQA__June_2017_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        for n in [1, 4, 6, 10] {
            let b = body(&pages, &map, n);
            assert!(!b.lines().any(|l| matches!(l.trim(), "Mechanism" | "Justification")), "Q{n}: {b}");
        }
        assert!(body(&pages, &map, 1).ends_with("Name and outline a mechanism for Reaction 3.\n[4 marks]"), "{}", body(&pages, &map, 1));
    }

    #[test]
    fn an_answer_label_needs_answer_space_under_it_and_no_list_around_it() {
        // The geometry of AQA Chemistry Jun 2017 page 9 ("Justification" over
        // two ruled lines 29 pt apart), and shapes that only look like it.
        let ln = |x0: f32, y0: f32, text: &str| LayoutLine { x0, x1: x0 + 60.0, y0, y1: y0 + 8.0, baseline: y0 + 8.0, size: 11.0, text: text.to_string(), glyphs: Vec::new(), furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0 };
        let page = |lines: Vec<LayoutLine>, drawings: Vec<[f32; 4]>| LayoutPage { width: 595.0, height: 842.0, lines, drawings, ..Default::default() };
        let (label, next) = (ln(149.0, 389.0, "Justification"), ln(149.0, 600.0, "(b) The next part."));
        let ruled = vec![[149.0, 428.0, 535.0, 428.5], [148.0, 457.0, 535.0, 457.5]];
        let p = page(vec![label.clone(), next.clone()], ruled.clone());
        assert!(answer_space_label(&p, &p.lines[0]));
        // A box's lower edge is one line, not answer space.
        let p = page(vec![label.clone(), next.clone()], vec![[140.0, 428.0, 535.0, 428.5]]);
        assert!(!answer_space_label(&p, &p.lines[0]));
        // Text between the lines: a table's rows.
        let p = page(vec![label.clone(), ln(149.0, 435.0, "Carbon"), next.clone()], ruled);
        assert!(!answer_space_label(&p, &p.lines[0]));
        // One of a column of words above an empty space.
        let p = page(vec![ln(149.0, 370.0, "Oxygen"), label, next], vec![]);
        assert!(!answer_space_label(&p, &p.lines[1]));
    }

    #[test]
    fn a_tick_list_with_an_unboxed_line_after_it_stays_as_printed() {
        // As AQA Chemistry GCSE Jun 2022 Q3 (options at x 115, 28 pt boxes at
        // x 248, 37 pt apart), but the third option wraps onto a line of its
        // own with no box.
        let ln = |y0: f32, text: &str| LayoutLine { x0: 115.0, x1: 175.0, y0, y1: y0 + 8.0, baseline: y0 + 8.0, size: 11.0, text: text.to_string(), glyphs: Vec::new(), furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0 };
        let boxes = vec![[248.0, 614.0, 277.0, 643.0], [248.0, 651.0, 277.0, 680.0], [248.0, 688.0, 277.0, 717.0]];
        let order: Vec<(usize, usize)> = (0..5).map(|l| (0, l)).collect();
        // The wrapped line beside the same box, and below it.
        for wrapped in [710.0, 722.0] {
            let lines = vec![ln(595.0, "Tick (✓) one box."), ln(625.0, "Burette"), ln(662.0, "Pipette"), ln(699.0, "Syringe with a"), ln(wrapped, "fixed plunger")];
            let pages = vec![LayoutPage { width: 595.0, height: 842.0, lines, drawings: boxes.clone(), ..Default::default() }];
            assert!(tick_box_options(&pages, &order).is_empty(), "{wrapped}");
        }
    }

    #[test]
    fn a_notice_where_a_question_begins_opens_no_question() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // OCR A Physics Jun 2019: page 9 carries only "Question 16 begins on
        // page 10"; Q16 itself opens page 10 with "16 (a) …" and prints 11
        // marks of allocations.
        let Some(pages) = corpus_pages("papers/used/Physics_A-level_Past-Papers_OCR-A__June_2019_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q16 = body(&pages, &map, 16);
        assert!(q16.starts_with("16 (a) Explain what is meant by the ultimate tensile strength"), "{q16}");
        let marks = printed_allocations(&q16);
        assert_eq!(marks, 11, "{q16}");
    }

    #[test]
    fn an_inequality_answer_line_keeps_its_allocation() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // CIE Nov 2016 (v1) Q1 prints 11 marks; (b)(ii)'s "……… ⩽ x < ……… [2]"
        // is answer space whose allocation is the question's.
        let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_CIE__November_2016_(v1)_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q1 = body(&pages, &map, 1);
        let marks = printed_allocations(&q1);
        assert_eq!(marks, 11, "{q1}");
    }

    #[test]
    fn a_star_set_in_text_weight_leaves_its_heading_bold() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel GCSE Jun 2016 1F sets the star of "*9" and "*24" in the
        // text weight before the bold number.
        let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_Edexcel-A-Old__June_2016_QP_-_Paper_1_(F)_Edexcel_(A)_Maths_GCSE.pdf") else { return };
        let map = build_layout_map(&pages);
        assert!(body(&pages, &map, 9).starts_with("*9 Shape"), "{}", body(&pages, &map, 9));
        assert!(body(&pages, &map, 24).starts_with("*24 The diagram shows the plan of a floor."), "{}", body(&pages, &map, 24));
        assert!(!body(&pages, &map, 8).contains("Shape $\\mathbf{A}$ and shape") && !body(&pages, &map, 23).contains("plan of a floor"));
    }

    #[test]
    fn a_page_opening_with_extra_answer_space_can_continue_its_question() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // OCR A Chemistry Jun 2022: page 23 opens "Additional answer space if
        // required." under Q20(a), then prints Q20(b)(i) and (ii), [1] each.
        let Some(pages) = corpus_pages("papers/used/Chemistry_A-level_Past-Papers_OCR-A__June_2022_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q20 = body(&pages, &map, 20);
        assert!(q20.contains("(b) In industry, hydrogen is also used") && q20.contains("Determine which student is correct."), "{q20}");
        let marks = printed_allocations(&q20);
        assert_eq!(marks, 8, "{q20}");
        assert!(!q20.contains("Additional answer space"), "{q20}");
    }

    #[test]
    fn a_choose_one_paper_records_its_alternatives() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // AQA Economics Jun 2021: "In Section A, answer EITHER Context 1 OR
        // Context 2. In Section B, answer ONE essay."
        let Some(pages) = corpus_pages("papers/used/Economics_A-level_Past-Papers_AQA__June_2021_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        assert_eq!(map.choice_groups, vec![vec![vec![1, 2, 3, 4], vec![5, 6, 7, 8]], vec![vec![9, 10], vec![11, 12], vec![13, 14]]]);
        // A paper with no choice instruction has none.
        let Some(pages) = corpus_pages("papers/used/Chemistry_A-level_Past-Papers_OCR-A__June_2022_QP.pdf") else { return };
        assert!(build_layout_map(&pages).choice_groups.is_empty());
    }

    #[test]
    fn a_question_printed_twice_is_kept_once() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel A Economics Jun 2018 prints Q6(a)–(g) as a list after its
        // extracts, then each part again above its answer space; the answer
        // form's "Chosen question number:" box closes it.
        let Some(pages) = corpus_pages("papers/used/Economics_A-level_Past-Papers_Edexcel-A__June_2018_QP_-_Paper_2_Edexcel_(A)_Economics_AS-level.pdf") else { return };
        let map = build_layout_map(&pages);
        let q6 = body(&pages, &map, 6);
        assert_eq!(q6.matches("With reference to Figure 1, explain one reason why the claimant count").count(), 1, "{q6}");
        assert_eq!(q6.matches("EITHER").count(), 1, "{q6}");
        assert!(!q6.contains("Chosen question number"), "{q6}");
    }

    #[test]
    fn a_total_printed_under_graph_paper_is_the_questions() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel GCSE Jun 2022 Q16 ("On the centimetre grid, draw …") prints
        // "(Total for Question 16 is 2 marks)" just under the grid.
        let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_Edexcel__June_2022_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q16 = map.questions.iter().find(|q| q.number == 16).unwrap();
        assert_eq!(question_body(&pages, q16).footer_marks, Some(2));
    }

    #[test]
    fn starred_questions_keep_the_papers_printed_total() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // Edexcel Physics AS Jun 2017 P2 ("TOTAL FOR PAPER = 80 MARKS") and
        // edexcel '17 (90) star their extended-response questions ("*14");
        // each question's printed total is its own.
        for (file, questions, total) in [
            ("papers/used/Physics_A-level_Past-Papers_Edexcel__June_2017_QP_-_Paper_2_Edexcel_Physics_AS-level.pdf", 17, 80),
            ("papers/used/edexcel '17 edexcel.pdf", 20, 90),
        ] {
            let Some(pages) = corpus_pages(file) else { continue };
            let map = build_layout_map(&pages);
            assert_eq!(map.questions.iter().map(|q| q.number).collect::<Vec<_>>(), (1..=questions).collect::<Vec<_>>(), "{file}");
            let footers: Vec<Option<u32>> = map.questions.iter().map(|q| question_body(&pages, q).footer_marks).collect();
            assert!(footers.iter().all(Option::is_some), "{file}: {footers:?}");
            assert_eq!(footers.iter().flatten().sum::<u32>(), total, "{file}");
        }
    }

    #[test]
    fn a_part_line_printed_again_drops_lines_only_from_a_reprint() {
        // Edexcel prints a data-response question's parts twice. A body whose
        // "(a)" line recurs above a part of its own is no reprint, and keeps
        // every line.
        let ln = |y0: f32, text: &str| LayoutLine { x0: 72.0, x1: 400.0, y0, y1: y0 + 8.0, baseline: y0 + 8.0, size: 11.0, text: text.to_string(), glyphs: Vec::new(), furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0 };
        let body_of = |texts: &[&str]| {
            let lines: Vec<LayoutLine> = texts.iter().enumerate().map(|(i, t)| ln(100.0 + 30.0 * i as f32, t)).collect();
            let q = LayoutQuestion { number: 6, lines: (0..lines.len()).map(|l| (0, l)).collect(), start_page: 0, end_page: 0, start_y: 100.0, end_y: None, reference_from: None, ahead: None, attached: Vec::new(), opening: 0, worth: None, holds_missed: false };
            let pages = vec![LayoutPage { width: 595.0, height: 842.0, lines, ..Default::default() }];
            question_body(&pages, &q).text
        };
        let reprint = body_of(&["6 (a) Explain one cause of migration.", "(b) Assess one policy on migration.", "6 (a) Explain one cause of migration.", "(b) Assess one policy on migration."]);
        assert_eq!(reprint.matches("Assess one policy on migration.").count(), 1, "{reprint}");
        let own_part = body_of(&["6 (a) Explain one cause of migration.", "Explain your answer.", "(b) Assess one policy on migration.", "6 (a) Explain one cause of migration.", "(c) Evaluate a second policy.", "Explain your answer."]);
        assert_eq!(own_part.matches("Explain your answer.").count(), 2, "{own_part}");
    }

    #[test]
    fn every_greek_letter_the_engine_writes_names_a_quantity_on_an_answer_line() {
        // The label of an answer line is read back from the LaTeX the engine
        // writes for a Greek letter, plain or subscripted ("σ =", "λ₁ =").
        let glyph = |ch: char| Glyph { idx: 0, ch, raw: ch as u32, font: String::new(), italic: false, bold: false, mono: false, size: 11.0, x0: 0.0, x1: 5.0, y0: 0.0, y1: 8.0, ox: 0.0, oy: 8.0, lx0: 0.0, lx1: 5.0, angle: 0.0 };
        for ch in ('Α'..='Ω').chain('α'..='ω').chain(['ϑ', 'ϕ', 'ϖ', 'ϵ', 'µ']) {
            let latex = latex_glyph(&glyph(ch));
            if !latex.starts_with('\\') || latex.starts_with("\\text") {
                continue;
            }
            for label in [format!("${latex} =$"), format!("${latex}_1 =$")] {
                let words = answer_space_words(&label);
                let greek = words.as_ref().is_some_and(|w| w.len() == 2 && w[0].chars().next().is_some_and(|c| c.is_alphabetic() && !c.is_ascii()));
                assert!(greek, "{ch} {label}: {words:?}");
            }
        }
    }

    #[test]
    fn questions_end_at_the_paper_end_and_maths_led_headings_open_questions() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        // "TOTAL FOR PAPER = 90 MARKS" ends the paper; the publisher's
        // notice after it belongs to no question.
        if let Some(pages) = corpus_pages("papers/used/edexcel '18 edexcel.pdf") {
            let map = build_layout_map(&pages);
            let q19 = body(&pages, &map, 19);
            assert!(q19.ends_with("(3)") && !q19.contains("TOTAL FOR PAPER") && !q19.contains("copyright"), "{q19}");
        }
        if let Some(pages) = corpus_pages("papers/used/Chemistry_A-level_Past-Papers_Edexcel__June_2022_QP_-_Paper_1_Edexcel_Chemistry_A-level.pdf") {
            let map = build_layout_map(&pages);
            let q8 = body(&pages, &map, 8);
            assert!(q8.ends_with("(7)"), "{q8}");
        }
        // "END OF QUESTION PAPER" (OCR) ends it before the extra answer
        // space and the copyright page.
        if let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_OCR__June_2024_QP.pdf") {
            let map = build_layout_map(&pages);
            let q27 = body(&pages, &map, 27);
            assert!(q27.ends_with("[1]") && !q27.contains("END OF") && !q27.contains("Copyright"), "{q27}");
        }
        // A heading whose question opens with maths: "26  a² − b² ≡ (a + b)(a − b)".
        if let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_AQA__November_2017_QP.pdf") {
            let map = build_layout_map(&pages);
            assert_eq!(map.questions.iter().map(|q| q.number).collect::<Vec<_>>(), (1..=30).collect::<Vec<_>>());
            assert!(body(&pages, &map, 25).ends_with("[3 marks]"), "{}", body(&pages, &map, 25));
            assert!(body(&pages, &map, 26).starts_with("26\t$a^{2} - b^{2}"), "{}", body(&pages, &map, 26));
        }
        // The footer under the last dotted answer line is no question text.
        if let Some(pages) = corpus_pages("papers/used/Economics_A-level_Past-Papers_OCR__June_2024_QP_-_Paper_1_OCR_Economics_A-level.pdf") {
            let map = build_layout_map(&pages);
            for q in &map.questions {
                assert!(!question_body(&pages, q).text.contains("© OCR"), "Q{}", q.number);
            }
        }
        // WJEC's blank pages between questions.
        if let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_WJEC__June_2025_QP_-_Unit_1_WJEC_Maths_AS-level.pdf") {
            let map = build_layout_map(&pages);
            for q in &map.questions {
                let b = question_body(&pages, q).text;
                assert!(!b.contains("BLANK PAGE") && !b.contains("PLEASE DO NOT WRITE"), "Q{}: {b}", q.number);
            }
        }
    }

    #[test]
    fn a_question_total_printed_after_its_last_allocation_is_the_footer() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_FP2_Papers-Edexcel__June_2005_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        // "(7)(Total 7 marks)": the part's allocation stays, the total is the footer.
        let q5 = map.questions.iter().find(|q| q.number == 5).unwrap();
        let b5 = question_body(&pages, q5);
        assert_eq!(b5.footer_marks, Some(7), "{}", b5.text);
        assert!(b5.text.ends_with("\n(7)") && !b5.text.contains("Total"), "{}", b5.text);
        // A one-part question's total after its text.
        let q2 = map.questions.iter().find(|q| q.number == 2).unwrap();
        let b2 = question_body(&pages, q2);
        assert_eq!(b2.footer_marks, Some(7), "{}", b2.text);
        assert!(b2.text.ends_with("$y = \\mathrm{f}(x)$."), "{}", b2.text);
    }

    #[test]
    fn answer_space_gives_its_allocation_only_beside_units_and_prompts() {
        let dots = ".".repeat(30);
        let mark = |s: String| answer_space_mark(&s);
        assert_eq!(mark(format!("(a) {dots} [1]")), Some("[1]".into()));
        assert_eq!(mark(format!("{dots} cm [1]")), Some("[1]".into()));
        assert_eq!(mark(format!("{dots} $\\mathrm{{cm}}^{{2}}$ [3]")), Some("[3]".into()));
        assert_eq!(mark(format!("(b)(i) $x =${dots} or $x =${dots} [3]")), Some("[3]".into()));
        assert_eq!(mark(format!("{dots} m/s [3]")), Some("[3]".into()));
        assert_eq!(mark(format!("{dots} days [2]")), Some("[2]".into()));
        assert_eq!(mark(format!("$AB =${dots} cm [3]")), Some("[3]".into()));
        // The printed allocation is kept as printed.
        assert_eq!(mark(format!("{dots} [1 mark]")), Some("[1 mark]".into()));
        // Question text beside the space.
        assert_eq!(mark(format!("1\t3\t6\t10\t{dots}\t[1]")), None);
        assert_eq!(mark(format!("(c) Find k {dots} [2]")), None);
        assert_eq!(mark(format!("State the value of k {dots} [1]")), None);
        assert_eq!(mark(format!("$\\sqrt{{x}} =$ {dots} [1]")), None);
        // A Greek letter names the quantity (OCR A Physics Jun 2019 Q16(c));
        // a relation spelt in LaTeX is the relation (CIE Nov 2016 Q1(b)(ii)).
        assert_eq!(mark(format!("$\\sigma =${dots} Pa [2]")), Some("[2]".into()));
        assert_eq!(mark(format!("${dots} \\leqslant x <${dots} [2]")), Some("[2]".into()));
    }

    #[test]
    fn allocations_printed_at_the_end_of_answer_lines_stay_with_the_question() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        if let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_OCR__June_2024_QP.pdf") {
            let map = build_layout_map(&pages);
            // "......... [5]" closes the answer space.
            let q26 = body(&pages, &map, 26);
            assert!(q26.ends_with("You must show your working.\n[5]"), "{q26}");
            // A part's answer line "(a) ...... [1]" gives its allocation; the
            // label repeats the part's own.
            let q1 = body(&pages, &map, 1);
            assert_eq!(q1.matches("[1]").count(), 2, "{q1}");
            assert_eq!(q1.matches("(b)").count(), 1, "{q1}");
            assert!(!q1.contains("...."), "{q1}");
            // A unit after the dots is part of the answer space.
            let q4 = body(&pages, &map, 4);
            assert!(q4.ends_with("diameter of the circle.\n[1]"), "{q4}");
            assert!(body(&pages, &map, 14).ends_with("travelled is 8 m.\n[3]"), "{}", body(&pages, &map, 14));
            // Terms printed beside an answer blank are question text.
            let q13 = body(&pages, &map, 13);
            assert!(q13.contains("1\t3\t6\t10"), "{q13}");
            assert!(q13.contains("7\t10\t17"), "{q13}");
        }
        if let Some(pages) = corpus_pages("papers/used/Physics_A-level_Past-Papers_OCR-A__June_2017_QP.pdf") {
            let map = build_layout_map(&pages);
            let q22 = body(&pages, &map, 22);
            assert!(q22.contains("internal energy of a substance.\n[1]\n(b)"), "{q22}");
            assert!(q22.ends_with("as it melts.\n[4]"), "{q22}");
        }
        if let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_CIE__November_2022_(v1)_QP.pdf") {
            let map = build_layout_map(&pages);
            let q3 = body(&pages, &map, 3);
            assert!(q3.contains("write down the modal group.\n[1]"), "{q3}");
        }
        if let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_WJEC__June_2025_QP_-_Unit_1_WJEC_Maths_AS-level.pdf") {
            let map = build_layout_map(&pages);
            // The allocation beside a formula is the same size as the
            // formula's own type: no stretched delimiter.
            let q3 = body(&pages, &map, 3);
            assert!(q3.contains("\\sqrt{3}}$\t[3]"), "{q3}");
            // The "Examiner only" column is margin furniture.
            let q12 = body(&pages, &map, 12);
            assert!(!q12.contains("only") && !q12.contains("Examiner"), "{q12}");
        }
    }

    /// A small stacked fraction set in a line of text stands on that line:
    /// it spans the text's baseline, its bar on the text's maths axis, so it
    /// is no exponent of the word before it (Edexcel M2 Jan 2009 Q2 "is
    /// 11/25", WJEC Physics Jun 2022 Q2 "is 3/2 kT"). A fraction set as an
    /// exponent stands clear above the baseline, and stays one.
    #[test]
    fn a_small_fraction_on_a_line_of_text_is_no_exponent() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let on_the_line: &[(&str, u32, &str)] = &[
            ("papers/used/Maths_A-level_M2_Papers-Edexcel__January_2009_QP.pdf", 1, r"where $\sin \theta = \frac{1}{14}$."),
            ("papers/used/Maths_A-level_M2_Papers-Edexcel__January_2009_QP.pdf", 2, r"the ground is $\frac{11}{25}$."),
            ("papers/used/Maths_A-level_M2_Papers-Edexcel__January_2009_QP.pdf", 7, r"the wall is $\frac{1}{5}$,"),
            ("papers/used/Physics_A-level_Past-Papers_WJEC-Wales__June_2022_QP_-_Unit_3_WJEC_Physics_A-Level.pdf", 2, r"is $\frac{3}{2}kT$ where"),
        ];
        let exponents: &[(&str, u32, &str)] = &[
            ("papers/used/Maths_A-level_Papers_OCR-MEI__June_2025_QP.pdf", 9, r"3 +x^{\frac{5}{2}}"),
            ("papers/used/07_legacy_c3_or_c4_qp.pdf", 12, r"x^{\frac{1}{2}} - x^{-\frac{1}{2}}"),
        ];
        for &(rel, n, printed) in on_the_line.iter().chain(exponents) {
            let Some(pages) = corpus_pages(rel) else { continue };
            let map = build_layout_map(&pages);
            let b = body(&pages, &map, n);
            assert!(b.contains(printed) && !b.contains(r"\text{is}^"), "{rel} Q{n}: {b}");
        }
    }

    /// The bar of a mean square (pV = ⅓Nm c̄², WJEC Physics Jun 2022 Q2) is
    /// drawn over the letter and its square: set high to clear the square, it
    /// does not touch the letter, which is still under it.
    #[test]
    fn a_bar_over_a_letter_and_its_square_covers_both() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Physics_A-level_Past-Papers_WJEC-Wales__June_2022_QP_-_Unit_3_WJEC_Physics_A-Level.pdf") else { return };
        let map = build_layout_map(&pages);
        let q2 = body(&pages, &map, 2);
        assert!(q2.contains(r"pV = \frac{1}{3}Nm\overline{c^{2}}"), "{q2}");
    }

    /// A relation's key stays underlined when the next line of text is set
    /// close under its rule (Eduqas Computer Science Jun 2023 Q7): that line
    /// runs on past the rule, so it is text below, not a part under a bar.
    #[test]
    fn a_key_underlined_above_a_close_line_of_text_stays_underlined() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Computer-Science_A-level_Past-Papers_Eduqas__June_2023_QP_-_Component_2_Eduqas_Computer_Science_A-level.pdf") else { return };
        let map = build_layout_map(&pages);
        let q7 = body(&pages, &map, 7);
        assert!(q7.contains(r"\underline{\text{destinationCode}}"), "{q7}");
        assert!(q7.contains("costPerNight)"), "{q7}");
    }

    /// "sin" in prose is a word, not the sine function: before a word, or
    /// ending a sentence, it is English ("I sin in envying", "so deep a
    /// sin.", OCR English Literature Nov 2021 Paper 1) or Spanish ("sin
    /// duda", without doubt; "sin techo", homeless; AQA GCSE Spanish Jun
    /// 2023, the second set in bold).
    #[test]
    fn sin_in_prose_is_a_word_not_the_sine_function() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        if let Some(pages) = corpus_pages("papers/used/English-Literature_A-level_Past-Papers_OCR__November_2021_QP_-_Paper_1_English_Literature_OCR_A-level.pdf") {
            let map = build_layout_map(&pages);
            let q1 = body(&pages, &map, 1);
            assert!(!q1.contains(r"\sin") && q1.contains("I sin in envying"), "{q1}");
            let q4 = body(&pages, &map, 4);
            assert!(!q4.contains(r"\sin") && q4.contains("so deep a sin."), "{q4}");
        }
        let Some(pages) = corpus_pages("papers/used/Spanish_GCSE__AQA-8698RH-QP-JUN23.pdf") else { return };
        let map = build_layout_map(&pages);
        let q5 = body(&pages, &map, 5);
        assert!(!q5.contains(r"\sin") && q5.contains("sin duda"), "{q5}");
        let q10 = body(&pages, &map, 10);
        assert!(!q10.contains(r"\sin") && !q10.contains(r"\mathbf{s}") && q10.contains("persona sin techo"), "{q10}");
    }

    /// A question ends at its own printed total: the answer booklet's
    /// instructions printed after it are no part of it (Edexcel A Economics
    /// Jun 2021 Q8, "Indicate which question you are answering…", "Write
    /// your answer here:").
    #[test]
    fn a_question_ends_at_its_own_printed_total() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Economics_A-level_Past-Papers_Edexcel-A__June_2021_QP_-_Paper_2_Edexcel_(A)_Economics_A-level.pdf") else { return };
        let map = build_layout_map(&pages);
        let q8 = question_body(&pages, map.questions.iter().find(|q| q.number == 8).expect("Q8 mapped"));
        assert!(q8.text.trim_end().ends_with("macroeconomic objectives."), "{}", q8.text);
        assert!(!q8.text.contains("Indicate which question") && !q8.text.contains("Write your answer here"), "{}", q8.text);
        assert_eq!(q8.footer_marks, Some(25));
        assert!(q8.ends_at_footer);
        let q7 = question_body(&pages, map.questions.iter().find(|q| q.number == 7).expect("Q7 mapped"));
        assert!(q7.text.trim_end().ends_with("during ‘a significant recession’."), "{}", q7.text);
    }

    /// When another question's total follows a question's own, a heading was
    /// missed: the merged text stays in the body for the gates to see.
    #[test]
    fn a_body_merged_past_its_own_total_keeps_the_merged_text() {
        let ln = |y0: f32, text: &str| LayoutLine { x0: 72.0, x1: 400.0, y0, y1: y0 + 8.0, baseline: y0 + 8.0, size: 11.0, text: text.to_string(), glyphs: Vec::new(), furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0 };
        let body_of = |texts: &[&str]| {
            let lines: Vec<LayoutLine> = texts.iter().enumerate().map(|(i, t)| ln(100.0 + 30.0 * i as f32, t)).collect();
            let q = LayoutQuestion { number: 13, lines: (0..lines.len()).map(|l| (0, l)).collect(), start_page: 0, end_page: 0, start_y: 100.0, end_y: None, reference_from: None, ahead: None, attached: Vec::new(), opening: 0, worth: None, holds_missed: false };
            let pages = vec![LayoutPage { width: 595.0, height: 842.0, lines, ..Default::default() }];
            question_body(&pages, &q)
        };
        let ended = body_of(&["13 Calculate the speed.", "(Total for Question 13 = 4 marks)", "Write your answer here:"]);
        assert_eq!(ended.text, "13 Calculate the speed.");
        assert!(ended.ends_at_footer);
        let merged = body_of(&["13 Calculate the speed.", "(Total for Question 13 = 4 marks)", "A student throws a ball upwards.", "(Total for Question 14 = 3 marks)"]);
        assert!(merged.text.contains("A student throws a ball upwards.") && merged.text.contains("Total for Question 14"), "{}", merged.text);
        assert!(!merged.ends_at_footer);
    }

    /// A table drawn as one rectangle per cell (Edexcel C4 Jan 2006 Q2's
    /// table of x and y to complete) is a table: its blank cells stay blank.
    #[test]
    fn a_table_drawn_as_cell_rectangles_keeps_its_blank_cells() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_C4_Papers-Edexcel__January_2006_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q2 = body(&pages, &map, 2);
        assert!(q2.contains(r"| $x$ | 0 | $\frac{\pi}{16}$ | $\frac{\pi}{8}$ | $\frac{3\pi}{16}$ | $\frac{\pi}{4}$ |"), "{q2}");
        assert!(q2.contains("| $y$ | 1 |  |  | 1.20269 |  |"), "{q2}");
    }

    /// Material printed for several questions ("Questions 3 and 4 refer to
    /// the following information.") opens each question it names, its figure
    /// included, and is no part of the question before it: edexcel '21 Q3
    /// and Q4 (their springs), OCR B Physics AS Jun 2018 Q19 and Q20.
    #[test]
    fn a_shared_stem_opens_every_question_it_names() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/edexcel '21 edexcel.pdf") else { return };
        let map = build_layout_map(&pages);
        let q = |n: u32| map.questions.iter().find(|q| q.number == n).unwrap_or_else(|| panic!("Q{n} mapped"));
        // The springs drawn under the stem, on page 3.
        let springs = pages[2].figures[0];
        let cy = (springs[1] + springs[3]) * 0.5;
        for (n, own) in [(3, "What is the stiffness of the combination of springs?"), (4, "What is the elastic strain energy stored")] {
            let b = question_body_with_figures(&pages, q(n), &[(2, springs)]).text;
            assert!(b.starts_with("Questions 3 and 4 refer to the following information."), "Q{n}: {b}");
            let stem = b.find("A horizontal force $F$ is applied to a horizontal spring").unwrap_or_else(|| panic!("Q{n} has its stem: {b}"));
            let figure = b.find(FIGURE_PLACEHOLDER).unwrap_or_else(|| panic!("Q{n} has the springs: {b}"));
            let question = b.find(own).unwrap_or_else(|| panic!("Q{n}: {b}"));
            assert!(stem < figure && figure < question, "Q{n}: {b}");
            assert!(question_figure_window(&pages, q(n), 2, cy), "the springs are Q{n}'s");
        }
        let q2 = body(&pages, &map, 2);
        assert!(!q2.contains("refer to") && !q2.contains("horizontal spring"), "{q2}");
        assert!(!question_figure_window(&pages, q(2), 2, cy), "the springs are not Q2's");

        let Some(pages) = corpus_pages("papers/used/Physics_A-level_Past-Papers_OCR-B__June_2018_QP_-_Paper_1_OCR_(B)_Physics_AS-level.pdf") else { return };
        let map = build_layout_map(&pages);
        for n in [19, 20] {
            let b = body(&pages, &map, n);
            assert!(b.starts_with("The following information is for use in questions 19 and 20."), "Q{n}: {b}");
            assert!(b.contains("Two moving objects, X and Y collide and then move off together."), "Q{n}: {b}");
        }
        let q18 = body(&pages, &map, 18);
        assert!(!q18.contains("for use in") && !q18.contains("Two moving objects"), "{q18}");
    }

    /// A question's first line set beside its bare number, a little higher
    /// (an equation 2.9 pt above the label's baseline), is the question's own
    /// and not the end of the one before: Edexcel Further Jun 2025 Q4's
    /// "y = √(15 + e^{2x})".
    #[test]
    fn a_line_beside_a_bare_label_opens_its_question() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_Edexcel-Further__June_2025_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q4 = body(&pages, &map, 4);
        let mut lines = q4.lines();
        assert_eq!(lines.next(), Some("4."), "{q4}");
        assert!(lines.next().is_some_and(|l| l.contains(r"15 + \mathrm{e}^{2x}")), "{q4}");
        let q3 = body(&pages, &map, 3);
        assert!(!q3.contains(r"\mathrm{e}^{2x}"), "{q3}");
    }

    /// An operator before a radical is no index of it, though stretched
    /// brackets under the sign are larger: Edexcel Further Jun 2025 Q4 reads
    /// "y = √(15 + e^{2x})", not `y \sqrt[=]{…}`.
    #[test]
    fn an_operator_before_a_radical_is_no_index() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_Edexcel-Further__June_2025_QP.pdf") else { return };
        let stem = pages[11].lines.iter().find(|l| l.text.contains(r"\mathrm{e}^{2x}")).map(|l| l.text.clone());
        assert_eq!(stem.as_deref(), Some(r"$y = \sqrt{\left(15 + \mathrm{e}^{2x}\right)}$"));
    }

    /// A shared stem serves the questions its lead-in names: "Questions 3
    /// and 5" are two questions, not a range.
    #[test]
    fn a_shared_stem_serves_the_questions_it_names() {
        assert_eq!(shared_stem("Questions 3 and 4 refer to the following information."), Some([3, 4]));
        assert_eq!(shared_stem("Questions 3 and 5 refer to the following information."), Some([3, 5]));
        assert_eq!(shared_stem("The following information is for use in questions 19 and 20."), Some([19, 20]));
        assert_eq!(shared_stem("Each of Questions 5 to 34 is followed by four responses."), None);
    }

    /// A stem printed under the end of the question before it, on the same
    /// page, is none of that question's, its figure included; a question it
    /// serves on the next page takes the stem's figure and page too; and the
    /// question it opens keeps its own reference material's place.
    #[test]
    fn a_shared_stem_beside_the_question_before_it_is_none_of_its() {
        let ln = |x0: f32, y0: f32, text: &str| LayoutLine { x0, x1: 500.0, y0, y1: y0 + 8.0, baseline: y0 + 8.0, size: 11.0, text: text.to_string(), glyphs: Vec::new(), furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0 };
        let stem_figure = [100.0, 440.0, 300.0, 480.0];
        let pages = vec![
            LayoutPage {
                width: 595.0,
                height: 842.0,
                lines: vec![
                    ln(50.0, 100.0, "1 Calculate the speed of the car. [2]"),
                    ln(50.0, 400.0, "Questions 2 and 3 refer to the following information."),
                    ln(72.0, 420.0, "A ball is thrown upwards."),
                    ln(50.0, 500.0, "2 Calculate the height it reaches. [1]"),
                    ln(72.0, 520.0, "This table is included so that you can answer question 2."),
                    ln(72.0, 540.0, "time 1 s"),
                ],
                figures: vec![stem_figure],
                ..Default::default()
            },
            LayoutPage { width: 595.0, height: 842.0, lines: vec![ln(50.0, 100.0, "3 Calculate the time it takes. [1]")], ..Default::default() },
        ];
        let map = build_layout_map(&pages);
        let q = |n: u32| map.questions.iter().find(|q| q.number == n).unwrap_or_else(|| panic!("Q{n} mapped"));
        let cy = (stem_figure[1] + stem_figure[3]) * 0.5;
        assert!(!question_figure_window(&pages, q(1), 0, cy), "the stem's figure is not Q1's");
        assert!(question_figure_window(&pages, q(2), 0, cy) && question_figure_window(&pages, q(3), 0, cy));
        assert_eq!(body(&pages, &map, 1), "1 Calculate the speed of the car. [2]");
        for n in [2, 3] {
            assert!(body(&pages, &map, n).starts_with("Questions 2 and 3 refer to the following information.\nA ball is thrown upwards."), "Q{n}");
        }
        assert_eq!(question_body(&pages, q(3)).pages, (0, 1), "Q3 is read from its stem's page too");
        let at = |k: usize| pages[q(2).lines[k].0].lines[q(2).lines[k].1].text.as_str();
        assert_eq!(q(2).reference_from.map(at), Some("This table is included so that you can answer question 2."));
    }

    /// Reference material printed under a question for one further on ("This
    /// figure is included so that you can answer question 2.") ends the
    /// question above it, figure included; the question it serves ends with
    /// it, the figure in place among its lines, after the question's own.
    #[test]
    fn reference_material_for_a_later_question_takes_its_figure_along() {
        let ln = |x0: f32, y0: f32, text: &str| LayoutLine { x0, x1: 500.0, y0, y1: y0 + 8.0, baseline: y0 + 8.0, size: 11.0, text: text.to_string(), glyphs: Vec::new(), furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0 };
        let figure = [100.0, 440.0, 300.0, 480.0];
        let own_figure = [100.0, 300.0, 300.0, 340.0];
        let pages = vec![
            LayoutPage {
                width: 595.0,
                height: 842.0,
                lines: vec![
                    ln(50.0, 100.0, "1 Calculate the speed of the car. [2]"),
                    ln(72.0, 400.0, "This figure is included so that you can answer question 2."),
                    ln(72.0, 500.0, "Figure 1"),
                ],
                figures: vec![figure],
                ..Default::default()
            },
            LayoutPage {
                width: 595.0,
                height: 842.0,
                lines: vec![ln(50.0, 100.0, "2 Use Figure 1 to find the height."), ln(72.0, 200.0, "(a) Show the forces. [1]"), ln(72.0, 400.0, "(b) Find the height. [1]")],
                figures: vec![own_figure],
                ..Default::default()
            },
        ];
        let map = build_layout_map(&pages);
        let q = |n: u32| map.questions.iter().find(|q| q.number == n).unwrap_or_else(|| panic!("Q{n} mapped"));
        let cy = (figure[1] + figure[3]) * 0.5;
        assert!(!question_figure_window(&pages, q(1), 0, cy), "the figure is not Q1's");
        assert!(question_figure_window(&pages, q(2), 0, cy), "the figure is Q2's");
        assert_eq!(body(&pages, &map, 1), "1 Calculate the speed of the car. [2]");
        let b = question_body_with_figures(&pages, q(2), &[(0, figure), (1, own_figure)]);
        assert_eq!(
            b.text,
            format!("2 Use Figure 1 to find the height.\n(a) Show the forces. [1]\n{FIGURE_PLACEHOLDER}\n(b) Find the height. [1]\nThis figure is included so that you can answer question 2.\n{FIGURE_PLACEHOLDER}\nFigure 1")
        );
        assert_eq!(b.pages, (0, 1), "Q2 is read from the figure's page too");
    }

    /// A lead-in printed under the question before ends that question
    /// there, its figure included: the figure is the question's it opens.
    #[test]
    fn a_lead_in_takes_its_figure_from_the_question_before() {
        let ln = |x0: f32, y0: f32, text: &str| LayoutLine { x0, x1: 500.0, y0, y1: y0 + 8.0, baseline: y0 + 8.0, size: 11.0, text: text.to_string(), glyphs: Vec::new(), furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0 };
        let figure = [100.0, 330.0, 300.0, 380.0];
        let pages = vec![LayoutPage {
            width: 595.0,
            height: 842.0,
            lines: vec![
                ln(50.0, 100.0, "1 Calculate the speed of the car. [2]"),
                ln(50.0, 300.0, "Question parts 02.1 and 02.2 use the following information."),
                ln(50.0, 400.0, "2 Calculate the height it reaches. [1]"),
            ],
            figures: vec![figure],
            ..Default::default()
        }];
        let map = build_layout_map(&pages);
        let q = |n: u32| map.questions.iter().find(|q| q.number == n).unwrap_or_else(|| panic!("Q{n} mapped"));
        let cy = (figure[1] + figure[3]) * 0.5;
        assert!(!question_figure_window(&pages, q(1), 0, cy), "the lead-in's figure is not Q1's");
        assert!(question_figure_window(&pages, q(2), 0, cy), "the lead-in's figure is Q2's");
        assert_eq!(body(&pages, &map, 1), "1 Calculate the speed of the car. [2]");
    }

    /// A pair of figures before a sentence opens a question ("8 3 kg of
    /// meat costs £54"); before a short label it is a quantity ("1 5 cm").
    #[test]
    fn a_pair_of_figures_opens_a_question_only_before_a_sentence() {
        let ln = |text: &str| LayoutLine { x0: 50.0, x1: 500.0, y0: 100.0, y1: 108.0, baseline: 108.0, size: 11.0, text: text.to_string(), glyphs: Vec::new(), furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0 };
        assert!(head_token(&ln("8 3 kg of meat costs £54")).is_some());
        assert_eq!(head_token(&ln("1 5 cm")), None);
        assert_eq!(head_token(&ln("2 4 cm")), None);
    }

    /// MathTechnical P01's "X" draws ⩽ and its "~" <: WJEC Further Unit 2's
    /// distributions read "0 ⩽ x < 1", "1 ⩽ x ⩽ 2" (Jun 2019 Q4, with no
    /// glyph unknown) and "−2 ⩽ x < 1", "1 ⩽ x ⩽ 2" (Jun 2024 Q2).
    #[test]
    fn a_pi_fonts_relations_are_those_its_outlines_draw() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_WJEC-Further__June_2019_QP_-_Unit_2_WJEC_Further_Maths_AS-level.pdf") else { return };
        let map = build_layout_map(&pages);
        let q4 = body(&pages, &map, 4);
        assert!(q4.contains(r"\text{for } 0 \leqslant x<1, \\ kx^{3} & \text{for } 1 \leqslant x\leqslant 2,") && !q4.contains(UNKNOWN_GLYPH), "{q4}");
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_WJEC-Further__June_2024_QP_-_Unit_2_WJEC_Further_Maths_AS-level.pdf") else { return };
        let page = pages[5].lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(page.contains(r"-2\leqslant\mathrm{x} < 1") && page.contains(r"1\leqslant\mathrm{x}\leqslant2"), "{page}");
    }

    /// A lead-in for a question's parts ("Question parts 02.1 and 02.2 use
    /// the following information.") opens that question, and the reference
    /// material printed at its end keeps its place.
    #[test]
    fn a_lead_in_keeps_its_questions_reference_material_in_place() {
        let ln = |x0: f32, y0: f32, text: &str| LayoutLine { x0, x1: 500.0, y0, y1: y0 + 8.0, baseline: y0 + 8.0, size: 11.0, text: text.to_string(), glyphs: Vec::new(), furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0 };
        let pages = vec![LayoutPage {
            width: 595.0,
            height: 842.0,
            lines: vec![
                ln(50.0, 100.0, "1 Calculate the speed of the car. [2]"),
                ln(50.0, 300.0, "Question parts 02.1 and 02.2 use the following information."),
                ln(72.0, 320.0, "A ball is thrown upwards."),
                ln(50.0, 400.0, "2 Calculate the height it reaches. [1]"),
                ln(72.0, 420.0, "This table is included so that you can answer question 2."),
                ln(72.0, 440.0, "time 1 s"),
            ],
            ..Default::default()
        }];
        let map = build_layout_map(&pages);
        let q2 = map.questions.iter().find(|q| q.number == 2).expect("Q2 mapped");
        assert!(body(&pages, &map, 2).starts_with("Question parts 02.1 and 02.2 use the following information."), "{}", body(&pages, &map, 2));
        let at = |k: usize| pages[q2.lines[k].0].lines[q2.lines[k].1].text.as_str();
        assert_eq!(q2.reference_from.map(at), Some("This table is included so that you can answer question 2."));
    }

    /// MathTechnical P01's glyph at the "$" code is a caret (its outline: an
    /// inverted V 556 units wide, the font's advance there), set over B: the
    /// hat of "cos AB̂C", WJEC Maths Unit 1 Jun 2023 Q6.
    #[test]
    fn a_pi_fonts_caret_is_the_hat_over_its_letter() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_WJEC__June_2023_QP_-_Unit_1_WJEC_Maths_AS-level.pdf") else { return };
        let line = pages[3].lines.iter().find(|l| l.text.contains("find the value of")).map(|l| l.text.clone()).unwrap_or_default();
        assert!(line.contains(r"$\cos A\hat{B}C$"), "{line}");
    }

    /// WJEC prints a part label as "a)" on the heading line ("0 1 a) Using
    /// the binomial theorem …"): the line is a heading, and every question
    /// of WJEC Maths Unit 1 Jun 2023 is mapped (Q1, Q4, Q9, Q13 and Q14 were
    /// not).
    #[test]
    fn a_heading_with_a_part_label_closed_by_a_bracket_opens_its_question() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_WJEC__June_2023_QP_-_Unit_1_WJEC_Maths_AS-level.pdf") else { return };
        let map = build_layout_map(&pages);
        let numbers: Vec<u32> = map.questions.iter().map(|q| q.number).collect();
        assert_eq!(numbers, (1..=14).collect::<Vec<_>>(), "{:?}", map.anomalies);
        assert!(body(&pages, &map, 1).starts_with("0 1 a) Using the binomial theorem"), "{}", body(&pages, &map, 1));
        assert!(body(&pages, &map, 4).starts_with("0 4 a) Find the remainder"), "{}", body(&pages, &map, 4));
    }

    /// A number with a question that opens with a figure ("8 3 kg of meat
    /// costs £54", Edexcel GCSE Jun 2018 Q8) is a heading, not a quantity.
    /// (The "f" of "of" stays unknown: two subsets of Times New Roman share
    /// the page, and its code is the other's "I", of the same advance.)
    #[test]
    fn a_question_opening_with_a_quantity_is_still_a_question() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_Edexcel__June_2018_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q8 = body(&pages, &map, 8);
        assert!(q8.starts_with("8 3 kg ") && q8.contains("meat costs £54
Nina buys 2 kg of the meat.
Work out how much Nina pays."), "{q8}");
        assert!(!body(&pages, &map, 7).contains("meat costs"), "{}", body(&pages, &map, 7));
    }

    /// An MT Extra subset numbers its glyphs in its own order (the first it
    /// uses is code 0x1F): the code says nothing of the glyph, its name does.
    /// Edexcel A-level Maths Jun 2024's 0x1F is "Rbb", ℝ ("x ∈ ℝ", Q5 and
    /// Q8); FP2 Jun 2024's is "Cbb", ℂ.
    #[test]
    fn a_double_struck_letter_is_the_one_its_glyph_name_says() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let text = |pages: &[LayoutPage]| pages.iter().flat_map(|p| p.lines.iter().map(|l| l.text.clone())).collect::<Vec<_>>().join("\n");
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_Edexcel__June_2024_QP.pdf") else { return };
        let edexcel = text(&pages);
        assert!(!edexcel.contains('ℂ') && !edexcel.contains(r"\mathbb{C}"), "the paper prints no ℂ");
        assert_eq!(edexcel.matches('ℝ').count() + edexcel.matches(r"\mathbb{R}").count(), 4, "x ∈ ℝ four times");
        let Some(pages) = corpus_pages("papers/used/fp2 '24.pdf") else { return };
        let fp2 = text(&pages);
        assert!(fp2.contains('ℂ') || fp2.contains(r"\mathbb{C}"), "FP2's Cbb is still ℂ");
    }

    /// A drawing of axis-aligned boxes and arrows is a figure: OCR B Physics
    /// AS Jun 2018's blocks X and Y on their track, whose arrows say they
    /// move towards each other (Q19 and Q20's momentum turns on it). No
    /// stroke of it is oblique, it is 26 pt tall, and its boxes, arrows and
    /// track made a grid.
    #[test]
    fn a_drawing_of_boxes_and_arrows_is_a_figure() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Physics_A-level_Past-Papers_OCR-B__June_2018_QP_-_Paper_1_OCR_(B)_Physics_AS-level.pdf") else { return };
        let drawing = pages[9].figures.iter().any(|r| r[0] <= 60.0 && r[2] >= 320.0 && r[1] <= 125.0 && r[3] >= 145.0);
        assert!(drawing, "{:?}", pages[9].figures);
    }

    /// An enlarged sign is no measure of its line's size: set in its own
    /// line, the 23 pt integral on page 33 of 01_edexcel_maths_p1_ms took
    /// the line of text above it for its superscript. On the same page "Answer is ∫ 8 − 8 cos 4t + …" is one
    /// line (before, its sign made a row of its own).
    #[test]
    fn an_enlarged_sign_takes_no_line_for_its_script() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/01_edexcel_maths_p1_ms.pdf") else { return };
        let lines: Vec<&str> = pages[32].lines.iter().map(|l| l.text.as_str()).collect();
        assert!(lines.contains(&"There are other more complicated methods so look carefully at what they are doing."), "{lines:#?}");
        assert!(lines.iter().any(|l| l.starts_with("$\\int 8 - 8 \\cos 4t + 48\\sin^{2} t \\cos t \\, \\mathrm{d}t =")), "{lines:#?}");
        assert!(lines.iter().any(|l| l.starts_with("Answer is") && l.contains("\\int 8 - 8 \\cos 4t")), "{lines:#?}");
    }

    /// An enlarged sign joins the line it is centred on: WJEC Maths Unit 1
    /// Jun 2023 Q13 a) "Find ∫(4x^{-2/3} + 5x³ + 7) dx. [3]" lowers its
    /// 25 pt integral 7.4 pt. The sign made a row of its own, which took the
    /// task beside it for its scripts, and the label and allocation were left
    /// on a line before it.
    #[test]
    fn an_enlarged_sign_does_not_part_a_line() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_WJEC__June_2023_QP_-_Unit_1_WJEC_Maths_AS-level.pdf") else { return };
        let map = build_layout_map(&pages);
        let q13 = body(&pages, &map, 13);
        let line = q13.lines().find(|l| l.contains("Find")).unwrap_or_default();
        assert!(line.contains("a)") && line.trim_end().ends_with("[3]"), "{q13}");
    }

    /// White text with no ink under it is not printed, so not read: mp1_t's
    /// difficulty ratings ("(***+)", "(*****)") are set white beside each
    /// heading, and Q2's made its heading a line of maths no rule knew (Q2
    /// was merged into Q1).
    #[test]
    fn white_text_on_a_white_page_is_not_read() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/mp1_t.pdf") else { return };
        let map = build_layout_map(&pages);
        assert_eq!(map.questions.iter().map(|q| q.number).collect::<Vec<_>>(), (1..=12).collect::<Vec<_>>(), "{:?}", map.anomalies);
        for n in [1, 2, 5] {
            let b = body(&pages, &map, n);
            assert!(!b.contains("**") && b.starts_with(&format!("Question {n}")), "Q{n}: {b}");
        }
    }

    /// A white code set over a light watermark is not printed, though one
    /// letter of it lies on a stroke of the watermark: m3_centre_of_mass's
    /// answers carry hidden codes ("FM2-Q"), and "FM2" or "F" was read
    /// before ", k = 6"; "FM2-M", where the watermark is denser, before
    /// ", tan θ = 5".
    #[test]
    fn a_white_code_over_a_watermark_is_not_read() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/m3_centre_of_mass.pdf") else { return };
        for (page, answer) in [(2, "k = 6"), (20, r"\tan\theta = 5")] {
            let line = pages[page].lines.iter().find(|l| l.text.contains(answer)).map(|l| l.text.as_str()).unwrap_or_default();
            assert!(line.starts_with(','), "p{}: {line}", page + 1);
        }
    }

    /// White text on a tint is printed: the header row of the Edexcel
    /// Further CP1 mark scheme's tables, white on grey, is read.
    #[test]
    fn white_text_on_a_tint_is_read() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/02_edexcel_further_maths_cp1_ms.pdf") else { return };
        let lines: Vec<&str> = pages[5].lines.iter().map(|l| l.text.as_str()).collect();
        assert!(lines.iter().any(|t| t.contains("| Question | Scheme | Marks | AOs |")), "{lines:#?}");
    }

    /// Arrows in boxes drawn cell by cell are the boxes' entries, no
    /// drawing: Edexcel Chemistry Jun 2020 P1's orbital boxes, of which two
    /// of five became figures and took the labels under all five ("1s² 2s²
    /// 2p⁶ 3s² 3p³") out of the text.
    #[test]
    fn arrows_in_boxes_drawn_cell_by_cell_are_no_figure() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Chemistry_A-level_Past-Papers_Edexcel__June_2020_QP_-_Paper_1_Edexcel_Chemistry_AS-level.pdf") else { return };
        let lp = &pages[1];
        assert!(!lp.figures.iter().any(|r| r[1] < 436.0 && r[3] > 403.0), "{:?}", lp.figures);
        assert!(lp.lines.iter().any(|l| l.text.contains(r"2\mathrm{p}^{6}")), "the labels are text");
    }

    /// Arrows seed figures only after the drawings seeded by oblique strokes
    /// have grown: seeded with them, the y-axis of edexcel '18 p17's graph
    /// joined its arrowhead first, the graph's grid lines no longer spanned
    /// it, and its region ended at 455 pt, not at the grid's 483.
    #[test]
    fn an_axis_arrow_leaves_its_graph_whole() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/edexcel '18 edexcel.pdf") else { return };
        assert!(pages[16].figures.iter().any(|r| r[0] <= 111.0 && r[2] >= 482.0), "{:?}", pages[16].figures);
    }

    /// Empty axes a question asks to sketch on are its figure, with their
    /// labels: AQA Jun 2019 Q7(a), "By sketching the graphs … on the axes
    /// below". (Until 1.0 the card named axes it did not show.)
    #[test]
    fn empty_axes_to_sketch_on_are_a_figure() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_AQA__June_2019_QP.pdf") else { return };
        let lp = &pages[7];
        assert!(lp.figures.iter().any(|r| r[0] < 190.0 && r[2] > 398.0 && r[1] < 206.0 && r[3] > 390.0), "{:?}", lp.figures);
    }

    /// An arrow beside a drawing is part of it: OCR B Physics AS Jun 2018
    /// Q5's phasor diagrams, whose arrows were left out of their region.
    #[test]
    fn an_arrow_beside_a_drawing_is_part_of_it() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Physics_A-level_Past-Papers_OCR-B__June_2018_QP_-_Paper_1_OCR_(B)_Physics_AS-level.pdf") else { return };
        assert!(pages[2].figures.iter().any(|r| r[0] <= 108.0 && r[2] >= 287.0 && r[1] <= 484.0 && r[3] >= 610.0), "{:?}", pages[2].figures);
    }

    /// A drawing beside a figure, in its band, with nothing between them but
    /// labels, is part of it: OCR B Physics AS Jun 2018 Q16's wire X (115 by
    /// 26 pt with its dimension arrows, under a figure's 30 pt), 59 pt left of
    /// wire Y, was no figure, and its labels "L" and "wire X" question text.
    #[test]
    fn a_drawing_beside_a_figure_in_its_band_is_part_of_it() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Physics_A-level_Past-Papers_OCR-B__June_2018_QP_-_Paper_1_OCR_(B)_Physics_AS-level.pdf") else { return };
        let lp = &pages[7];
        assert!(lp.figures.iter().any(|r| r[0] <= 100.0 && r[2] >= 470.0 && r[1] <= 494.0 && r[3] >= 519.0), "{:?}", lp.figures);
        let lines: Vec<&str> = lp.lines.iter().map(|l| l.text.as_str()).collect();
        assert!(!lines.iter().any(|t| t.contains("$L$") || t.contains("wire X")), "{lines:#?}");
    }

    /// A margin's hatching is no drawing beside a figure, nor is a word drawn
    /// in outlines: edexcel '19 draws its text, and without the beside rule's
    /// arrow its Q10 option graphs took the "DO NOT WRITE IN THIS AREA" strip
    /// beside them, and graph A the question's text above it.
    #[test]
    fn a_margins_hatching_is_no_drawing_beside_a_figure() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/edexcel '19 edexcel.pdf") else { return };
        assert!(pages[6].figures.iter().all(|r| r[0] >= 90.0 && r[1] >= 120.0), "{:?}", pages[6].figures);
    }

    /// A dimension line beside a drawing is part of it, as one under it is:
    /// Edexcel GCSE Jun 2022 Q28's "4x" arrow, 17 pt left of rectangle STUV,
    /// was left out of its figure, and its label read as question text.
    #[test]
    fn a_dimension_line_beside_a_drawing_is_part_of_it() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_Edexcel__June_2022_QP.pdf") else { return };
        let lp = &pages[17];
        assert!(lp.figures.iter().any(|r| r[0] <= 160.0 && r[2] >= 430.0 && r[1] <= 140.0 && r[3] >= 270.0), "{:?}", lp.figures);
        let lines: Vec<&str> = lp.lines.iter().map(|l| l.text.as_str()).collect();
        assert!(!lines.iter().any(|t| t.contains("4x")), "{lines:#?}");
    }

    /// A drawing an arrow points from is part of the arrow's figure:
    /// Chemistry Edexcel Jun 2024 P3's cyclohexene, before "Step 1, HBr" and
    /// the arrow to bromocyclohexane, was left out of its region.
    #[test]
    fn a_drawing_at_an_arrows_end_is_part_of_its_figure() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Chemistry_A-level_Past-Papers_Edexcel__June_2024_QP_-_Paper_3_Edexcel_Chemistry_A-level.pdf") else { return };
        assert!(pages[13].figures.iter().any(|r| r[0] <= 72.0 && r[2] >= 300.0 && r[1] <= 117.0 && r[3] >= 160.0), "{:?}", pages[13].figures);
    }

    /// A chart's data labels at different heights are no label row and its
    /// gap: Edexcel-A Economics Jun 2021 Q5's bar chart read "3.41
    /// ${}^{3}.^{54}$ 3.38 3.50", its labels merged into one line.
    #[test]
    fn a_charts_data_labels_are_no_label_row() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Economics_A-level_Past-Papers_Edexcel-A__June_2021_QP_-_Paper_2_Edexcel_(A)_Economics_A-level.pdf") else { return };
        // (They are print of the chart's picture, not lines of the card.)
        let lines: Vec<&str> = pages[9].lines.iter().chain(&pages[9].furniture).map(|l| l.text.as_str()).collect();
        assert!(!pages[9].lines.iter().any(|l| l.text.contains("3.54")), "{lines:#?}");
        // Each label is a line at its own height: "3.54" and "3.38" alone,
        // "3.41" with the "3.50" printed at its height.
        assert!(!lines.iter().any(|t| t.contains("^{54}")), "{lines:#?}");
        assert!(lines.contains(&"3.54") && lines.contains(&"3.38") && lines.contains(&"3.41\t3.50"), "{lines:#?}");
        assert!(!lines.iter().any(|t| t.contains("3.41") && (t.contains("54") || t.contains("3.38"))), "{lines:#?}");
    }

    /// A fraction set in the gap of its sentence, off its baseline, is in
    /// that line: physics '18 Q9, "What is the ratio (mass of gas in X)/(mass
    /// of gas in Y) ?", whose fraction was a line of its own.
    #[test]
    fn a_fraction_in_its_sentences_gap_is_in_its_line() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/physics '18.pdf") else { return };
        let lines: Vec<&str> = pages[22].lines.iter().map(|l| l.text.as_str()).collect();
        assert!(lines.iter().any(|t| t.starts_with("What is the ratio") && t.contains(r"\frac{") && t.trim_end().ends_with('?')), "{lines:#?}");
    }

    /// A table among outlined letters is no figure: edexcel '19 draws its
    /// text as outlines, and Q17(b)(ii)'s table of grating spacings
    /// ("d/10⁻⁶ m 1.0 1.7 2.0 3.3") became a figure, its values lost.
    #[test]
    fn a_table_among_outlined_letters_is_no_figure() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/edexcel '19 edexcel.pdf") else { return };
        assert!(!pages[20].figures.iter().any(|r| r[1] < 100.0 && r[3] > 80.0), "{:?}", pages[20].figures);
    }

    /// An answer grid's arrowed axes are its borders: Nov 2024 Q1's grid
    /// reaches its y-axis, and the title under its x-axis ("Time (t
    /// minutes)") is the grid's, not question text.
    #[test]
    fn an_answer_grids_arrowed_axes_are_its_borders() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Nov 2024 QP.pdf") else { return };
        let lines: Vec<&str> = pages[1].lines.iter().map(|l| l.text.as_str()).collect();
        assert!(!lines.iter().any(|t| t.starts_with("Time $(t$ minutes)")), "{lines:#?}");
        let title = pages[1].furniture.iter().find(|l| l.text.starts_with("Time $(t$ minutes)"));
        assert_eq!(title.map(|l| l.furniture), Some(Some(FurnitureKind::AnswerLine)), "{:#?}", pages[1].furniture);
    }

    /// A paper that prints no question number, over a task in lettered parts
    /// with allocations after "Answer all questions.", is one question: WJEC
    /// Physics Unit 5 Jun 2024's practical task, 25 marks (it gave no card).
    #[test]
    fn a_task_with_no_question_number_is_one_question() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Physics_A-level_Past-Papers_WJEC-Wales__June_2024_QP_-_Unit_5_(Examination_1)_WJEC_Physics_A-level.pdf") else { return };
        assert!(build_layout_map(&pages).questions.is_empty());
        let map = LayoutMap { questions: unnumbered_task(&pages).into_iter().collect(), ..Default::default() };
        let b = body(&pages, &map, 1);
        assert!(b.starts_with("You are asked to investigate how the resistance"), "{b}");
        assert_eq!(printed_allocations(&b), 25, "{b}");
    }

    /// An allocation in brackets alone ("[3]") is never a figure's label,
    /// however near the drawing: OCR A Chemistry Jun 2017 Q18 prints 14
    /// marks, and the [3] under its flowchart was lost (11).
    #[test]
    fn an_allocation_beside_a_drawing_is_no_label() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Chemistry_A-level_Past-Papers_OCR-A__June_2017_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        assert_eq!(printed_allocations(&body(&pages, &map, 18)), 14, "{}", body(&pages, &map, 18));
    }

    /// A part's expression set a little below its label and its allocation,
    /// in the gap between them, is their line: WJEC Maths Unit 1 Jun 2019 Q7
    /// b) "2√(6b²)/√2 − √27 + √192 [3]" (3.2 pt below; it followed the
    /// allocation).
    #[test]
    fn an_expression_between_its_label_and_its_allocation_is_their_line() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_WJEC__June_2019_QP_-_Unit_1_WJEC_Maths_AS-level.pdf") else { return };
        let map = build_layout_map(&pages);
        let q7 = body(&pages, &map, 7);
        let line = q7.lines().find(|l| l.contains(r"\sqrt{192}")).unwrap_or_default();
        assert!(line.starts_with(r"$\mathbf{b})") && line.trim_end().ends_with("[3]"), "{q7}");
    }

    /// A glyph its text object's clip path leaves out of sight is not
    /// printed, so not read: Edexcel Jun 2024's MathType equations repeat
    /// the "f(x) =" set beside them as text, clipped out (Q1, Q3 and Q5 read
    /// "gg((xx)) ==", "ff((xx)) ==").
    #[test]
    fn a_glyph_clipped_out_of_sight_is_not_read() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_Edexcel__June_2024_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        for n in [1, 3, 5] {
            let b = body(&pages, &map, n);
            assert!(!b.contains("((xx") && !b.contains("==") && !b.contains("ff(") && !b.contains("gg("), "Q{n}: {b}");
        }
    }

    /// An AES-encrypted paper's minus signs, named only in its encrypted
    /// font dictionaries, are read: AQA Further Jun 2021 Q1's "Var(4X − 2)"
    /// (before, its strict card read "Var(4X 2)": the unnamed bar became a
    /// rule).
    #[test]
    fn an_encrypted_papers_minus_signs_are_read() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_AQA-Further__June_2021_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q1 = body(&pages, &map, 1);
        assert!(q1.contains("Var(4X − 2)"), "{q1}");
    }

    /// A fraction under a radical's bar is built before the radical, though
    /// the bar, set in glyph pieces, ends a little short of the fraction's:
    /// AQA Jun 2021 Q7(c)'s "x_{n+1} = √(x_n − 1 + 3/x_n)", whose minus
    /// signs its encrypted font dictionaries name.
    #[test]
    fn a_fraction_under_a_radicals_bar_is_built_first() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_AQA__June_2021_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q7 = body(&pages, &map, 7);
        assert!(q7.contains(r"\sqrt{x_n - 1 + \frac{3}{x_n}}"), "{q7}");
        // Its first page has no letter but "x", which tells no italic face from
        // an upright one: the letters of the pages after it do.
        assert!(q7.contains(r"$x^{2} = x^{3} + x - 3$ has a single solution, $x = \alpha$"), "{q7}");
    }

    /// Advent 3B2's maths, Greek and symbol fonts read as their glyphs'
    /// outlines draw them (AQA Further Jun 2019): bracket pieces and tall
    /// brackets, braces and a bar, a radical's overbar in pieces, a ratio
    /// colon, α β γ ε μ and the degree sign. No glyph of its questions is
    /// unknown.
    #[test]
    fn advent_fonts_read_as_their_outlines_draw() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_AQA-Further__June_2019_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        for q in &map.questions {
            let b = question_body(&pages, q).text;
            assert!(!b.contains(UNKNOWN_GLYPH), "Q{}: {b}", q.number);
        }
        let q = |n: u32| body(&pages, &map, n);
        assert!(q(1).contains(r"the set $\{x : |x| < 1\}$ as its"), "{}", q(1));
        assert!(q(5).contains(r"\begin{bmatrix}1 \\ 1 \\ 1\end{bmatrix} = 7") && q(5).contains("0.1°"), "{}", q(5));
        assert!(q(11).contains(r"$x \frac{\mathrm{d}y}{\mathrm{d}x} - 2y = \frac{x^{3}}{\sqrt{4 - 2x - x^{2}}}$"), "{}", q(11));
        assert!(q(13).contains(r"\alpha^{2} + \beta^{2} + \gamma^{2}"), "{}", q(13));
        assert!(q(14).contains(r"9m\varepsilon"), "{}", q(14));
    }

    /// A fraction set at an integral sign's top is its upper limit, though
    /// its π is set at the text's size (Advent's π, x-height tall, is no
    /// taller there than the 3 under it): AQA Further Jun 2019 Q8(c)'s
    /// "∫₀^{π/3} sin⁵θ dθ", not a line of its own above the integral.
    #[test]
    fn a_fraction_at_an_integrals_top_is_its_upper_limit() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_AQA-Further__June_2019_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q8 = body(&pages, &map, 8);
        assert!(q8.contains(r"\int_{0}^{\frac{\pi}{3}} \sin^{5} \theta"), "{q8}");
    }

    /// A superscript set at the text's own size, raised a third of an em and
    /// tight after its base, is a superscript still: AQA Further Jun 2019 Q9's
    /// "in the form re^{iθ}" (its i at 12 pt raised 3.9 pt, beside a 9.5 pt
    /// θ), not a line of its own that sorts before Q9's heading into Q8.
    #[test]
    fn a_superscript_at_the_texts_own_size_is_still_one() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_A-level_Papers_AQA-Further__June_2019_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q9 = body(&pages, &map, 9);
        assert!(q9.contains(r"in the form $r\mathrm{e}^{\mathrm{i}\theta}$ where"), "{q9}");
        let q8 = body(&pages, &map, 8);
        assert!(!q8.contains(r"\mathrm{i}_{\theta}"), "{q8}");
    }

    /// A script follows its exponent to its line when the exponent's row
    /// moved there piece by piece: mp1_t Q10's "(e²)^{x² − 4x + 5}", whose
    /// square on x (7.2 pt, raised 5 pt over the 9 pt exponent) was a line of
    /// its own above the equation, leaving "x − 4x + 5" in the exponent. The
    /// exponent's row also held the square of "(x − 2)²", which went by way
    /// of its bracket's row.
    #[test]
    fn a_script_follows_an_exponent_moved_piece_by_piece() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/mp1_t.pdf") else { return };
        let lines: Vec<&str> = pages[4].lines.iter().map(|l| l.text.as_str()).collect();
        assert!(!lines.iter().any(|t| t.trim() == "2"), "{lines:#?}");
        assert!(lines.iter().any(|t| t.contains(r"\right)^{x^{2}")), "{lines:#?}");
    }

    /// MT Extra's U+F061, a code of the font's own cmap (its glyph's outline
    /// an arrow from a bar), is ↦: Edexcel IGCSE Jun 2022 Q14's "f : x ↦ …",
    /// and "f⁻¹ : x ↦" twice more.
    #[test]
    fn a_maps_to_arrow_is_read_as_one() {
        let _guard = crate::pdf_render::pdfium_test_lock();
        let Some(pages) = corpus_pages("papers/used/Maths_GCSE_Past-Papers_Edexcel-IGCSE-A__June_2022_QP.pdf") else { return };
        let map = build_layout_map(&pages);
        let q14 = body(&pages, &map, 14);
        assert_eq!(q14.matches(r"\mapsto").count(), 3, "{q14}");
        assert!(!q14.contains(UNKNOWN_GLYPH), "{q14}");
    }
}

/// The rules that decide how a card reads, each on a page set by hand.
#[cfg(test)]
#[path = "layout_format_tests.rs"]
mod format_tests;
