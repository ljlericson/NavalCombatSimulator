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
- **The same goes for `assets/sounds/`,** until the licence of every file is known.
  `licenses.txt` in that folder keeps the list.
- Don't commit or push unless you are asked to.
- **Never change the files in `assets/models/T055_destroyer/`**, and don't give that ship a
  `paint`. Its licence (CC BY-ND) allows sharing the model only as it is, with
  credit. Fit it to the game with the numbers in `ship.json`.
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
  Lights count too: the enemy's warships and aircraft sail dark (`Lights::now`).
- **The enemy plays by the same rules.** `combat/commander.rs` knows only its own side's
  picture and acts only through orders and fire requests. Don't let it cheat.
- Orders are given with the mouse. Typed commands were tried and removed; the text form of
  orders (`"move 1 km west"`) is only for level files.
- Real scale and plausible numbers. When balancing a level, lean slightly towards the player.

## Look and layout

- All panels use `src/theme.rs`: its colours, `frame`, `brackets`, `title`, `choice`,
  `main_button`. Don't style widgets on the spot.
- The middle of the screen belongs to the ships. In a battle, groups are top left, the map
  bottom left, the objectives with the news below them top right, the selected group with its
  tabs bottom right, the clock bottom centre with requests to fire between it and the map,
  and warnings at the top. `Places` in `combat_ui.rs` works out the bottom row.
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
- `combat/radar.rs` has everything about radar cross sections: how far away a ship is found,
  how brightly seekers see it and how well chaff covers it. Change the numbers there or in
  `ship.json`, not in the sensors.
- `noises.rs` plays the sounds of the world. `Effects::noise` notes what made a short one, and
  a `Trail` remembers where things that go on making noise were, because sound arrives late;
  delay, Doppler effect and sonic booms all come from that. `Noises::is_known` keeps the fog
  of war: use it for every new sound. `sound.rs` has the alarms and the sound device.
- `environment.rs` works out sun, moon, wind (`wind.rs`), clouds, rain and lightning from the
  level's `Weather` and the time. Sensors use its `visibility()` too.
- `combat/` is the simulation: `Battle::update` runs sensors, fire control, projectiles,
  damage, goals and the enemy. It needs no graphics card, so it is easy to test.
- `events.rs`: whoever causes something pushes a `GameEvent`. Listeners are called in
  `State::dispatch_events`.
- `*_ui.rs`, `command.rs` and `dev_menu.rs` are the interface.
- `renderer.rs` draws the scene, in the order given in `Renderer::draw`. `shader.rs` holds what
  Rust and WGSL must agree on. `sky.rs`, `shadows.rs`, `lamps.rs` and `effects_renderer.rs`
  (smoke, spray, fire) make what lights and shades everything; `finish.rs` turns the light into
  the picture.
- `settings.rs` has the graphics presets. Anything expensive needs a setting there, and a
  cheaper version for the preset Low.

Units: metres, seconds and degrees; speeds in JSON are in knots. x is east, z is south and
y is up, with the sea at 0. A `Vec2` on the map is `(x, z)`. Heading 0 is north, 90 is east.

## Traps

- **Distances reach 50 km, too far for `f32` in clip space.** Shaders must use
  `to_clip(world)` from `common.wgsl`, and Rust `Camera::offset_to_clip`, which take away the
  camera's position first. A plain view-projection matrix makes ships jitter.
- **Tests only check that shaders compile** (`shaders_are_valid`), not that they fit the
  bindings in Rust or look right. After changing a shader, start the game.
- **Light has no upper limit.** Shaders write linear light, and `finish.wgsl` applies the
  exposure, which is much higher at night. Anything that glows by itself is multiplied by
  `frame.glow`, or it would be blinding in the dark.
- In a fragment shader, `position.w` is one divided by the distance.
- On the sea, multiply directions that change from place to place only with short distances.
  Far from the middle of the map, a small turn shifts waves by many lengths and makes rings.
- **Some code exists twice and must match:** `waves.rs` with `waves.wgsl` and
  `sea_ripple.wgsl`; `FrameUniform`, `NearbyUniform` and `LampUniform` in `shader.rs` with
  `Frame`, `Nearby` and `Lamp` in `common.wgsl`; `Puff` and `Sprite` in `effects_renderer.rs`
  with `smoke_shape.wgsl` and `sprites.wgsl`; the constants in `rain.rs` with `rain.wgsl`.
- **Models are drawn from both sides**, because nearly all of them ask for it. The loader turns
  each triangle to where its normals point (`turn_to_normals`), and `default.wgsl` lights the
  side that is seen. If a part looks inside out, look there; don't change the model.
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
- **An aircraft:** `assets/aircraft/<name>/aircraft.json`; `combat/helicopters.rs` flies it, or
  `combat/planes.rs` if it has `"airbase": true`. Both dodge missiles with `combat/evasion.rs`.
  Planes belong to a side: they are bought as flights, called in, stay for hours and leave
  again. A plane acts as a group of its own, but isn't one in `Fleet::groups`: its orders and
  requests use `planes::ITSELF` instead of a group's index. The camera can lock onto it
  (`Scene::watch_plane`), and then only looks around. It keeps away from warships that its
  side has identified, unless the player sends it there.
  The last order counts: a patrol or recall also breaks off its attack.
  Ships need a `flight_deck` to carry one. Every missile in flight is drawn with the model in
  `assets/models/missile`, scaled to the munition's `length`.
- **Land:** `import-terrain`, see the README. Look at the result from the sea: the source
  data has mistakes. `fiordland` was corrected by hand, so don't import it again
  (`assets/terrain/ATTRIBUTION.md` says what was wrong).
- **A sound:** a file in `assets/sounds/` with one of the names in `Kind` (`noises.rs`). The
  folder is ignored by git, see above. Write down where the file is from in its
  `licenses.txt`. Code and tests must work when files are missing.
- **A weapon:** `assets/weapons.json` describes munitions and the mounts that fire them. Each
  `ship.json` lists which mounts the ship has and what is in them.
- **A game mode:** a combination of goals, see `Mode::battle` in `combat/scenario.rs`.
- **A level:** easiest in the level editor. It then appears on the home screen by itself; add
  it to the table in the README.
- **A shader:** put it in `shaders/` and include it with `shader_source!`, which adds
  `common.wgsl`.

## Planned

More ships, carriers; a better interface for the level editor; original music
and its producer's logo in the intro; perhaps a small local language model that picks the
enemy's plan from a short list, while the rules still carry it out.
