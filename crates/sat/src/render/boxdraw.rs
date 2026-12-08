//! Box drawing (U+2500–U+257F) and block elements (U+2580–U+259F), drawn
//! in code so that lines and blocks join across cells without gaps
//! (ADR 0006; the golden screenshots showed gaps with font glyphs). The
//! idea comes from Ghostty's documentation; no code was read.
//!
//! All positions are whole device pixels. Lines: light = the underline
//! thickness, heavy = twice that, double = two light lines with a light
//! gap. Each line character is described by its four arms (up, right,
//! down, left). Arcs and diagonals are stroked paths.
//!
//! Character names: <https://www.unicode.org/charts/PDF/U2500.pdf>,
//! <https://www.unicode.org/charts/PDF/U2580.pdf>.

use gtk::{gdk, graphene, gsk, prelude::*};

use super::model::CellMetrics;

/// The weight of one arm of a line character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Weight {
    None,
    Light,
    Heavy,
    Double,
}

/// Arms of U+2500..=U+257F in the order up, right, down, left: `.` none,
/// `l` light, `h` heavy, `d` double. `*` marks characters drawn otherwise
/// (dashes, arcs, diagonals).
const ARMS: [&str; 128] = [
    ".l.l", ".h.h", "l.l.", "h.h.", "*", "*", "*", "*", // 2500
    "*", "*", "*", "*", ".ll.", ".hl.", ".lh.", ".hh.", // 2508
    "..ll", "..lh", "..hl", "..hh", "ll..", "lh..", "hl..", "hh..", // 2510
    "l..l", "l..h", "h..l", "h..h", "lll.", "lhl.", "hll.", "llh.", // 2518
    "hlh.", "hhl.", "lhh.", "hhh.", "l.ll", "l.lh", "h.ll", "l.hl", // 2520
    "h.hl", "h.lh", "l.hh", "h.hh", ".lll", ".llh", ".hll", ".hlh", // 2528
    ".lhl", ".lhh", ".hhl", ".hhh", "ll.l", "ll.h", "lh.l", "lh.h", // 2530
    "hl.l", "hl.h", "hh.l", "hh.h", "llll", "lllh", "lhll", "lhlh", // 2538
    "hlll", "llhl", "hlhl", "hllh", "hhll", "llhh", "lhhl", "hhlh", // 2540
    "lhhh", "hlhh", "hhhl", "hhhh", "*", "*", "*", "*", // 2548
    ".d.d", "d.d.", ".dl.", ".ld.", ".dd.", "..ld", "..dl", "..dd", // 2550
    "ld..", "dl..", "dd..", "l..d", "d..l", "d..d", "ldl.", "dld.", // 2558
    "ddd.", "l.ld", "d.dl", "d.dd", ".dld", ".ldl", ".ddd", "ld.d", // 2560
    "dl.l", "dd.d", "ldld", "dldl", "dddd", "*", "*", "*", // 2568
    "*", "*", "*", "*", "...l", "l...", ".l..", "..l.", // 2570
    "...h", "h...", ".h..", "..h.", ".h.l", "l.h.", ".l.h", "h.l.", // 2578
];

/// True for the characters that this module draws.
pub(crate) fn is_drawn(c: char) -> bool {
    ('\u{2500}'..='\u{259f}').contains(&c)
}

/// What one character needs for drawing: the cell rectangle in device
/// pixels and the colors.
pub(crate) struct BoxCell<'a> {
    /// Left edge of the cell, in device pixels.
    pub(crate) left: f64,
    /// Width of the cell (two columns for a wide cell), in device pixels.
    pub(crate) width: f64,
    /// Line and block color.
    pub(crate) fg: &'a gdk::RGBA,
    /// The cell background, for the gap inside double lines.
    pub(crate) bg: &'a gdk::RGBA,
}

