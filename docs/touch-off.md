# Z Surface

**Z Surface** is the probing strategy that touches off (task Single Surface, id `single-surface`): it touches the stock top with a probe that touches along Z and sets work Z0 there. **Probing** on the Prepare toolbar, or **Probing** in **Add Operation**, adds one to the selected setup: choose **Z Surface**, and the operation takes a library probe the machine lets touch off, on the Z1 a probe that touches along Z only, in T0, such as the Makera Wired Probe 2.0, or the Makera 3D Probe in T9999 ([probing](probing.md#adding-a-probing-operation)). It also runs on its own, step by step, with **Start Interactive**: a single touch straight down from where the user brought the probe ([interactive runs](probing.md#interactive-runs)).

From the probe position, or after a `G53` travel from a stored anchor, it touches with a fast and a slow `G38.2` touch straight down, then `G10 L20 P0 Z0` ([OpenSpindle's touch](#openspindles-touch)). The NC is generated from the settings whenever the setup is compiled. Read the [firmware background](#firmware-background) and check the work Z it sets before cutting.

## Settings

| Setting          | Meaning                                                                                                                                            | Range     | Default   |
| ---------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- | --------- | --------- |
| Probe Travel     | How far the fast touch searches down before the machine alarms (OpenSpindle's touch only)                                                          | 1–150 mm  | 108 mm    |
| Clearance Height | The lift above the probed surface once work Z is set                                                                                               | 0.5–50 mm | 5 mm      |
| Override WCS     | Whether the surface becomes work Z0; off, it only measures ([probing](probing.md#override-wcs)) |           | On        |
| Relative to      | Where the probe touches: the probe position, or one of the machine's stored anchors with X and Y from it ([placement](probing.md#placement))        |           | See below |

The ranges are the Z1's, OpenSpindle's limits rather than a clearance check (`crates/domain/src/machines/makera_z1/probing_nc.rs`). The default travel is as far as the firmware's tool rack Z (`coordinate.toolrack_z`) on the Z1: a probe change, or the travel to an anchor, ends near the top of Z travel, and the search has to reach the stock from there.

On the Z1 with OpenSpindle's touch, Override WCS off generates no NC: the machine reports nothing of a played file's touch, so the job would measure nothing ("This machine reports no contacts from a played file, so with Override WCS off a Z Surface in a job measures nothing: turn Override WCS on, or run it interactively.").

**Probe Position** touches below the probe where it is when the operation starts; from one of the machine's [stored anchors](stored-anchors.md) it rises to machine Z −3, travels with `G53` to the anchor plus X and Y, then touches, as Makera Studio's Z probe does. A new Z Surface touches the middle of the setup's work area from a stored anchor, as **Center** places it, when the setup has anchors and a work area; otherwise it touches at the probe position.

**Center**, at the end of the **Placement** group's title, anchors the touch point in the middle of the setup's work area, the extent of its cuts on the stock (the whole stock when the setup has no machining operations) that the height map's **Fit Grid** covers: relative to the current anchor, or else Anchor 1, the bed's origin. It needs stored anchors of the setup's machine ("Centering needs the stored anchors of the setup's machine.").

**Pick**, beside it, touches at a point clicked on the stock, a fixture or the bed in the 3D view, one of the outside corners, the stock's top centre and the centres of the fixtures' tops, or a point of what is under the pointer ([placement](probing.md#placement)): relative to the current anchor, or else Anchor 1. Escape, or the button again, ends picking. It needs stored anchors of the setup's machine.

The 3D view marks the touch point: at the anchored point, or with the probe position where the program leaves the probe (the last sample of a grid probed before it, or the probe's start). Tool changes return the probe to its XY; after any other XY move the program no longer says where it is, and no marker is drawn. The probe's path to the touch follows the firmware ([firmware-preview.md](firmware-preview.md)).

The probed surface always becomes work Z0, so programs that cut down from Z0 on the stock top, as CAM and pcb2gcode write them, cut at their depth whatever the stock height says. A setup with a Z Surface keeps its work origin's Z on the stock top to match: whatever moves the stock or the origin, the origin's Z is put back on the top (`touched_work_origin`, `crates/domain/src/setup/work_origin.rs`). A program written with Z0 on the stock bottom would cut above the stock by its height, which the stock-depth check warns of ([workspace-model.md](workspace-model.md#rules)).

## OpenSpindle's touch

Default settings from the probe position, with the Makera Wired Probe 2.0 in T0, produce:

```gcode
; Z surface
; Touches the stock top and sets work Z0 there with G10 L20.
; REQUIRE: homed machine, installed/calibrated probe, tested probe signal.
; Position the probe above the point to touch before Run;
; it touches straight down from where the probe change leaves it.
; The probe searches at most 108 mm down; no contact alarms the machine.
; Replaces work Z of the active coordinate system.
M5
G21 G90
M6 T0
M494.1
; Touch fast, back off, touch again slowly (relative G38.2 distances).
G91
G38.2 Z-108 F500
G0 Z1
G38.2 Z-2 F100
G90
; The probed surface is the stock top: work Z0.
G10 L20 P0 Z0
G0 Z5
M494.2
M2
```

The program is made of the machine's probing NC ([probing](probing.md#what-the-machine-contributes)): the probe change, the indicator, the travel to an anchor and the touch feeds and back-off are the Z1's (`crates/domain/src/probing/generic/surface_touch.rs`). From a stored anchor, on a setup whose program does not set work X and Y, the positioning comments are replaced by explicit travel after `M494.1`, as for the height map but without `M370`, so the compensation of an earlier height map stays active. With the factory-default anchors, for instance:

```gcode
; Probe placement: stored anchor "anchor-1"; FACTORY DEFAULT coordinates - verify against the machine before Run.
; Rises to the machine's clearance before moving in X and Y; verify homing.
G53 G0 Z-3
G53 G0 X-182.4 Y-189.3
```

- `M6 T0` changes to the probe and calibrates it; Run sets no tool first, so the change and the measurement run even when the machine believes the probe is loaded ([transaction](device-jobs.md#transaction)). After a probe change the firmware returns to its configured clearance Z (`coordinate.clearance_z`) above the previous XY, which is why the default search covers the whole stroke, like the firmware's own.
- The fast touch searches the probe travel at 500 mm/min, the probe backs off 1 mm, and the slow touch searches 1 mm past where the fast one stopped at 100 mm/min: the Z1 configuration's speeds and back-off, as the firmware's own Z probe uses them.
- The firmware reads `G38.2` distances as relative in any distance mode; `G91` says so for every reader. No contact within the travel is `ALARM: Probe fail`, and a probe that is already triggered halts before moving.
- `G10 L20 P0 Z0` sets Z0 of the active work coordinate system at the contact. The Z1's firmware also makes the current tool, the calibrated probe, the reference for later tool lengths, so every tool change afterwards keeps that Z. G54 is saved by the firmware and stays after the job.
- `M494.1` and `M494.2` switch the probe indicator on and off, as the firmware's own Z probe does.

The explicit touches report nothing, as lines a file plays reply to a null stream, so the operation's card in the Job tab shows no touch point.

## Sections and combining

The touches, the back-off, `G10 L20` and the lift form one section, **Z-height probing**, in the Setups list, the G-code list and the Job timeline. When a setup combines operations, only a Z Surface operation may contain these probing and work-offset codes, with T0 or T9999 active and a stopped spindle: a plain NC file with them is refused.

## Order with a height grid

A height map measures heights relative to its grid's first point, while `G10 L20` sets work Z from the position without compensation. So:

- **Height Map, then Z Surface**: work Z is exact wherever it touches.
- **Z Surface, then Height Map**: work Z is exact only where the grid starts, and off by any height difference elsewhere. It starts there when both use the probe position and the height map follows directly without **Pause Before** (`G32` starts above the point just touched), or when both use the same anchor and offset.

Otherwise the Z Surface warns that a later probe grid may start elsewhere (`single-surface/before-grid`).

## Checks

Errors block Run; warnings inform. What stops the NC from being generated is the operation's error (`probing-invalid`, or `probing-probe` for the probe); the rest are rules in the [rule list](workspace-model.md#rules) (`crates/domain/src/probing/tasks/single_surface/rules.rs`).

| Check                                                                                       | Id                                 | Severity |
| ------------------------------------------------------------------------------------------- | ---------------------------------- | -------- |
| A setting the way it touches reads is missing or out of range                               | `probing-invalid`                  | error    |
| Stored anchor: the setup's machine has no anchors, or the anchor is gone                    | `probing-invalid`                  | error    |
| An anchored touch point leaves the ±10,000 mm coordinate range                              | `probing-invalid`                  | error    |
| Override WCS off on a machine that reports no played contacts                               | `probing-invalid`                  | error    |
| T0 holds no probe the strategy runs with ([probing](probing.md#checks))                     | `probing-probe`                    | error    |
| The setup holds the factory-default anchors                                                 | `single-surface/factory-anchors`   | warning  |
| The setup has no stock size to check the touch point against                                | `single-surface/stock-unspecified` | warning  |
| An anchored touch point, placed on the bed as the 3D view shows it, is off the stock        | `single-surface/outside-stock`     | warning  |
| A later probe grid may start elsewhere (see above)                                          | `single-surface/before-grid`       | warning  |

Before Run, an anchored touch point needs anchors read from the connected machine, exactly like an anchored height map (`probing/anchors-…`).

## Firmware background

Sources in [Makera's Z1 firmware](https://github.com/MakeraInc/MakeraZ1Firmware/tree/b3a2e26a9eaa2b01358f74ccdef549b993a08175), by line:

- [`ATCHandler.cpp`](https://github.com/MakeraInc/MakeraZ1Firmware/blob/b3a2e26a9eaa2b01358f74ccdef549b993a08175/src/modules/tools/atc/ATCHandler.cpp): `M495` with `O`/`F` offsets runs `fill_zprobe_scripts` (2561–2569, 2615–2622), the sequence above (355–405). Setting work Z makes the current tool's calibrated length the reference (`set_ref_tool_mz`, 3183–3192); later calibrations offset from it (1917). A tool change returns to clearance Z, then to the saved XY (2827–2833).
- [`ZProbe.cpp`](https://github.com/MakeraInc/MakeraZ1Firmware/blob/b3a2e26a9eaa2b01358f74ccdef549b993a08175/src/modules/tools/zprobe/ZProbe.cpp): `probe_XYZ` (530–609) moves by the given distances, reports `[PRB:…]` and alarms without contact. Soft limits are not checked while probing (`Robot.cpp` 1496).
- [`Robot.cpp`](https://github.com/MakeraInc/MakeraZ1Firmware/blob/b3a2e26a9eaa2b01358f74ccdef549b993a08175/src/modules/robot/Robot.cpp): `G10 L2/L20` (568–641), including the tool-length reset and saving G54.
- [`CartGridStrategy.cpp`](https://github.com/MakeraInc/MakeraZ1Firmware/blob/b3a2e26a9eaa2b01358f74ccdef549b993a08175/src/modules/tools/zprobe/CartGridStrategy.cpp): grid heights relative to the first point (665–699).
- [`configZ1.default`](https://github.com/MakeraInc/MakeraZ1Firmware/blob/b3a2e26a9eaa2b01358f74ccdef549b993a08175/src/configZ1.default): `coordinate.toolrack_z` (413), `coordinate.clearance_z` (427), `atc.probe.*` feeds and retract (465–467).

Before running: home all axes; install, calibrate and test the probe; stop the spindle; with the probe position, place the probe above a point on the stock top; keep every travel clear of fixtures.

The strategy is `single-surface` in `crates/domain/src/probing/strategy.rs`, where `method_for` (`crates/domain/src/probing/strategies.rs`) chooses how it touches. OpenSpindle's touch is `crates/domain/src/probing/generic/surface_touch.rs`, made of the Z1's probing NC and ranges in `crates/domain/src/machines/makera_z1/probing_nc.rs`. The task is in `crates/domain/src/probing/tasks/single_surface` (parameters, planning, **Center** and rules). Previews find touch points in any NC file in `crates/domain/src/machines/makera_z1/wired_probe/single_surface.rs`, and combining checks a touch-off's blocks in `crates/domain/src/machines/makera_z1/nc_grammar.rs`.
