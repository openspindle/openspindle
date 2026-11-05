# PCB

PCB preparation turns KiCad's Gerber and Excellon exports, or a KiCad board, into Front, Back, Front Mask, Back Mask, Outline, Drill and Mill drill operations on a setup. It is built into OpenSpindle. [pcb2gcode](https://github.com/pcb2gcode/pcb2gcode), which you install yourself, generates the programs locally. Importing, editing and generating never send anything to the machine.

Use **PCB** on the Prepare toolbar, or **PCB** in the **Add Operation** dialog. Select a PCB operation to edit its file, type, tool and cutting values in the inspector.

## pcb2gcode

OpenSpindle does not include pcb2gcode: install it, with [Homebrew](https://brew.sh) for example (`brew install pcb2gcode`). On Windows, pcb2gcode's [releases](https://github.com/pcb2gcode/pcb2gcode/releases) carry a Windows build only now and then; its README describes building one with MSYS2.

In **Settings › PCB**, **pcb2gcode Executable** names the program, or shows **Automatic** while none is chosen: **Select Executable** chooses one, and **Clear** goes back to automatic. Automatically, OpenSpindle looks at `/opt/homebrew/bin/pcb2gcode`, then `/usr/local/bin/pcb2gcode`, and takes one owned by you or root that nobody else can change; it does not search `PATH`. On Windows, choose `pcb2gcode.exe`. Either way, pcb2gcode must run and report its version with `--version`.

A chosen executable is used even when it cannot run. Settings shows the **Version** of a pcb2gcode that is ready, else what is wrong and **Check Again**, which checks again after installing or upgrading it. A PCB operation's inspector says the same, with **Select pcb2gcode** and **Check Again**. Operations keep their files and settings while they wait for a working pcb2gcode.

pcb2gcode is distributed by its authors under GPL-3.0-or-later. OpenSpindle runs it as a separate program; pcb2gcode, Homebrew and KiCad do not endorse this integration.

## Importing

**PCB** opens the importer for the selected setup. Drop files on it, or use **Choose Files** or **Import from KiCad**.

- **Gerber and drill files**: `.gbr`, `.ger`, `.gtl`, `.gbl`, `.gts`, `.gbs`, `.gko`, `.gm1`, and Excellon `.drl`, `.xln`, and `.txt` with an Excellon `M48` header. Other files are ignored. At most 50 files are imported at once, each up to 8 MiB. File names and Gerber X2 metadata say which file is copper, solder mask, outline or drill; a file they do not settle comes in without a type, and Gerber layers OpenSpindle does not machine (silkscreen and others) are ignored.
- **A KiCad board** (`.kicad_pcb`, or the `.kicad_pro` beside it) is plotted by the `kicad-cli` of the KiCad you installed, version 8 or later: `F.Cu`, `B.Cu`, `F.Mask`, `B.Mask` and `Edge.Cuts` as Gerber X2 files, and every hole in one Excellon file, all from the board's drill/place file origin. Layers with nothing on them are left out. OpenSpindle plots a copy of the board as it was last saved, and changes nothing beside it. On macOS `kicad-cli` is looked for inside `/Applications/KiCad`, on Windows in KiCad's folders under `Program Files\KiCad`.

Each recognised file becomes a pending operation of its own: two copper files make two operations. They go on the selected setup; over the empty setup of a new project, they go on a new setup in its place, which keeps its stock where it has some and otherwise has none. The importer then closes and selects the first new operation.

## The operation

A PCB operation's inspector shows its file, its **Type** and, once it has a type, its **Tool** and cutting values, grouped as its type uses them. **Type** offers what its file can make: Front, Back, Front Mask, Back Mask or Outline for a Gerber, Drill or Mill drill for a drill file. An operation whose type does not fit its file waits for its type to be chosen again.

A change to the file, type, tool or a value generates the operation's program again through pcb2gcode after a short pause, updating its toolpath in the 3D view (**Updating toolpath…** meanwhile). Only that operation is generated again; its siblings stay as they are. The file, settings, generated NC and tool assignment are kept in the operation and saved with the project. A file picked or dropped from disk is also linked to it, with its path and modification time: the operation says when the file has changed on disk or is no longer found. The operation's row in the Setups tree updates it from a changed file, and replaces its file with another, keeping the operation; a file of another type starts over and waits for a tool. Under a generated operation, **Paths** lists its toolpath's paths, each of which can be suppressed (**Pick Paths**, **Invert**, **Run All**; [workspace model](workspace-model.md#operations)).

An operation stays **pending**, without a program, until it has a type, a tool and every cutting value, and a pending operation blocks Run. A program is saved with the settings it was generated from, at the operation's revision: when the operation changed meanwhile, the program is not kept and the operation is generated as it is now. A failed generation says why, with **Retry**, until the operation changes. Saved programs stay usable without a working pcb2gcode. While a job runs, PCB operations cannot be added or changed, from the window or by an agent ("PCB editing is unavailable while running a job."), and none is generated.

## KiCad exports

Plot the layers you need as Gerber: `F.Cu`, `B.Cu`, `F.Mask`, `B.Mask` and `Edge.Cuts`, and an Excellon drill file, all with the **same drill/place file origin**, set to the board's bottom-left corner. The work origin then stands for that corner, as the stock's front-left corner. The PCB rules check it: `pcb/plot-origin` warns about a file plotted from elsewhere, and `pcb/outside-stock` about cuts beside the stock (`crates/domain/src/pcb/rules.rs`). Combined drill files and separate PTH and NPTH drill files both work. Several files of the same type are separate operations, each with its own settings.

## Tools and cutting values

All dimensions and feeds are in millimetres and mm/min. The **Tool** card opens **Select Tool**, on the tool types the operation usually takes first (flat, bull nose, chamfer or engraving tools for copper; flat, chamfer or engraving tools for mask; flat end mills for the outline and for milled holes; drills for drilled holes); any tool can be chosen. After a tool, **Cutting Preset** offers that tool's presets, its preset named PCB first, else one for the stock's material: **Apply Preset** sets the spindle speed, feeds and depths from it, and **Keep Current Values** keeps the values as they are. Cutting values a preset does not give stay empty until entered, and an entered value is kept apart from what the tool and preset give.

The tool's geometry gives the cutter diameter. For tapered (chamfer and engraving) tools, the **Effective Tool Diameter** follows the copper depth: tip + 2 × depth × tan(half the point angle), so a 0.1 mm, 30° tip cuts 0.148 mm wide at 0.09 mm deep. An entered diameter replaces it. On a setup with stock, drill and outline depths start at the stock's height plus 0.2 mm; check the final depth, drill point included, for the cut you want. Outline and drill operations need stock on their setup before they generate: "Assign stock to this setup in the workspace before generating this operation."

## Solder mask

**Front Mask** and **Back Mask** remove solder mask inside the pad openings a mask Gerber draws. KiCad's `F_Mask` / `B_Mask` and `F.Mask` / `B.Mask` names, Gerber X2 solder-mask metadata and `.gts` / `.gbs` files say the side; a file without a side gets its type in **Type**. Enter the mask's **Depth** yourself: presets give its feeds and spindle speed, never its depth. A tapered tool's effective diameter follows its geometry at that depth.

Mask clearing goes round each opening in rings, so a spring-loaded bit scrapes it evenly (`crates/domain/src/pcb/mask_paths.rs`): the outermost a tool radius inside the opening's edge, the innermost half a stepover from its middle (the same in every opening), and the rest evenly spaced between, at most a **Stepover** apart (1% to 50% of the effective tool diameter). The outermost goes round **Edge Passes** times (1 to 6), since only its rim reaches the edge, and **Passes** (1 to 10) goes round every ring that many times. The tool never plunges where it cuts: it comes down to the surface, leads in along the ring on a vertical arc of **Lead-in/out Radius**, and after its laps leads out over the same stretch, which is then cut as deep as the rest. Between rings it lifts at most 0.5 mm. The program is only absolute straight moves, each with its X, Y and Z, never arcs: the Z1 can lose or repeat a played line without reporting it, which costs such a move at most a chord. The tool must fit the openings: it cannot enter an opening narrower than its effective diameter, or make corners smaller than its radius. Back Mask uses the same flip axis and origin as Back.

## Holes

An Excellon file is a Drill or a Mill drill operation, chosen in **Type**:

- **Drill** plunges a drill into every hole, with its depth, plunge feed, spindle speed and side. The file goes to pcb2gcode as it is, which takes one drill per hole size, so a file with more than one size makes a program of several tool slots, which is refused. A library drill's diameter need not match the file's.
- **Mill drill** makes every hole with one end mill, however many sizes the file has (pcb2gcode's milldrill, from a hole diameter of 0). Holes wider than the end mill are cut as helical circles, and slots as ovals, going down by the depth per pass; holes as wide as the end mill are plunged. Holes narrower than the end mill come out at its width, and the operation warns which sizes do.

A drill file with more than one hole size starts as Mill drill, since no single drill makes it; one with one size starts as Drill.

## How pcb2gcode runs

Each operation maps to pcb2gcode's inputs: Front to `--front`, Back to `--back`, Outline to `--outline`, and Drill and Mill drill to `--drill`. The mask layers go to `--front` / `--back` in a run of their own with `--invert-gerbers` and `--isolation-width=0`, one pass round each opening; OpenSpindle reads those loops back and lays out the rings inside them with [Clipper2](https://github.com/AngusJohnson/Clipper2) (`crates/domain/src/pcb/clipper.rs`), keeping pcb2gcode's start and end of the program. Each generated operation must use a single tool slot: output with several is refused, and the operation stays pending.

The settings keep KiCad's origin in every file generated on its own. **Back-side Flip Axis X** and the drill and outline sides (**Machine from**: Front, or Back (Mirrored)) make mirroring explicit; nothing shifts a file to zero on its own, which would break alignment. Front and back programs need separate physical board setups and alignment. The 3D view shows the coordinates pcb2gcode generated.

OpenSpindle asks for metric input and output (`--metric`, `--metricoutput`), no configuration file (`--noconfigfile`), explicit drilling moves instead of `G81` (`--nog81`), and no `G64` or `G91.1` header (`--nog64`, `--nog91-1`). Milled holes are `G2` arcs whose `I`/`J` centres are relative to the arc's start. pcb2gcode's tool changes, pauses, spindle commands, coordinates and moves are kept. OpenSpindle adds no probing, renumbers no tools and makes up no height compensation. Each program starts with comments naming OpenSpindle PCB, the toolpath and the SHA-256 of its inputs.

pcb2gcode runs without a shell, with only fixed flags and checked values: no configuration files or other options. Each run has a temporary folder of its own, removed afterwards, inputs of at most 8 MiB a file and 16 MiB in all, bounded output and logs, and a two-minute time limit. One conversion runs at a time. Changing the operation again, or quitting OpenSpindle, ends its pcb2gcode process.

## Code

| Path                                | What it holds                                                                                          |
| ----------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `crates/domain/src/pcb`             | The operation's data, file recognition, cutting values, pcb2gcode's arguments and output, mask rings, the PCB rules |
| `crates/adapters/src/edit/pcb.rs`   | Importing files as pending operations, the editor's changes, saving what pcb2gcode made              |
| `crates/app/src/app_core/pcb.rs`    | Reading files and plotting boards, generating off the UI thread, linked files, pcb2gcode's setting   |
| `crates/host/src/pcb.rs`, `pcb_convert.rs` | Finding and running pcb2gcode                                                                  |
| `crates/host/src/kicad.rs`          | Plotting a KiCad board with `kicad-cli`                                                                |
| `crates/present/src/presenter/pcb.rs` | The importer, the operation's inspector, the tool chooser and Settings › PCB                         |

References: [pcb2gcode's options](https://github.com/pcb2gcode/pcb2gcode/blob/master/src/options.cpp) and [KiCad's Gerber and drill output](https://docs.kicad.org/9.0/en/pcbnew/pcbnew.html#fabrication-outputs).
