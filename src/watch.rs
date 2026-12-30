//! Looks at the game a few times a second on its own thread and says what the overlay shows.

use crate::capture::{self, Camera};
use crate::engine::{self, Move, Opponent, Options};
use crate::live::{Live, Seen, Turn};
use crate::overlay::Canvas;
use crate::rules::*;
use crate::session::action_json;
use crate::{reader, show};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

pub enum Out {
    Show(i32, i32, Canvas),
    Hide,
}

pub struct Watch {
    pub on: AtomicBool,
    table: Mutex<Option<Value>>,
}

/// First advice after this long, so a hasty first guess never shows.
const FIRST: Duration = Duration::from_millis(600);
/// Pictures of tables that would not read, kept to improve the reader.
const PICTURES: usize = 30;

type Thought = Arc<Mutex<Vec<Move>>>;

impl Watch {
    pub fn start(game: String, root: &Path, send: impl Fn(Out) + Send + 'static) -> Arc<Watch> {
        let w = Arc::new(Watch { on: AtomicBool::new(true), table: Mutex::new(None) });
        let (this, root) = (w.clone(), root.to_path_buf());
        std::thread::spawn(move || this.run(&game, root, send));
        w
    }

    /// The table on screen now, for the setup page.
    pub fn table(&self) -> Option<Value> {
        self.table.lock().unwrap().clone()
    }

    fn run(&self, game: &str, root: PathBuf, send: impl Fn(Out)) {
        let begin = Instant::now();
        let mut live = Live::default();
        let mut camera: Option<(isize, RECT, Camera)> = None;
        let mut shown: Option<(RECT, show::Advice)> = None;
        let mut thinking: Option<(u64, Arc<AtomicBool>, Thought)> = None;
        let mut picture: Option<capture::Picture> = None;
        let mut pictured = false;
        // Opponents in the game have simple habits. One who breaks them gets full respect.
        let mut opponent = Opponent::Game;
        let mut advised: Vec<(State, Move)> = vec![];
        loop {
            let front = unsafe { GetForegroundWindow() };
            let hwnd = self.on.load(Relaxed).then(|| match &camera {
                Some((h, ..)) if *h == front.0 as isize => Some(front),
                _ => capture::find(game).filter(|h| *h == front),
            });
            let place = hwnd.flatten().and_then(|h| capture::inside(h).map(|r| (h, r)));
            let Some((hwnd, r)) = place else {
                if shown.take().is_some() {
                    send(Out::Hide);
                }
                camera.take().into_iter().for_each(|c| capture::retire(c.2));
                std::thread::sleep(Duration::from_millis(250));
                continue;
            };
            if camera.as_ref().is_none_or(|(h, was, _)| *h != hwnd.0 as isize || *was != r) {
                picture = None;
                camera.take().into_iter().for_each(|c| capture::retire(c.2));
                camera = Camera::new(hwnd).ok().map(|c| (hwnd.0 as isize, r, c));
            }
            // A window that draws nothing new still looks like its last picture.
            match camera.as_ref().map(|c| c.2.next(if picture.is_some() { 100 } else { 1000 })) {
                Some(Ok(Some(p))) => picture = Some(p),
                Some(Ok(None)) => {}
                _ => picture = None,
            }
            let Some(picture) = &picture else {
                camera.take().into_iter().for_each(|c| capture::retire(c.2));
                std::thread::sleep(Duration::from_millis(500));
                continue;
            };
            let reading = reader::read(picture);
            let seen = live.feed(reading.as_ref(), begin.elapsed().as_millis() as u64);
            let turns: Vec<Turn> = live.turns.drain(..).collect();
            log(&root, &turns, &advised);
            if live.state.is_some_and(|s| s.filled.count_ones() == 1) {
                opponent = Opponent::Game;
                advised.clear();
            } else if turns.iter().any(|t| t.before.turn == 1 && !engine::in_character(&t.before, t.action)) {
                opponent = Opponent::Strong;
            }
            *self.table.lock().unwrap() = live.setup();

            let mine = reading.is_some_and(|r| r.turn == 0);
            let state = live.state.filter(|s| !s.over() && seen == Seen::Clear);
            // Think once for every new position of yours; stop as soon as it is gone.
            let wanted = state.filter(|s| s.turn == 0).map(|_| live.id);
            if thinking.as_ref().map(|t| t.0) != wanted && !(wanted.is_none() && seen == Seen::Looking) {
                if let Some((_, stop, _)) = thinking.take() {
                    stop.store(true, Relaxed);
                }
                if let (Some(id), Some(s)) = (wanted, state) {
                    let (stop, thought) = (Arc::new(AtomicBool::new(false)), Thought::default());
                    thinking = Some((id, stop.clone(), thought.clone()));
                    std::thread::spawn(move || think(s, opponent, &stop, &thought));
                }
            }
            let moves = thinking.as_ref().map(|t| t.2.lock().unwrap().clone()).unwrap_or_default();
            if let (Some(s), Some(m)) = (state.filter(|s| s.turn == 0), moves.first()) {
                advised.retain(|a| a.0 != s);
                advised.push((s, *m));
            }
            let advice = match (seen, state) {
                (Seen::Nothing | Seen::Looking, _) => None,
                // On their turn cards move about, and there is nothing to decide.
                (Seen::Unsure, _) if !mine => None,
                (Seen::Unsure, _) => Some(show::message("Can't read the table", &live.trouble())),
                (Seen::Clear, Some(s)) if s.turn == 1 => Some(show::theirs(&s)),
                (Seen::Clear, Some(s)) if !moves.is_empty() => Some(show::yours(&s, &live.hands[0], &live.steps, &moves, live.guessed, live.guessing())),
                (Seen::Clear, _) => None,
            };
            let unread = mine && (seen == Seen::Unsure || live.guessing());
            if unread && !pictured {
                keep(&root, picture);
            }
            pictured = unread || (pictured && seen != Seen::Clear);

            let next = advice.map(|a| (r, a));
            if next != shown {
                send(match &next {
                    Some((r, a)) => Out::Show(r.left, r.top, show::draw(a, r.right - r.left, r.bottom - r.top)),
                    None => Out::Hide,
                });
                shown = next;
            }
            std::thread::sleep(Duration::from_millis(if reading.is_some() { 60 } else { 500 }));
        }
    }
}

