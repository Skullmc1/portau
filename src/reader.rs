//! Reads a Portau table from a picture of the game. Every place is measured on a 2560 x 1440
//! picture; the camera stands still during a match, so the cards are always in the same spots.

use crate::capture::Picture;
use crate::rules::*;
use std::sync::OnceLock;

pub type Quad = [[f32; 2]; 4];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Slot {
    Empty,
    Card,
    Joker,
    Unsure,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reading {
    pub board: [Slot; 13],
    /// Yours, then theirs, left to right. None where a card could not be read.
    pub hands: [[Option<u8>; 4]; 2],
    /// The same, with the likeliest card where one lies but could not be read for certain.
    pub likely: [[Option<u8>; 4]; 2],
    /// How far each of your cards has moved over for gaps left by trades, see `moved`.
    pub steps: [i32; 4],
    /// 0 when it is your turn, 1 when it is theirs.
    pub turn: u8,
    pub score: [Option<i16>; 2],
}

impl Reading {
    pub fn complete(&self) -> bool {
        !self.board.contains(&Slot::Unsure) && self.hands.iter().flatten().all(|c| c.is_some()) && self.score.iter().all(|s| s.is_some())
    }

    /// The likeliest table when parts do not read. Scores come from the last known position.
    pub fn best(&self, score: [i16; 2]) -> Reading {
        Reading {
            board: self.board.map(|b| if b == Slot::Unsure { Slot::Card } else { b }),
            hands: self.likely,
            score: std::array::from_fn(|p| self.score[p].or(Some(score[p]))),
            ..*self
        }
    }
}

/// Corners go top left, top right, bottom right, bottom left.
pub fn board_quad(slot: usize) -> Quad {
    let k = slot as f32 - 1.0;
    [[351.0 + 172.7 * k, 626.0], [478.5 + 172.7 * k, 626.0], [442.0 + 180.6 * k, 775.0], [307.0 + 180.6 * k, 775.0]]
}
pub const HANDS: [[Quad; 4]; 2] = [
    [
        [[842.0, 1054.0], [1048.0, 1031.0], [1064.0, 1302.0], [853.0, 1329.0]],
        [[1065.0, 1028.0], [1272.0, 1018.0], [1282.0, 1292.0], [1063.0, 1301.0]],
        [[1289.0, 1017.0], [1493.0, 1024.0], [1487.0, 1301.0], [1278.0, 1292.0]],
        [[1516.0, 1029.0], [1718.0, 1053.0], [1705.0, 1331.0], [1484.0, 1302.0]],
    ],
    [
        [[917.0, 322.0], [1047.0, 322.0], [1034.0, 457.0], [899.0, 457.0]],
        [[1117.0, 322.0], [1247.0, 322.0], [1246.0, 457.0], [1110.0, 457.0]],
        [[1317.0, 322.0], [1446.0, 322.0], [1456.0, 457.0], [1320.0, 457.0]],
        [[1517.0, 322.0], [1648.0, 322.0], [1666.0, 457.0], [1530.0, 457.0]],
    ],
];
/// Where a card of a hand lies when gaps have pushed it `steps` half gaps to the right.
pub fn moved(hand: usize, i: usize, steps: i32) -> Quad {
    let q = HANDS[hand][i];
    let dx = steps as f32 * if hand == 0 { 53.0 } else { 34.0 };
    // Along the fan, not straight sideways.
    let slope = (q[1][1] - q[0][1]) / (q[1][0] - q[0][0]);
    q.map(|p| [p[0] + dx, p[1] + dx * slope])
}
pub const TRADE: Quad = [[2055.0, 995.0], [2230.0, 995.0], [2272.0, 1195.0], [2095.0, 1195.0]];
pub const DISCARD: Quad = [[1995.0, 1236.0], [2390.0, 1236.0], [2390.0, 1280.0], [1995.0, 1280.0]];

/// Where the 2560 x 1440 layout sits in a window of another size: scale, left, top.
pub fn fit(w: u32, h: u32) -> (f32, f32, f32) {
    let s = (w as f32 / 2560.0).min(h as f32 / 1440.0);
    (s, (w as f32 - 2560.0 * s) / 2.0, (h as f32 - 1440.0 * s) / 2.0)
}

/// A grey picture with bigger numbers for darker ink, or a template made ready for comparing.
struct Grey {
    w: usize,
    h: usize,
    v: Vec<f32>,
}

struct Template {
    x: usize,
    y: usize,
    grey: Grey,
}

struct Templates {
    middle: Vec<Template>,
    corner: Vec<Template>,
    column: Template,
    art: Template,
    words: Vec<Template>,
    digits: Vec<Template>,
}

fn templates() -> &'static Templates {
    static T: OnceLock<Templates> = OnceLock::new();
    T.get_or_init(|| {
        let mut rest: &[u8] = include_bytes!("glyphs.bin");
        let mut take = |x: usize, y: usize, w: usize, h: usize| {
            let (now, later) = rest.split_at(w * h);
            rest = later;
            let mean = now.iter().map(|v| *v as f32).sum::<f32>() / now.len() as f32;
            let size = now.iter().map(|v| (*v as f32 - mean).powi(2)).sum::<f32>().sqrt();
            Template { x, y, grey: Grey { w, h, v: now.iter().map(|v| (*v as f32 - mean) / size).collect() } }
        };
        Templates {
            middle: (0..10).map(|_| take(36, 32, 48, 56)).collect(),
            corner: (0..3).map(|_| take(4, 4, 14, 20)).collect(),
            column: take(1, 3, 16, 82),
            art: take(9, 7, 42, 72),
            words: (0..2).map(|_| take(0, 0, 174, 36)).collect(),
            digits: (0..10).map(|_| take(0, 0, 16, 24)).collect(),
        }
    })
}

