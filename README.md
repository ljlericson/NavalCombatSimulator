# Naval Combat Simulator

A single player naval combat simulator in Rust and [wgpu](https://wgpu.rs). You
command groups of warships and submarines at real scale: find the enemy before it
finds you, decide when to switch on your radar, and approve every attack your ships
want to make.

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
- **Submarines, on both sides.** They are quiet while they are slow, and hide below the
  layer where the water gets cold. They listen for ships, guide their torpedoes by wire
  and slip away. At periscope depth they can fire missiles, but their mast can be seen.
- **Hunting them.** Slow down to listen, tow a sonar that hears far more but limits your
  speed, or send out a ping that everybody hears. Then ask for ASROC rockets, which drop
  a torpedo on top of the submarine.
- **Groups on automatic.** With many groups to look after, let some of them defend
  themselves: they shoot down missiles, run from torpedoes and suggest targets. They
  still need your permission to attack.
- **Chaff.** Ships fire decoys at missiles that got through. Chaff rockets hang a
  screen that radar can't see through, so that a group can break off.
- **Pick your own task force.** Spend points on warships and their loadouts, against a
  planned or random enemy. You choose how much intelligence you get about it.
- **Radar cuts both ways.** An active radar sees ships up to the horizon, but is heard
  from much further away. Hills and the curve of the Earth block it.
- **A tactical map.** Radar, sonar, lookouts and reports all end up on one map. Open it on
  the whole screen, drag it around, zoom in until you see the shapes of the ships, and
  send your groups anywhere with a right click.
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
| Missiles are coming: prepare an intercept, or wait? | The group is ready and asks what to fire |

| | |
|---|---|
| ![A fishing boat next to a burning container ship](docs/raid.jpg) | ![The briefing before a battle](docs/planning.jpg) |
| This fishing boat isn't here to fish | The briefing before the battle |

| | |
|---|---|
| ![A frigate runs from torpedoes and asks to fire rockets at the submarine](docs/torpedo.jpg) | ![A submarine at periscope depth, seen from below the surface](docs/submarine.jpg) |
| A group on automatic runs from torpedoes, and asks to fire back | At periscope depth |

![The tactical map of the attack on Wellington harbour](docs/map.jpg)

![A missile hits a destroyer](docs/hit.jpg)

## Running it

You need a recent stable [Rust](https://rustup.rs) and a graphics card that supports
Vulkan, Metal or DirectX 12. So far it has only been tested on Linux.

```sh
git clone https://github.com/ljlericson/NavalCombatSimulator.git
cd NavalCombatSimulator
cargo run --release
```

The game opens with 20 seconds of credits and logos, which any key or click skips. The
home screen, with action shots in the background, lists every level in `levels/`, and has
the level editor and the settings. `cargo run --release -- levels/fleet_action.json`
skips all of that.

| Level | |
|---|---|
| `levels/fleet_action.json` | Two task forces on the open sea, and a submarine of your own. Start here. |
| `levels/submarine_hunt.json` | Bring a convoy through waters where enemy submarines are waiting. |
| `levels/wolfpack.json` | Two submarines against a heavily guarded convoy. |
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
| Double click | Select a ship's whole group; in the list of groups, look at it |
| M | The map on the whole screen, and back |
| Drag, scroll on the map | Look around and zoom |
| Right click on the map | Send the selected group there; with Shift, after its other orders |
| Space | Stop and start the clock |
| Esc | Cancel, close the map or deselect; if there is nothing to cancel, the pause menu |
| F1 | Level editor |

## Making your own

Everything is JSON, and mistakes are reported in the editor.

- `assets/weapons.json`: missiles, guns, launchers and their performance
- `assets/ships/<name>/ship.json`: a glTF model, its size, radar, sonar, weapons and
  loadouts
- `levels/`: levels, easiest to make in the editor. A group can start with `"automatic"`,
  `"towing"` (both `true` or `false`) and `"depth"` (`"surface"`, `"periscope"` or `"deep"`)
- `assets/audio/`: the music, which isn't included yet; without it the game only has
  alarms. Every `.mp3` or `.wav` needs a `.json` with the same name that says what it is
  for: `{ "class": "battle", "low": 0, "medium": 502, "high": 1046 }`
  - `class`: `menu` for the home screen and the level editor, `battle` for the game. If there are several of a
    class, the game picks one at random.
  - `low`, `medium` and `high`: the seconds at which the calm, tense and hectic parts
    start. Leave out the ones that a track doesn't have.
- `assets/logos/naval_combat_simulator.png`: the logo on the home screen, and the `.svg`
  that it can be edited or enlarged with
- The other files in `assets/logos/`: the logos that are shown when the game opens, after the credits. Which
  ones, in which order, and the credits themselves are at the top of `src/intro.rs`.
  Whoever adds a model has to add its creator there
- `src/montage.rs`: the action shots behind the home screen

For submarine warfare, a `ship.json` can have:

```json
"noise": 0.7,
"sonar": { "name": "Sonar 2150", "range": 18000, "active_range": 13000 },
"towed_sonar": { "name": "Sonar 2087", "range": 65000, "max_speed": 18, "deploy_time": 200 },
"dive": { "periscope": 11, "deep": 150 }
```

- `noise`: how loud it is, compared to a usual warship (1)
- `sonar`: in the hull. `range` is how many metres away it hears a usual warship at 15
  knots; `active_range` is how far its ping reaches.
- `towed_sonar`: any ship with this can tow one. It limits the ship to `max_speed` knots
  and takes `deploy_time` seconds to let out.
- `dive`: the two depths of a submarine in metres, for ships of the class `submarine`

To make land from a greyscale picture, press **Import a height map...** under Land in
the level editor. Land anywhere on Earth can also be downloaded by its latitude,
longitude and size in kilometres:

```sh
cargo run --release -- import-terrain "Gibraltar" 36.0 -5.5 40
```

## Status

Work in progress. There are four warships: the Arleigh Burke destroyer, the Type 26 and
Type 054A frigates, and a submarine. Their weapons and sonars are estimates. The real
Columbia class carries ballistic missiles; here it is armed as an attack submarine.
Planned: more ships, aircraft, and a small local language model that plans for the enemy.

Run the tests with `cargo test`.

## Credits

- Ship model: ["1:1 Low poly US NAVY DDG-51 USS Arleigh Burke."](https://sketchfab.com/3d-models/11-low-poly-us-navy-ddg-51-uss-arleigh-burke-17be09c31c6047e4a5969b68c29eba03)
  by [Yi Tsung Lee](https://sketchfab.com/WTigerTw), licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Submarine model: ["Columbia-class Submarine (SSBN-826)"](https://sketchfab.com/3d-models/columbia-class-submarine-ssbn-826-c20eba8d112a4260b076036012fda80a)
  by [Anonuser383583934](https://sketchfab.com/TnTmachine2011), licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Frigate models: ["Type-054A Class Frigate"](https://sketchfab.com/3d-models/type-054a-class-frigate-948cca64a5274644a35e4600e023d61d)
  and ["Komodo class Frigate"](https://sketchfab.com/3d-models/komodo-class-frigate-8b0eb13533cb489a9eb5e359a001a52c)
  (used as the Type 26) by Muhamad Mirza Arrafi, licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Supply ship model: ["Container Ship"](https://sketchfab.com/3d-models/container-ship-aaa41cca946b4a08bc08cf692b7757be)
  by [RM02](https://sketchfab.com/RM02), licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Fishing boat models: ["Fishing Vessel 02"](https://sketchfab.com/3d-models/fishing-vessel-02-8c5a6016f8b34279aceb465f7204c643)
  and ["Fishing Boat VI"](https://sketchfab.com/3d-models/fishing-boat-vi-f9d0f1a971904da28488063f4e598586)
  by [gogiart](https://sketchfab.com/agt14032013), licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Fonts: [Barlow](https://github.com/jpt/barlow) and
  [Chakra Petch](https://github.com/cadsondemak/Chakra-Petch), licensed under the
  [SIL Open Font License](assets/fonts/OFL-Barlow.txt)
- Terrain: [Terrain Tiles on AWS](https://registry.opendata.aws/terrain-tiles/) by
  Mapzen and Tilezen; see the [full credits](assets/terrain/ATTRIBUTION.md)
