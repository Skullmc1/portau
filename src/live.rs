//! Follows a real match from one reading to the next: whose turn it is, how many trades are
//! left and which cards are gone. It only believes a table it has seen several times in a row.

use crate::reader::{Reading, Slot};
use crate::rules::*;
use serde_json::{json, Value};

/// Readings that must agree, and how long they must span, in milliseconds.
const AGREE: (u32, u64) = (3, 250);
/// A change the rules cannot explain is only believed after this long.
const ODD: u64 = 1200;
/// Advice stays this long while the reading contradicts it, for cards in the air.
const HOLD: u64 = 1000;
/// On your turn, after this long without a certain reading, it goes with the likeliest one.
const GUESS: u64 = 1200;
/// After this long without a readable table it says so.
const LOST: u64 = 2500;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Seen {
    /// No table on screen.
    Nothing,
    /// A table, not read yet.
    Looking,
    /// A table that will not read.
    Unsure,
    /// The position in `state` is what is on screen.
    Clear,
}

/// What a player did between two settled tables.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Turn {
    pub before: State,
    pub action: Action,
    pub trades: u8,
}

/// The parts of a complete reading the rules care about.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Table {
    filled: u16,
    jokers: u16,
    hands: [[u8; KINDS]; 2],
    score: [i16; 2],
    turn: u8,
}

impl Table {
    fn of(r: &Reading) -> Option<Table> {
        if !r.complete() {
            return None;
        }
        let mut t = Table { filled: 0, jokers: 0, hands: [[0; KINDS]; 2], score: [r.score[0]?, r.score[1]?], turn: r.turn };
        for (i, s) in r.board.iter().enumerate() {
            t.filled |= ((*s != Slot::Empty) as u16) << i;
            t.jokers |= ((*s == Slot::Joker) as u16) << i;
        }
        for (h, cards) in r.hands.iter().enumerate() {
            cards.iter().flatten().for_each(|c| t.hands[h][*c as usize] += 1);
        }
        (t.filled != 0 && t.shown().iter().all(|n| *n <= 4)).then_some(t)
    }

    fn from(s: &State) -> Table {
        Table { filled: s.filled, jokers: s.jokers, hands: s.hands, score: s.score, turn: s.turn }
    }

    /// How many of each kind lie open on the table.
    fn shown(&self) -> [u8; KINDS] {
        let mut n: [u8; KINDS] = std::array::from_fn(|c| self.hands[0][c] + self.hands[1][c]);
        n[JOKER as usize] += self.jokers.count_ones() as u8;
        (0..13).for_each(|r| n[r] += ((self.filled & !self.jokers) >> r & 1) as u8);
        n
    }
}

fn minus(a: &[u8; KINDS], b: &[u8; KINDS]) -> [u8; KINDS] {
    std::array::from_fn(|c| a[c].saturating_sub(b[c]))
}

fn count(a: &[u8; KINDS]) -> u8 {
    a.iter().sum()
}

/// Puts a table and the cards known to be gone together into a position.
fn position(t: &Table, gone: &[u8; KINDS], trades: [u8; 2], missing: u8, fresh: [u8; KINDS]) -> Option<State> {
    let mut s = State::empty(IN_GAME);
    let shown = t.shown();
    for c in 0..KINDS {
        s.unseen[c] = 4u8.checked_sub(shown[c] + gone[c])?;
    }
    (s.filled, s.jokers, s.hands, s.score, s.turn) = (t.filled, t.jokers, t.hands, t.score, t.turn);
    (s.trades, s.fresh) = (trades, fresh);
    s.missing = missing.min(count(&s.unseen));
    Some(s)
}

