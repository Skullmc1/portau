//! One match on the 2D table. Player 0 is you.

use crate::rules::*;
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Rival {
    Ai,
    House,
    /// The user enters what the real opponent did.
    Me,
}

#[derive(Clone)]
struct Moment {
    state: State,
    /// Cards in the order they lie in each hand.
    hands: [Vec<u8>; 2],
    /// Cards seen leaving play.
    gone: Vec<u8>,
    rng: Rng,
    last: Option<Value>,
}

pub struct Session {
    now: Moment,
    past: Vec<Moment>,
    pub rival: Rival,
    /// The user enters each card that was really drawn.
    pub manual_draws: bool,
    /// Changes with everything that happens, so late advice can be told apart.
    pub id: u64,
}

const SHORT: [&str; KINDS] = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K", "Joker"];

pub fn action_json(s: &State, a: Action) -> Value {
    match a {
        Action::Place(card, slot) => json!({ "kind": "place", "card": card, "slot": slot, "points": points(s.filled, slot) }),
        Action::Steal(slot) => json!({ "kind": "steal", "card": slot, "slot": slot, "points": s.rules.steal_points }),
        Action::Trade(card) => json!({ "kind": "trade", "card": card, "points": -1 }),
        Action::Discard => json!({ "kind": "discard" }),
        Action::Pass => json!({ "kind": "pass" }),
    }
}

pub fn read_action(v: &Value) -> Option<Action> {
    let n = |k: &str| v[k].as_u64().filter(|n| *n < KINDS as u64).map(|n| n as u8);
    Some(match v["kind"].as_str()? {
        "place" => Action::Place(n("card")?, n("slot")?),
        "steal" => Action::Steal(n("slot")?),
        "trade" => Action::Trade(n("card")?),
        "discard" => Action::Discard,
        "pass" => Action::Pass,
        _ => return None,
    })
}

fn spread(hand: &[u8; KINDS]) -> Vec<u8> {
    (0..KINDS as u8).flat_map(|c| std::iter::repeat_n(c, hand[c as usize] as usize)).collect()
}

impl Session {
    pub fn shuffled(rules: Rules, rival: Rival, manual_draws: bool, seed: u64) -> Session {
        let mut rng = Rng::new(seed);
        let state = deal(rules, &mut rng);
        let hands = [spread(&state.hands[0]), spread(&state.hands[1])];
        Session { now: Moment { state, hands, gone: vec![], rng, last: None }, past: vec![], rival, manual_draws, id: 1 }
    }

    /// Starts from an entered table, or says in plain words what is wrong with it.
    /// board: 13 numbers, 0 empty, 1 its card, 2 a Joker. hands: two lists of cards.
    pub fn from_setup(v: &Value, rules: Rules, rival: Rival, manual_draws: bool, seed: u64) -> Result<Session, String> {
        let mut s = State::empty(rules);
        let mut used = [0u8; KINDS];
        let board = v["board"].as_array().filter(|b| b.len() == 13).ok_or("The board needs 13 slots.")?;
        for (i, b) in board.iter().enumerate() {
            match b.as_u64() {
                Some(0) => {}
                Some(k @ 1..=2) => {
                    s.filled |= 1 << i;
                    if k == 2 {
                        s.jokers |= 1 << i;
                    }
                    used[if k == 2 { JOKER as usize } else { i }] += 1;
                }
                _ => return Err("A slot can be empty, its own card or a Joker.".into()),
            }
        }
        if s.filled == 0 {
            return Err("Put the starting card on the board. Click its slot.".into());
        }
        if s.filled == FULL {
            return Err("Every slot is full, so this match is already over.".into());
        }
        let cards = |v: &Value| -> Vec<u8> { v.as_array().map(|a| a.iter().filter_map(|c| c.as_u64()).filter(|c| *c < KINDS as u64).map(|c| c as u8).collect()).unwrap_or_default() };
        let hands = [cards(&v["hands"][0]), cards(&v["hands"][1])];
        for (p, whose) in ["Your hand", "The opponent's hand"].iter().enumerate() {
            if hands[p].len() != 4 {
                return Err(format!("{whose} needs 4 cards. It has {}.", hands[p].len()));
            }
            for c in &hands[p] {
                s.hands[p][*c as usize] += 1;
                used[*c as usize] += 1;
            }
        }
        let gone = cards(&v["gone"]);
        gone.iter().for_each(|c| used[*c as usize] += 1);
        for c in 0..KINDS {
            if used[c] > 4 {
                let name = if c == 13 { "Joker".to_string() } else { SHORT[c].to_string() };
                return Err(format!("There are {} of {name} here, and the deck only has 4.", used[c]));
            }
            s.unseen[c] = 4 - used[c];
        }
        for p in 0..2 {
            s.score[p] = v["score"][p].as_i64().filter(|n| (0..=99).contains(n)).ok_or("Scores go from 0 to 99.")? as i16;
            s.trades[p] = v["trades"][p].as_i64().filter(|n| (0..=TRADES as i64).contains(n)).ok_or("Trades left go from 0 to 4.")? as u8;
        }
        s.turn = (v["turn"].as_u64() == Some(1)) as u8;
        Ok(Session { now: Moment { state: s, hands, gone, rng: Rng::new(seed), last: None }, past: vec![], rival, manual_draws, id: 1 })
    }