fn think(s: State, opponent: Opponent, stop: &AtomicBool, thought: &Thought) {
    let begin = Instant::now();
    let moves = engine::analyse(&s, Options::live(opponent), stop, |m| {
        if begin.elapsed() >= FIRST {
            *thought.lock().unwrap() = m.to_vec();
        }
    });
    if !moves.is_empty() {
        *thought.lock().unwrap() = moves;
    }
}

/// Writes down every turn, with what was advised, to learn from real matches.
fn log(root: &Path, turns: &[Turn], advised: &[(State, Move)]) {
    for t in turns {
        let s = &t.before;
        let mut line = json!({ "who": if s.turn == 0 { "you" } else { "them" }, "filled": s.filled, "jokers": s.jokers, "them": s.hands[1], "you": s.hands[0], "score": s.score, "trades_left": s.trades, "traded": t.trades, "did": action_json(s, t.action) });
        if let Some((_, m)) = advised.iter().find(|a| a.0 == *s) {
            line["advised"] = action_json(s, m.action);
            line["win"] = json!(m.win);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(root.join("data").join("moves.jsonl")) {
            let _ = writeln!(f, "{line}");
        }
    }
}

fn keep(root: &Path, p: &capture::Picture) {
    let folder = root.join("captures").join("unread");
    let _ = std::fs::create_dir_all(&folder);
    let n = std::fs::read_dir(&folder).map_or(PICTURES, |d| d.count());
    if n < PICTURES {
        let _ = p.save(&folder.join(format!("unread-{:02}.png", n + 1)));
    }
}
