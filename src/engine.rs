//! Finds the move with the best chance to win. A tree search that treats every draw as chance:
//! it picks random unseen cards and never knows the real deck order.

use crate::rules::*;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Points a Joker kept in hand is worth, roughly.
const JOKER_WORTH: f32 = 2.5;
/// How much a sure win still cares about winning by more. Too small to change real choices.
const MARGIN: f32 = 0.02;
/// How freely it tries moves that look worse. Chosen with the arena.
pub const EXPLORE: f32 = 1.1;
/// Tree size limit for each thread, so memory stays low next to the game.
const MAX_NODES: usize = 60_000;

pub const NAMES: [&str; KINDS] = ["Ace", "2", "3", "4", "5", "6", "7", "8", "9", "10", "Jack", "Queen", "King", "Joker"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Opponent {
    /// Plays as well as we do.
    Strong,
    /// Plays the website House's habits.
    House,
    /// Plays like the opponents in the game, as recorded from real matches.
    Game,
}

impl Opponent {
    /// The move of an opponent with fixed habits, or None when it has to be searched for.
    fn habit(self, s: &State, rng: &mut Rng) -> Option<Action> {
        match self {
            Opponent::Strong => None,
            Opponent::House => Some(house(s, rng)),
            Opponent::Game => Some(gamer(s, rng)),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Options {
    pub threads: usize,
    pub time: Duration,
    /// Tries for each thread; 0 for no limit.
    pub tries: u32,
    pub seed: u64,
    pub opponent: Opponent,
    pub explore: f32,
}

impl Options {
    pub fn live(opponent: Opponent) -> Options {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        Options { threads: (cores / 4).clamp(1, 8), time: Duration::from_millis(1800), tries: 0, seed: 1, opponent, explore: EXPLORE }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Move {
    pub action: Action,
    /// Chance to win for the player to move, a tie counting half.
    pub win: f32,
    pub tries: u32,
}

/// The best points this player could score right now, and with which card on which slot.
pub fn best_reply(s: &State, player: u8) -> Option<(i16, u8, u8)> {
    let h = &s.hands[player as usize];
    let mut best: Option<(i16, u8, u8)> = None;
    for r in 0..13u8 {
        if s.filled >> r & 1 == 0 && (h[r as usize] > 0 || h[JOKER as usize] > 0) {
            let p = points(s.filled, r);
            let card = if h[r as usize] > 0 { r } else { JOKER };
            if best.is_none_or(|b| p > b.0 || (p == b.0 && b.1 == JOKER && card != JOKER)) {
                best = Some((p, card, r));
            }
        }
    }
    best
}

/// Slots whose Joker this player could swap for a card in hand right now.
pub fn jokers_to_take(s: &State, player: u8) -> Vec<u8> {
    (0..13).filter(|r| s.jokers >> r & 1 == 1 && s.hands[player as usize][*r as usize] > 0).collect()
}

/// "the Joker on 5", or "the Joker on 3 or 5".
pub fn joker_words(slots: &[u8]) -> String {
    let names: Vec<&str> = slots.iter().map(|r| NAMES[*r as usize]).collect();
    format!("the Joker on {}", names.join(" or "))
}

#[inline]
fn reply_points(filled: u16, hand: &[u8; KINDS]) -> f32 {
    let mut best = 0;
    for r in 0..13u8 {
        if filled >> r & 1 == 0 && (hand[r as usize] > 0 || hand[JOKER as usize] > 0) {
            best = best.max(points(filled, r));
            if best == 7 {
                break;
            }
        }
    }
    best as f32
}

/// A quick guess at how good each action is: its points minus the best answer to it. With
/// `odds`, trades are weighed by what could be drawn. That makes the win chance steadier when
/// trades are possible; in 2,700 matches it won as often as the plain guess.
fn rate(s: &State, actions: &[Action], out: &mut Vec<f32>, odds: bool) {
    let them = &s.hands[s.turn as usize ^ 1];
    let mut best = f32::MIN;
    out.clear();
    for a in actions {
        let v = match *a {
            Action::Place(card, slot) => {
                let filled = s.filled | 1 << slot;
                let last = filled == FULL;
                points(s.filled, slot) as f32 - 0.85 * reply_points(filled, them) - if card == JOKER && !last { JOKER_WORTH } else { 0.0 }
            }
            Action::Steal(_) => s.rules.steal_points as f32 + JOKER_WORTH - 0.85 * reply_points(s.filled, them),
            _ => continue_later(),
        };
        best = best.max(v);
        out.push(v);
    }
    if odds && s.can_trade() {
        return rate_trades(s, actions, out, them);
    }
    let base = if best == f32::MIN { 0.0 } else { best };
    for (a, v) in actions.iter().zip(out.iter_mut()) {
        if let Action::Trade(c) = *a {
            let dead = c != JOKER && s.filled >> c & 1 == 1 && s.jokers >> c & 1 == 0;
            *v = base - if dead { 0.8 } else if c == JOKER { 6.0 } else { 2.5 };
        } else if v.is_nan() {
            *v = 0.0;
        }
    }
}

/// A trade costs a point and is worth the best of what the new card and the other cards can do.
fn rate_trades(s: &State, actions: &[Action], out: &mut [f32], them: &[u8; KINDS]) {
    // What each kind would be worth as the card just drawn.
    let steal = s.rules.steal_points as f32 + JOKER_WORTH - 0.85 * reply_points(s.filled, them);
    let mut worth = [f32::MIN; KINDS];
    for r in 0..13u8 {
        if s.filled >> r & 1 == 0 {
            let filled = s.filled | 1 << r;
            let v = points(s.filled, r) as f32 - 0.85 * reply_points(filled, them);
            worth[r as usize] = v;
            worth[JOKER as usize] = worth[JOKER as usize].max(v - if filled == FULL { 0.0 } else { JOKER_WORTH });
        } else if s.jokers >> r & 1 == 1 {
            worth[r as usize] = steal;
        }
    }
    let hand = &s.hands[s.turn as usize];
    // With nothing to play the hand is thrown away and the turn is lost.
    let stuck = -0.85 * reply_points(s.filled, them);
    let all: u32 = s.unseen.iter().map(|n| *n as u32).sum();
    for (a, v) in actions.iter().zip(out.iter_mut()) {
        if let Action::Trade(card) = *a {
            let keep = (0..KINDS).filter(|c| hand[*c] > (*c == card as usize) as u8).map(|c| worth[c]).fold(stuck, f32::max);
            let sum: f32 = (0..KINDS).map(|c| s.unseen[c] as f32 * worth[c].max(keep)).sum();
            *v = sum / all as f32 - 1.0;
        } else if v.is_nan() {
            *v = stuck;
        }
    }
}

/// Marks an action whose value depends on the others.
fn continue_later() -> f32 {
    f32::NAN
}

fn draw_all(s: &mut State, rng: &mut Rng) -> u32 {
    let mut cards = [0u8; 4];
    let mut n = 0;
    while s.pending > 0 {
        let c = random_card(&s.unseen, rng);
        s.draw(c);
        cards[n] = c + 1;
        n += 1;
    }
    cards[..n].sort_unstable();
    cards.iter().fold(0, |k, c| k << 4 | *c as u32)
}

/// Plays the rest of the match quickly but sensibly.
fn finish(s: &mut State, rng: &mut Rng, actions: &mut Vec<Action>, rates: &mut Vec<f32>) {
    while !s.over() {
        s.actions(actions);
        rate(s, actions, rates, true);
        let mut pick = 0;
        let mut top = f32::MIN;
        for (i, v) in rates.iter().enumerate() {
            let v = v + rng.unit() * 1.5;
            if v > top {
                (top, pick) = (v, i);
            }
        }
        s.act(actions[pick]);
        draw_all(s, rng);
    }
}

struct Edge {
    action: Action,
    prior: f32,
    tries: u32,
    /// Sums for player 0: with the small bonus for margin, and plain wins.
    value: f32,
    wins: f32,
    next: Vec<(u32, u32)>,
}

struct Tree {
    nodes: Vec<Vec<Edge>>,
    rng: Rng,
    root: State,
    opponent: Opponent,
    explore: f32,
    actions: Vec<Action>,
    rates: Vec<f32>,
    path: Vec<(u32, u32)>,
}

impl Tree {
    fn new(root: State, opponent: Opponent, explore: f32, seed: u64) -> Tree {
        let mut t = Tree { nodes: vec![], rng: Rng::new(seed), root, opponent, explore, actions: vec![], rates: vec![], path: vec![] };
        t.grow(&root);
        t
    }

    fn grow(&mut self, s: &State) -> u32 {
        s.actions(&mut self.actions);
        rate(s, &self.actions, &mut self.rates, false);
        let top = self.rates.iter().copied().fold(f32::MIN, f32::max);
        let weights: Vec<f32> = self.rates.iter().map(|v| ((v - top) / 2.5).exp()).collect();
        let sum: f32 = weights.iter().sum();
        let edges = self.actions.iter().zip(weights).map(|(a, w)| Edge { action: *a, prior: w / sum, tries: 0, value: 0.0, wins: 0.0, next: vec![] }).collect();
        self.nodes.push(edges);
        self.nodes.len() as u32 - 1
    }

    fn select(&self, node: u32, player: u8) -> usize {
        let edges = &self.nodes[node as usize];
        let n: u32 = edges.iter().map(|e| e.tries).sum();
        let total: f32 = edges.iter().map(|e| e.value).sum();
        let mean = |value: f32, tries: u32| {
            let v = value / tries as f32;
            if player == 0 { v } else { 1.0 - v }
        };
        // Something untried is expected to be a little worse than what is known.
        let unknown = if n == 0 { 0.5 } else { mean(total, n) - 0.08 };
        let spread = self.explore * (n as f32 + 1.0).sqrt();
        let (mut best, mut pick) = (f32::MIN, 0);
        for (i, e) in edges.iter().enumerate() {
            let v = if e.tries == 0 { unknown } else { mean(e.value, e.tries) } + spread * e.prior / (1 + e.tries) as f32;
            if v > best {
                (best, pick) = (v, i);
            }
        }
        pick
    }

    fn step(&mut self) {
        let mut s = self.root;
        let mut node = 0u32;
        self.path.clear();
        while !s.over() {
            let habit = if s.turn != self.root.turn { self.opponent.habit(&s, &mut self.rng) } else { None };
            let i = match habit {
                Some(a) => self.nodes[node as usize].iter().position(|e| e.action == a).unwrap(),
                None => self.select(node, s.turn),
            };
            self.path.push((node, i as u32));
            s.act(self.nodes[node as usize][i].action);
            let key = draw_all(&mut s, &mut self.rng);
            if s.over() {
                break;
            }
            let known = self.nodes[node as usize][i].next.iter().find(|n| n.0 == key).map(|n| n.1);
            if let Some(next) = known {
                node = next;
                continue;
            }
            if self.nodes.len() < MAX_NODES {
                let next = self.grow(&s);
                self.nodes[node as usize][i].next.push((key, next));
            }
            if self.opponent == Opponent::Strong {
                finish(&mut s, &mut self.rng, &mut self.actions, &mut self.rates);
            } else {
                self.finish_against_habits(&mut s);
            }
            break;
        }
        let win = s.result();
        let margin = (s.score[0] - s.score[1]) as f32;
        let value = win * (1.0 - MARGIN) + MARGIN * (0.5 + margin / 80.0).clamp(0.0, 1.0);
        for (n, i) in &self.path {
            let e = &mut self.nodes[*n as usize][*i as usize];
            e.tries += 1;
            e.value += value;
            e.wins += win;
        }
    }

    fn finish_against_habits(&mut self, s: &mut State) {
        while !s.over() {
            let habit = if s.turn != self.root.turn { self.opponent.habit(s, &mut self.rng) } else { None };
            let a = habit.unwrap_or_else(|| careful(s, &mut self.rng));
            s.act(a);
            draw_all(s, &mut self.rng);
        }
    }

    /// Tries and win chance for each first move. The chance follows the best moves found rather
    /// than the average of everything tried, which would undersell a good position.
    fn tally(&self) -> Vec<(u32, f32)> {
        // Later nodes are always deeper, so going backwards has every answer ready.
        let mut worth = vec![0.0f32; self.nodes.len()];
        for (i, edges) in self.nodes.iter().enumerate().rev() {
            let n: u32 = edges.iter().map(|e| e.tries).sum();
            worth[i] = if n < 40 {
                -1.0
            } else {
                edges.iter().max_by_key(|e| e.tries).map_or(-1.0, |e| Self::edge_worth(e, &worth, &self.nodes))
            };
        }
        self.nodes[0].iter().map(|e| (e.tries, e.tries as f32 * if e.tries == 0 { 0.0 } else { Self::edge_worth(e, &worth, &self.nodes) })).collect()
    }

    fn edge_worth(e: &Edge, worth: &[f32], nodes: &[Vec<Edge>]) -> f32 {
        let mean = e.wins / e.tries as f32;
        // Swap the average for the better number wherever a next position was looked at enough.
        let mut sum = e.wins;
        for (_, n) in &e.next {
            let w = worth[*n as usize];
            if w >= 0.0 {
                let (tries, wins) = nodes[*n as usize].iter().fold((0, 0.0), |(t, w), e| (t + e.tries, w + e.wins));
                sum += w * tries as f32 - wins;
            }
        }
        if e.next.is_empty() { mean } else { (sum / e.tries as f32).clamp(0.0, 1.0) }
    }
}

fn ranked(root: &State, tallies: &[Vec<(u32, f32)>]) -> Vec<Move> {
    let mut actions = vec![];
    root.actions(&mut actions);
    let mut moves: Vec<Move> = actions
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let (n, w) = tallies.iter().filter_map(|t| t.get(i)).fold((0, 0.0), |(n, w), t| (n + t.0, w + t.1));
            let win = if n == 0 { 0.0 } else { w / n as f32 };
            Move { action: *a, win: if root.turn == 0 { win } else { 1.0 - win }, tries: n }
        })
        .filter(|m| m.tries > 0)
        .collect();
    // The most tried move is the pick: against picking by win chance it won slightly more
    // matches. A less tested move that looks better is only shown as equally good.
    moves.sort_by(|a, b| b.tries.cmp(&a.tries));
    let top = moves.first().map_or(0.0, |m| m.win);
    moves.iter_mut().for_each(|m| m.win = m.win.min(top));
    if let Some(rest) = moves.get_mut(1..) {
        rest.sort_by(|a, b| b.win.total_cmp(&a.win));
    }
    moves
}

/// Every move that was tried, best first. `on_update` gets early answers along the way.
/// Returns nothing if `stop` was set or no move is due.
pub fn analyse(root: &State, o: Options, stop: &AtomicBool, mut on_update: impl FnMut(&[Move])) -> Vec<Move> {
    if root.over() || root.pending > 0 {
        return vec![];
    }
    let tallies = Mutex::new(vec![vec![]; o.threads]);
    let begin = Instant::now();
    let running = std::sync::atomic::AtomicUsize::new(o.threads);
    std::thread::scope(|scope| {
        for t in 0..o.threads {
            let (tallies, running) = (&tallies, &running);
            scope.spawn(move || {
                let mut tree = Tree::new(*root, o.opponent, o.explore, o.seed.wrapping_mul(1000) + t as u64);
                let mut done = 0;
                let mut told = Instant::now();
                while (o.tries == 0 || done < o.tries) && !stop.load(Relaxed) && (o.time.is_zero() || begin.elapsed() < o.time) {
                    let n = if o.tries == 0 { 256 } else { 256.min(o.tries - done) };
                    (0..n).for_each(|_| tree.step());
                    done += n;
                    if told.elapsed() > Duration::from_millis(120) {
                        let now = tree.tally();
                        tallies.lock().unwrap()[t] = now;
                        told = Instant::now();
                    }
                }
                let last = tree.tally();
                tallies.lock().unwrap()[t] = last;
                running.fetch_sub(1, Relaxed);
            });
        }
        let mut next = Duration::from_millis(250);
        while o.tries == 0 && running.load(Relaxed) > 0 {
            std::thread::sleep(Duration::from_millis(15));
            if begin.elapsed() > next && !stop.load(Relaxed) {
                next += Duration::from_millis(350);
                let now = ranked(root, &tallies.lock().unwrap());
                if !now.is_empty() {
                    on_update(&now);
                }
            }
        }
    });
    if stop.load(Relaxed) {
        return vec![];
    }
    let moves = ranked(root, &tallies.lock().unwrap());
    moves
}

fn pick(list: &[Action], rng: &mut Rng) -> Option<Action> {
    (!list.is_empty()).then(|| list[rng.below(list.len() as u32) as usize])
}

/// Always takes the most points now, and trades only when stuck.
pub fn greedy(s: &State, rng: &mut Rng) -> Action {
    let mut all = vec![];
    s.actions(&mut all);
    let worth = |a: &Action| match a {
        Action::Place(c, slot) => points(s.filled, *slot) * 2 - (*c == JOKER) as i16,
        Action::Steal(_) => 1,
        Action::Trade(_) => 0,
        _ => -1,
    };
    let top = all.iter().map(worth).max().unwrap();
    all.retain(|a| worth(a) == top);
    pick(&all, rng).unwrap()
}

/// Points minus the best answer, one move ahead.
pub fn careful(s: &State, rng: &mut Rng) -> Action {
    let (mut all, mut rates) = (vec![], vec![]);
    s.actions(&mut all);
    rate(s, &all, &mut rates, false);
    let mut top = (f32::MIN, 0);
    for (i, v) in rates.iter().enumerate() {
        let v = v + rng.unit() * 0.1;
        if v > top.0 {
            top = (v, i);
        }
    }
    all[top.1]
}

/// The website House, as two fan guides describe it. The in-game House may differ.
pub fn house(s: &State, rng: &mut Rng) -> Action {
    let mut all = vec![];
    s.actions(&mut all);
    let of = |p: i16| -> Vec<Action> { all.iter().copied().filter(|a| matches!(a, Action::Place(_, slot) if points(s.filled, *slot) == p)).collect() };
    let trades: Vec<Action> = all.iter().copied().filter(|a| matches!(a, Action::Trade(_))).collect();
    let dead: Vec<Action> = trades.iter().copied().filter(|a| matches!(a, Action::Trade(c) if *c != JOKER && s.filled >> c & 1 == 1)).collect();
    let trade = if dead.is_empty() { &trades } else { &dead };
    if let Some(a) = pick(&of(7), rng).or_else(|| pick(&of(4), rng)) {
        return a;
    }
    let twos = of(2);
    let steals: Vec<Action> = all.iter().copied().filter(|a| matches!(a, Action::Steal(_))).collect();
    let (plays, chance) = if !twos.is_empty() { (twos, 0.3) } else if !steals.is_empty() { (steals, 0.6) } else { (vec![], 1.0) };
    if !trades.is_empty() && rng.unit() < chance {
        return pick(trade, rng).unwrap();
    }
    pick(&plays, rng).unwrap_or(*all.last().unwrap())
}

/// How opponents in the game play, from 38 recorded moves of 2026-12-30: a 7 or a 4 every time
/// it can, otherwise a 2, a stolen Joker or a trade, nearly always of a card with no place.
pub fn gamer(s: &State, rng: &mut Rng) -> Action {
    let mut all = vec![];
    s.actions(&mut all);
    let of = |p: i16| -> Vec<Action> { all.iter().copied().filter(|a| matches!(a, Action::Place(_, slot) if points(s.filled, *slot) == p)).collect() };
    if let Some(a) = pick(&of(7), rng).or_else(|| pick(&of(4), rng)) {
        return a;
    }
    let trades: Vec<Action> = all.iter().copied().filter(|a| matches!(a, Action::Trade(_))).collect();
    let dead: Vec<Action> = trades.iter().copied().filter(|a| matches!(a, Action::Trade(c) if *c != JOKER && (s.filled & !s.jokers) >> c & 1 == 1)).collect();
    let twos = of(2);
    let steals: Vec<Action> = all.iter().copied().filter(|a| matches!(a, Action::Steal(_))).collect();
    let stuck = twos.is_empty() && steals.is_empty();
    // Without a dead card it was never seen to trade, but too little is recorded to rule it out.
    let chance = if stuck { 1.0 } else if dead.is_empty() { 0.1 } else { 0.5 };
    if !trades.is_empty() && rng.unit() < chance {
        return pick(if dead.is_empty() || rng.unit() < 0.1 { &trades } else { &dead }, rng).unwrap();
    }
    let plays = if steals.is_empty() || (!twos.is_empty() && rng.unit() < 0.5) { &twos } else { &steals };
    pick(plays, rng).unwrap_or(*all.last().unwrap())
}

/// Whether the opponents in the game would do this: they never leave more points lying.
pub fn in_character(s: &State, a: Action) -> bool {
    let most = best_reply(s, s.turn).map_or(0, |b| b.0);
    most < 4 || matches!(a, Action::Place(_, slot) if points(s.filled, slot) == most)
}

/// One short line on why a move is good.
pub fn reason(s: &State, a: Action) -> String {
    let mut after = *s;
    after.act(a);
    after.pending = 0;
    let take = jokers_to_take(&after, s.turn ^ 1);
    let answer = || match best_reply(&after, s.turn ^ 1) {
        _ if after.filled == FULL => "It fills the last slot.".to_string(),
        Some((7, _, slot)) if !take.is_empty() => format!("They can answer with a 7 on {}, or take {}.", NAMES[slot as usize], joker_words(&take)),
        _ if !take.is_empty() => format!("It leaves them no 7, but they can take {}.", joker_words(&take)),
        Some((7, JOKER, slot)) => format!("Their Joker can take a 7 on {}.", NAMES[slot as usize]),
        Some((7, _, slot)) => format!("They can answer with a 7 on {}.", NAMES[slot as usize]),
        _ => "It leaves them no 7.".to_string(),
    };
    match a {
        Action::Place(..) => answer(),
        Action::Steal(_) => format!("Puts the Joker in your hand. {}", answer()),
        Action::Trade(c) if c != JOKER && (s.filled & !s.jokers) >> c & 1 == 1 => format!("Your {} has nowhere to go.", NAMES[c as usize]),
        Action::Trade(_) => "A new card is worth more than the point.".into(),
        Action::Discard => "Nothing in this hand can be played.".into(),
        Action::Pass => "The deck is empty and nothing fits.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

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
    fn best(s: &State, tries: u32) -> Vec<Move> {
        let o = Options { threads: 4, time: Duration::ZERO, tries, seed: 7, opponent: Opponent::Strong, explore: EXPLORE };
        analyse(s, o, &AtomicBool::new(false), |_| {})
    }

    /// The true win chance for player 0, by going through every draw.
    fn exact(s: &State, seen: &mut HashMap<String, f32>) -> f32 {
        if s.over() {
            return s.result();
        }
        let key = format!("{s:?}");
        if let Some(v) = seen.get(&key) {
            return *v;
        }
        let v = if s.pending > 0 {
            let total: u32 = s.unseen.iter().map(|n| *n as u32).sum();
            (0..KINDS).filter(|c| s.unseen[*c] > 0).map(|c| {
                let mut t = *s;
                t.draw(c as u8);
                s.unseen[c] as f32 / total as f32 * exact(&t, seen)
            }).sum()
        } else {
            let mut all = vec![];
            s.actions(&mut all);
            let values = all.iter().map(|a| {
                let mut t = *s;
                t.act(*a);
                exact(&t, seen)
            });
            if s.turn == 0 { values.fold(0.0, f32::max) } else { values.fold(1.0, f32::min) }
        };
        seen.insert(key, v);
        v
    }

    #[test]
    fn agrees_with_the_full_calculation_on_endings() {
        let all = Mutex::new(vec![]);
        let next = std::sync::atomic::AtomicU64::new(0);
        std::thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| loop {
                    let seed = next.fetch_add(1, Relaxed);
                    if seed >= 40 {
                        return;
                    }
                    let mut rng = Rng::new(seed);
                    let mut s = deal(IN_GAME, &mut rng);
                    // Four slots left, a few points each and a five-card deck.
                    while s.empties() > 4 {
                        let slot = rng.below(13) as u8;
                        if s.filled >> slot & 1 == 0 {
                            s.filled |= 1 << slot;
                            if rng.below(5) == 0 {
                                s.jokers |= 1 << slot;
                            }
                        }
                    }
                    s.score = [15 + rng.below(4) as i16, 15 + rng.below(4) as i16];
                    s.trades = [1, 1];
                    while s.deck() > 5 {
                        let c = random_card(&s.unseen, &mut rng);
                        s.unseen[c as usize] -= 1;
                    }
                    let truth = exact(&s, &mut HashMap::new());
                    let truth = if s.turn == 0 { truth } else { 1.0 - truth };
                    let moves = best(&s, 25_000);
                    // What the chosen move is really worth.
                    let mut t = s;
                    t.act(moves[0].action);
                    let real = exact(&t, &mut HashMap::new());
                    let real = if s.turn == 0 { real } else { 1.0 - real };
                    all.lock().unwrap().push((truth - real, (moves[0].win - truth).abs()));
                });
            }
        });
        let all = all.into_inner().unwrap();
        let worst = all.iter().map(|a| a.0).fold(0.0, f32::max);
        let lost = all.iter().map(|a| a.0).sum::<f32>() / 40.0;
        let off = all.iter().map(|a| a.1).sum::<f32>() / 40.0;
        println!("largest loss against perfect play: {worst}, {lost} on average; shown chance off by {off} on average");
        assert!(worst < 0.05 && lost < 0.004 && off < 0.02);
    }

    #[test]
    fn takes_the_winning_last_card() {
        let mut s = table(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], &[12, 1, 1, 1], &[12, 2, 2, 2]);
        s.score = [30, 31];
        let m = best(&s, 2000);
        assert_eq!(m[0].action, Action::Place(12, 12));
        assert!(m[0].win > 0.99);
    }

    #[test]
    fn does_not_open_a_seven_for_a_held_card() {
        // Both score 2. The 8 makes the 6 an exact middle, and they hold a 6. The 9 leaves no middle.
        let s = table(&[0, 1, 2, 3], &[7, 8, 0, 0], &[5, 0, 1, 1]);
        let m = best(&s, 20_000);
        assert_eq!(m[0].action, Action::Place(8, 8), "{m:?}");
    }

    #[test]
    fn stops_when_told_and_stays_quiet_without_a_move() {
        let s = deal(IN_GAME, &mut Rng::new(3));
        assert!(analyse(&s, Options::live(Opponent::Strong), &AtomicBool::new(true), |_| {}).is_empty());
        let mut t = s;
        t.pending = 1;
        assert!(best(&t, 100).is_empty());
    }

    #[test]
    fn first_answer_within_a_second() {
        let s = deal(IN_GAME, &mut Rng::new(5));
        let begin = Instant::now();
        let mut first = None;
        let m = analyse(&s, Options::live(Opponent::Strong), &AtomicBool::new(false), |_| {
            first.get_or_insert(begin.elapsed());
        });
        println!("first after {first:?}, {} tries", m.iter().map(|m| m.tries).sum::<u32>());
        assert!(first.unwrap() < Duration::from_secs(1));
    }

    #[test]
    fn game_opponents_keep_their_habits() {
        let mut rng = Rng::new(3);
        for seed in 0..300 {
            let mut s = deal(IN_GAME, &mut Rng::new(seed));
            while !s.over() {
                let mut all = vec![];
                s.actions(&mut all);
                let a = gamer(&s, &mut rng);
                assert!(all.contains(&a) && in_character(&s, a), "{a:?} in {s:?}");
                s.act(a);
                draw_all(&mut s, &mut rng);
            }
        }
        // Leaving a 7 between 4 and 6 for a 2 is not something they do.
        let s = table(&[3, 5], &[4, 12, 1, 1], &[]);
        assert!(!in_character(&s, Action::Place(12, 12)) && in_character(&s, Action::Place(4, 4)));
    }
}