/// How well the template matches at this place in the picture, from -1 to 1.
fn match_at(g: &Grey, x: usize, y: usize, t: &Grey) -> f32 {
    let (mut dot, mut sum, mut squares) = (0.0f32, 0.0f32, 0.0f32);
    for r in 0..t.h {
        let a = &g.v[(y + r) * g.w + x..][..t.w];
        let b = &t.v[r * t.w..][..t.w];
        for c in 0..t.w {
            dot += a[c] * b[c];
            sum += a[c];
            squares += a[c] * a[c];
        }
    }
    let spread = squares - sum * sum / t.v.len() as f32;
    if spread < 1.0 { 0.0 } else { dot / spread.sqrt() }
}

/// The best match anywhere in the picture: every other place first, then around the best.
/// Small letters are looked for in every place, since a step of two can miss them.
fn seek(g: &Grey, t: &Grey) -> f32 {
    let (mx, my) = (g.w - t.w, g.h - t.h);
    let step = if t.w < 20 { 1 } else { 2 };
    let mut best = (-1.0, 0, 0);
    let mut look = |x: usize, y: usize| {
        let v = match_at(g, x, y, t);
        if v > best.0 {
            best = (v, x, y);
        }
        best
    };
    for y in (0..=my).step_by(step) {
        for x in (0..=mx).step_by(step) {
            look(x, y);
        }
    }
    let (_, bx, by) = look(0, 0);
    for y in by.saturating_sub(1)..=(by + 1).min(my) {
        for x in bx.saturating_sub(1)..=(bx + 1).min(mx) {
            look(x, y);
        }
    }
    look(0, 0).0
}

#[derive(Clone, Copy)]
struct Find {
    sure: Option<u8>,
    likely: Option<u8>,
    steps: i32,
    fit: f32,
}

struct Eye<'a> {
    p: &'a Picture,
    s: f32,
    left: f32,
    top: f32,
    /// Look through red only: the cyan glow of your turn disappears that way.
    red: bool,
}

