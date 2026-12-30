# Portau helper

**Shows you the best move in Warframe's card game Portau, right on top of the game.**

![The overlay points a Queen at its slot, with a 62% chance to win](docs/images/overlay-play.jpg)

A small Windows app reads the table from your screen, works out the move most likely to win, and draws it over the match: which card, where it goes and what it scores. There is also a 2D table for practising against an AI or trying out any position.

It only looks at the game window. It never clicks for you, reads the game's memory or changes its files.

## Start

1. Run `target\release\portau.exe`. It sits in the tray, next to the clock.
2. Start a Portau match in Warframe.
3. On your turn, follow the gold arrow.

| Keys | What they do |
| --- | --- |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>P</kbd> | Show or hide the overlay |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>T</kbd> | Open the 2D table with your current match filled in |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>S</kbd> | Save a picture of the game |

Closing the table keeps the app running. To close it completely, right-click the tray icon and choose Quit.

## The overlay

The panel shows your chance to win, why the move is good, and the next two best moves. It also points out Jokers worth taking and cards worth trading.

| Take a Joker | Trade a card |
| --- | --- |
| ![An arrow from a 5 to the Joker on slot 5](docs/images/overlay-joker.jpg) | ![An arrow from a 9 to the trade spot](docs/images/overlay-trade.jpg) |

On the opponent's turn it shows their best card, and any Joker they can take.

**Good to know**

- **Start it before the match.** The game doesn't show how many trades are left, so the app counts them. If it joins halfway it assumes 4 each and says so.
- **A card it can't read** is replaced by the likeliest one after about a second, and the panel says so.
- **You can still lose.** The app never knows the next card, only the odds.

## The 2D table

![The 2D table, with the best move marked and every other move ranked](docs/images/table.png)

- **New match** plays against the best AI, a simpler House, or moves you enter yourself.
- **Set the table** starts from any position you like.
- **Show the best move** ranks your moves by chance to win. Turn it off to practise.

## How it picks a move

It plays out thousands of possible endings from the current table, with random draws from the cards nobody has seen yet, and picks the move that wins most often.

Opponents in the game turned out to have simple habits: when they can score 4 or 7, they nearly always take the most points. The app plans for that, and goes back to expecting perfect play for the rest of the match if an opponent breaks the habit.

| Simulated opponent | Matches won |
| --- | --- |
| Plays like the opponents in the game | about 87% |
| Plays perfectly | about 46% while planning for the habits, an even match otherwise |

These come from 1,000 or more simulated matches each. The habits come from a small number of real ones, so real results can differ.

## The rules it uses

- A card goes on its own slot. A Joker goes on any empty slot.
- A slot scores **7** when the nearest cards on both sides are equally far away, **4** when they aren't, and **2** when one side has no card.
- The matching card can swap a Joker off the board into your hand. That ends your turn.
- A trade swaps one card for 1 point, up to 4 times in a match.
- With nothing to play, you can trade your whole hand and end your turn.
- The match ends when all 13 slots are filled. The higher score wins.

## Build it

You need Windows 10 or 11 and [Rust](https://rustup.rs). Quit the app before rebuilding.

```powershell
cargo build --release
```

| Where | What |
| --- | --- |
| `src/rules.rs`, `src/engine.rs` | The rules and the move search |
| `src/reader.rs`, `src/capture.rs` | Reading cards from the game's picture |
| `src/live.rs`, `src/watch.rs` | Following a match from turn to turn |
| `src/show.rs`, `src/overlay.rs` | Drawing over the game |
| `src/table.rs`, `src/session.rs`, `ui/` | The 2D table |
| `src/bin/arena.rs` | Simulated matches that measure win rates |

Your saved pictures (`captures/`) and match records (`data/`) stay on your PC and are left out of the repo.

## Tested on

Warframe in a borderless window at 2560 × 1440. Pictures shrunk to 1920 × 1080 and 1600 × 900 also read correctly. Other screen shapes haven't been tried.

---

A fan project, not connected to Digital Extremes. Warframe and its artwork belong to Digital Extremes.
