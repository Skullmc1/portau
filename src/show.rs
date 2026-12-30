//! Draws the advice over the game: marks on the table and a small panel beside it.

use crate::engine::{self, Move, NAMES};
use crate::overlay::{width, Canvas};
use crate::reader::{board_quad, fit, Quad, moved, DISCARD, TRADE};
use crate::rules::*;

const GOLD: [f32; 3] = [1.0, 0.718, 0.169];
const FELT: [f32; 3] = [0.094, 0.082, 0.235];
const PALE: [f32; 3] = [0.965, 0.961, 1.0];
const LILAC: [f32; 3] = [0.765, 0.741, 0.965];
/// The free space at the top, right of the opponent's cards.
const PANEL: [f32; 3] = [1800.0, 48.0, 500.0];

/// Everything one picture of the overlay says. Two equal ones look the same.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Advice {
    pub head: String,
    /// Small words after the head.
    pub beside: String,
    pub play: String,
    pub why: String,
    pub others: Vec<(String, String)>,
    pub note: String,
    pub mark: Option<Mark>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mark {
    pub action: Action,
    pub points: i16,
    /// Which of your four cards to use.
    pub from: usize,
    /// How far that card has moved over, see `reader::moved`.
    pub steps: i32,
}

pub fn words(s: &State, a: Action) -> String {
    match a {
        Action::Place(JOKER, slot) => format!("Joker on {}, +{}", NAMES[slot as usize], points(s.filled, slot)),
        Action::Place(card, _) => format!("Play the {}, +{}", NAMES[card as usize], points(s.filled, card)),
        Action::Steal(slot) => format!("Take the Joker with your {}", NAMES[slot as usize]),
        Action::Trade(card) => format!("Trade the {}, \u{2212}1", NAMES[card as usize]),
        Action::Discard => "Trade all and end the turn".into(),
        Action::Pass => "Nothing to play".into(),
    }
}

fn percent(win: f32) -> String {
    format!("{:.0}%", (win * 100.0).clamp(0.0, 100.0))
}

pub fn yours(s: &State, hand: &[u8; 4], steps: &[i32; 4], moves: &[Move], guessed: bool, unclear: bool) -> Advice {
    let best = moves[0];
    let card = match best.action {
        Action::Place(c, _) | Action::Steal(c) | Action::Trade(c) => Some(c),
        _ => None,
    };
    let from = card.and_then(|c| hand.iter().position(|h| *h == c)).unwrap_or(0);
    let points = match best.action {
        Action::Place(_, slot) => points(s.filled, slot),
        Action::Trade(_) => -1,
        _ => 0,
    };
    Advice {
        head: percent(best.win),
        beside: "to win".into(),
        play: words(s, best.action),
        why: engine::reason(s, best.action),
        others: moves[1..].iter().take(2).map(|m| (words(s, m.action), percent(m.win))).collect(),
        note: if unclear {
            "A card is hard to read, so this uses the likeliest one.".into()
        } else if guessed { "Joined halfway, so trades left are a guess.".into() } else { String::new() },
        mark: Some(Mark { action: best.action, points, from, steps: steps[from] }),
    }
}

pub fn theirs(s: &State) -> Advice {
    let take = engine::jokers_to_take(s, 1);
    let place = match engine::best_reply(s, 1) {
        Some((p, card, slot)) if card == JOKER => format!("Their best is the Joker on {}, +{p}.", NAMES[slot as usize]),
        Some((p, card, _)) => format!("Their best is the {}, +{p}.", NAMES[card as usize]),
        None if take.is_empty() => "They have nothing to play.".into(),
        None => String::new(),
    };
    let why = match (place.is_empty(), take.is_empty()) {
        (_, true) => place,
        (true, false) => format!("They can take {}.", engine::joker_words(&take)),
        (false, false) => format!("{} They can also take {}.", place, engine::joker_words(&take)),
    };
    Advice { play: "Their turn".into(), why, ..Default::default() }
}

