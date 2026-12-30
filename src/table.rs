//! Runs the table page: takes what the user did, answers with scripts for the page to run.

use crate::engine::{self, Move, Opponent, Options};
use crate::rules::*;
use crate::session::*;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Send = Arc<dyn Fn(String) + std::marker::Send + Sync>;

struct Inner {
    session: Session,
    rules: Rules,
    advice: Opponent,
    /// Set to stop the thinking that is going on.
    stop: Arc<AtomicBool>,
}

#[derive(Clone)]
pub struct Table {
    inner: Arc<Mutex<Inner>>,
    send: Send,
}

fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64)
}

fn read_rules(v: &Value) -> Rules {
    match v["rules"].as_str() {
        Some("website") => WEBSITE,
        Some("keep") => Rules { steal_ends_turn: false, ..IN_GAME },
        _ => IN_GAME,
    }
}

fn read_rival(v: &Value) -> Rival {
    match v["rival"].as_str() {
        Some("house") => Rival::House,
        Some("me") => Rival::Me,
        _ => Rival::Ai,
    }
}

impl Table {
    pub fn new(send: impl Fn(String) + std::marker::Send + Sync + 'static) -> Table {
        let session = Session::shuffled(IN_GAME, Rival::Ai, false, seed());
        Table { inner: Arc::new(Mutex::new(Inner { session, rules: IN_GAME, advice: Opponent::Strong, stop: Arc::default() })), send: Arc::new(send) }
    }

    /// Stops thinking, for when nobody is looking.
    pub fn rest(&self) {
        self.inner.lock().unwrap().stop.store(true, Relaxed);
    }

    pub fn handle(&self, text: &str) {
        let Ok(m) = serde_json::from_str::<Value>(text) else { return };
        let mut i = self.inner.lock().unwrap();
        let manual = m["draws"] == "me";
        let ok = match m["do"].as_str().unwrap_or_default() {
            "hello" => true,
            "new" => {
                i.rules = read_rules(&m);
                i.session = Session::shuffled(i.rules, read_rival(&m), manual, seed());
                true
            }
            "setup" => match Session::from_setup(&m["table"], read_rules(&m), read_rival(&m), manual, seed()) {
                Ok(s) => {
                    i.rules = read_rules(&m);
                    i.session = s;
                    (self.send)("closeSetup(true)".into());
                    true
                }
                Err(text) => {
                    (self.send)(format!("complain({})", json!(text)));
                    false
                }
            },
            // Rules, who moves the opponent and where cards come from can change mid-match.
            "seats" => {
                i.rules = read_rules(&m);
                let rules = i.rules;
                i.session.set_rules(rules);
                i.session.rival = read_rival(&m);
                i.session.set_manual(manual);
                true
            }
            "advice" => {
                i.advice = match m["expects"].as_str() {
                    Some("house") => Opponent::House,
                    Some("game") => Opponent::Game,
                    _ => Opponent::Strong,
                };
                true
            }
            // A click meant for an older position does nothing.
            "act" if m["id"] == i.session.id && !i.session.rival_to_move() => read_action(&m["action"]).is_some_and(|a| i.session.act(a)),
            "draw" if m["id"] == i.session.id => m["card"].as_u64().is_some_and(|c| i.session.draw(c.min(255) as u8)),
            "undo" => i.session.undo(),
            _ => false,
        };
        if ok {
            self.refresh(&mut i);
        }
    }

    /// Shows the position and starts thinking about it.
    fn refresh(&self, i: &mut Inner) {
        i.stop.store(true, Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        i.stop = stop.clone();
        (self.send)(format!("show({})", i.session.view()));
        let (id, state) = (i.session.id, *i.session.state());
        if state.over() || state.pending > 0 {
            return;
        }
        let this = self.clone();
        if i.session.rival_to_move() {
            let rival = i.session.rival;
            std::thread::spawn(move || {
                let action = if rival == Rival::House {
                    std::thread::sleep(Duration::from_millis(900));
                    engine::house(&state, &mut Rng::new(seed()))
                } else {
                    let o = Options { time: Duration::from_millis(1300), ..Options::live(Opponent::Strong) };
                    match engine::analyse(&state, o, &stop, |_| {}).first() {
                        Some(m) => m.action,
                        None => return,
                    }
                };
                let mut i = this.inner.lock().unwrap();
                if !stop.load(Relaxed) && i.session.id == id && i.session.act(action) {
                    this.refresh(&mut i);
                }
            });
        } else {
            // A second pair of eyes on the opponent's side always assumes good play.
            let expects = if state.turn == 0 { i.advice } else { Opponent::Strong };
            std::thread::spawn(move || {
                let tell = |moves: &[Move], done: bool| {
                    let list: Vec<Value> = moves.iter().take(8).map(|m| json!({ "action": action_json(&state, m.action), "win": m.win, "why": engine::reason(&state, m.action) })).collect();
                    // Checked under the lock, so advice can never follow a newer position.
                    let i = this.inner.lock().unwrap();
                    if !stop.load(Relaxed) && i.session.id == id {
                        (this.send)(format!("advise({})", json!({ "id": id, "moves": list, "done": done })));
                    }
                };
                let moves = engine::analyse(&state, Options::live(expects), &stop, |m| tell(m, false));
                if !moves.is_empty() {
                    tell(&moves, true);
                }
            });
        }
    }
}