    pub fn state(&self) -> &State {
        &self.now.state
    }

    /// True when the app should move for the opponent.
    pub fn rival_to_move(&self) -> bool {
        let s = &self.now.state;
        s.turn == 1 && s.pending == 0 && self.rival != Rival::Me && !s.over()
    }

    pub fn act(&mut self, a: Action) -> bool {
        let mut legal = vec![];
        self.now.state.actions(&mut legal);
        if !legal.contains(&a) {
            return false;
        }
        self.past.push(self.now.clone());
        let p = self.now.state.turn as usize;
        let mut last = action_json(&self.now.state, a);
        last["player"] = json!(p);
        let m = &mut self.now;
        m.last = Some(last);
        // Empty places are kept as 255 so a new card lands where the old one was.
        let mut leave = |c: u8, with: u8| {
            // With an old and a new card of one kind, the old one goes first.
            let i = m.hands[p].iter().position(|h| *h == c).unwrap();
            m.hands[p][i] = with;
        };
        match a {
            Action::Place(c, _) => leave(c, 255),
            Action::Steal(c) => leave(c, JOKER),
            Action::Trade(c) => {
                leave(c, 255);
                m.gone.push(c);
            }
            Action::Discard => {
                let old = std::mem::take(&mut m.hands[p]);
                m.hands[p] = vec![255; old.len()];
                m.gone.extend(old);
            }
            Action::Pass => {}
        }
        m.state.act(a);
        self.id += 1;
        self.fill();
        true
    }

    fn fill(&mut self) {
        while self.now.state.pending > 0 && !self.manual_draws {
            let c = random_card(&self.now.state.unseen, &mut self.now.rng);
            self.receive(c);
        }
        if self.now.state.pending == 0 {
            self.now.hands.iter_mut().for_each(|h| h.retain(|c| *c != 255));
        }
    }

    fn receive(&mut self, card: u8) {
        let hand = &mut self.now.hands[self.now.state.turn as usize];
        match hand.iter().position(|c| *c == 255) {
            Some(i) => hand[i] = card,
            None => hand.push(card),
        }
        self.now.state.draw(card);
    }

    /// The user says which card was drawn.
    pub fn draw(&mut self, card: u8) -> bool {
        if self.now.state.pending == 0 || self.now.state.unseen.get(card as usize).is_none_or(|n| *n == 0) {
            return false;
        }
        self.past.push(self.now.clone());
        self.receive(card);
        self.id += 1;
        self.fill();
        true
    }

    /// The new rules count from here on, also after an undo.
    pub fn set_rules(&mut self, rules: Rules) {
        self.now.state.rules = rules;
        self.past.iter_mut().for_each(|m| m.state.rules = rules);
        self.id += 1;
    }

    /// Changes who draws in the middle of a match.
    pub fn set_manual(&mut self, manual: bool) {
        self.manual_draws = manual;
        self.id += 1;
        self.fill();
    }

    /// Back to the last time the user had something to decide.
    pub fn undo(&mut self) -> bool {
        let Some(mut i) = self.past.len().checked_sub(1) else { return false };
        let theirs = |m: &Moment| self.rival != Rival::Me && m.state.turn == 1 && m.state.pending == 0;
        while theirs(&self.past[i]) {
            if i == 0 {
                return false;
            }
            i -= 1;
        }
        self.past.truncate(i + 1);
        self.now = self.past.pop().unwrap();
        self.id += 1;
        true
    }

