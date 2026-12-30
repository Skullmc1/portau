//! Portau's rules. Cards 0 to 12 are Ace to King and 13 is a Joker; suits do not matter.
//! Players are 0 and 1. Slots 0 to 12 are Ace to King.

pub const JOKER: u8 = 13;
pub const KINDS: usize = 14;
pub const FULL: u16 = (1 << 13) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Place(u8, u8),
    /// Put the real card on this slot's Joker and take the Joker.
    Steal(u8),
    Trade(u8),
    Discard,
    Pass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    pub steal_points: i16,
    /// True: 4 trades for the whole match. False: 4 in each turn.
    pub trades_per_match: bool,
    /// True: stealing a Joker is the whole turn.
    pub steal_ends_turn: bool,
}

pub const IN_GAME: Rules = Rules { steal_points: 0, trades_per_match: true, steal_ends_turn: true };
pub const WEBSITE: Rules = Rules { steal_points: 1, trades_per_match: false, steal_ends_turn: true };
pub const TRADES: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub rules: Rules,
    /// Filled slots, and which of them hold a Joker.
    pub filled: u16,
    pub jokers: u16,
    pub hands: [[u8; KINDS]; 2],
    pub score: [i16; 2],
    pub trades: [u8; 2],
    pub turn: u8,
    /// Cards the current player drew by trading this turn.
    pub fresh: [u8; KINDS],
    /// Cards not seen yet, by kind.
    pub unseen: [u8; KINDS],
    /// How many unseen cards left play without being noticed, so are not in the deck.
    pub missing: u8,
    /// Cards still to be drawn before play goes on.
    pub pending: u8,
    ends: bool,
}

/// Points for filling `slot` when `filled` is already on the board.
#[inline]
pub fn points(filled: u16, slot: u8) -> i16 {
    let left = filled & ((1 << slot) - 1);
    let right = filled >> (slot + 1);
    if left == 0 || right == 0 {
        return 2;
    }
    let to_left = slot as u32 - (15 - left.leading_zeros());
    let to_right = right.trailing_zeros() + 1;
    if to_left == to_right { 7 } else { 4 }
}

impl State {
    /// A table with everything still unseen and nothing placed.
    pub fn empty(rules: Rules) -> State {
        let mut unseen = [4; KINDS];
        unseen[JOKER as usize] = 4;
        State { rules, filled: 0, jokers: 0, hands: [[0; KINDS]; 2], score: [0; 2], trades: [TRADES; 2], turn: 0, fresh: [0; KINDS], unseen, missing: 0, pending: 0, ends: false }
    }

    pub fn deck(&self) -> u32 {
        (self.unseen.iter().map(|n| *n as u32).sum::<u32>()).saturating_sub(self.missing as u32)
    }

    pub fn hand_size(&self, player: u8) -> u32 {
        self.hands[player as usize].iter().map(|n| *n as u32).sum()
    }

    pub fn empties(&self) -> u32 {
        13 - self.filled.count_ones()
    }

    /// Can this player put something on the board or steal?
    pub fn can_play(&self, player: u8) -> bool {
        let h = &self.hands[player as usize];
        (h[JOKER as usize] > 0 && self.filled != FULL) || (0..13).any(|r| h[r] > 0 && (self.filled >> r & 1 == 0 || self.jokers >> r & 1 == 1))
    }

    pub fn can_trade(&self) -> bool {
        self.trades[self.turn as usize] > 0 && self.score[self.turn as usize] >= 1 && self.deck() > 0
    }

    pub fn over(&self) -> bool {
        self.filled == FULL || (self.pending == 0 && self.deck() == 0 && !self.can_play(0) && !self.can_play(1))
    }

    /// Everything the current player may do. Never empty while the match is on and no draw is due.
    pub fn actions(&self, out: &mut Vec<Action>) {
        out.clear();
        if self.pending > 0 || self.over() {
            return;
        }
        let h = &self.hands[self.turn as usize];
        for r in 0..13u8 {
            if self.filled >> r & 1 == 0 {
                if h[r as usize] > 0 {
                    out.push(Action::Place(r, r));
                }
                if h[JOKER as usize] > 0 {
                    out.push(Action::Place(JOKER, r));
                }
            } else if self.jokers >> r & 1 == 1 && h[r as usize] > 0 {
                out.push(Action::Steal(r));
            }
        }
        let stuck = out.is_empty();
        if self.can_trade() {
            for c in 0..KINDS as u8 {
                if h[c as usize] > self.fresh[c as usize] {
                    out.push(Action::Trade(c));
                }
            }
        }
        if stuck {
            out.push(if self.deck() > 0 { Action::Discard } else { Action::Pass });
        }
    }