impl Eye<'_> {
    /// The darkest of red, green and blue at a place in the 2560 x 1440 layout. Red ink, blue
    /// ink and black all come out dark this way, and the pale card stays light.
    fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x * self.s + self.left - 0.5, y * self.s + self.top - 0.5);
        let (x, y) = (x.clamp(0.0, self.p.w as f32 - 1.01), y.clamp(0.0, self.p.h as f32 - 1.01));
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let px = |x: usize, y: usize| {
            let i = (y * self.p.w as usize + x) * 3;
            if self.red {
                return self.p.rgb[i] as f32;
            }
            self.p.rgb[i].min(self.p.rgb[i + 1]).min(self.p.rgb[i + 2]) as f32
        };
        (px(x0, y0) * (1.0 - fx) + px(x0 + 1, y0) * fx) * (1.0 - fy) + (px(x0, y0 + 1) * (1.0 - fx) + px(x0 + 1, y0 + 1) * fx) * fy
    }

    /// Part of a card, straightened. The card counts as 120 x 170 and `zoom` shrinks that.
    fn card(&self, q: &Quad, x: f32, y: f32, w: usize, h: usize, zoom: f32) -> Grey {
        let m = square_to(q);
        let mut v = Vec::with_capacity(w * h);
        for r in 0..h {
            for c in 0..w {
                let mut sum = 0.0;
                for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    let (u, t) = ((x + (c as f32 + dx) * zoom) / 120.0, (y + (r as f32 + dy) * zoom) / 170.0);
                    let d = m[6] * u + m[7] * t + 1.0;
                    sum += self.at((m[0] * u + m[1] * t + m[2]) / d, (m[3] * u + m[4] * t + m[5]) / d);
                }
                v.push(255.0 - sum / 4.0);
            }
        }
        Grey { w, h, v }
    }

    /// An upright box of the layout, shrunk to w x h.
    fn flat(&self, x: f32, y: f32, bw: f32, bh: f32, w: usize, h: usize) -> Grey {
        let mut v = Vec::with_capacity(w * h);
        for r in 0..h {
            for c in 0..w {
                let mut sum = 0.0;
                for i in 0..9 {
                    let (dx, dy) = ((i % 3) as f32 / 3.0 + 1.0 / 6.0, (i / 3) as f32 / 3.0 + 1.0 / 6.0);
                    sum += self.at(x + (c as f32 + dx) * bw / w as f32, y + (r as f32 + dy) * bh / h as f32);
                }
                v.push(sum / 9.0);
            }
        }
        Grey { w, h, v }
    }

    /// How sure it is that this place holds this card.
    /// Corners and columns are given for both ends of the card, as the glow often hides one.
    fn looks_like(&self, card: u8, middle: &Grey, corners: &[Grey], columns: &[Grey], q: &Quad) -> f32 {
        let t = templates();
        let either = |ends: &[Grey], t: &Grey| ends.iter().map(|g| seek(g, t)).fold(-1.0, f32::max);
        match card {
            0..=9 => seek(middle, &t.middle[card as usize].grey),
            10..=12 => either(corners, &t.corner[card as usize - 10].grey),
            _ => {
                let by_name = either(columns, &t.column.grey);
                if by_name > 0.85 {
                    return by_name;
                }
                // The pointer often hides the corner, so the drawing counts too.
                let art = self.card(q, (t.art.x as f32 - 4.0) * 2.0, (t.art.y as f32 - 6.0) * 2.0, t.art.grey.w + 8, t.art.grey.h + 12, 2.0);
                by_name.max(seek(&art, &t.art.grey))
            }
        }
    }

    /// The likeliest card, whether that is certain, how well it matches and its lead.
    fn read_card(&self, q: &Quad, kinds: &[u8]) -> (u8, bool, f32, f32) {
        let t = templates();
        let around = |eye: &Eye, q: &Quad, t: &Template, dx: usize, dy: usize| eye.card(q, t.x as f32 - dx as f32, t.y as f32 - dy as f32, t.grey.w + 2 * dx, t.grey.h + 2 * dy, 1.0);
        let middle = around(self, q, &t.middle[0], 6, 10);
        let red = Eye { red: true, ..*self };
        let ends = [*q, [q[2], q[3], q[0], q[1]]];
        let (corners, columns) = ([self, &red].map(|eye| ends.map(|q| around(eye, &q, &t.corner[0], 5, 8))), ends.map(|q| around(self, &q, &t.column, 3, 9)));
        let like = |c: &u8| (self.looks_like(*c, &middle, corners.as_flattened(), &columns, q), *c);
        let mut all: Vec<(f32, u8)> = kinds.iter().filter(|c| **c < 10).map(like).collect();
        // A clear number in the middle settles it: the 0 of a small 10 looks like a Q.
        let clear = all.iter().any(|a| a.0 > 0.88);
        all.extend(kinds.iter().filter(|c| **c == JOKER || (**c >= 10 && !clear)).map(like));
        // The J of JOKER looks just like a Jack's.
        if all.iter().any(|a| a.1 == JOKER && a.0 > 0.7) {
            all.retain(|a| a.1 != 10);
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let second = all.get(1).map_or(0.0, |a| a.0);
        let lead = all[0].0 - second;
        // Glow lowers every score, so a card far ahead of the next one may score less.
        (all[0].1, all[0].0 > 0.7 && lead > 0.07 && all[0].0 + lead > 0.96, all[0].0, lead)
    }

    /// The four cards of a hand. A trade leaves a gap in it that stays open, with the cards on
    /// either side pushed apart, so the layout that fits all four best is looked for.
    fn hand(&self, h: usize) -> [Find; 4] {
        const ALL: [u8; 14] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];
        let find = |i: usize, steps: i32| {
            let q = moved(h, i, steps);
            let look = |q: &Quad| if self.paper(q) { self.read_card(q, &ALL) } else { (0, false, 0.0, 0.0) };
            let mut seen = look(&q);
            if h == 1 && !seen.1 {
                // The opponent lifts a card a little while thinking about it.
                let up = look(&q.map(|p| [p[0], p[1] - 12.0]));
                if up.2 + up.3 > seen.2 + seen.3 {
                    seen = up;
                }
            }
            let (card, sure, score, lead) = seen;
            // Below this it is not looking at a card's number at all.
            Find { sure: sure.then_some(card), likely: (sure || score > 0.55).then_some(card), steps, fit: score + lead }
        };
        let base: [Find; 4] = std::array::from_fn(|i| find(i, 0));
        if base.iter().all(|f| f.sure.is_some()) {
            return base;
        }
        let row = |i: usize| std::array::from_fn(|k| if k == 3 { base[i] } else { find(i, k as i32 - 3) });
        let row = &row;
        let near: [[Find; 7]; 4] = std::thread::scope(|s| {
            [0, 1, 2, 3].map(|i| s.spawn(move || row(i))).map(|t| t.join().unwrap())
        });
        let total = |f: &[Find; 4]| f.iter().map(|f| f.fit).sum::<f32>();
        // Another layout has to be clearly better than the usual one.
        let (mut best, mut most) = (base, total(&base) + 0.4);
        for gaps in 1..27 {
            let wide = [gaps % 3, gaps / 3 % 3, gaps / 9];
            let all: i32 = wide.iter().sum();
            if all > 3 {
                continue;
            }
            let hand = std::array::from_fn(|i| near[i][(3 - all + 2 * wide[..i].iter().sum::<i32>()) as usize]);
            if total(&hand) > most {
                (best, most) = (hand, total(&hand));
            }
        }
        best
    }

    /// Whether anything as pale as a card lies here.
    fn paper(&self, q: &Quad) -> bool {
        let g = self.card(q, 6.0, 6.0, 54, 79, 2.0);
        g.v.iter().filter(|v| **v < 165.0).count() as f32 / g.v.len() as f32 >= 0.2
    }

    fn slot(&self, i: usize) -> Slot {
        let q = board_quad(i);
        if !self.paper(&q) {
            return Slot::Empty;
        }
        match self.read_card(&q, &[i as u8, JOKER]) {
            (JOKER, true, ..) => Slot::Joker,
            (_, true, ..) => Slot::Card,
            _ if self.settled(&q) => Slot::Card,
            _ => Slot::Unsure,
        }
    }

    /// Only its own card or a Joker can lie on a slot, so a card that lies straight and is
    /// clearly no Joker needs no reading. Cards still in the air show no paper at some corner.
    fn settled(&self, q: &Quad) -> bool {
        let paper = |x: f32, y: f32| self.card(q, x, y, 9, 7, 2.0).v.iter().filter(|v| **v < 165.0).count() > 55;
        let straight = paper(94.0, 5.0) && paper(8.0, 151.0) && paper(50.0, 4.0) && paper(50.0, 152.0);
        let nothing = self.card(q, 0.0, 0.0, 1, 1, 1.0);
        straight && self.looks_like(JOKER, &nothing, &[], &[self.card(q, 0.0, 0.0, 22, 100, 1.0)], q) < 0.6
    }

    /// Who has "PLAYING" under the portrait: 0 you, 1 them. None when this is not a table.
    fn turn(&self) -> Option<u8> {
        let t = templates();
        let says = |y: f32| {
            let g = self.flat(130.0, y - 6.0, 190.0, 48.0, 190, 48);
            let v = [seek(&g, &t.words[0].grey), seek(&g, &t.words[1].grey)];
            (v[0].max(v[1]) > 0.85).then_some(v[0] > v[1])
        };
        match (says(1257.0)?, says(438.0)?) {
            (true, false) => Some(0),
            (false, true) => Some(1),
            _ => None,
        }
    }

    /// The number in front of "POINTS": whatever is left of its six letters.
    fn score(&self, y: f32) -> Option<i16> {
        let g = self.flat(130.0, y, 190.0, 34.0, 380, 68);
        let lit = |x: usize| (0..g.h).any(|r| g.v[r * g.w + x] > 150.0);
        let mut runs: Vec<(usize, usize)> = vec![];
        for x in 0..g.w {
            if lit(x) {
                match runs.last_mut() {
                    Some(r) if r.1 == x => r.1 = x + 1,
                    _ => runs.push((x, x + 1)),
                }
            }
        }
        let n = runs.len().checked_sub(6).filter(|n| (1..=2).contains(n))?;
        let mut total = 0;
        for (a, b) in &runs[..n] {
            let rows: Vec<usize> = (0..g.h).filter(|r| (*a..*b).any(|x| g.v[r * g.w + x] > 150.0)).collect();
            let (top, bottom) = (*rows.first()?, *rows.last()? + 1);
            let d = self.flat(130.0 + *a as f32 / 2.0, y + top as f32 / 2.0, (b - a) as f32 / 2.0, (bottom - top) as f32 / 2.0, 16, 24);
            let mut all: Vec<(f32, i16)> = templates().digits.iter().enumerate().map(|(i, t)| (match_at(&d, 0, 0, &t.grey), i as i16)).collect();
            all.sort_by(|a, b| b.0.total_cmp(&a.0));
            if all[0].0 < 0.8 || all[0].0 - all[1].0 < 0.06 {
                return None;
            }
            total = total * 10 + all[0].1;
        }
        Some(total)
    }
}