    pub fn view(&self) -> Value {
        let s = &self.now.state;
        let mut actions = vec![];
        if !self.rival_to_move() {
            s.actions(&mut actions);
        }
        json!({
            "id": self.id,
            "board": (0..13).map(|i| (s.filled >> i & 1) + (s.jokers >> i & 1)).collect::<Vec<_>>(),
            "hands": self.now.hands,
            "score": s.score,
            "trades": s.trades,
            "turn": s.turn,
            "pending": s.pending,
            "deck": s.deck(),
            "unseen": s.unseen,
            "gone": self.now.gone,
            "actions": actions.iter().map(|a| action_json(s, *a)).collect::<Vec<_>>(),
            "over": s.over(),
            "last": self.now.last,
            "undo": !self.past.is_empty(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Value {
        json!({ "board": [1,0,0,0,1,0,0,2,0,0,0,0,0], "hands": [[6,8,1,13],[10,13,2,12]], "score": [2,4], "trades": [4,4], "turn": 0 })
    }
    fn start(v: &Value) -> Result<Session, String> {
        Session::from_setup(v, IN_GAME, Rival::Me, true, 1)
    }

    #[test]
    fn impossible_tables_are_refused_in_plain_words() {
        assert!(start(&setup()).is_ok());
        let mut v = setup();
        v["hands"][0] = json!([6, 8, 1]);
        assert_eq!(start(&v).err().unwrap(), "Your hand needs 4 cards. It has 3.");
        let mut v = setup();
        v["hands"] = json!([[4, 4, 4, 4], [1, 2, 3, 5]]);
        assert_eq!(start(&v).err().unwrap(), "There are 5 of 5 here, and the deck only has 4.");
        let mut v = setup();
        v["board"] = json!(vec![0; 13]);
        assert!(start(&v).is_err());
        v["board"] = json!(vec![1; 13]);
        assert!(start(&v).is_err());
        let mut v = setup();
        v["score"][0] = json!(-3);
        assert!(start(&v).is_err());
        assert!(start(&json!({})).is_err());
    }

    #[test]
    fn entered_cards_land_where_the_old_one_was() {
        let mut s = start(&setup()).unwrap();
        assert!(!s.act(Action::Place(6, 5)), "not its slot");
        assert!(s.act(Action::Place(8, 8)));
        assert_eq!(s.view()["pending"], 1);
        assert_eq!(s.view()["actions"], json!([]));
        assert!(!s.draw(99));
        assert!(s.draw(3));
        assert_eq!(s.now.hands[0], [6, 3, 1, 13]);
        assert_eq!(s.state().turn, 1);
    }

    #[test]
    fn undo_restores_exactly_and_repeats_the_same_cards() {
        for seed in 0..50 {
            let mut s = Session::shuffled(IN_GAME, Rival::Me, false, seed);
            for _ in 0..6 {
                let (before, mut v) = (s.view(), vec![]);
                s.state().actions(&mut v);
                s.act(v[0]);
                let after = s.view();
                assert!(s.undo());
                let mut again = s.view();
                again["id"] = before["id"].clone();
                assert_eq!(again, before);
                s.act(v[0]);
                assert_eq!(s.view()["hands"], after["hands"]);
                for p in 0..2 {
                    let mut count = [0; KINDS];
                    s.now.hands[p].iter().for_each(|c| count[*c as usize] += 1);
                    assert_eq!(count, s.state().hands[p]);
                }
            }
        }
    }

    #[test]
    fn undo_goes_back_to_your_own_turn() {
        let mut v = setup();
        v["turn"] = json!(0);
        let mut s = Session::from_setup(&v, IN_GAME, Rival::Ai, false, 1).unwrap();
        s.act(Action::Place(8, 8));
        assert!(s.rival_to_move());
        let mut all = vec![];
        s.state().actions(&mut all);
        s.act(all[0]);
        while s.state().turn == 1 {
            s.state().actions(&mut all);
            s.act(all[0]);
        }
        assert!(s.undo());
        assert_eq!((s.state().turn, s.state().score), (0, [2, 4]));
        assert!(!s.undo());
    }
}