    /// Does a legal action. Cards it calls for must then be given with `draw`.
    pub fn act(&mut self, a: Action) {
        let p = self.turn as usize;
        let mut draws = 0;
        self.ends = true;
        match a {
            Action::Place(card, slot) => {
                self.score[p] += points(self.filled, slot);
                self.hands[p][card as usize] -= 1;
                self.filled |= 1 << slot;
                if card == JOKER {
                    self.jokers |= 1 << slot;
                }
                draws = if self.filled == FULL { 0 } else { 1 };
            }
            Action::Steal(slot) => {
                self.score[p] += self.rules.steal_points;
                self.hands[p][slot as usize] -= 1;
                self.hands[p][JOKER as usize] += 1;
                self.jokers &= !(1 << slot);
                self.ends = self.rules.steal_ends_turn;
            }
            Action::Trade(card) => {
                self.score[p] -= 1;
                self.trades[p] -= 1;
                self.hands[p][card as usize] -= 1;
                self.ends = false;
                draws = 1;
            }
            Action::Discard => {
                draws = self.hand_size(self.turn) as u8;
                self.hands[p] = [0; KINDS];
            }
            Action::Pass => {}
        }
        self.pending = (draws as u32).min(self.deck()) as u8;
        self.settle();
    }

    /// The current player gets this card from the deck.
    pub fn draw(&mut self, card: u8) {
        let p = self.turn as usize;
        self.unseen[card as usize] -= 1;
        self.hands[p][card as usize] += 1;
        if !self.ends {
            self.fresh[card as usize] += 1;
        }
        self.pending -= 1;
        self.settle();
    }

    fn settle(&mut self) {
        if self.pending == 0 && self.ends {
            self.ends = false;
            self.fresh = [0; KINDS];
            self.turn ^= 1;
            if !self.rules.trades_per_match {
                self.trades = [TRADES; 2];
            }
        }
    }

    /// 1 when player 0 has won, 0 when player 1 has, a half for a tie.
    pub fn result(&self) -> f32 {
        match self.score[0].cmp(&self.score[1]) {
            std::cmp::Ordering::Greater => 1.0,
            std::cmp::Ordering::Equal => 0.5,
            std::cmp::Ordering::Less => 0.0,
        }
    }
}

/// Small, fast random numbers that can be repeated from a seed.
#[derive(Clone)]
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03);
        r.next();
        r
    }
    #[inline]
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    #[inline]
    pub fn below(&mut self, n: u32) -> u32 {
        ((self.next() >> 32) * n as u64 >> 32) as u32
    }
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// A random card out of the unseen ones.
#[inline]
pub fn random_card(unseen: &[u8; KINDS], rng: &mut Rng) -> u8 {
    let total: u32 = unseen.iter().map(|n| *n as u32).sum();
    let mut k = rng.below(total);
    for (c, n) in unseen.iter().enumerate() {
        if k < *n as u32 {
            return c as u8;
        }
        k -= *n as u32;
    }
    unreachable!()
}

