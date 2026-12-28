# Naval Combat Simulator

A single player naval combat simulator in Rust and [wgpu](https://wgpu.rs). You
command strike groups of destroyers at real scale: find the enemy before it finds
you, decide when to switch on your radar, and approve every missile your ships want
to fire.

![Destroyers launching missiles off the coast of Wellington](docs/launch.jpg)

## Features

- **You are the commander.** Give orders to naval groups by clicking on the map or
  typing them ("move 5 km north west"). Ships keep formation and find their own way
  around land and each other.
- **Ships ask before they fire.** They suggest weapons and numbers; you approve,
  change or decline. Only the close-in guns (CIWS) act alone.
- **Radar cuts both ways.** An active radar sees ships up to the horizon, but is heard
  from much further away. Hills and the curve of the Earth block it.
- **Fog of war.** You only know what your ships have found, and the camera stays with
  them. The enemy commander plays by the same rules.
- **Damage that matters.** Ships burn, flood, lose equipment, list and sink.
- **Real terrain** from elevation data, volumetric clouds, and waves that move the
  ships.
- **A level editor** inside the game, with six game modes: fleet action, assault,
  defence, breakout, convoy and strait control.

| | |
|---|---|
| ![Ships asking for permission to fire at incoming missiles](docs/request.jpg) | ![Tomahawks launched at a contact on the radar](docs/command.jpg) |
| Fifteen missiles incoming: what do you fire? | Tomahawks on their way to a contact 50 km away |

![Two damaged destroyers trailing smoke](docs/burning.jpg)

## Running it

You need a recent stable [Rust](https://rustup.rs) and a graphics card that supports
Vulkan, Metal or DirectX 12. So far it has only been tested on Linux.

```sh
git clone https://github.com/ljlericson/NavalCombatSimulator.git
cd NavalCombatSimulator
cargo run --release -- levels/fleet_action.json
```

| Level | |
|---|---|
| `levels/fleet_action.json` | Four against four on the open sea. Start here. |
| `levels/wellington_assault.json` | Take Wellington harbour from its defenders. |
| `levels/wellington_defence.json` | Hold the harbour against a larger force. |
| `levels/wellington_exercise.json` | No enemy, just sailing. |

Without a level, it opens the Wellington scene in the editor.

## Controls

| | |
|---|---|
| W A S D, left Shift | Move the camera, faster |
| Right mouse button | Hold to look around |
| Click | Select a ship, group or contact |
| Shift + click | Select more ships, or add several destinations in a row |
| Double click | Select a ship's whole group |
| Esc | Cancel or deselect; quits if there is nothing to cancel |
| F1 | Level editor |

## Making your own

Everything is JSON, and mistakes are reported in the editor.

- `assets/weapons.json`: missiles, guns, launchers and their performance
- `assets/ships/<name>/ship.json`: a glTF model, its size, radar and weapons
- `levels/`: levels, easiest to make in the editor

Land anywhere on Earth can be downloaded by its latitude, longitude and size in
kilometres:

```sh
cargo run --release -- import-terrain "Gibraltar" 36.0 -5.5 40
```

## Status

Work in progress. The only ship so far is the Arleigh Burke, and the balance of the
weapons is an estimate. Planned: more ships, and a small local language model that
understands typed orders and plans for the enemy.

Run the tests with `cargo test`.

## Credits

- Ship model: ["1:1 Low poly US NAVY DDG-51 USS Arleigh Burke."](https://sketchfab.com/3d-models/11-low-poly-us-navy-ddg-51-uss-arleigh-burke-17be09c31c6047e4a5969b68c29eba03)
  by [Yi Tsung Lee](https://sketchfab.com/WTigerTw), licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Terrain: [Terrain Tiles on AWS](https://registry.opendata.aws/terrain-tiles/) by
  Mapzen and Tilezen; see the [full credits](assets/terrain/ATTRIBUTION.md)