pub fn message(play: &str, why: &str) -> Advice {
    Advice { play: play.into(), why: why.into(), ..Default::default() }
}

fn wrap(s: &str, size: f32, room: f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for w in s.split(' ') {
        let last = lines.last_mut().unwrap();
        let longer = if last.is_empty() { w.to_string() } else { format!("{last} {w}") };
        if last.is_empty() || width(&longer, size, false) <= room {
            *last = longer;
        } else {
            lines.push(w.to_string());
        }
    }
    lines
}

/// The whole overlay for a game of this size.
pub fn draw(a: &Advice, w: i32, h: i32) -> Canvas {
    let mut c = Canvas::new(w, h);
    let (s, left, top) = fit(w as u32, h as u32);
    let at = |p: [f32; 2]| [p[0] * s + left, p[1] * s + top];
    if let Some(m) = &a.mark {
        marks(&mut c, m, s, &at);
    }

    let [x, y] = at([PANEL[0], PANEL[1]]);
    let (pad, room) = (24.0 * s, (PANEL[2] - 48.0) * s);
    let why = if a.why.is_empty() { vec![] } else { wrap(&a.why, 24.0 * s, room) };
    let note = if a.note.is_empty() { vec![] } else { wrap(&a.note, 20.0 * s, room) };
    let head = if a.head.is_empty() { 0.0 } else { 74.0 };
    let others = if a.others.is_empty() { 0.0 } else { 14.0 + 34.0 * a.others.len() as f32 };
    let tall = head + 44.0 + 30.0 * why.len() as f32 + others + if note.is_empty() { 0.0 } else { 10.0 + 26.0 * note.len() as f32 };
    c.panel(x, y, PANEL[2] * s, tall * s + 2.0 * pad, 14.0 * s, FELT, 0.9);
    let (x, mut y) = (x + pad, y + pad);
    if head > 0.0 {
        let n = c.text(x, y - 12.0 * s, 72.0 * s, true, GOLD, &a.head);
        c.text(x + n + 12.0 * s, y + 28.0 * s, 28.0 * s, false, LILAC, &a.beside);
        y += head * s;
    }
    c.text(x, y, 34.0 * s, true, PALE, &a.play);
    y += 44.0 * s;
    for l in &why {
        c.text(x, y, 24.0 * s, false, LILAC, l);
        y += 30.0 * s;
    }
    if others > 0.0 {
        y += 14.0 * s;
        for (what, win) in &a.others {
            c.text(x, y, 24.0 * s, false, PALE, what);
            c.text(x + room - width(win, 24.0 * s, false), y, 24.0 * s, false, PALE, win);
            y += 34.0 * s;
        }
    }
    if !note.is_empty() {
        y += 10.0 * s;
        for l in &note {
            c.text(x, y, 20.0 * s, false, LILAC, l);
            y += 26.0 * s;
        }
    }
    c
}

