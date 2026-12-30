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
  change or decline. Only the close-in weapons (CIWS), chaff and flares act alone. Some
  ships have guns for this, the Type 054A has small missiles that reach further.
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
- **Helicopters.** Ships with a flight deck can take a Seahawk along, for extra points.
  Send it on patrol: it dips a sonar into the water to find submarines, and its radar sees
  over the horizon and behind hills. It drops torpedoes on submarines or fires missiles at
  ships, once you approve. It has to come back for fuel and weapons. It can be shot down,
  but it dives, dodges and releases chaff and flares when a missile comes at it.
- **A patrol plane from an airbase.** Buy a P-8 Poseidon before the battle, loaded to
  patrol or to strike, and call it in when you need it. It flies in from outside the map and
  stays for up to four hours. It is a group of its own: give it orders, or look at it and fly
  along. Its radar finds and names ships across nearly the whole battlefield, and its sonar
  buoys listen for submarines. It attacks with torpedoes or Harpoons once you approve. The
  crew keeps out of reach of the warships it knows, unless you send it closer. Its radar can
  be heard, and the enemy may have one too.
- **Groups on automatic.** With many groups to look after, let some of them defend
  themselves: they shoot down missiles, run from torpedoes, send
  their helicopters on patrol and suggest targets. They
  still need your permission to attack.
- **Chaff.** Ships fire decoys at missiles that got through. Chaff rockets hang a
  screen that radar can't see through, so that a group can break off.
- **Pick your own task force.** Spend points on warships and their loadouts, against a
  planned or random enemy. You choose how much intelligence you get about it.
- **Radar cuts both ways.** An active radar sees ships up to the horizon, but is heard
  from much further away. Hills and the curve of the Earth block it.
- **Stealth.** Every ship has its own radar cross section. A Type 26 frigate comes much
  closer than a Ticonderoga cruiser before radar finds it, most of all if it points its bow
  at the enemy. Missiles prefer the ship that shines brighter, chaff works better for a ship
  that is hard to see, and waves and rain hide what is small.
- **A tactical map.** Radar, sonar, lookouts and reports all end up on one map. Open it on
  the whole screen, drag it around, zoom in until you see the shapes of the ships, and
  send your groups anywhere with a right click.
- **Fog of war.** You only know what your ships have found, and the camera stays with
  them. The enemy commander plays by the same rules.
- **Damage that matters.** Ships burn, flood, lose equipment, list and sink.
- **Water that reacts.** Waves move the ships, hulls push the water aside and leave a
  wake, and explosions throw it up and send out rings. The waves never repeat, however far
  you zoom out.
- **Wind and weather.** The wind turns, drops and gusts all the time. It carries the clouds,
  bends columns of smoke, breaks the waves into white caps and tears spray off them. There
  is rain, lightning and fog.
- **Day and night.** Every battle can be fought at sunrise, by day, at sunset, by moonlight
  or in a storm, or as it was planned. At night and in rain, lookouts don't see far. Your
  ships and aircraft carry lights as they do in reality; the enemy's warships sail dark.
- **Smoke you can't see through.** Smoke, fire and spray are volumes that light shines
  through and that cast shadows. They rise, drift and thin out.
- **Real terrain** from elevation data, up to 100 km across, and volumetric clouds. Fight
  in Cook Strait, the Hauraki Gulf, Wellington harbour or between the mountains of Milford
  Sound.
- **Music that follows the battle.** It is calm while nothing is going on, tense once
  enemies are found, and hectic while missiles are in the air.
- **Sound that travels.** It takes three seconds for each kilometre, so you see a distant
  hit long before you hear it. Missiles can be heard from many kilometres away, howl as they
  come closer and drop in pitch as they pass. The ones that are faster than sound arrive
  first, and their bang after them. Explosions roll on, echo from the mountains, and are
  muffled behind them. You hear nothing that your side doesn't know about.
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

| | |
|---|---|
| ![A Seahawk hovers low above the sea](docs/helicopter.jpg) | ![A frigate between the steep mountains of Milford Sound](docs/milford.jpg) |
| A Seahawk listens for submarines | Milford Sound |

| | |
|---|---|
| ![Two missiles leave a destroyer at night](docs/night.jpg) | ![A frigate in a storm, with lightning behind it](docs/storm.jpg) |
| A launch by moonlight | A storm |