/// Numbers that turn a place in the unit square into a place in the quad.
fn square_to(q: &Quad) -> [f32; 8] {
    let [a, b, c, d] = *q;
    let (dx1, dy1, dx2, dy2) = (b[0] - c[0], b[1] - c[1], d[0] - c[0], d[1] - c[1]);
    let (sx, sy) = (a[0] - b[0] + c[0] - d[0], a[1] - b[1] + c[1] - d[1]);
    let det = dx1 * dy2 - dx2 * dy1;
    let (g, h) = ((sx * dy2 - dx2 * sy) / det, (dx1 * sy - sx * dy1) / det);
    [b[0] - a[0] + g * b[0], d[0] - a[0] + h * d[0], a[0], b[1] - a[1] + g * b[1], d[1] - a[1] + h * d[1], a[1], g, h]
}

/// What is on the table, or None when the picture does not show one.
pub fn read(p: &Picture) -> Option<Reading> {
    let (s, left, top) = fit(p.w, p.h);
    let eye = Eye { p, s, left, top, red: false };
    let turn = eye.turn()?;
    let cards = [eye.hand(0), eye.hand(1)];
    Some(Reading {
        board: std::array::from_fn(|i| eye.slot(i)),
        hands: cards.map(|h| h.map(|c| c.sure)),
        likely: cards.map(|h| h.map(|c| c.likely)),
        steps: cards[0].map(|c| c.steps),
        turn,
        score: [eye.score(998.0), eye.score(178.0)],
    })
}