/// Draws `c` into `sub` at the top of the row. Does nothing for other
/// characters.
pub(crate) fn draw(sub: &gtk::Snapshot, m: &CellMetrics, c: char, cell: &BoxCell<'_>) {
    let code = u32::from(c);
    let painter = Painter {
        sub,
        m,
        left: cell.left,
        w: cell.width,
        h: f64::from(m.height),
        light: f64::from(m.line_thickness.max(1)),
    };
    match code {
        0x2504..=0x250b | 0x254c..=0x254f => painter.dashes(code, cell.fg),
        0x256d..=0x2570 => painter.arc(code, cell.fg),
        0x2571..=0x2573 => painter.diagonals(code, cell.fg),
        0x2500..=0x257f => {
            let arms = ARMS
                .get((code - 0x2500) as usize)
                .and_then(|s| parse_arms(s));
            if let Some(arms) = arms {
                painter.lines(arms, cell.fg, cell.bg);
            }
        }
        0x2580..=0x259f => painter.block(code, cell.fg),
        _ => {}
    }
}

fn parse_arms(s: &str) -> Option<[Weight; 4]> {
    let mut out = [Weight::None; 4];
    let mut chars = s.chars();
    for arm in &mut out {
        *arm = match chars.next()? {
            'l' => Weight::Light,
            'h' => Weight::Heavy,
            'd' => Weight::Double,
            '.' => Weight::None,
            _ => return None,
        };
    }
    Some(out)
}

/// The arms of a line character on one axis, as the other axis sees
/// them. All values are device pixels across the axis.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about the arms"
)]
struct Axis {
    /// One of the arms is double.
    double: bool,
    /// One of the arms is light or heavy.
    single: bool,
    /// Both arms are double.
    both_double: bool,
    /// Both arms are light or heavy: one straight line.
    through_single: bool,
    /// Start and thickness of the widest single line.
    band: (f64, f64),
    /// Start of the outer stroke of a double line.
    outer: f64,
    /// Start of the gap inside a double line.
    gap: f64,
    /// The middle.
    mid: f64,
}

/// Draws into one cell, in device pixels relative to the cell.
struct Painter<'a> {
    sub: &'a gtk::Snapshot,
    m: &'a CellMetrics,
    left: f64,
    w: f64,
    h: f64,
    light: f64,
}

/// Start of a band of thickness `t` centered in `dim`, on whole pixels.
fn centered(dim: f64, t: f64) -> f64 {
    ((dim - t) / 2.0).floor()
}