/// The next position when one player's trades, or trades and then a move, explain the change.
fn step(s: &State, gone: &[u8; KINDS], t: &Table) -> Option<(State, [u8; KINDS], Turn)> {
    let (p, q) = (s.turn as usize, s.turn as usize ^ 1);
    if t.hands[q] != s.hands[q] || t.score[q] != s.score[q] {
        return None;
    }
    let (added, taken) = (t.filled & !s.filled, s.jokers & !t.jokers);
    if s.filled & !t.filled != 0 || added.count_ones() + taken.count_ones() > 1 || t.jokers & !s.jokers & !added != 0 {
        return None;
    }
    let change = t.score[p] - s.score[p];
    let mut lost = minus(&s.hands[p], &t.hands[p]);
    let (action, worth) = if t.turn as usize == p {
        if added | taken != 0 || change >= 0 {
            return None;
        }
        (Action::Trade(lost.iter().position(|n| *n > 0).unwrap_or(JOKER as usize) as u8), 0)
    } else if added != 0 {
        let slot = added.trailing_zeros() as u8;
        (Action::Place(if t.jokers & added != 0 { JOKER } else { slot }, slot), points(s.filled, slot))
    } else if taken != 0 {
        (Action::Steal(taken.trailing_zeros() as u8), s.rules.steal_points)
    } else {
        lost = s.hands[p];
        (Action::Discard, 0)
    };
    // Every point missing from the move's worth paid for a trade.
    let trades = u8::try_from(worth - change).ok().filter(|k| *k <= s.trades[p] && *k as i16 <= s.score[p])?;
    if let Action::Place(card, _) | Action::Steal(card) = action {
        let had = &mut lost[card as usize];
        if *had > 0 {
            *had -= 1;
        } else if s.hands[p][card as usize] == 0 && trades == 0 {
            return None;
        }
    }
    if action == Action::Discard && s.can_play(s.turn) && trades == 0 {
        return None;
    }
    let seen = if action == Action::Discard { 0 } else { count(&lost) };
    let hidden = trades.checked_sub(seen)?;
    let gone: [u8; KINDS] = std::array::from_fn(|c| gone[c] + lost[c]);
    let mut left = s.trades;
    left[p] -= trades;
    let fresh = if t.turn as usize == p {
        let got = minus(&t.hands[p], &s.hands[p]);
        std::array::from_fn(|c| (s.fresh[c] + got[c]).min(t.hands[p][c]))
    } else {
        [0; KINDS]
    };
    Some((position(t, &gone, left, s.missing + hidden, fresh)?, gone, Turn { before: *s, action, trades }))
}

/// The same for a change that took both players' turns.
fn two_steps(s: &State, gone: &[u8; KINDS], t: &Table) -> Option<(State, [u8; KINDS], [Turn; 2])> {
    let (p, q) = (s.turn as usize, s.turn as usize ^ 1);
    let (added, taken) = (t.filled & !s.filled, s.jokers & !t.jokers);
    let mut best: Option<(State, [u8; KINDS], [Turn; 2])> = None;
    // The first player's part: one changed slot, a Joker that was then stolen, or no slot at all.
    for i in 0..=26 {
        let (bit, stolen) = ((1u16 << (i % 13)) & if i == 26 { 0 } else { FULL }, i >= 13 && i < 26);
        if bit != 0 && (if stolen { added & !t.jokers } else { added | taken }) & bit == 0 {
            continue;
        }
        let mut mid = Table::from(s);
        mid.filled |= added & bit;
        mid.jokers = if stolen { mid.jokers | bit } else { (mid.jokers | (t.jokers & added & bit)) & !(taken & bit) };
        (mid.hands[p], mid.score[p], mid.turn) = (t.hands[p], t.score[p], q as u8);
        let Some((a, g, first)) = step(s, gone, &mid) else { continue };
        let Some((b, g, second)) = step(&a, &g, t) else { continue };
        // The plainest story wins: fewest trades, then fewest cards drawn unseen or at all.
        let plain = |s: &State| (4 * TRADES - s.trades[0] - s.trades[1], s.missing, 56 - s.deck());
        if best.as_ref().is_none_or(|(o, ..)| plain(&b) < plain(o)) {
            best = Some((b, g, [first, second]));
        }
    }
    best
}

#[derive(Default)]
pub struct Live {
    pub state: Option<State>,
    gone: [u8; KINDS],
    /// Your cards and theirs, left to right.
    pub hands: [[u8; 4]; 2],
    /// How far your cards have moved over, see `reader::moved`.
    pub steps: [i32; 4],
    /// True when it did not see the whole match, so the trades left are a guess.
    pub guessed: bool,
    /// Grows with every new position.
    pub id: u64,
    /// Turns that finished, for the log.
    pub turns: Vec<Turn>,
    last: Option<Reading>,
    candidate: Option<(Reading, u32, u64)>,
    /// When it last saw a table, last agreed with the position, and first saw this table.
    table_at: u64,
    good_at: u64,
    since: Option<u64>,
    /// The turn has passed since it last agreed, so the position is over even if it is your turn again.
    passed: bool,
    turn_at: u64,
    /// Set while the position rests on a guess: what was known before it.
    before: Option<(Option<State>, [u8; KINDS], bool)>,
}

