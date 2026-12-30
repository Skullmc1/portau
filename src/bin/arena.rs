//! Measures win rates: arena <pairs of matches> <tries per move>
//! Each deal is played twice with the seats swapped.
use portau::{engine::*, rules::*};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Duration;

type Player = dyn Fn(&State, &mut Rng) -> Action + Sync;

fn play(mut s: State, a: &Player, b: &Player, rng: &mut Rng) -> f32 {
    while !s.over() {
        let action = if s.turn == 0 { a(&s, rng) } else { b(&s, rng) };
        s.act(action);
        while s.pending > 0 {
            let c = random_card(&s.unseen, rng);
            s.draw(c);
        }
    }
    s.result()
}

fn versus(name: &str, pairs: u64, a: &Player, b: &Player) {
    let next = AtomicU64::new(0);
    let all = Mutex::new(vec![]);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) * 3 / 4;
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let seed = next.fetch_add(1, Relaxed);
                if seed >= pairs {
                    return;
                }
                let start = deal(IN_GAME, &mut Rng::new(seed));
                let one = play(start, a, b, &mut Rng::new(seed + 1_000_000));
                let two = 1.0 - play(start, b, a, &mut Rng::new(seed + 1_000_000));
                all.lock().unwrap().push((one + two) / 2.0);
            });
        }
    });
    let v = all.into_inner().unwrap();
    let n = v.len() as f32;
    let mean = v.iter().sum::<f32>() / n;
    let error = 1.96 * (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / (n - 1.0) / n).sqrt();
    println!("{name:<34} {:5.1}% +- {:.1}  ({} matches)", mean * 100.0, error * 100.0, v.len() * 2);
}

fn main() {
    let arg = |i: usize, d: u64| std::env::args().nth(i).and_then(|a| a.parse().ok()).unwrap_or(d);
    let (pairs, tries) = (arg(1, 400), arg(2, 4000) as u32);
    let search = |opponent| {
        move |s: &State, rng: &mut Rng| {
            let o = Options { threads: 1, time: Duration::ZERO, tries, seed: rng.next(), opponent, explore: EXPLORE };
            analyse(s, o, &AtomicBool::new(false), |_| {})[0].action
        }
    };
    let (strong, exploit) = (search(Opponent::Strong), search(Opponent::House));
    println!("{tries} tries per move, ties count half");
    match std::env::args().nth(3).as_deref() {
        Some("strong") => return versus("engine vs game opponent", pairs, &strong, &gamer),
        Some("game") => return versus("knowing the opponent vs game opponent", pairs, &search(Opponent::Game), &gamer),
        Some("house") => return versus("knowing the opponent vs House", pairs, &search(Opponent::Game), &house),
        Some("mirror") => return versus("knowing the opponent vs perfect play", pairs, &search(Opponent::Game), &strong),
        Some("careful") => return versus("one move ahead vs game opponent", pairs, &careful, &gamer),
        _ => {}
    }
    versus("one move ahead vs most points", pairs * 20, &careful, &greedy);
    versus("engine vs most points", pairs, &strong, &greedy);
    versus("engine vs one move ahead", pairs, &strong, &careful);
    versus("engine vs website House", pairs, &strong, &house);
    versus("engine knowing House vs House", pairs, &exploit, &house);
}
