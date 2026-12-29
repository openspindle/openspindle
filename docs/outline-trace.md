# Outline trace

**Outline Trace** is the probing strategy for an outline (task `outline`): it traces the edges of the setup's work area, or chosen edges of its stock and fixtures, with a probe's laser pointer at a safe height, so the outline can be checked against the stock and fixtures before anything is cut. OpenSpindle's own NC performs it, the explicit equivalent of the margin scan in the Z1 firmware's `M495` automation. **Probing** on the Prepare toolbar, or **Probing** in **Add Operation**, adds one to the selected setup: choose **Outline Trace**, and the operation takes a library probe with a laser pointer, such as the Makera Wired Probe 2.0 ([probing](probing.md#adding-a-probing-operation)). Its NC is generated whenever the setup is compiled.

The trace follows the firmware's own margin scan; the [firmware background](#firmware-background) explains it.

It probes with a probe whose **Laser Pointer** is on in the tool library, and the machine must let that probe trace: on the Z1, a probe that touches along Z only, in T0. The program is made of the machine's probing NC ([probing](probing.md#what-the-machine-contributes)): the machine switches the pointer on (`M494.0` on the Z1), and the ranges and defaults are the machine's. A machine that cannot switch a pointer on, or gives no ranges for the trace, does not support it.

## What it traces

**Trace** chooses what it follows:

- **Toolpath Bounds**: the setup's [toolpath bounds](#toolpath-bounds), where its machining operations cut, not clipped to the stock, so cuts that overhang the stock show as an outline that does too. The rectangle is in work coordinates, so it shows where the machine will cut with the work X and Y it has. The 3D view draws the same bounds as an outline on the stock. A setup without machining operations has nothing to trace this way.
- **Edges**: chosen edges of the tops of the setup's stock and of the fixtures on its bed (`item_edges`, `crates/domain/src/setup/item_edges.rs`), each listed by name with a button that removes it. **Pick** marks the edges in the 3D view as the pointer comes near them; clicking one adds it, clicking it again drops it, and Escape or the button again ends picking. **Stock Outline** chooses the stock's four top edges. The edges are traced in machine coordinates from the machine's first anchor, where the setup puts them, whatever work X and Y are, so a setup needs no machining operations, but its anchors read from the machine ([stored anchors](stored-anchors.md#coordinate-registration)). Up to 32 edges.

A new trace on a setup with stock and without machining operations traces the stock's outline. Both are derived on every compile and never go stale. An outline has no placement and no **Pick** start.

## Settings

| Setting             | Meaning                                                     | Range           | Default     |
| ------------------- | ----------------------------------------------------------- | --------------- | ----------- |
| Machine Z           | Absolute machine Z of the trace (`G53`), clear of stock and fixtures | −102 to −1 mm   | −3 mm       |
| Trace Feed          | How fast the probe's laser follows the outline              | 100–3000 mm/min | 1000 mm/min |
| Pause After Tracing | Pause after the trace to check the outline                  |                 | On          |

On the Z1 the defaults are the firmware's own: its configured clearance Z (`coordinate.clearance_z`, −3 as Makera configures the Z1) and margin speed (`atc.margin_rate_mm_m`). Machine Z stays within the Z the Z1 moves in: its firmware stops a move above −1 and below −102. The feeds are OpenSpindle's limits; neither range is a clearance check (`crates/domain/src/machines/makera_z1/probing_nc.rs`).

## Generated program

For cuts from X5 Y5 to X45 Y30, with the Makera Wired Probe 2.0 in T0:

```gcode
; Outline trace
; Traces the edges of the setup's work area with the probe's pointer.
; REQUIRE: homed machine, installed probe; work X/Y set to the setup's work origin.
; Outline: X5 to X45, Y5 to Y30 in work coordinates.
M5
G21 G90
M6 T0
M494.0
G53 G0 Z-3
G0 X5 Y5
G1 X5 Y30 F1000
G1 X45 Y30
G1 X45 Y5
G1 X5 Y5
; Check the outline against the stock and fixtures, then Resume or Stop.
M0
M2
```

- `M6 T0` changes to the probe. `M494.0` switches its laser on. The firmware switches it off itself after five minutes or when another tool is loaded; the program does not, because `M494` is not queued with the moves and would switch it off before the trace ran.
- The rectangle is in work coordinates, from its lower-left corner, as the firmware's margin scan: it shows where the machine will cut with the work X and Y it has, set by hand, by the program from the setup's work origin ([stored anchors](stored-anchors.md#work-origin-from-an-anchor)), or by a corner or centre probed before the trace. The bounds are rounded outwards to hundredths.
- The pause is a standard `M0` program stop (sent as `M600`); Resume continues, Stop ends the job before it cuts.

Tracing edges, the program goes up to the machine Z as above, then follows each edge in machine coordinates: `G53 G0 X… Y…` to its start, unless it continues the edge before (an edge is reversed when that saves the travel), and `G53 G1 X… Y… F…` along it, each point the first anchor's machine position plus its X and Y on the bed. Its header names the edges.

The traced moves form one **Probe scan** section: feed moves with a probe in a probe slot (T0 or T9999) never cut, so the Setups list, the G-code list and the Job timeline name them as a scan, and the 3D view draws them as the probe's ([firmware-preview.md](firmware-preview.md)).

## Checks

Errors block Run; warnings inform. What stops the NC from being generated is the operation's error (`probing-invalid`, or `probing-probe` for the probe); the rest are rules in the [rule list](workspace-model.md#rules) (`crates/domain/src/probing/tasks/outline/rules.rs`).

| Check                                                                                                                                     | Id                        | Severity |
| ----------------------------------------------------------------------------------------------------------------------------------------- | ------------------------- | -------- |
| A setting is missing or out of range                                                                                                      | `probing-invalid`         | error    |
| Nothing to trace: the setup has no machining operations, or they have no cutting moves (toolpath bounds)                                  | `probing-invalid`         | error    |
| No edges chosen, or a chosen edge's stock or fixture is gone or no longer lies flat (edges)                                               | `probing-invalid`         | error    |
| Edges without the setup's anchors, or beyond the supported coordinate range                                                               | `probing-invalid`         | error    |
| Anchors for traced edges not read from the connected machine, or changed since ([probing](probing.md#checks))                              | `probing/anchors-…`       | error    |
| T0 holds no probe the strategy runs with, such as one without a laser pointer ([probing](probing.md#checks))                              | `probing-probe`           | error    |
| The toolpath bounds reach beyond the stock as placed (toolpath bounds)                                                                    | `outline/outside-stock`   | warning  |
| A machining operation runs before the trace, which then checks too late                                                                   | `outline/after-machining` | warning  |
| A corner or centre probed after the trace, and before machining, sets work X or Y (toolpath bounds) | `outline/before-origin`   | warning  |

## Toolpath bounds

The toolpath bounds are where a setup cuts. One definition, `setup_toolpath_bounds` in `crates/domain/src/compile/toolpath_bounds.rs` (measured in `cutting_bounds.rs`), serves Outline Trace, the height map's **Fit Grid**, the Z Surface's **Center** and the 3D view:

- A cutting move is a feed move that is neither made with a probe in a probe slot (T0 or T9999) nor probing, such as a tool's touch on the tool setter. Rapids and probe moves travel.
- A program's cutting bounds are the extent of its cutting moves. The start of the program's first move is the preview's assumed position, not a place it moves to, and does not count.
- A setup's toolpath bounds are the union over its operations outside the setup phase, each measured from its own NC, so a setup operation such as an outline trace can trace them while its setup compiles. A probing operation's NC measures them only when it reads them.
- The work area, which Fit Grid and Center use, is those bounds on the bed within the stock, rounded outwards to hundredths, or the whole stock when the setup has no machining operations (`setup_work_area`).

The 3D view outlines the bounds.

## Firmware background

[`ATCHandler.cpp`](https://github.com/MakeraInc/MakeraZ1Firmware/blob/b3a2e26a9eaa2b01358f74ccdef549b993a08175/src/modules/tools/atc/ATCHandler.cpp) in Makera's Z1 firmware: `M495 X Y C D` runs `fill_margin_scripts` (lines 304–340): `M494.0`, `G53 G0 Z<clearance_z>`, `G90 G0` to the start, then `G1` around the rectangle at `margin_rate` and back; the laser is left on (`M494.2` is commented out). `countdown_probe_laser` (1709–1742) switches the laser off after 300 s or as soon as a tool other than the probe is active. [`configZ1.default`](https://github.com/MakeraInc/MakeraZ1Firmware/blob/b3a2e26a9eaa2b01358f74ccdef549b993a08175/src/configZ1.default): `coordinate.clearance_z` (427), `atc.margin_rate_mm_m` (463).

Before running: home all axes, install the probe, set work X and Y, and keep the trace height clear of fixtures.

The strategy is `outline-trace` in `crates/domain/src/probing/strategy.rs`; OpenSpindle's trace that performs it is `crates/domain/src/probing/generic/outline_trace.rs`, made of the Z1's probing NC, with the trace's ranges, in `crates/domain/src/machines/makera_z1/probing_nc.rs`. The outline task is in `crates/domain/src/probing/tasks/outline` (parameters, planning and rules).