impl Live {
    /// Takes the newest reading. `now` is a clock in milliseconds.
    pub fn feed(&mut self, r: Option<&Reading>, now: u64) -> Seen {
        let Some(r) = r else {
            self.candidate = None;
            if self.since.is_some() && now - self.table_at < 300 {
                return Seen::Looking;
            }
            self.since = None;
            return Seen::Nothing;
        };
        if self.last.is_none_or(|l| l.turn != r.turn) {
            self.turn_at = now;
        }
        self.last = Some(*r);
        self.table_at = now;
        let since = *self.since.get_or_insert(now);

        // Better the likeliest table than no advice at all.
        let late = r.turn == 0 && now - self.good_at.max(since).max(self.turn_at) > GUESS;
        let guess = late && !r.complete();
        let r = &if guess { r.best(self.state.map_or([0, 0], |s| s.score)) } else { *r };
        if let Some(t) = Table::of(r) {
            let (n, from) = match self.candidate {
                Some((c, n, from)) if c == *r => (n + 1, from),
                _ => (1, now),
            };
            self.candidate = Some((*r, n, from));
            if self.state.is_some_and(|s| Table::from(&s) == t) {
                (self.hands, self.steps) = (r.hands.map(|h| h.map(|c| c.unwrap())), r.steps);
                if !guess {
                    self.before = None;
                }
            } else if n >= AGREE.0 && now - from >= AGREE.1 {
                self.settle(r, &t, guess || now - from >= ODD, guess);
            }
        } else {
            self.candidate = None;
        }

        let Some(s) = self.state else { return if now - since > LOST { Seen::Unsure } else { Seen::Looking } };
        if self.agrees(&s, r) {
            self.good_at = now;
            self.passed = false;
        } else if r.turn != s.turn {
            self.passed = true;
        }
        let quiet = now - self.good_at.max(since).max(self.turn_at);
        if !self.passed && self.good_at >= since && quiet < HOLD {
            Seen::Clear
        } else if quiet > LOST {
            Seen::Unsure
        } else {
            Seen::Looking
        }
    }

    /// Nothing readable contradicts the position. A card in the hand or on its way may not read.
    fn agrees(&self, s: &State, r: &Reading) -> bool {
        let board = r.board.iter().enumerate().all(|(i, b)| match b {
            Slot::Unsure => true,
            Slot::Empty => s.filled >> i & 1 == 0,
            Slot::Card => s.filled >> i & 1 == 1 && s.jokers >> i & 1 == 0,
            Slot::Joker => s.jokers >> i & 1 == 1,
        });
        let hand = |h: usize| {
            let mut n = [0; KINDS];
            r.hands[h].iter().flatten().for_each(|c| n[*c as usize] += 1);
            count(&minus(&n, &s.hands[h])) == 0
        };
        board && r.turn == s.turn && hand(0) && hand(1) && (0..2).all(|p| r.score[p].is_none_or(|v| v == s.score[p]))
    }

    /// The position rests on a card that did not read for certain.
    pub fn guessing(&self) -> bool {
        self.before.is_some()
    }

