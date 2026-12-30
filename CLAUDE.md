# CLAUDE.md

A single player naval combat simulator in Rust (edition 2024), wgpu 30, winit and egui.
The package is called `s3dl5`. `README.md` covers the features, controls, levels and JSON
formats. This file covers what the code alone won't tell you.

## Commands

```sh
cargo run --release                                  # the game; any key skips the intro
cargo run --release -- levels/fleet_action.json      # straight into a level
cargo test                                           # all tests, a few seconds once built
cargo test torpedo                                   # only tests with this in their name
cargo fmt                                            # default settings; keep the repo clean
```

- Run everything from the root of the repository: assets, levels and settings are found
  relative to the working directory.
- The game writes `settings.json` when it closes. That file is the owner's and is ignored
  by git, so to try things out, run the game from a copy of the project.
- `cargo check` warns that `tobj` is unused. That is known.

## Never do this

- **Never commit, publish or force-add anything in `assets/audio/`.** The music there is a
  copyrighted placeholder and the repository is public. Code and tests must work when the
  folder is empty or missing. Music made for the game will replace it later.
- Don't commit or push unless you are asked to.
- Don't add stand-in ship models. The owner chooses the models and adds them.

## Rules of the game

The owner decided these. Check new features against them, and ask before you break one.

- **The player is a commander, and ships ask before they fire.** Only CIWS, chaff and flares
  act alone, also where the CIWS fires missiles (`Role::PointDefence`). Everything else,
  including the weapons of helicopters, goes through a `Request` in
  `combat/fire_control.rs`, which the player approves, changes or declines. Groups on automatic may also shoot down missiles
  and send helicopters on patrol without asking, but never attack without permission.
- **Fog of war has no exceptions.** Never let the player see, hear, select or command more
  than their side knows. That includes menus, messages, the map, the camera and the music,
  not only the 3D view. Use `Battle::picture(side)`, `Scene::has_fog`, `Scene::may_command`
  and `Projectile::is_noticed_by`. Nothing may reveal which fishing boats are raiders.
- **The enemy plays by the same rules.** `combat/commander.rs` knows only its own side's
  picture and acts only through orders and fire requests. Don't let it cheat.
- Orders are given with the mouse. Typed commands were tried and removed; the text form of
  orders (`"move 1 km west"`) is only for level files.
- Real scale and plausible numbers. When balancing a level, lean slightly towards the player.

## Look and layout

- All panels use `src/theme.rs`: its colours, `frame`, `brackets`, `title`, `choice`,
  `main_button`. Don't style widgets on the spot.
- The middle of the screen belongs to the ships. In a battle, groups are top left, the map
  bottom left, orders on the right, the clock and goals at the bottom with requests to fire
  beside them, and warnings at the top. `Places` in `combat_ui.rs` works out the bottom row.
- The home screen exists to show off the montage behind it. Keep its bar slim.
- Artwork must not look AI-generated: flat colours and one clear idea, without glow, chrome
  or gradients.
- When asked to move something, only move it.

## How it fits together

Every module starts with a `//!` comment that says what it is for. Read that first.

A frame, in `State::redraw` (`app.rs`): update the `Scene`, hand out its events, run the
interface, act on what it returned, draw.

- `data.rs` reads the JSON files (`Level`, `ShipDef`, `Catalog`) and enforces `limits`.
- **The `Level` is the source of truth for editing.** The editor changes only the level;
  `assets.rs` then builds the scene from it. A `Change` says how much to rebuild:
  `None < Live < Edited < Opened`.
- `scene.rs` holds the world: `Fleet` (ships, groups, orders), `Battle`, `Environment`,
  camera. It knows nothing about windows or drawing.
- `combat/` is the simulation: `Battle::update` runs sensors, fire control, projectiles,
  damage, goals and the enemy. It needs no graphics card, so it is easy to test.
- `events.rs`: whoever causes something pushes a `GameEvent`. Listeners are called in
  `State::dispatch_events`.