impl Painter<'_> {
    fn rect(&self, color: &gdk::RGBA, x0: f64, y0: f64, x1: f64, y1: f64) {
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let m = self.m;
        self.sub.append_color(
            color,
            &graphene::Rect::new(
                m.logical(self.left + x0),
                m.logical(y0),
                m.logical(x1 - x0),
                m.logical(y1 - y0),
            ),
        );
    }

    fn thickness(&self, weight: Weight) -> f64 {
        match weight {
            Weight::None => 0.0,
            Weight::Light => self.light,
            Weight::Heavy => 2.0 * self.light,
            Weight::Double => 3.0 * self.light,
        }
    }

    /// The arms on one axis (`a` and `b`: up and down, or left and
    /// right), seen from the other axis. `dim` is the cell size across
    /// the axis.
    fn axis(&self, a: Weight, b: Weight, dim: f64) -> Axis {
        let t = self.light;
        let single = |w: Weight| matches!(w, Weight::Light | Weight::Heavy);
        let thick = self.thickness(a).max(self.thickness(b));
        Axis {
            double: a == Weight::Double || b == Weight::Double,
            single: single(a) || single(b),
            both_double: a == Weight::Double && b == Weight::Double,
            through_single: single(a) && single(b),
            band: (centered(dim, thick), thick),
            outer: centered(dim, 3.0 * t),
            gap: centered(dim, t),
            mid: (dim / 2.0).floor(),
        }
    }

    /// Lines with up to four arms.
    fn lines(&self, arms: [Weight; 4], fg: &gdk::RGBA, bg: &gdk::RGBA) {
        let [up, right, down, left] = arms;
        // `vert` describes the vertical arms across the width; `horz` the
        // horizontal arms across the height.
        let vert = self.axis(up, down, self.w);
        let horz = self.axis(left, right, self.h);
        self.double_arms(arms, fg, bg, &vert, &horz);
        self.single_arms(arms, fg, &vert, &horz);
    }

    /// Double arms: a bar three lines wide, then the gap in its middle in
    /// the background color.
    fn double_arms(
        &self,
        arms: [Weight; 4],
        fg: &gdk::RGBA,
        bg: &gdk::RGBA,
        vert: &Axis,
        horz: &Axis,
    ) {
        let [up, right, down, left] = arms;
        let (w, h, t) = (self.w, self.h, self.light);
        let (ox, oy) = (vert.outer, horz.outer);
        // A double arm reaches over the other axis: over its double line,
        // or over its single line.
        let reach = |other: &Axis| {
            if other.single && !other.double {
                other.band
            } else {
                (other.outer, 3.0 * t)
            }
        };
        let (hx, hw) = reach(vert);
        let (vy, vh) = reach(horz);
        // The gap stops at a single line of the other axis, and runs into
        // the middle of a double one.
        let gap = |other: &Axis| {
            if other.single && !other.double {
                (other.band.0 + other.band.1, other.band.0)
            } else {
                (other.gap, other.gap + t)
            }
        };
        let (gx0, gx1) = gap(vert);
        let (gy0, gy1) = gap(horz);
        let double = |a: Weight| a == Weight::Double;
        // All bars first: a bar must not cover the gap of another arm.
        if double(right) {
            self.rect(fg, hx, oy, w, oy + 3.0 * t);
        }
        if double(left) {
            self.rect(fg, 0.0, oy, hx + hw, oy + 3.0 * t);
        }
        if double(down) {
            self.rect(fg, ox, vy, ox + 3.0 * t, h);
        }
        if double(up) {
            self.rect(fg, ox, 0.0, ox + 3.0 * t, vy + vh);
        }
        if double(right) {
            self.rect(bg, gx0, oy + t, w, oy + 2.0 * t);
        }
        if double(left) {
            self.rect(bg, 0.0, oy + t, gx1, oy + 2.0 * t);
        }
        if double(down) {
            self.rect(bg, ox + t, gy0, ox + 2.0 * t, h);
        }
        if double(up) {
            self.rect(bg, ox + t, 0.0, ox + 2.0 * t, gy1);
        }
    }

    /// Light and heavy arms. Against a double line, a single arm stops at
    /// the near stroke when the double line goes on to both sides (a tee),
    /// and at the far stroke otherwise (a corner). Two single arms on one
    /// axis across a double line form one straight line.
    fn single_arms(&self, arms: [Weight; 4], fg: &gdk::RGBA, vert: &Axis, horz: &Axis) {
        let [up, right, down, left] = arms;
        let (w, h, t) = (self.w, self.h, self.light);
        // Where a single arm meets the other axis: (end of the up or left
        // arm, start of the down or right arm). `None`: the other axis has
        // no arms, so the arm reaches just past the center by itself.
        let meet = |own: &Axis, other: &Axis| {
            if other.double {
                let o = other.outer;
                Some(if own.through_single {
                    (other.mid, other.mid)
                } else if other.both_double {
                    (o + t, o + 2.0 * t)
                } else {
                    (o + 3.0 * t, o)
                })
            } else if other.single {
                Some((other.band.0 + other.band.1, other.band.0))
            } else {
                None
            }
        };
        let single = |a: Weight| matches!(a, Weight::Light | Weight::Heavy);
        let v_meet = meet(vert, horz);
        let h_meet = meet(horz, vert);
        if single(up) {
            let s = self.thickness(up);
            let x = centered(w, s);
            self.rect(
                fg,
                x,
                0.0,
                x + s,
                v_meet.map_or(centered(h, s) + s, |m| m.0),
            );
        }
        if single(down) {
            let s = self.thickness(down);
            let x = centered(w, s);
            self.rect(fg, x, v_meet.map_or(centered(h, s), |m| m.1), x + s, h);
        }
        if single(left) {
            let s = self.thickness(left);
            let y = centered(h, s);
            self.rect(
                fg,
                0.0,
                y,
                h_meet.map_or(centered(w, s) + s, |m| m.0),
                y + s,
            );
        }
        if single(right) {
            let s = self.thickness(right);
            let y = centered(h, s);
            self.rect(fg, h_meet.map_or(centered(w, s), |m| m.1), y, w, y + s);
        }
    }

    /// Dashed lines: U+2504–U+250B (3 or 4 dashes) and U+254C–U+254F
    /// (2 dashes).
    fn dashes(&self, code: u32, fg: &gdk::RGBA) {
        let (count, vertical, heavy) = match code {
            0x2504 => (3, false, false),
            0x2505 => (3, false, true),
            0x2506 => (3, true, false),
            0x2507 => (3, true, true),
            0x2508 => (4, false, false),
            0x2509 => (4, false, true),
            0x250a => (4, true, false),
            0x250b => (4, true, true),
            0x254c => (2, false, false),
            0x254d => (2, false, true),
            0x254e => (2, true, false),
            _ => (2, true, true),
        };
        let s = if heavy { 2.0 * self.light } else { self.light };
        let len = if vertical { self.h } else { self.w };
        let slot = len / f64::from(count);
        let gap = (slot / 3.0).round().max(1.0);
        for i in 0..count {
            let a = (f64::from(i) * slot).floor() + (gap / 2.0).floor();
            let b = (f64::from(i + 1) * slot).floor() - (gap / 2.0).ceil();
            if vertical {
                let x = centered(self.w, s);
                self.rect(fg, x, a, x + s, b);
            } else {
                let y = centered(self.h, s);
                self.rect(fg, a, y, b, y + s);
            }
        }
    }

    /// Rounded corners U+256D–U+2570: two straight pieces joined by a
    /// quarter circle, stroked with the light thickness.
    fn arc(&self, code: u32, fg: &gdk::RGBA) {
        let m = self.m;
        let t = self.light;
        // Line centers.
        let cx = centered(self.w, t) + t / 2.0;
        let cy = centered(self.h, t) + t / 2.0;
        let r = (self.w.min(self.h) / 2.0).floor().max(1.0);
        // (vertical end, horizontal end): +1 = down / right, -1 = up / left.
        let (vy, hx) = match code {
            0x256d => (1.0, 1.0),
            0x256e => (1.0, -1.0),
            0x256f => (-1.0, -1.0),
            _ => (-1.0, 1.0),
        };
        let edge_y = if vy > 0.0 { self.h } else { 0.0 };
        let edge_x = if hx > 0.0 { self.w } else { 0.0 };
        let p = |x: f64, y: f64| (m.logical(self.left + x), m.logical(y));
        let builder = gsk::PathBuilder::new();
        let (x, y) = p(cx, edge_y);
        builder.move_to(x, y);
        let (x, y) = p(cx, cy + vy * r);
        builder.line_to(x, y);
        let (x1, y1) = p(cx, cy);
        let (x2, y2) = p(cx + hx * r, cy);
        builder.conic_to(x1, y1, x2, y2, std::f32::consts::FRAC_1_SQRT_2);
        let (x, y) = p(edge_x, cy);
        builder.line_to(x, y);
        let stroke = gsk::Stroke::new(m.logical(t));
        self.sub.append_stroke(&builder.to_path(), &stroke, fg);
    }

    /// Diagonals U+2571–U+2573, from corner to corner.
    fn diagonals(&self, code: u32, fg: &gdk::RGBA) {
        let m = self.m;
        let builder = gsk::PathBuilder::new();
        let p = |x: f64, y: f64| (m.logical(self.left + x), m.logical(y));
        if code != 0x2572 {
            let (x, y) = p(self.w, 0.0);
            builder.move_to(x, y);
            let (x, y) = p(0.0, self.h);
            builder.line_to(x, y);
        }
        if code != 0x2571 {
            let (x, y) = p(0.0, 0.0);
            builder.move_to(x, y);
            let (x, y) = p(self.w, self.h);
            builder.line_to(x, y);
        }
        let stroke = gsk::Stroke::new(m.logical(self.light));
        self.sub.append_stroke(&builder.to_path(), &stroke, fg);
    }

    /// Block elements U+2580–U+259F.
    fn block(&self, code: u32, fg: &gdk::RGBA) {
        let (w, h) = (self.w, self.h);
        let eighth_h = |n: u32| (h * f64::from(n) / 8.0).round();
        let eighth_w = |n: u32| (w * f64::from(n) / 8.0).round();
        let half_w = (w / 2.0).round();
        let half_h = (h / 2.0).round();
        match code {
            0x2580 => self.rect(fg, 0.0, 0.0, w, half_h),
            0x2581..=0x2588 => self.rect(fg, 0.0, h - eighth_h(code - 0x2580), w, h),
            0x2589..=0x258f => self.rect(fg, 0.0, 0.0, eighth_w(0x2590 - code), h),
            0x2590 => self.rect(fg, half_w, 0.0, w, h),
            0x2591..=0x2593 => {
                let mut shade = *fg;
                shade.set_alpha(fg.alpha() * (code - 0x2590) as f32 / 4.0);
                self.rect(&shade, 0.0, 0.0, w, h);
            }
            0x2594 => self.rect(fg, 0.0, 0.0, w, eighth_h(1)),
            0x2595 => self.rect(fg, w - eighth_w(1), 0.0, w, h),
            _ => {
                // Quadrants: bit 1 upper left, 2 upper right, 4 lower left,
                // 8 lower right.
                let bits = match code {
                    0x2596 => 4,
                    0x2597 => 8,
                    0x2598 => 1,
                    0x2599 => 13,
                    0x259a => 9,
                    0x259b => 7,
                    0x259c => 11,
                    0x259d => 2,
                    0x259e => 6,
                    _ => 14,
                };
                for (bit, x0, y0, x1, y1) in [
                    (1, 0.0, 0.0, half_w, half_h),
                    (2, half_w, 0.0, w, half_h),
                    (4, 0.0, half_h, half_w, h),
                    (8, half_w, half_h, w, h),
                ] {
                    if bits & bit != 0 {
                        self.rect(fg, x0, y0, x1, y1);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_character_has_arms_or_a_special_drawing() {
        for (i, s) in ARMS.iter().enumerate() {
            let code = 0x2500 + i as u32;
            let special = matches!(code, 0x2504..=0x250b | 0x254c..=0x254f | 0x256d..=0x2573);
            assert_eq!(*s == "*", special, "U+{code:04X}");
            if !special {
                let arms = parse_arms(s).unwrap_or_else(|| panic!("U+{code:04X}: {s}"));
                assert!(arms.iter().any(|a| *a != Weight::None), "U+{code:04X}");
            }
        }
    }

    #[test]
    fn table_spot_checks() {
        use Weight::{Double as D, Heavy as H, Light as L, None as N};
        let arms = |c: char| parse_arms(ARMS[(u32::from(c) - 0x2500) as usize]).unwrap();
        assert_eq!(arms('┼'), [L, L, L, L]);
        assert_eq!(arms('┏'), [N, H, H, N]);
        assert_eq!(arms('┭'), [N, L, L, H]);
        assert_eq!(arms('╆'), [L, H, H, L]);
        assert_eq!(arms('╔'), [N, D, D, N]);
        assert_eq!(arms('╡'), [L, N, L, D]);
        assert_eq!(arms('╫'), [D, L, D, L]);
        assert_eq!(arms('╿'), [H, N, L, N]);
    }

    #[test]
    fn drawn_range() {
        assert!(is_drawn('─') && is_drawn('╿') && is_drawn('▀') && is_drawn('▟'));
        assert!(!is_drawn('a') && !is_drawn('\u{24ff}') && !is_drawn('\u{25a0}'));
    }
}