fn marks(c: &mut Canvas, m: &Mark, s: f32, at: &impl Fn([f32; 2]) -> [f32; 2]) {
    let outline = |c: &mut Canvas, q: &Quad| {
        let mut p: Vec<[f32; 2]> = q.iter().map(|p| at(*p)).collect();
        p.push(p[0]);
        // The dark edge keeps gold readable on pale cards and on the game's own glow.
        c.line(&p, 13.0 * s, 0.0, FELT, 0.85);
        c.line(&p, 7.0 * s, 26.0 * s, GOLD, 1.0);
    };
    let middle = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let card = moved(0, m.from, m.steps);
    let (goal, end, sign) = match m.action {
        Action::Place(_, slot) => {
            let q = board_quad(slot as usize);
            (q, middle(q[2], q[3]), format!("+{}", m.points))
        }
        Action::Steal(slot) => {
            let q = board_quad(slot as usize);
            (q, middle(q[2], q[3]), "Swap".to_string())
        }
        Action::Trade(_) => (TRADE, middle(TRADE[0], TRADE[3]), "\u{2212}1".to_string()),
        Action::Discard => return outline(c, &DISCARD),
        Action::Pass => return,
    };
    outline(c, &card);
    outline(c, &goal);

    // An arrow from the card to the slot, bent a little so it reads as a throw.
    let trade = matches!(m.action, Action::Trade(_));
    let begin = if trade { middle(card[1], card[2]) } else { middle(card[0], card[1]) };
    let bend = if trade { [middle(begin, end)[0], begin[1].min(end[1]) - 60.0] } else { [end[0], middle(begin, end)[1]] };
    let gap = if trade { [-26.0, 0.0] } else { [0.0, 26.0] };
    let end = [end[0] + gap[0], end[1] + gap[1]];
    let on = |t: f32| -> [f32; 2] { std::array::from_fn(|i| (1.0 - t) * (1.0 - t) * begin[i] + 2.0 * t * (1.0 - t) * bend[i] + t * t * end[i]) };
    let path: Vec<[f32; 2]> = (0..24).map(|i| at(on(i as f32 / 23.0))).collect();
    let (tip, back) = (path[23], path[20]);
    let n = (tip[0] - back[0]).hypot(tip[1] - back[1]).max(1.0);
    let (ux, uy) = ((tip[0] - back[0]) / n, (tip[1] - back[1]) / n);
    let wing = |k: f32| [tip[0] - 26.0 * s * ux + k * 18.0 * s * uy, tip[1] - 26.0 * s * uy - k * 18.0 * s * ux];
    let arrow = [wing(1.0), tip, wing(-1.0)];
    for (wide, glow, color, a) in [(14.0, 0.0, FELT, 0.85), (7.0, 12.0, GOLD, 1.0)] {
        c.line(&path, wide * s, glow * s, color, a);
        c.line(&arrow, wide * s, 0.0, color, a);
    }

    let size = 46.0 * s;
    let top = at(middle(goal[0], goal[1]));
    let wide = width(&sign, size, true) + 32.0 * s;
    let (x, y) = (top[0] - wide / 2.0, top[1] - 82.0 * s);
    c.panel(x, y, wide, 60.0 * s, 12.0 * s, GOLD, 1.0);
    c.text(x + 16.0 * s, y + 3.0 * s, size, true, FELT, &sign);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(theirs: &[u8]) -> State {
        let mut s = State::empty(IN_GAME);
        // 2, a Joker on 3, 4, a Joker on 5, and 7.
        (s.filled, s.jokers, s.turn) = (0b1011110, 0b0010100, 1);
        theirs.iter().for_each(|c| s.hands[1][*c as usize] += 1);
        s
    }

    #[test]
    fn their_turn_names_jokers_they_can_take() {
        assert_eq!(theirs(&table(&[1, 6, 6, 4])).why, "They can take the Joker on 5.");
        assert_eq!(theirs(&table(&[2, 6, 6, 4])).why, "They can take the Joker on 3 or 5.");
        assert_eq!(theirs(&table(&[11, 6, 4, 8])).why, "Their best is the 9, +2. They can also take the Joker on 5.");
        assert_eq!(theirs(&table(&[1, 6, 6, 3])).why, "They have nothing to play.");
    }

    #[test]
    fn your_reason_warns_about_jokers() {
        let mut s = table(&[4, 6, 6, 1]);
        s.turn = 0;
        s.hands[0][12] = 1;
        s.hands[0][2] = 1;
        assert_eq!(engine::reason(&s, Action::Place(12, 12)), "It leaves them no 7, but they can take the Joker on 5.");
        // This 3 can take a Joker, so it does have somewhere to go.
        assert_eq!(engine::reason(&s, Action::Trade(2)), "A new card is worth more than the point.");
    }
}
