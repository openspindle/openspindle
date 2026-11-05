# Corners and centres

**Outside Corner**, **Inside Corner**, **Pocket Center** and **Boss Center** are the probing strategies that find a work offset with a 3D probe (task `origin`): each finds a corner or a centre and sets the work offset there, an outside or inside corner, or the centre of a pocket or of a boss, on the stock or on anything else on the bed, such as a bracket the stock is set against or a dowel pin. On the Makera Z1 they run the firmware's own 3D probing routines (`M480`), one routine per strategy, which report every contact. **Probing** on the Prepare toolbar, or **Probing** in **Add Operation**, adds one to the selected setup: choose the strategy, and the operation takes a library probe that touches in X, Y and Z, such as the Makera 3D Probe ([probing](probing.md#adding-a-probing-operation)). Its NC is generated from its settings whenever the setup is compiled. Each also runs on its own, step by step, with **Start Interactive** ([interactive runs](probing.md#interactive-runs)).

The routines follow the firmware's source; the [firmware background](#firmware-background) explains them. Check the work offset they set before cutting.

## The probe

The routines probe with a probe whose **Touches** is X, Y and Z in the tool library, and take its ball from it: the probe's diameter is the ball's diameter, which the routines take from 0.5 to 10 mm. The operation has no ball setting of its own. Correcting the probe's diameter in the tool library, or assigning another probe, changes the ball of every operation that probes with it.