/// A fresh match: one card on the board (never a Joker), four cards each, a random first player.
pub fn deal(rules: Rules, rng: &mut Rng) -> State {
    let mut s = State::empty(rules);
    let first = rng.below(13) as u8;
    s.unseen[first as usize] -= 1;
    s.filled = 1 << first;
    for i in 0..8 {
        let c = random_card(&s.unseen, rng);
        s.unseen[c as usize] -= 1;
        s.hands[i % 2][c as usize] += 1;
    }
    s.turn = rng.below(2) as u8;
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(board: &[u8], mine: &[u8], theirs: &[u8]) -> State {
        let mut s = State::empty(IN_GAME);
        for b in board {
            s.filled |= 1 << b;
            s.unseen[*b as usize] -= 1;
        }
        for (p, h) in [mine, theirs].iter().enumerate() {
            for c in *h {
                s.hands[p][*c as usize] += 1;
                s.unseen[*c as usize] -= 1;
            }
        }
        s
    }
    fn actions(s: &State) -> Vec<Action> {
        let mut v = vec![];
        s.actions(&mut v);
        v
    }

    #[test]
    fn official_scoring_example() {
        let filled = 1 | 1 << 4 | 1 << 7; // A, 5 and 8
        for (slot, p) in [(2, 7), (1, 4), (3, 4), (5, 4), (6, 4), (8, 2), (9, 2), (10, 2), (11, 2), (12, 2)] {
            assert_eq!(points(filled, slot), p, "slot {slot}");
        }
        assert_eq!(points(1 << 3 | 1 << 5, 4), 7, "side by side on both sides");
        assert_eq!(points(1 << 5, 0), 2);
    }

    #[test]
    fn placing_draws_one_and_ends_the_turn() {
        let mut s = table(&[0, 4], &[2, 2, 9, 13], &[1, 1, 1, 1]);
        s.act(Action::Place(2, 2));
        assert_eq!((s.score, s.pending, s.turn), ([7, 0], 1, 0));
        assert!(actions(&s).is_empty(), "waits for the card");
        s.draw(8);
        assert_eq!((s.pending, s.turn, s.hand_size(0)), (0, 1, 4));
    }

    #[test]
    fn stealing_a_joker() {
        for (rules, gain) in [(IN_GAME, 0), (WEBSITE, 1)] {
            let mut s = table(&[0], &[6, 1, 1, 1], &[2, 2, 2, 2]);
            s.rules = rules;
            s.filled |= 1 << 6;
            s.jokers = 1 << 6;
            assert!(actions(&s).contains(&Action::Steal(6)));
            s.act(Action::Steal(6));
            assert_eq!((s.score[0], s.jokers, s.filled >> 6 & 1), (gain, 0, 1));
            assert_eq!((s.hands[0][13], s.hands[0][6], s.pending, s.turn), (1, 0, 0, 1));
        }
        let mut s = table(&[0], &[6, 1, 1, 1], &[2, 2, 2, 2]);
        s.rules.steal_ends_turn = false;
        s.filled |= 1 << 6;
        s.jokers = 1 << 6;
        s.act(Action::Steal(6));
        assert_eq!(s.turn, 0);
    }

    #[test]
    fn trades_cost_a_point_and_fresh_cards_stay() {
        let mut s = table(&[0], &[5, 6, 7, 8], &[2, 2, 2, 2]);
        assert!(!actions(&s).iter().any(|a| matches!(a, Action::Trade(_))), "no points, no trade");
        s.score[0] = 3;
        s.act(Action::Trade(5));
        s.draw(6);
        assert_eq!((s.score[0], s.trades[0], s.turn, s.hands[0][6]), (2, 3, 0, 2));
        // One of the two 7s is fresh, the other can still go.
        assert!(actions(&s).contains(&Action::Trade(6)));
        s.act(Action::Trade(6));
        s.draw(9);
        assert!(!actions(&s).contains(&Action::Trade(6)));
        assert!(!actions(&s).contains(&Action::Trade(9)));
        assert!(actions(&s).contains(&Action::Trade(7)));
        s.trades[0] = 0;
        assert!(!actions(&s).iter().any(|a| matches!(a, Action::Trade(_))), "none left");
    }

    #[test]
    fn trades_come_back_each_turn_only_on_the_website() {
        for (rules, left) in [(IN_GAME, 3), (WEBSITE, 4)] {
            let mut s = table(&[0], &[5, 6, 7, 8], &[2, 2, 2, 2]);
            s.rules = rules;
            s.score[0] = 3;
            s.act(Action::Trade(5));
            s.draw(9);
            s.act(Action::Place(9, 9));
            s.draw(9);
            assert_eq!(s.trades[0], left);
        }
    }

    #[test]
    fn discard_only_when_stuck() {
        let mut s = table(&[0, 1], &[0, 0, 1, 1], &[2, 2, 2, 2]);
        assert_eq!(actions(&s), [Action::Discard]);
        s.act(Action::Discard);
        assert_eq!(s.pending, 4);
        for c in [5, 6, 7, 8] {
            s.draw(c);
        }
        assert_eq!((s.turn, s.score), (1, [0, 0]));
        assert!(!actions(&table(&[0, 1], &[0, 0, 1, 13], &[])).contains(&Action::Discard), "a Joker can always go down");
        let mut s = table(&[0, 1], &[0, 0, 1, 1], &[]);
        s.jokers = 1;
        assert_eq!(actions(&s), [Action::Steal(0)]);
    }

    #[test]
    fn empty_deck_stops_draws() {
        let mut s = table(&[0, 1], &[0, 0, 1, 1], &[5, 6, 7, 8]);
        s.score = [3, 3];
        s.missing = s.unseen.iter().sum();
        assert_eq!(s.deck(), 0);
        assert_eq!(actions(&s), [Action::Pass]);
        s.act(Action::Pass);
        s.act(Action::Place(5, 5));
        assert_eq!((s.pending, s.turn, s.hand_size(1)), (0, 0, 3));
        s.hands[1] = [0; KINDS];
        assert!(s.over(), "nobody can go on");
    }

    #[test]
    fn last_card_ends_the_match() {
        let mut s = table(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], &[12, 1, 1, 1], &[2, 2, 2]);
        s.act(Action::Place(12, 12));
        assert!(s.over());
        assert_eq!((s.score[0], s.pending, s.result()), (2, 0, 1.0));
        assert!(actions(&s).is_empty());
    }

    #[test]
    fn random_matches_all_end_with_56_cards() {
        let mut v = vec![];
        for seed in 0..10_000 {
            let mut rng = Rng::new(seed);
            let mut s = deal(if seed % 2 == 0 { IN_GAME } else { WEBSITE }, &mut rng);
            let (mut gone, mut steps) = (0u32, 0);
            while !s.over() {
                s.actions(&mut v);
                assert!(!v.is_empty(), "seed {seed}: no action");
                let a = v[rng.below(v.len() as u32) as usize];
                gone += match a {
                    Action::Trade(_) => 1,
                    Action::Discard => s.hand_size(s.turn),
                    _ => 0,
                };
                s.act(a);
                while s.pending > 0 {
                    let c = random_card(&s.unseen, &mut rng);
                    s.draw(c);
                }
                let seen = s.filled.count_ones() + s.hand_size(0) + s.hand_size(1) + gone;
                assert_eq!(seen + s.unseen.iter().map(|n| *n as u32).sum::<u32>(), 56);
                assert!(s.score.iter().all(|p| *p >= 0));
                steps += 1;
                assert!(steps < 500, "seed {seed} never ends");
            }
            assert!(s.score[0] + s.score[1] <= 80);
        }
    }
}
