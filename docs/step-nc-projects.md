# OpenSpindle STEP-NC project files

OpenSpindle saves projects as ISO 10303-21 text (`.stpnc`) using a small documentary profile of the AP238:2020 entity model. The file contains a machining project, ordered workplans, original NC source documents, and application properties that preserve the OpenSpindle project for reopening.

This is an archive and round-trip profile. It does **not** convert arbitrary G-code into portable STEP-NC machining features, operations, or toolpaths. No AP238 conformance class or external controller compatibility is claimed. Opening a project restores the workspace; it does not execute the NC programs. The importer supports this OpenSpindle profile, not arbitrary STEP-NC files from other applications.

## Usage

Choose **File › New Project** (⌘N) to start a new project, **File › Save** (⌘S) or **File › Save As…** (⇧⌘S) to save the current workspace, or **File › Open…** (⌘O) to reopen it. Dropping a single project file on the window opens it too, as **Open…** does; a project dropped together with other files is refused.

**File › Import NC Files…** (⇧⌘O) imports NC programs, as dropping NC files on the window does. Programs go to a new setup, set up as the first one describes: the stock, where it sits, the work origin and the fixtures that hold it, as OpenSpindle's markers from [Autodesk Fusion](fusion360.md#stock-and-fixtures) say them, else the stock Makera CAM's markers describe; a program that describes no stock takes the selected setup's ([workspace model](workspace-model.md#stock-and-part)). The first setup of a new project takes the place of its empty setup, keeping what was set up there. Nothing already in the project changes. The new setup is named after the first program's file, without the extension. A program is split into one operation per toolpath. When a program holds what its machine would not run as written ([program rules](design-rules.md#program-rules)), a dialog first asks how to fix it; closing it imports nothing. An import is one undo step. An NC file that carries its setup ([setup definition](setup-definition.md)) comes in as a setup of its own. Setups come from Autodesk Fusion as Fusion sends them ([Autodesk Fusion](fusion360.md#sending-setups)); **File › Connect Autodesk Fusion…** connects it.

OpenSpindle starts with a new project; a project is kept only by saving it. The tool library is the app's own: a saved project carries a copy of it, and opening one keeps yours, adding the tools its setups use that yours lacks (a tool you have stays as you have it). Before replacing a project with unsaved changes, or closing the window with them, choose **Save**, **Don't Save** or **Cancel**. OpenSpindle reads and validates the whole file before replacing the workspace; a file it cannot open leaves the current project as it is. Opening restores the saved workspace without connecting to a machine or running a program.

The project's machine is saved in `profile`, even when the project has no setups; each setup's assembly says the machine model it is set up on and the machine it is for ([workspace model](workspace-model.md#machines-and-fixtures)).

## Two layers and their versions

A project file has two layers, versioned independently:

- The **container** is the ISO 10303-21 file described below: its header, the documentary AP238 graph with each operation's exact NC text, and the application payload stored inside it. Its profile, named in `FILE_DESCRIPTION`, is `OpenSpindle STEP-NC project archive v1`. The container does not interpret the payload. It is implemented in `crates/formats/src/project/step_nc.rs`.
- The **project document** is the application payload: JSON whose `schemaVersion` names the project format, `PROJECT_SCHEMA_VERSION` (`crates/formats/src/project/document.rs`), currently **45**.

`encode_project` and `decode_project` (`crates/formats/src/project/project.rs`) write and read the current format, and no other. A payload of another `schemaVersion` is refused, naming its format number: "This project was saved by a newer version of OpenSpindle" or "…by an earlier version of OpenSpindle, which this version cannot open. Import its programs into a new project."

## Schema identity

The header uses:

```step
FILE_DESCRIPTION(('OpenSpindle STEP-NC project archive v1'),'2;1');
FILE_SCHEMA(('MODEL_BASED_INTEGRATED_MANUFACTURING_SCHEMA'));
```

This is the schema name introduced by AP238 edition 2, published as ISO 10303-238:2020. The first edition used `INTEGRATED_CNC_SCHEMA`. `STEP_MERGED_AP_SCHEMA`, used in STEP Tools' combined reference documentation, is not the interchange schema name for this profile. [STEP Tools edition 2 notes](https://www.steptools.com/docs/stp_aim/notes_ap238e2.html)

The writer emits one `HEADER` section and one `DATA` section, with `FILE_DESCRIPTION`, `FILE_NAME`, and `FILE_SCHEMA` in that order. `FILE_NAME` contains the project name with `.stpnc`, an ISO timestamp, author and organization lists containing an empty string, and `OpenSpindle` as both preprocessor and originating system. `APPLICATION_PROTOCOL_DEFINITION` identifies the lowercase schema name, the integer year `2020`, and status `international standard`.

## Standard entity structure

The project root follows the `MACHINING_PROJECT` → formation → product definition → process association → main workplan structure illustrated in the AP238 annotated examples. Workplan order is expressed with `MACHINING_PROCESS_SEQUENCE_RELATIONSHIP.sequence_position`; entity numbers and physical line order are not ordering mechanisms. [AP238 annotated examples, Annex J](https://stepmfg.github.io/ap238/data/annexJ.htm)

Each setup has a workplan, and each of its operations has a documentary setup-instructions entry in operation order. An operation with NC associates its exact NC text as a source document. An operation without NC when saved, such as a PCB operation whose toolpath is not generated yet, is a pending entry: it associates a recipe document and carries an `openspindle:operation-state` property whose single item is `state` = `pending`; it has no NC source. These instructions represent reviewing the attached source, not a fabricated AP238 machining operation.

Every `MACHINING_WORKPLAN` requires at least one sequence relationship to a `MACHINING_PROCESS_EXECUTABLE`, so an empty workplan is never written. A setup without operations gets one placeholder entry, `Empty setup`, whose operator instruction associates a `<setup ID>/archive` document of type `OpenSpindle project archive`. A project without setups uses a single root instruction, `Empty project`, associating the `openspindle-project/archive` document, with no synthetic setup or NC program: the inherited associated-document set cannot be empty. [Associated-document attribute](https://www.steptools.com/stds/stp_aim/html/t_action_method_with_associated_documents.html)

`setup instructions` is an allowed description for the executable base entity; its instruction relationships refer to `MACHINING_OPERATOR_INSTRUCTION`, which has an associated document set. [Workplan definition](https://www.steptools.com/stds/stp_aim/html/t_machining_workplan.html), [executable definition](https://steptools.com/docs/stp_aim/html/t_machining_process_executable.html), [operator instruction definition](https://www.steptools.com/stds/stp_aim/html/t_machining_operator_instruction.html), [ordered instruction relationship](https://downloads.steptools.com/docs/stp_aim/html/t_machining_operator_instruction_relationship.html)

## Exact source and project payload

The standard `ACTION_PROPERTY` → `ACTION_PROPERTY_REPRESENTATION` → `REPRESENTATION` → `DESCRIPTIVE_REPRESENTATION_ITEM` structure stores application-defined text. Names beginning `openspindle:` belong to this application profile; they are not standardized machining properties. The representation uses `REPRESENTATION_CONTEXT('','units not necessary')` because its items contain descriptive text, not geometry. `DESCRIPTIVE_REPRESENTATION_ITEM` supplies a name and text description. [Descriptive representation item](https://www.steptools.com/stds/stp_aim/html/t_descriptive_representation_item.html), [representation definition](https://www.steptools.com/stds/stp_aim/html/t_representation.html)

The main workplan has an action property named `openspindle:project`. Its representation contains:

| Item name                          | Description                                             |
| ---------------------------------- | ------------------------------------------------------- |
| `openspindle:project:manifest`     | JSON with `encoding`, `bytes`, `checksum`, and `chunks` |
| `openspindle:project:chunk:000000` | First base64 text chunk                                 |
| `openspindle:project:chunk:000001` | Second base64 text chunk, if needed                     |

`encoding` is `base64-json`. The project document JSON is encoded as UTF-8 and then base64. Base64 text is divided into chunks of at most 65,536 characters. `bytes` is the decoded UTF-8 byte length, `chunks` is the number of chunks, and `checksum` is the Adler-32 checksum of those UTF-8 bytes expressed as eight lowercase hexadecimal digits. Adler-32 detects accidental corruption; it is not a signature or proof that a file is trusted. The writer places the manifest first and the chunks after it in numeric suffix order. Although `REPRESENTATION.items` is an unordered SET in EXPRESS, this deliberately narrow importer requires that canonical aggregate order as well as the suffixes. The same base64-JSON encoding (`crates/formats/src/base64_json.rs`) carries a setup in NC files ([setup definition](setup-definition.md)).

Each operation's setup-instructions leaf with NC also has an `openspindle:source` action property. Its representation contains one descriptive item named `nc-source`, whose description contains the operation's exact NC text using Part 21 string escaping: line endings, tabs, quotes, backslashes, and every Unicode character round-trip byte for byte. The associated `DOCUMENT` has the ID `<setup ID>/<operation ID>/source` (`<setup ID>/<operation ID>/recipe` for a pending operation) and the operation name; its description is explanatory metadata, not an alternate content field. For an NC file the attached text is the NC the operation contributes, which opening works out again from the payload and requires to be identical. An operation whose NC is generated or derived (a probing operation, whose method writes its NC whenever the setup compiles; a PCB operation; NC with suppressed paths) attaches the NC it had when saved, and opening takes it as the file has it.

Both project and source representations use the same name as their owning action property (`openspindle:project` or `openspindle:source`). The project product ID is `openspindle-project`, its formation ID is `1`, and its main workplan name is the saved project name. Each setup workplan is named `Setup N: <setup name>`, or `Setup N` for a setup without a name, which opening checks. These identifiers are part of the OpenSpindle profile, rather than additional AP238 requirements.

Setups and their assemblies, tool tables and library records, fixtures, work origins, operation sources and PCB recipes, and other saved application state remain application data in this profile. They are not advertised as reconstructed AP238 workpiece geometry or fully defined machining resources.

## Project document

The payload is a JSON object, the `ProjectDocument` of `crates/formats/src/project/document.rs`, with its fields in this order. Its setups have exactly the types of the workspace's (`Setup`), and a field the document itself does not name is refused.

| Field                | Content                                                                                                                                                                                                                                                                                       |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `schemaVersion`      | `45`                                                                                                                                                                                                                                                                                          |
| `name`               | Project name: 1–200 characters without control characters, read trimmed                                                                                                                                                                                                                       |
| `profile`            | The project's machine (`deviceId`), or none                                                                                                                                                                                                                                                   |
| `setups`             | The setups, in order, each as the workspace holds it ([workspace model](workspace-model.md#setups)): its name, its `assembly` (its machine's occurrence, the occurrences placed on it with their relations and flags, its roles `wcs`, `stock` and `part`, and the machine it is set up for), its assists, its tool table, its operations with their sources and NC, its groups of program sections and its notices |
| `selectedSetupId`    | The selected setup, or `null`                                                                                                                                                                                                                                                                 |
| `tools`              | The tool library, each tool a version 5 record                                                                                                                                                                                                                                                |
| `defaultToolId`      | The library's default tool, or `null`                                                                                                                                                                                                                                                         |
| `heightMaps`         | Stored height maps, keyed by the machine that measured them                                                                                                                                                                                                                                   |
| `ruleSettings`       | How the project reports its rules, and their limits ([design-rules.md](design-rules.md)), by rule id: `{ severity, limit }`, with `severity` `error`, `warning` or `ignore` and a limit only for a rule with one, within its range. It holds at most 200 rules, only those set differently from their defaults; a setting for a rule this version does not know, or one a project cannot set, is refused |
| `savedPositions`     | The machine positions the project keeps under a name, at most 200; absent for none                                                                                                                                                                                                            |
| `usedModels`         | The models its setups' occurrences are of besides the machine definitions' own: stocks, parts, fixtures from the Models library and the user's copies of machine models, the meshes they draw named as the project's own (below); absent for none                                                       |
| `models`             | Every mesh those models draw, each once (below)                                                                                                                                                                                                                                               |
| `visibility`         | What the project's 3D views show of each kind of thing: `part`, `stock`, `fixtures`, `toolpaths`, `bed` and `grid`, each `show`, `semi` (see-through) or `hide`, or `null` to leave it to the app                                                                                                            |
| `hidden`             | The nodes and operations its 3D views hide by their own eyes; absent for none                                                                                                                                                                                                                |

Setup, tool, saved position and model IDs are unique; the selected setup and the default tool must exist; each height map is filed under its own machine. A setup's tool-table entry may name a tool that is no longer in the library; as in the workspace, the entry is kept and blocks Run until a tool is assigned. A tool's 3D model, when it is a chosen GLB rather than a bundled path, must be one self-contained GLB.

Frames are stored exactly, as the domain holds them (`crates/domain/src/models/composition/frame_file.rs`): an `offset` in millimetres and, for a frame that turns, its `axes` (its X, Y and Z unit vectors), not angles. A frame must only turn and move. A relation's offset that is the identity is left out.

An operation's source is an NC file (`file`), a PCB source and recipe (`pcb`) or a probing operation (`probing`). A file keeps its NC, whether its closing park runs (`park`), where it came from when it can be updated from Autodesk Fusion (`origin`) and the markers it came with outside its NC (`markers`). An operation can be suppressed (`suppressed`), and a PCB operation can suppress paths of its toolpath by their middles (`suppressedParts`, [workspace model](workspace-model.md#operations)). A PCB source keeps its original file (with `link`, the path and modification time of the file on disk it came from), role, settings, selected tool and preset, last generated settings and any generation error in `data`; `nc: null` means its toolpath still needs generating and is distinct from empty NC (`""`). A probing source keeps its task, the T number of its probe and its parameters, which name its strategy where the task has several ([workspace model](workspace-model.md#operations)); the method the setup's machine performs its strategy with writes its NC from them when compiling.

The writer validates the document before encoding it (`encode_project`), so a project that saves also opens. The reader validates it again and refuses a payload the schema cannot read, with the schema's reasons. The STEP-NC graph must then document the document as read, so a project, setup or operation name the schema reads trimmed, such as one with surrounding spaces, fails the graph check.

### Models

A setup's occurrences are of the machine definitions' own models, which every copy of OpenSpindle has, or of models the project keeps (`usedModels`). Each of those draws meshes of the project's own, by id; `models` holds one entry per mesh they draw, in first-use order:

| Field   | Content                                                                                                         |
| ------- | --------------------------------------------------------------------------------------------------------------- |
| `asset` | The model's record (its id, name, mesh size and triangles, bounding box and when it was added, with its appearance, collision boxes and exact geometry where it has them), without the uploaded file |
| `mesh`  | The display mesh: the binary glTF, base64, at most 32 MiB                                                       |

Every entry must be drawn by a model in use, every mesh a model in use draws must be among them, and a project holds at most 64 of each. Saving takes each mesh from the project, else from the [Models library](models.md); a mesh in neither is left out, and the save says which model's it was, which the saved project draws as a box. Opening keys each mesh by its SHA-256 whatever id the file gives it, and the models drawing it follow. Once a project is open, the models it keeps that the Models library also holds follow the library's ([workspace model](workspace-model.md#undo-and-redo)).

## Representation limits

An arbitrary NC file may contain interpolation, probing cycles, machine-specific commands, macros, and state that OpenSpindle cannot reconstruct completely. It must not be stored as a purported `NC_LEGACY_FUNCTION` or an `extended function` machining command. AP238's `Extended_NC_function` excludes interpolated axis motion; attaching the original source as a document avoids that incorrect meaning. [AP238 extended NC function definition, clause 4.3.152](https://stepmfg.github.io/ap238/data/clause4.htm)

The application payload is required to reopen an OpenSpindle project. A different STEP implementation can inspect the documentary graph and strings but is not expected to restore OpenSpindle-specific state or run the attached NC source. A renamed JSON file is not accepted as a STEP-NC project, and a valid external AP238 machining file without this profile is not an OpenSpindle project.

The importer reconstructs the expected documentary graph from the validated payload and compares it with the parsed entities. This detects a changed source document, extra executable entity, missing link, or mismatch between the visible structure and the archived state. It permits comments, ordinary token whitespace, a leading UTF-8 BOM, and reordered DATA entity records. It intentionally rejects entity renumbering, changed graph labels or links, reordered representation item aggregates, unsupported entity forms, and extra sections. A general-purpose STEP editor may make a semantically equivalent change that this importer rejects; that is a profile limitation, not proof that the edited file violates AP238.

## File and data limits

The Open dialog accepts `.stpnc`, `.step`, `.stp`, and `.p21`. Content must still match this profile.

The limits are defined once, in `PROJECT_LIMITS` (`crates/formats/src/project/step_nc.rs`); the document's checks and the container use the same values when saving and when opening, so a project that saves also opens.

| Limit                                | Maximum                     |
| ------------------------------------ | --------------------------- |
| Complete STEP-NC file                | 100 MiB (104,857,600 bytes) |
| Decoded project JSON                 | 100 MiB                     |
| Setups                               | 100                         |
| Operations per setup                 | 100                         |
| NC text of one operation             | 10 MiB (UTF-8)              |
| Tool library entries                 | 10,000                      |
| Models kept, and meshes              | 64 each                     |
| Stored height maps                   | 100                         |
| DATA entity records                  | 101,816                     |
| Entries in one parsed STEP aggregate | 1,601                       |
| STEP aggregate nesting               | Parser depth limit 12       |

The entity record and aggregate limits follow from the others: they are the documentary graph and the payload item list of the largest project within them. Setups also bound their own tables: at most 128 occurrences, 100 tool-table entries, 500 groups and 100 notices.

The full-file limit applies after base64 expansion, Part 21 escaping, and the exact-source representations. Each operation's NC is stored twice (in the payload and as its source document), so a project below the decoded JSON limit may still be too large to save. Limits are checked before a project replaces the workspace.

## Validation scope and references

The entity signatures and relevant local constraints were reviewed against STEP Tools' published schema reference and the AP238 project/workplan examples; the exporter and importer additionally enforce the OpenSpindle profile and payload integrity. This is not full EXPRESS validation, a Protocol Implementation Conformance Statement, or certification of any AP238 conformance class.

The [AP238 edition 2 overview](https://www.ap238.org/ap238e2/) identifies the published 2020 edition. The live [STEP Manufacturing repository](https://github.com/stepmfg/ap238) documents a 2026 edition 4 draft; its links above are cross-references for the longstanding structures, not a claim that the draft is the published 2020 standard.