![Flying along with a Poseidon patrol plane, which asks to fire at a frigate](docs/poseidon.jpg)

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
| `levels/submarine_hunt.json` | Bring a convoy through waters where enemy submarines are waiting, with a patrol plane to help. |
| `levels/wolfpack.json` | Two submarines against a heavily guarded convoy, at night. |
| `levels/shipping_lane.json` | Protect eight cargo ships from raiders that look like fishing boats. |
| `levels/cook_strait_crossing.json` | Bring supply ships through Cook Strait at sunset, on a map 96 km across. |
| `levels/cook_strait_narrows.json` | Keep control of the narrowest part of Cook Strait. |
| `levels/milford_sound.json` | Find the ships that hide between the mountains of Fiordland. |
| `levels/hauraki_gulf.json` | Protect the shipping lanes to Auckland from raiders. |
| `levels/wellington_assault.json` | Take Wellington harbour from its defenders. |
| `levels/wellington_defence.json` | Hold the harbour against a larger force. |
| `levels/escort_convoy.json` | Bring three supply ships across 70 km of open sea, from sunrise on. |
| `levels/escort_replenishment.json` | Protect two supply ships for an hour. |
| `levels/escort_raid.json` | Stop an enemy convoy in a storm. |
| `levels/wellington_exercise.json` | No enemy, just sailing. |

## Controls

| | |
|---|---|
| W A S D, left Shift | Move the camera, faster |
| Right mouse button | Hold to look around |
| Click | Select a ship, group or contact |
| Shift + click | Select more ships, or add several destinations in a row |
| Double click | Select a ship's whole group; in the list of groups, look at it |
| Double click on the patrol plane, or Look at | Fly along with it: hold the right mouse button to look around. Esc or Leave brings you back |
| Search..., then click on the map or the sea | Send the patrol plane there |
| 1 to 9 | Select a group, by its number in the list; again to look at it |
| M | The map on the whole screen, and back |
| Drag, scroll on the map | Look around and zoom |
| Right click on the map | Send the selected group there; with Shift, after its other orders |
| Patrol..., then click on the map or the sea | Send the group's helicopters there; Recall brings them back. Both also break off an attack |
| Space | Stop and start the clock |
| Esc | Cancel, leave the patrol plane, close the map or deselect; if there is nothing to cancel, the pause menu |
| F1 | Level editor |

## Graphics settings

The home screen and the pause menu have four presets, and every part can be changed on its
own under **Graphics details**. The first time, the game picks one that suits the graphics
card.

| Preset | For | |
|---|---|---|
| Low | Laptops without a graphics card of their own | Fewer pixels, simple smoke, no shadows of ships |
| Medium | Older graphics cards | Shadows of ships |
| High | Most graphics cards | Sun rays, glare and soft shadows in corners |
| Ultra | Fast graphics cards with a lot of memory | More pixels, sharp clouds and smoke |

## Making your own

Everything is JSON, and mistakes are reported in the editor.

- `assets/weapons.json`: missiles, guns, launchers and their performance
- `assets/ships/<name>/ship.json`: a glTF model, its size, radar, sonar, weapons and
  loadouts
- `assets/aircraft/<name>/aircraft.json`: helicopters, with their rotors, radar, dipping
  sonar, loads, `decoys` (chaff and flares) and price. Planes have `"airbase": true`,
  sonobuoys (`buoys`) instead of the dipping sonar, `endurance` in minutes over the
  battle, and `turnaround`, the minutes until the next one is ready. `pictures` of a radar is
  from how many metres away it sees which type a warship is
- `levels/`: levels, easiest to make in the editor. A group can start with `"automatic"`,
  `"towing"` (both `true` or `false`) and `"depth"` (`"surface"`, `"periscope"` or `"deep"`)
- `assets/sounds/`: `.wav` or `.mp3` files for what happens in the world, which aren't
  included yet; the game runs without them. They are named after what they are for. The name has to begin with one of these words. If there are several of a
  kind, like `gun_1.wav` and `gun_2.wav`, the game picks one at random. What has no file stays silent.
  - Once: `missile_launch`, `sonic_boom`, `gun`, `explosion`, `explosion_far`, `hit`,
    `decoys`, `torpedo_launch`, `sonar_ping`, `splash`, `thunder`
  - Repeating without a gap: `missile_flying`, `ciws`, `ship_engine`, `bow_wave`,
    `helicopter`, `jet` (or `poseidon`), `fire`, `wind`, `rain`. The game makes these equally
    loud all the way and adds the Doppler effect itself, so recordings of something that
    stays in one place work best.
  - `helicopter_startup`: the 20 seconds before it takes off. `turbine_startup` is used if
    there is none.
- `assets/audio/`: the music, which isn't included yet; without it the game only has
  alarms and sounds. Every `.mp3` or `.wav` needs a `.json` with the same name that says what it is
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

Other optional parts of a `ship.json`:

```json
"radar_cross_section": 1200,
"paint": [0.4, 0.42, 0.44],
"flight_deck": [0, 4.1, -55.4]
```