- `*_ui.rs`, `command.rs` and `dev_menu.rs` are the interface.
- `renderer.rs` draws the scene. `shader.rs` holds what Rust and WGSL must agree on.

Units: metres, seconds and degrees; speeds in JSON are in knots. x is east, z is south and
y is up, with the sea at 0. A `Vec2` on the map is `(x, z)`. Heading 0 is north, 90 is east.

## Traps

- **Distances reach 50 km, too far for `f32` in clip space.** Shaders must use
  `to_clip(world)` from `common.wgsl`, and Rust `Camera::offset_to_clip`, which take away the
  camera's position first. A plain view-projection matrix makes ships jitter.
- **Tests don't check shaders.** WGSL is compiled into the program, but mistakes in it only
  show once the game runs. After changing a shader, start the game.
- **Some code exists twice and must match:** `waves.rs` with `waves.wgsl` and
  `sea_ripple.wgsl`, and `FrameUniform` in `shader.rs` with `Frame` in `common.wgsl`.
- **Depth is reversed:** 1 is close to the camera, 0 is infinitely far away.
- egui may run the interface closure more than once per frame. Collect what the player did
  the way `show_game` does, so that a second run doesn't lose it.
- egui panels that scroll need `theme::make_room` first, or they never grow again.
- The clock runs up to 20 times faster than real time. `Scene::update` splits long steps, so
  put anything that depends on time inside it.
- JSON is strict (`deny_unknown_fields`). Give new fields a `#[serde(default)]`, or existing
  levels and ships stop loading.
- Random things in a battle come from the seeded `combat/random.rs`, so tests are repeatable.

## Style

- Comments and names are plain English, and say why rather than what. Constants sit at the
  top of the file, with a comment that gives the unit.
- Test names are sentences: `nothing_is_launched_without_approval`. Tests live at the bottom
  of the file they test. For battles, use `Game` in the tests of `combat/mod.rs`.
- Prefer a small function in the module that owns the data over new layers or traits.
- Use `anyhow` for errors from files. A bad file should be reported, not crash the game.

## Before you say it is done

1. `cargo fmt`, `cargo test`, and no new warnings.
2. Look at it. Interface and graphics bugs don't fail tests. The repository has no screenshot
   tool, so run the game, or render without a window in a temporary copy of the project. Try
   a small window too, about 1280×720. Run rendering jobs one after another: several at once
   can use up the graphics memory.
3. Build with `cargo build --release`, because the owner starts that program directly.
4. Update `README.md` if features, controls, levels or file formats changed, and the
   1600×900 pictures in `docs/` if they show something that looks different now.

## Adding things

- **A ship:** the model with its `license.txt` in `assets/models/<name>/`, and
  `assets/ships/<name>/ship.json`. Name its creator in `CREDITS` in `src/intro.rs` (a test
  checks this) and in the README.
- **Any other asset from somebody else:** credit it in the same two places.
- **An aircraft:** `assets/aircraft/<name>/aircraft.json`; `combat/helicopters.rs` flies it.
  The last order counts: a patrol or recall also breaks off its attack.
  Ships need a `flight_deck` to carry one. Every missile in flight is drawn with the model in
  `assets/models/missile`, scaled to the munition's `length`.
- **Land:** `import-terrain`, see the README. Look at the result from the sea: the source
  data has mistakes. `fiordland` was corrected by hand, so don't import it again
  (`assets/terrain/ATTRIBUTION.md` says what was wrong).
- **A weapon:** `assets/weapons.json` describes munitions and the mounts that fire them. Each
  `ship.json` lists which mounts the ship has and what is in them.
- **A game mode:** a combination of goals, see `Mode::battle` in `combat/scenario.rs`.
- **A level:** easiest in the level editor. It then appears on the home screen by itself; add
  it to the table in the README.
- **A shader:** put it in `shaders/` and include it with `shader_source!`, which adds
  `common.wgsl`.

## Planned

More ships and aircraft, carriers; a better interface for the level editor; original music
and its producer's logo in the intro; perhaps a small local language model that picks the
enemy's plan from a short list, while the rules still carry it out.
