# Naval Combat Simulator

A single player naval combat simulator in Rust and [wgpu](https://wgpu.rs). You
command strike groups of destroyers at real scale: find the enemy before it finds
you, decide when to switch on your radar, and approve every missile your ships want
to fire.

![A destroyer cutting through the waves](docs/sailing.jpg)

![The home screen](docs/home.jpg)

## Features

- **You are the commander.** Give orders to naval groups with the
  mouse. Ships keep formation and find their own way around land and each other.
- **Ships ask before they fire.** They suggest weapons and numbers; you approve,
  change or decline. Only the close-in guns (CIWS), chaff and flares act alone.
- **Missile warnings.** An alarm sounds and a banner shows what is coming. You choose
  whether the group prepares an intercept or waits; only then does it ask to fire.
- **A shipping lane to defend.** Cargo ships report their positions all the time, for
  everyone to see. Fishing boats are all around, and a few of them are raiders. Find out
  which ones: if you sink an innocent boat, you lose.
- **Chaff.** Ships fire decoys at missiles that got through. Chaff rockets hang a
  screen that radar can't see through, so that a group can break off.
- **Pick your own task force.** Spend points on warships and their loadouts, against a
  planned or random enemy. You choose how much intelligence you get about it.
- **Radar cuts both ways.** An active radar sees ships up to the horizon, but is heard
  from much further away. Hills and the curve of the Earth block it.
- **Fog of war.** You only know what your ships have found, and the camera stays with
  them. The enemy commander plays by the same rules.
- **Damage that matters.** Ships burn, flood, lose equipment, list and sink.
- **Water that reacts.** Waves move the ships, hulls push the water aside and leave a
  wake, and explosions throw it up and send out rings.
- **Real terrain** from elevation data, and volumetric clouds.
- **Music that follows the battle.** It is calm while nothing is going on, tense once
  enemies are found, and hectic while missiles are in the air.
- **A level editor** inside the game, with these game modes: fleet action, assault,
  defence, breakout, strait control, shipping lane, and three kinds of escort: bring a convoy through,
  protect ships while they unload, or raid the enemy's convoy.

| | |
|---|---|
| ![A red banner that warns about a missile launch](docs/warning.jpg) | ![A group asking for permission to fire at a missile](docs/request.jpg) |
| A raider fires: prepare an intercept, or wait? | The group is ready and asks what to fire |

| | |
|---|---|
| ![A fishing boat next to a burning container ship](docs/raid.jpg) | ![The briefing before a battle](docs/planning.jpg) |
| This fishing boat isn't here to fish | The briefing before the battle |

![A missile hits a destroyer](docs/hit.jpg)

## Running it

You need a recent stable [Rust](https://rustup.rs) and a graphics card that supports
Vulkan, Metal or DirectX 12. So far it has only been tested on Linux.

```sh
git clone https://github.com/ljlericson/NavalCombatSimulator.git
cd NavalCombatSimulator
cargo run --release
```

The home screen lists every level in `levels/`, and has the level editor and the
settings. `cargo run --release -- levels/fleet_action.json` skips it.

| Level | |
|---|---|
| `levels/fleet_action.json` | Four against four on the open sea. Start here. |
| `levels/shipping_lane.json` | Protect eight cargo ships from raiders that look like fishing boats. |
| `levels/wellington_assault.json` | Take Wellington harbour from its defenders. |
| `levels/wellington_defence.json` | Hold the harbour against a larger force. |
| `levels/escort_convoy.json` | Bring three supply ships across 70 km of open sea. |
| `levels/escort_replenishment.json` | Protect two supply ships for an hour. |
| `levels/escort_raid.json` | Stop an enemy convoy. |
| `levels/wellington_exercise.json` | No enemy, just sailing. |

## Controls

| | |
|---|---|
| W A S D, left Shift | Move the camera, faster |
| Right mouse button | Hold to look around |
| Click | Select a ship, group or contact |
| Shift + click | Select more ships, or add several destinations in a row |
| Double click | Select a ship's whole group |
| Esc | Cancel or deselect; if there is nothing to cancel, the pause menu |
| F1 | Level editor |

## Making your own

Everything is JSON, and mistakes are reported in the editor.

- `assets/weapons.json`: missiles, guns, launchers and their performance
- `assets/ships/<name>/ship.json`: a glTF model, its size, radar, weapons and loadouts
- `levels/`: levels, easiest to make in the editor
- `assets/audio/background1.mp3`: the music, which isn't included yet; without it the
  game only has alarms. `background1.json` next to it has the seconds at which the
  calm, tense and hectic parts start: `{ "low": 0, "medium": 502, "high": 1046 }`
- `assets/logo.png`: the logo on the home screen, a placeholder for now

To make land from a greyscale picture, press **Import a height map...** under Land in
the level editor. Land anywhere on Earth can also be downloaded by its latitude,
longitude and size in kilometres:

```sh
cargo run --release -- import-terrain "Gibraltar" 36.0 -5.5 40
```

## Status

Work in progress. The only warship so far is the Arleigh Burke, and the balance of the
weapons is an estimate. Planned: more ships, and a small local language model that
plans for the enemy.

Run the tests with `cargo test`.

## Credits

- Ship model: ["1:1 Low poly US NAVY DDG-51 USS Arleigh Burke."](https://sketchfab.com/3d-models/11-low-poly-us-navy-ddg-51-uss-arleigh-burke-17be09c31c6047e4a5969b68c29eba03)
  by [Yi Tsung Lee](https://sketchfab.com/WTigerTw), licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Supply ship model: ["Container Ship"](https://sketchfab.com/3d-models/container-ship-aaa41cca946b4a08bc08cf692b7757be)
  by [RM02](https://sketchfab.com/RM02), licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Fishing boat models: ["Fishing Vessel 02"](https://sketchfab.com/3d-models/fishing-vessel-02-8c5a6016f8b34279aceb465f7204c643)
  and ["Fishing Boat VI"](https://sketchfab.com/3d-models/fishing-boat-vi-f9d0f1a971904da28488063f4e598586)
  by [gogiart](https://sketchfab.com/agt14032013), licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Terrain: [Terrain Tiles on AWS](https://registry.opendata.aws/terrain-tiles/) by
  Mapzen and Tilezen; see the [full credits](assets/terrain/ATTRIBUTION.md)