- `radar_cross_section`: in square metres, averaged over all directions. It is smaller from
  ahead and larger from the side. Without it, the ship reflects as much as others of its
  weight.
- `surface_range`, inside `radar`: how many metres away it can find a ship of 10,000 m²
  (40,000 without it). The horizon may be closer.
- `paint`: a colour for models that come without one
- `flight_deck`: where a helicopter stands, in metres to starboard, up and forward of the
  middle of the ship. Only ships with this can take one along.

In a level, a ship gets its helicopter with
`"helicopter": { "aircraft": "seahawk", "loadout": "Strike" }`; without `loadout` it carries
the usual load. A group can start with the orders `"patrol 5000 -8000"` (metres east and
south of the middle of the map) and `"recall helicopters"`.

Planes from an airbase belong to a side, not to a ship. `sorties` is how many times one can
come, and `from` the direction of the airbase:

```json
"air_support": [{ "side": "ally", "aircraft": "p8_poseidon", "sorties": 1, "from": 270 }]
```

The `weather` of a level can have these values. All are optional:

```json
"weather": {
  "cloud_coverage": 0.9, "cloud_base": 850, "visibility_km": 14,
  "sun_heading": 60, "sun_elevation": 26,
  "wind_knots": 35, "wind_from": 280,
  "rain": 0.6, "lightning": 0.5
}
```

- `cloud_coverage`, `rain` and `lightning` go from 0 to 1.
- `sun_elevation`: degrees above the horizon. Below 0 it is night. The sun moves on during
  the battle.
- `wind_knots`: without it, the wind is as strong as it takes to raise the `sea_state`. White
  caps start at about 10 knots. `wind_from` is a compass direction.

In `assets/weapons.json`, missiles with the role `point_defence` are for CIWS, and are fired
without asking. `length` is how long a missile is in metres.

To make land from a greyscale picture, press **Import a height map...** under Land in
the level editor. Land anywhere on Earth can also be downloaded by its latitude,
longitude and size in kilometres:

```sh
cargo run --release -- import-terrain "Gibraltar" 36.0 -5.5 40
```

The land can be up to 100 km across. The depth of the sea is only known roughly, so close to
the coast it is made up. Two more numbers change that: the least depth in metres and how
steeply the shore goes down, for example `250 0.3` for a fiord.

## Status

Work in progress. These are the warships:

| | Points | Helicopter | CIWS |
|---|---|---|---|
| Ticonderoga cruiser | 14 | yes | guns |
| Type 055 destroyer | 12 | | guns and missiles |
| Arleigh Burke destroyer | 10 | | guns |
| Hobart destroyer | 8 | yes | guns |
| Type 26 frigate | 7 | yes | guns |
| Type 054A frigate | 5 | | missiles |
| Columbia submarine | 10 | | |

A helicopter costs 2 points, and each flight of a Poseidon 8. The weapons and sonars are estimates. The real Columbia
class carries ballistic missiles; here it is armed as an attack submarine.
Planned: more ships and aircraft, carriers, and a small local language model that plans
for the enemy.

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
- Destroyer and cruiser models: ["Hobart Destroyer"](https://sketchfab.com/3d-models/hobart-destroyer-f6064a6265ac45c2b6e4cbb87b4c4bdf)
  and ["US+CG-52+ Bunker+ Hill"](https://sketchfab.com/3d-models/uscg-52-bunker-hill-4e2846e8ed754e29929d116f005bee1d)
  by [ammar_ssr](https://sketchfab.com/ammar_ssr), licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Destroyer model: ["Type 055 Renhai class destroyer [Free]"](https://sketchfab.com/3d-models/type-055-renhai-class-destroyer-free-c0a3c5cb49fd4b688b65e4f3a18b5917)
  by [andertan](https://sketchfab.com/andertan), licensed under
  [CC BY-ND 4.0](http://creativecommons.org/licenses/by-nd/4.0/). The files are unmodified,
  and changed versions of them may not be shared
- Helicopter model: ["SH-60B Seahawk Helicopter"](https://sketchfab.com/3d-models/sh-60b-seahawk-helicopter-558373489bc145e292342efbe4b982ed)
  by Muhamad Mirza Arrafi, licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Patrol plane model: ["Boeing P-8 Poseidon"](https://sketchfab.com/3d-models/boeing-p-8-poseidon-3fc134024b69403bb5df5ab3aff48919)
  by Muhamad Mirza Arrafi, licensed under
  [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/)
- Missile model: ["Kh-38MT air-to-ground missile"](https://sketchfab.com/3d-models/kh-38mt-air-to-ground-missile-559e695e8ade454eb575745cc1213ab9)
  by [Jeyhun1985](https://sketchfab.com/Jeyhun1985), licensed under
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
