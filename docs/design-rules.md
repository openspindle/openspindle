# Design rules

Design rules are what a setup's program is checked against, as a PCB editor checks a board against its design rules. **Check Design Rules** (the shield on the Prepare toolbar) lists what the selected setup breaks, and its badge counts the errors and warnings. The Job tab checks the setup before Run. **Project Settings** (beside the shield) sets the rules on its **Design Rules** page. The rules belong to the project: they are saved in the project file, and changing them is an unsaved change. A project keeps only what it sets differently from a rule's default, so a rule it does not set takes its default. A setting for a rule the app does not know, or for one a project cannot set, is refused.

Each rule is reported as an **Error** or a **Warning**, or not at all (**Ignore**). An error blocks Run (**Design Rules** in the run checklist); a warning does not. Checking sends nothing to a machine.

The design rules are the rules a project sets: the move rules, the tool length rules and the program rules, which the project keeps by their ids ([rules](workspace-model.md#rules)). The move rules and the tool length rules are in `crates/domain/src/design_rules/move_rules.rs`, the program rules for every machine in `crates/domain/src/design_rules/common_rules.rs`, and the Z1's own in `crates/domain/src/machines/makera_z1/program_rules.rs`. The settings list the rules for every machine first, then each machine's own under its name. **Reset to Defaults** sets every rule back, and **Save** keeps the change.

## Move rules

| Rule                          | Id                              | What breaks it                                                                                    | Default              |
| ----------------------------- | ------------------------------- | ------------------------------------------------------------------------------------------------- | -------------------- |
| Max Cutting Feed              | `max-cutting-feed`              | A cutting move faster than the limit                                                              | 2000 mm/min, warning |
| Max Plunge Rate               | `max-plunge-rate`               | A plunge (a feed move straight down into the stock) faster than the limit                         | 300 mm/min, warning  |
| Max Depth Under the Stock     | `max-depth-under-stock`         | A cut reaching further below the stock bottom than the limit, into what the stock lies on         | 0.3 mm, warning      |
| Spindle Stopped While Cutting | `spindle-stopped-while-cutting` | A cutting move while the spindle is stopped (`M5`, or no `M3`/`M4` yet), or turns without a speed | warning              |
| Rapid Move Into the Stock     | `rapid-into-stock`              | A rapid move (`G0`) into the stock                                                                | warning              |

Limits are from 1 to 100,000 mm/min for feeds and from 0 to 1,000 mm for depths. Feeds are the feeds the moves run at, `M220` overrides included.

## Tool length rules

| Rule              | Id                   | What breaks it                                                                                                                 | Default |
| ----------------- | -------------------- | ------------------------------------------------------------------------------------------------------------------------------ | ------- |
| Tool Body Length  | `tool-length/holder` | A cut reaching deeper below the stock top than its tool's body length, so the holder runs into the stock                       | error   |
| Tool Flute Length | `tool-length/flutes` | A cut reaching deeper below the stock top than its tool's flute length (past a narrower neck, its shoulder length), so the shank rubs the wall | warning |

The lengths are the library tool's that the setup's tool number holds. A tool that does not give a length is not checked against it.

The move rules measure a move with its tool's diameter. A move whose tool has none is not checked, which **Tool Diameter Known** (`tool-diameter-known`) reports as an error; a project cannot set it.

## Program rules

Program rules find what the setup's machine would not run as written in each operation's own NC, or should not run from a program at all, and suggest a fix that keeps the program's line numbers. Each operation starts with the spindle speed the operations before it leave set. Importing a program asks how to resolve what they find ([importing](step-nc-projects.md#usage)); a rule set to Ignore is not asked about. The Job tab's console holds a typed line to the connected machine's program rules the project reports as errors, as they block Run: a line that breaks one is not sent, and the field says why ([machine controls](device-controls.md)).

| Rule                                     | Id                     | Machine   | Default | Suggested fix                                                   |
| ---------------------------------------- | ---------------------- | --------- | ------- | --------------------------------------------------------------- |
| Spindle Speed Not Set                    | `spindle-speed`        | any       | warning | Start the spindle at the speed set before it, when there is one |
| Spindle Reverse (M4)                     | `spindle-reverse`      | Makera Z1 | error   | Replace with `M3`, or drop `M4`                                 |
| Relative arc centres (G91.1)             | `relative-arc-centres` | Makera Z1 | error   | Drop `G91.1`                                                    |
| Absolute Arc Centres (G90.1)             | `absolute-arc-centres` | Makera Z1 | error   | Give each arc its centre as an offset, and drop `G90.1`         |
| Arcs Given by a Radius (R)               | `radius-arcs`          | Makera Z1 | error   | Replace `R` with `I`, `J` and `K`                               |
| Mode cancels (G40, G49, G80)             | `mode-cancels`         | Makera Z1 | warning | Drop them                                                       |
| Tool length offsets (G43)                | `tool-length-offsets`  | Makera Z1 | warning | Drop `G43` and `H`                                              |
| Cutter compensation (G41, G42)           | `cutter-compensation`  | Makera Z1 | warning | Drop `G41`, `G42` and `D`                                       |
| Erase stored tool data (M498.2)          | `erase-stored-data`    | Makera Z1 | error   | Drop `M498.2`                                                   |
| Firmware Commands (rm, config-set, play) | `firmware-commands`    | Makera Z1 | error   | Remove the commands, leaving their lines empty                  |

A project sets Spindle Speed Not Set and the Z1's three warnings. The Z1's errors are always errors: the Z1 does not run what they find as written.

`M498.2` zeroes the tool number, the tool lengths and the G54 offsets the Z1 saves, so the work offset and the tool reference that probing set are lost. The firmware commands are the Z1's own commands that delete or rename files on its storage (`rm`, `mv`), change or reload the settings it stores or its factory settings (`config-set`, `config-load`, `fset`), start firmware update mode (`dfu`) or play a file outside Run (`play`).

Hovering a rule's name in the settings says what it finds.

## What is measured

The move rules and the tool length rules are checked on the setup's program as it runs: every operation combined, in order, with the setup's tool numbers.

- **Where the stock is.** Heights are measured from the setup's work origin against the stock as the setup's composition places it. Only the part of a move over the stock counts, widened by the radius of the tool making it (the library tool its tool number holds), so a tool whose side reaches the stock's edge counts too. Moves beside the stock, such as travel to a tool change, do not count.
- **Without stock**, the stock is taken to reach down from the program's Z0 over the area the program cuts, and Max Depth Under the Stock is not checked.
- **Cutting moves** are feed moves (`G1`, `G2`, `G3`) that reach below the stock top. The probes' moves (on the Z1, T0 and the 3D probe's T9999) do not cut, and a move straight up (a retract) leaves through what the tool has cut, so none of these count.
- **Plunges** are moves straight down (Z falls with no travel in X or Y) into the stock. A move straight down where the cutting moves before it, in this operation or an earlier one, reach at least as deep at the tool's axis goes into what they cut: it is not a plunge and cuts nothing. How deep a cut reaches follows its tool's end: flat, or rounded by its corner radius. A move that goes down while it travels in X or Y is a ramp or a cut, which Max Cutting Feed covers.
- **Rapid moves** count when they end below the stock top or travel sideways below it; a rapid straight up out of a cut does not, nor does a rapid straight down into what earlier moves cut.
- **Lifts to the clearance.** A move in machine coordinates is not in the program's work coordinates. After one that moves Z alone (`G53 G0 Z…`, which the combined program makes between operations and before it ends), and at the start of the program, the tool is taken to be at the machine's clearance: moves that keep Z travel above the stock, and the first move that sets Z comes down from there.
- **Operations that do not compile** (for example a PCB operation that has not generated its NC) are not in the program; the program rules still read their NC.

Beyond moves straight down, the check does not model material already removed: a move that travels sideways into a pocket an earlier move cleared counts as a move into the stock.

## Results

The results are a card over the 3D view, with its own close, for the selected setup as its program was last made: **Checking…** while it is made, and why when it cannot be. They name the setup and list each problem under its rule's name, errors first: what breaks it and where (the worst value against the limit and how many lines break it, or the lines a program rule found, numbered as in the operation's own NC), and how to fix it. A program rule's fix in an NC file's operation is a button of its own, such as **Replace with M3**, which can be undone; PCB operations show the suggestion only. **Show** selects the operation a problem is about. A setup with nothing to list says "Nothing on this setup breaks a design rule." **Check Again** (the arrow) checks the setup again.

Before Run, **Design Rules** in the run checklist lists the first problems the same way, and **Show in Prepare** opens the results.