    fn settle(&mut self, r: &Reading, t: &Table, sure: bool, guess: bool) {
        let start = t.filled.count_ones() == 1 && t.score == [0, 0];
        let follow = |s: Option<State>, gone: &[u8; KINDS]| {
            let s = s?;
            let one = step(&s, gone, t).map(|(s, g, a)| (s, g, vec![a]));
            one.or_else(|| two_steps(&s, gone, t).map(|(s, g, a)| (s, g, a.to_vec())))
        };
        // What was known before a guess comes first, so a wrong guess leaves nothing behind.
        let earlier = self.before.and_then(|b| follow(b.0, &b.1).map(|n| (n, b.2)));
        let next = match earlier {
            Some((n, guessed)) => {
                self.guessed = guessed;
                Some(n)
            }
            None => follow(self.state, &self.gone),
        };
        let kept = self.before.map(|_| (self.state, self.gone, self.guessed));
        let known = self.before.unwrap_or((self.state, self.gone, self.guessed));
        if next.is_none() {
            if let Some(b) = self.before {
                (self.state, self.gone, self.guessed) = b;
            }
        }
        if let Some((s, gone, turns)) = next {
            self.state = Some(s);
            self.gone = gone;
            // A match joined halfway has no trustworthy trades, but moves stay moves.
            if !guess {
                self.turns.extend(turns);
            }
        } else if let Some(s) = self.state.filter(|s| s.filled & !t.filled == 0 && !start) {
            if !sure {
                if let Some(b) = kept {
                    (self.state, self.gone, self.guessed) = b;
                }
                return;
            }
            let left = minus(&Table::from(&s).shown(), &t.shown());
            let gone = std::array::from_fn(|c| self.gone[c] + left[c]);
            let Some(new) = position(t, &gone, s.trades, s.missing, [0; KINDS]).or_else(|| position(t, &[0; KINDS], s.trades, 0, [0; KINDS])) else { return };
            self.gone = if new.missing == s.missing && new.unseen.iter().zip(&gone).zip(t.shown()).all(|((u, g), n)| u + g + n == 4) { gone } else { [0; KINDS] };
            self.state = Some(new);
            self.guessed = true;
        } else {
            self.gone = [0; KINDS];
            self.state = position(t, &self.gone, [TRADES; 2], 0, [0; KINDS]);
            self.guessed = !start;
        }
        self.before = guess.then_some(known);
        (self.hands, self.steps) = (r.hands.map(|h| h.map(|c| c.unwrap())), r.steps);
        self.id += 1;
    }

    /// The table as the setup page takes it, with null for cards that did not read.
    pub fn setup(&self) -> Option<Value> {
        let r = self.last.filter(|_| self.since.is_some())?;
        let s = self.state.filter(|s| self.agrees(s, &r));
        let gone: Vec<usize> = if s.is_some() { (0..KINDS).flat_map(|c| std::iter::repeat_n(c, self.gone[c] as usize)).collect() } else { vec![] };
        Some(match s {
            Some(s) => json!({ "board": (0..13).map(|i| (s.filled >> i & 1) + (s.jokers >> i & 1)).collect::<Vec<_>>(), "hands": self.hands, "gone": gone, "score": s.score, "trades": s.trades, "turn": s.turn }),
            None => json!({
                "board": r.board.map(|b| match b { Slot::Card => 1, Slot::Joker => 2, _ => 0 }),
                "hands": r.hands, "gone": gone, "score": r.score.map(|v| v.unwrap_or(0)), "trades": [TRADES, TRADES], "turn": r.turn,
            }),
        })
    }