The Makera 3D Probe (Makera sells it as the 3D Wired Probe) is in the Makera tool catalog and the starter library: its 1/8″ shank fitted, its Ø2 mm ruby ball on an M2 stylus, and its CAD model ([`assets/models/makera-3d-probe.step`](../assets/models/makera-3d-probe.step)), converted to the tool's model by `cargo run -p openspindle-adapters --example step_glb`. The Z1 firmware knows a 3D probe by tool number 9999: the operation changes to `T9999`, and the setup's T9999 entry holds the probe ([probing](probing.md#the-probes-slot)). Like T0, T9999 is a probe slot: only a probe may fill it, it is never renumbered, and moves made with it never cut. The firmware measures the 3D probe on the tool setter like any other tool.

Without a probe the routines can use, the operation generates no NC and shows an error (`probing-probe`) whose fix assigns a tool to T9999: when the setup's table has no T9999 entry or no tool in it, when the tool there is missing from the library, is no probe, is a probe of unknown profile or one that touches along Z only, and when the probe has no diameter or one outside 0.5–10 mm ("Makera 3D Probe in T9999 has no ball diameter: set it in the tool library, or assign another probe.").

## Strategies

| Strategy       | What it touches                                                                                                                                                                        | Sets                                              | Firmware          |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------- | ----------------- |
| Outside Corner | The top where it starts, then from outside the two sides at the corner, Probe Depth below the top                                                                                      | X0 Y0 at the corner, Z0 on the top                | `M480.1`–`M480.4` |
| Inside Corner  | The walls' top where it starts, outside the corner beyond both walls; then, stepped the distances diagonally into the corner and Probe Depth below that top, the two walls from inside | X0 Y0 at the corner, Z0 on the top                | `M480.5`–`M480.8` |
| Pocket Center  | The walls either side, from where the probe is inside the pocket                                                                                                                       | X0 and Y0 midway between the walls                | `M480.9`          |
| Boss Center    | The boss's top where it starts, then from outside its sides either side, Probe Depth below the top                                                                                     | X0 and Y0 midway between the sides, Z0 on the top | `M480.10`         |

The corner subcodes run back-left, back-right, front-right and front-left, as seen from the front of the machine. A centre strategy centres in X and Y, or in one of them.

## Settings

| Setting       | Meaning                                                                                                                                                                                                                         | Range     | Default        |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------- | -------------- |
| Datum         | What an Outside Corner probes: a top corner or an upright edge of the stock or the part ([the datum](#the-datum))                                                                                                              |           | The stock's top corner at its Corner |
| Corner        | The corner an Inside Corner finds: **Front Left**, **Front Right**, **Back Left** or **Back Right**                                                                                                                            |           | Front Left     |
| Axes          | The axes a Pocket Center or Boss Center centres: **X and Y**, **X Only** or **Y Only**                                                                                                                                         |           | X and Y        |
| Distance X, Y | How far the probe moves out from where it starts before it comes down and touches back: past a corner's side, or past a boss's, more than half the boss plus the ball's radius; a pocket's centring searches this far each way | 2–100 mm  | 10 mm          |
| Probe Depth   | How far below the top, which the probe touches first, it touches the sides (corners and bosses)                                                                                                                                 | 0.5–50 mm | 2 mm           |
| Override WCS  | Whether what it finds becomes the work offset; on the Z1 always on and locked, as its routines always set it ([probing](probing.md#override-wcs))                                                                               |           | On             |
| Relative to   | Where the routine starts: the probe position, or one of the machine's stored anchors with X and Y from it ([placement](probing.md#placement))                                                                                  |           | Probe Position |
| Z             | The height on the bed the probe comes down to over its start before the routine; empty, it stays where the probe change or the travel leaves it. Pocket Center needs one                                                       |           | Empty          |

The form shows only the distances and the depth the routine reads: a centre's distance in the axes it centres, and no depth for a pocket. The inspector's **Strategy**, above the probe, switches between the four, keeping the other settings ([probing](probing.md#changing-the-strategy-and-the-probe)). The ranges are OpenSpindle's limits, not a clearance check; the firmware's own defaults are 20 mm distances and a 2 mm depth (`crates/domain/src/machines/makera_z1/strategies/routines.rs`).

From the **Probe Position** the routine runs where the probe is in X and Y when the job starts (a probe change returns above it at the firmware's clearance height); from one of the machine's [stored anchors](stored-anchors.md) it rises to machine Z −3 and travels with `G53` to the anchor plus X and Y. With a **Z**, the probe then comes down to that height on the bed, in work coordinates like the rest of the setup's program, so work Z must already be on the setup's work origin; a Z below the top of the stock or a fixture under the start brings the probe down into it, which a warning says (`origin/start-below-top`). It starts best half the distances in from an outside corner, over its top; half the distances out from an inside corner, over the walls' top beyond both walls, from where the routine steps the distances diagonally into the corner; and over the middle of a boss, whose distances then take the probe past its sides. A pocket's centring touches no top and never moves Z, so it needs a Z: the height on the bed at which the ball touches the pocket's walls. Without one the probe would search at the clearance, above the pocket, touch nothing and alarm, so the operation generates no NC until it has one (`probing-invalid`), except in an interactive run, which starts where the user brought the probe.

**Pick**, on the **Placement** group, starts from a point clicked on the stock, a fixture or the bed instead of typed offsets ([placement](probing.md#placement)). The routine then starts where it is best started from there, for the corner and distances set: a corner target sets the operation's corner too, so clicking the stock's back-right corner probes back-right, while a free pick keeps the corner the operation has. Set the distances first; picking again moves the start after changing them. The start is kept from the operation's anchor, or else from Anchor 1, the bed's origin, and has no Z: the probe stays at the clearance the travel leaves it at and the routine searches down for the top, whatever work Z is. A pocket picked on a hole or slot starts Probe Depth below its top.

The firmware reads where a routine starts as `M480` arrives, not after the moves queued before it, so the program waits for them (`M400`) right before the routine: a travel or a descent still under way would otherwise give it the wrong start.

The routine sets the machine's work offset where it finds the corner or centre. The setup's programs run from there, so the setup's work origin belongs on what the routine finds.

## The datum

An Outside Corner probes its **Datum** (`OriginParams::datum`, `crates/domain/src/probing/datum.rs`): a corner (a vertex) or an upright edge of the body of the stock or the part, named by its entity (`GeometryRef`), so it stays the same feature when the stock or part moves or changes size. **Datum** lists the outside corners and then the upright outside edges of the stock's and the part's bodies as the setup places them, on a box its four top corners and four upright edges, each named by what it is and where it is on the table ("Stock · Front Left Corner", "Part · Back Right Edge"). Choosing one sets the corner the routine finds to the corner it is, so the inspector shows **Datum** in place of **Corner**. A corner sets work X, Y and Z there; an edge sets X and Y, and Z on the top it meets. An operation without a datum of its own probes the stock's top corner at its corner. In an interactive run of the operation, **Pick** on the Select Corner step picks the datum in the 3D view.

The work offset a routine finds is its datum, so the setup's work origin should be there: where an operation's own datum on the stock is away from the work origin, a warning says how far (`origin/datum-off-origin`). A datum that is no outside corner or upright outside edge of its body is an error (`origin/datum-feature`).

## Generated program

An Outside Corner, front left, from the probe position, with the Makera 3D Probe in T9999, produces:

```gcode
; Makera 3D Probe - 3D probing: outside corner, front left
; The firmware's corner routine (M480.4) touches the top, then the left and front sides,
; and sets work X0 Y0 at the corner and Z0 on the top.
; REQUIRE: homed machine, installed 3D probe with its cable in, tested probe signal.
; Position the probe about X5 Y5 in from the corner, over its top, before Run;
; a probe change returns above it at the firmware's clearance height.
; A search that touches nothing alarms the machine.
; Replaces work X, Y and Z of the active coordinate system; the firmware saves G54.
M5
G21 G90
M6 T9999
; Wait for the moves before it: the routine starts from where they end.
M400
M480.4 D2 X10 Y10 Z2
M2
```

The title names the probe in the setup's T9999 entry. `M480.n` runs the routine with `D` the probe's ball diameter, `X` and `Y` the distances and `Z` the depth, which a pocket's centring, touching no top, does without; a centring routine skips an axis given as 0. From a stored anchor the travel comes before it (`G53 G0 Z-3`, then `G53 G0 X… Y…`), and with a Z, from either start, the descent to it (`G0 Z…`); `M400` follows them.

The wait and the routine form one **3D probing** section in the Setups list, the G-code list and the Job timeline. When a setup combines operations, only an origin probing operation may run `M480`, with T9999 active, a stopped spindle and `G21 G90`. The 3D view draws the probe's path as the firmware moves ([firmware-preview.md](firmware-preview.md)): its touches and side searches meet the stock and the setup's fixtures where the setup places them, and what the setup does not model, such as a pocket, is found where the setup's work origin is when the routine reaches it from its start, or else where its start was set for it.

### In the Job tab

The firmware's routines reply to every connection, even from a played file, so the machine reports each contact (`[PRB:x,y,z:1]`), which the operation's card in the Job tab counts as they come ([device-jobs.md](device-jobs.md#the-job-tab)).

Once a routine that set both X0 and Y0 is done, **Save as Anchor** keeps where it found its corner or centre as one of the connected machine's anchors, such as Anchor 1 at the L-bracket's inner corner ([stored anchors](stored-anchors.md#changing-the-anchors)). Its dialog chooses the **Anchor** and, for the first, whether the others move with it (on by default, as the Z1 stores Anchor 2 as its offset from Anchor 1), lists what changes, and **Write Anchors** writes them, as the Machine page's anchors are written. It is offered only when the machine stores anchors and they have been read since it connected.

**Probe Anchor** on the Machine page's **Anchors** card adds a setup, "Probe Anchor", without stock, with one Inside Corner operation that finds the corner front left from where the probe is, as at Anchor 1, with the library's first probe that can (`crates/domain/src/anchors/probe_anchor.rs`), and opens the Job tab: jog the probe over the top beyond both walls of the corner, change the operation's **Corner** in Prepare where the corner is another, Run, then **Save as Anchor**.

## Checks

Errors block Run; warnings inform. What stops the NC from being generated is the operation's error (`probing-invalid`, or `probing-probe` for the probe and its ball); the rest are rules in the [rule list](workspace-model.md#rules) (`crates/domain/src/probing/tasks/origin/rules.rs`).

| Check                                                                                                                                                                                                          | Id                        | Severity |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------- | -------- |
| A setting is missing or out of range                                                                                                                                                                           | `probing-invalid`         | error    |
| Stored anchor: the setup's machine has no anchors, or the anchor is gone                                                                                                                                        | `probing-invalid`         | error    |
| An anchored start leaves the ±10,000 mm coordinate range                                                                                                                                                       | `probing-invalid`         | error    |
| Pocket Center has no Z: "The routine touches the walls at the height it starts, and the probe arrives at the clearance: set the start's Z to a height inside the pocket, below its rim."                       | `probing-invalid`         | error    |
| T9999 holds no 3D probe with a ball the routines take (see [the probe](#the-probe))                                                                                                                            | `probing-probe`           | error    |
| The datum is no outside corner or upright outside edge of its body                                                                                                                                              | `origin/datum-feature`    | error    |
| The operation's own datum on the stock is away from the setup's work origin                                                                                                                                                     | `origin/datum-off-origin` | warning  |
| The setup holds the factory-default anchors                                                                                                                                                                    | `origin/factory-anchors`  | warning  |
| An anchored start's Z lies below the top of the stock or a fixture under its X and Y, so the probe comes down into it (not for Pocket Center, which starts in its pocket); the 3D view marks the point         | `origin/start-below-top`  | warning  |
| A later probe grid, unless it starts from the same stored anchor and offset: the routine leaves the probe over what it found, not over the top it touched ([Z Surface](touch-off.md#order-with-a-height-grid)) | `origin/before-grid`      | warning  |

The order check applies to the strategies that set work Z, all but Pocket Center. The start check takes the stock and the fixtures as the setup places them, each fixture where it is solid, as the preview does ([firmware-preview.md](firmware-preview.md#the-makera-z1)): "The probe comes down to Z 10 inside L-bracket · thick, whose top is at Z 15: raise Z above it, or leave Z empty to search down from the clearance." Before Run, an anchored start needs anchors read from the connected machine, exactly like an anchored height map (`probing/anchors-…`).

## Firmware background

Sources in [Makera's Z1 firmware](https://github.com/MakeraInc/MakeraZ1Firmware/tree/b3a2e26a9eaa2b01358f74ccdef549b993a08175), by line:

- [`ATCHandler.cpp`](https://github.com/MakeraInc/MakeraZ1Firmware/blob/b3a2e26a9eaa2b01358f74ccdef549b993a08175/src/modules/tools/atc/ATCHandler.cpp): `M480` (2251–2489) runs `fill_OutCorner_scripts` (545–705), `fill_InCorner_scripts` (706–874), `fill_InPocket_scripts` (876–1048) or `fill_OutPocket_scripts` (1050–1389), with defaults of a 2 mm ball, 20 mm distances and a 2 mm depth, and does nothing unless the machine is homed. Each routine touches twice, at `atc.probe.slow_rate_mm_m` (100 mm/min) and then half of it, backing off `atc.probe.retract_mm` (1 mm) between; it comes down beside a side at 10 % speed (`M220 S10`), rises back to the height it started at between the sides (an inside corner instead goes back to where it came down, at depth, and searches its second wall from there), and sets the work origin with `G10 L20 P0`, the ball's radius beyond the touch at a side. The corners and the boss go back over X0 Y0 at that height; a pocket's centring stays at its centre. The firmware keeps the distance mode, feed and units the program had, and leaves the speed override at 100 %. The outside corners' lines are queued and echoed like the firmware's other routines; the others run at once without an echo, their contacts still reported.
- The same file, for T9999: a change to it calibrates it on the tool setter like any tool (`fill_change_scripts` and `fill_cali_scripts`, 126–302) and switches the probe's port on (2041–2050, 2199–2210), which the main loop keeps on while it is in (3094–3099). [`ZProbe.cpp`](https://github.com/MakeraInc/MakeraZ1Firmware/blob/b3a2e26a9eaa2b01358f74ccdef549b993a08175/src/modules/tools/zprobe/ZProbe.cpp) ignores a double tap on the probe with T9999 in (`probe_doubleHit`, 255–300), and [`SpindleControl.cpp`](https://github.com/MakeraInc/MakeraZ1Firmware/blob/b3a2e26a9eaa2b01358f74ccdef549b993a08175/src/modules/tools/spindle/SpindleControl.cpp) refuses to start the spindle with a tool from 1000 up (55).
- `ZProbe.cpp`: `probe_XYZ` (530–608) moves by the given distances, reports `[PRB:…]` and alarms when nothing is touched; while the probe is not probing, a contact during a move in X or Y, or up, halts the machine (`read_probe`, 204–220).
- [`Gcode.cpp`](https://github.com/MakeraInc/MakeraZ1Firmware/blob/b3a2e26a9eaa2b01358f74ccdef549b993a08175/src/modules/communication/utils/Gcode.cpp) reads the digits after a code's point as a whole number (224), so `M480.10` is the boss's routine and `M480.1` a corner's, although both are the number 480.1; the preview reads the subcode as written.

Before running: home all axes; install the 3D probe with its cable in and test its signal; with the probe position, place the probe where the settings say; keep every travel, and the probe's cable, clear of fixtures.

The four strategies are `outside-corner`, `inside-corner`, `pocket-center` and `boss-center` in `crates/domain/src/probing/strategy.rs`, each running its routine (`OriginParams::strategy`, which choosing the strategy sets). The Z1's cycle that performs them (the routines' program, their ranges and the ball it takes from the probe) is `crates/domain/src/machines/makera_z1/strategies/routines.rs`. The origin task is in `crates/domain/src/probing/tasks/origin` (parameters, planning, the start, rules and the result from the contacts), what it probes in `crates/domain/src/probing/datum.rs`, and the targets a start is picked on in `crates/domain/src/setup/snap_points`. How the Z1's NC reads the routines is in `crates/domain/src/machines/makera_z1/probe_3d/blocks.rs`, with the blocks combining accepts in `crates/domain/src/machines/makera_z1/nc_grammar.rs` and the preview's motion in `crates/domain/src/machines/makera_z1/firmware.rs`.