    /// Cards that will not read right now, in words.
    pub fn trouble(&self) -> String {
        let Some(r) = self.last else { return String::new() };
        let bad = |h: usize| r.hands[h].iter().filter(|c| c.is_none()).count();
        if bad(0) > 0 {
            "Some of your cards do not read. Move the pointer off them.".into()
        } else if bad(1) > 0 {
            "Some of their cards do not read.".into()
        } else if r.board.contains(&Slot::Unsure) {
            "Something on the board does not read.".into()
        } else if r.score.contains(&None) {
            "The scores do not read.".into()
        } else if Table::of(&r).is_some() {
            "The table keeps changing.".into()
        } else {
            "These cards cannot all be in one deck.".into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(s: &State) -> Reading {
        let hand = |h: &[u8; KINDS]| {
            let mut v = (0..KINDS as u8).flat_map(|c| std::iter::repeat_n(c, h[c as usize] as usize));
            std::array::from_fn(|_| v.next())
        };
        Reading {
            board: std::array::from_fn(|i| if s.jokers >> i & 1 == 1 { Slot::Joker } else if s.filled >> i & 1 == 1 { Slot::Card } else { Slot::Empty }),
            hands: [hand(&s.hands[0]), hand(&s.hands[1])],
            likely: [hand(&s.hands[0]), hand(&s.hands[1])],
            steps: [0; 4],
            turn: s.turn,
            score: s.score.map(Some),
        }
    }
    fn hold(l: &mut Live, r: &Reading, now: &mut u64, ms: u64) -> Seen {
        let mut seen = Seen::Nothing;
        for _ in 0..ms / 100 {
            *now += 100;
            seen = l.feed(Some(r), *now);
        }
        seen
    }

    /// Whole random matches, shown at every step, after every turn, or after every second turn.
    #[test]
    fn follows_matches() {
        let (mut trades, mut hidden, mut skipped, mut wrong) = (0, 0, 0, 0);
        for seed in 0..6000 {
            let mut rng = Rng::new(seed);
            let mut s = deal(IN_GAME, &mut rng);
            let (mut l, mut now, mut all) = (Live::default(), 0, vec![]);
            let first = s.turn;
            assert_eq!(hold(&mut l, &reading(&s), &mut now, 600), Seen::Clear);
            loop {
                let turn = s.turn;
                s.actions(&mut all);
                let trade: Vec<Action> = all.iter().copied().filter(|a| matches!(a, Action::Trade(_))).collect();
                let a = if !trade.is_empty() && rng.below(3) == 0 { trade[rng.below(trade.len() as u32) as usize] } else { all[rng.below(all.len() as u32) as usize] };
                trades += matches!(a, Action::Trade(_)) as u32;
                s.act(a);
                while s.pending > 0 {
                    let c = random_card(&s.unseen, &mut rng);
                    s.draw(c);
                }
                if s.over() || s.hand_size(0) + s.hand_size(1) < 8 {
                    break;
                }
                let show = match seed % 3 { 0 => true, 1 => s.turn != turn, _ => s.turn != turn && s.turn == first };
                if !show {
                    continue;
                }
                assert_eq!(hold(&mut l, &reading(&s), &mut now, 600), Seen::Clear, "seed {seed} after {a:?}");
                let mut got = l.state.unwrap();
                assert!(!l.guessed);
                skipped += (seed % 3 == 2) as u32;
                if seed % 3 == 2 && (got.trades, got.deck()) != (s.trades, s.deck()) {
                    // Two whole turns went by unseen, and more than one story fits.
                    wrong += 1;
                    break;
                }
                assert_eq!((got.trades, got.deck()), (s.trades, s.deck()), "seed {seed} after {a:?}");
                if seed % 3 == 0 {
                    if got.missing > 0 {
                        // A card traded for one of its own kind cannot be known, only counted.
                        hidden += 1;
                        (got.missing, got.unseen, got.fresh) = (s.missing, s.unseen, s.fresh);
                    }
                    assert_eq!(got, s, "seed {seed} after {a:?}");
                }
            }
        }
        assert!(trades > 500, "{trades}");
        println!("{trades} trades, {hidden} positions with an unknown card, {wrong} of {skipped} skipped turns misjudged");
        assert!(wrong * 100 < skipped);
    }

    fn start() -> (Live, u64, State) {
        let mut s = deal(IN_GAME, &mut Rng::new(5));
        s.turn = 0;
        let (mut l, mut now) = (Live::default(), 0);
        assert_eq!(hold(&mut l, &reading(&s), &mut now, 600), Seen::Clear);
        (l, now, s)
    }

    #[test]
    fn keeps_advice_while_a_card_is_dragged() {
        let (mut l, mut now, s) = start();
        let mut r = reading(&s);
        (r.hands[0][2], r.likely[0][2]) = (None, None);
        assert_eq!(hold(&mut l, &r, &mut now, 8000), Seen::Clear);
        // Over a slot it can look placed for a moment.
        r.board[s.filled.trailing_ones() as usize] = Slot::Card;
        assert_eq!(hold(&mut l, &r, &mut now, 500), Seen::Clear);
        assert_eq!(hold(&mut l, &r, &mut now, 1000), Seen::Looking);
        assert_eq!(hold(&mut l, &r, &mut now, 2000), Seen::Unsure);
    }

    #[test]
    fn unclear_cards_never_stop_the_advice() {
        let s = { let mut s = deal(IN_GAME, &mut Rng::new(5)); s.turn = 0; s };
        let (mut l, mut now) = (Live::default(), 0);
        let mut r = reading(&s);
        (r.hands[0][1], r.hands[1][3], r.score[1]) = (None, None, None);
        r.board[s.filled.trailing_zeros() as usize] = Slot::Unsure;
        assert_eq!(hold(&mut l, &r, &mut now, 1800), Seen::Clear);
        assert!(l.guessing());
        assert_eq!(l.state.unwrap(), s);
        // It stays, and a proper reading makes it certain.
        assert_eq!(hold(&mut l, &r, &mut now, 5000), Seen::Clear);
        assert_eq!(hold(&mut l, &reading(&s), &mut now, 300), Seen::Clear);
        assert!(!l.guessing() && !l.guessed);
    }

    #[test]
    fn a_wrong_guess_leaves_nothing_behind() {
        for seed in 0..300 {
            let mut rng = Rng::new(seed);
            let mut s = deal(IN_GAME, &mut rng);
            s.turn = 1;
            let (mut l, mut now, mut all) = (Live::default(), 0, vec![]);
            hold(&mut l, &reading(&s), &mut now, 600);
            s.actions(&mut all);
            let a = *all.iter().find(|a| !matches!(a, Action::Trade(_))).unwrap();
            s.act(a);
            while s.pending > 0 {
                let c = random_card(&s.unseen, &mut rng);
                s.draw(c);
            }
            let good = reading(&s);
            let mut r = good;
            // One of their cards does not read, and the likeliest card is wrong.
            r.hands[1][2] = None;
            r.likely[1][2] = Some((good.hands[1][2].unwrap() + 1) % 13);
            assert_eq!(hold(&mut l, &r, &mut now, 2200), Seen::Clear, "seed {seed}");
            assert!(l.guessing());
            hold(&mut l, &good, &mut now, 3200);
            let got = l.state.unwrap();
            assert_eq!((got.hands, got.trades, got.deck()), (s.hands, s.trades, s.deck()), "seed {seed}");
            assert!(!l.guessing() && !l.guessed, "seed {seed}");
        }
    }

    #[test]
    fn turn_change_ends_advice_at_once() {
        let (mut l, mut now, s) = start();
        let mut r = reading(&s);
        (r.turn, r.hands[0][1]) = (1, None);
        assert_ne!(hold(&mut l, &r, &mut now, 100), Seen::Clear);
    }

    #[test]
    fn old_advice_stays_away_when_the_turn_comes_back() {
        let (mut l, mut now, s) = start();
        let mut r = reading(&s);
        r.turn = 1;
        r.hands[1][0] = None;
        hold(&mut l, &r, &mut now, 200);
        hold(&mut l, &r, &mut now, 2000);
        // Your turn again, on a table that needs a while to believe.
        let mut r = reading(&s);
        r.score = [Some(20), Some(11)];
        assert_eq!(hold(&mut l, &r, &mut now, 900), Seen::Looking);
        assert_eq!(hold(&mut l, &r, &mut now, 900), Seen::Clear);
        assert_eq!(l.state.unwrap().score, [20, 11]);
    }

    #[test]
    fn waits_before_believing() {
        let s = deal(IN_GAME, &mut Rng::new(5));
        let mut l = Live::default();
        assert_eq!(l.feed(Some(&reading(&s)), 100), Seen::Looking);
        assert_eq!(l.feed(Some(&reading(&s)), 200), Seen::Looking);
        assert_eq!(l.feed(Some(&reading(&s)), 350), Seen::Clear);
        assert_eq!(l.feed(None, 400), Seen::Looking);
        assert_eq!(l.feed(None, 800), Seen::Nothing);
    }

    #[test]
    fn joined_halfway_then_a_new_match() {
        let (mut l, mut now, s) = start();
        let mut r = reading(&s);
        r.score = [Some(20), Some(11)];
        hold(&mut l, &r, &mut now, 900);
        assert_eq!(l.state, Some(s));
        assert_eq!(hold(&mut l, &r, &mut now, 900), Seen::Clear);
        assert!(l.guessed);
        l.feed(None, now + 1000);
        now += 1000;
        let again = deal(IN_GAME, &mut Rng::new(77));
        assert_eq!(hold(&mut l, &reading(&again), &mut now, 600), Seen::Clear);
        assert!(!l.guessed);
        assert_eq!(l.state.unwrap(), again);
    }

    #[test]
    fn five_of_a_kind_is_a_misread() {
        let (mut l, mut now, s) = start();
        let mut r = reading(&s);
        (r.hands[0], r.hands[1][0]) = ([Some(4); 4], Some(4));
        assert_eq!(hold(&mut l, &r, &mut now, 4000), Seen::Unsure);
        assert_eq!(l.state, Some(s));
    }
}
