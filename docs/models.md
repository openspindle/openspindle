# Models

The Models library holds the models setups are made of: machines and fixtures. Each model is a tree of models, each with its own frame, mesh, joint and named points. A setup uses them as occurrences in its assembly ([workspace model](workspace-model.md#setups)).

## The library

Home's **Models** section and **Library › Models…** list the library, each model as a tile with its picture, its name, its category and its size ("Fixture · 120 × 80 × 25 mm"; a machine shows no size). **Filter** shows **All**, **Machines** or **Fixtures**. Choosing a model opens its page ([below](#a-models-page)).

The library lists the user's own models by name, then the models that come with the app: each machine definition's machine and the accessories made for it ([below](#machines-and-their-definitions)). Those are read from the app as it is, never copied into the library, and are read-only: their panels show their fields refused with "Read-only. Copy to My Models to edit it." **Copy to My Models** keeps a copy of one as the user's own, named as a copy ("Makera Z1 3 Axis (copy)", then "(copy 2)") with the id `<id>-own`, and opens it; a copy of a machine names the machine definition it is the machine of. Copying changes no setup: the user chooses the copy in a setup's **Machine**, and renames it to the name Autodesk Fusion gives its machine when imports should find it by name. **Delete** on one of the user's own asks first ("Delete <name>?") and removes it with the meshes only it draws; projects that use it keep their copies.

A model's categories say what it is for: **Machine**, **Fixture**, both or neither (`Category`, `crates/domain/src/models/composition/category.rs`). They are tags only: they group models in the library and in the lists that offer them, and nothing is placed, drawn or matched by them. The setup panel's **Machine** offers the Machine models, and **Add Fixture…** opens the library on its Fixtures. Stock and the part belong to a project, not to the library. **Categories** on a model's panel sets them.

## Adding models

**Add Models…** asks for STEP files (`.step`, `.stp`) and adds them one after another, showing "Adding <file>…". A file that cannot be added is listed with its reason ("2 files could not be added"), and the others go on. A STEP file is at most 64 MB.

A STEP file (AP203, AP214 or AP242) is read once, on a worker thread, with OpenCASCADE's XCAF reader (`crates/cad`): its assembly tree, and each part as its exact geometry (faces, edges and vertices) and a mesh whose vertices name the face they are of, coloured as the file paints its faces. Triangles stray at most 0.05 mm from their face (`MESH_DEFLECTION`), and neighbouring triangles of a curved face turn at most 0.5 rad from each other (`MESH_ANGLE`). The model is in millimetres, in the file's own axes, so a part drawn Y up in its file stands on its edge; a file in other units is converted. A file with no surface to show is refused.

- A file of one part becomes a model of its one mesh, and the file is kept as its source.
- A file of several parts becomes a model made of models: one for each occurrence of the file's assembly tree, mounted where the file has it, each part's mesh stored once. An occurrence without a name is named "Part" and its number, and a part without a surface draws nothing.

A display mesh (binary glTF) is at most 32 MB and 1,000,000 triangles, within 10 metres of its origin; a more detailed model is refused with a request to simplify it. Its box is measured from its mesh and rounded to the micrometre (`crates/formats/src/models/glb.rs`).

A GLB comes only from Autodesk Fusion: **Send Fixture to OpenSpindle** in the add-in sends a design, each part's mesh a self-contained glTF 2.0 GLB that is kept as its own source. With it the add-in sends the design as Fusion exports it to STEP, where every part and body of it is shown: each part then takes its exact geometry (its faces, edges and vertices) and its mesh from that STEP, read as an added STEP file is, its colours as the STEP paints its faces; its points and joints stay Fusion's (`step_bodies`, `crates/adapters/src/host/fusion.rs`). The STEP's tree is Fusion's: below a part, each of its parts is the one of its name and frame, and its own bodies are the rest, as many as Fusion meshed. Where Fusion sends no STEP, where it does not read, where the trees differ, or for a part with decals, the part keeps Fusion's mesh, without faces, and the log says why. The design becomes a model in the Fixture category, in place of the user's Fixture model of the same name, whatever its case and spacing (`model_key`, `crates/domain/src/models/naming.rs`), which keeps its id, its categories, its materials and its appearance ([Autodesk Fusion](fusion360.md)).

## Storage and identity

The library is kept in the app's data folder, in `models/` (`ModelStore`, `crates/host/src/models.rs`, behind the models port in `crates/adapters/src/host/models.rs`):

- Each mesh is one folder, `models/<id>/`, its id the SHA-256 of its GLB's bytes, with `mesh.glb`, `source.step` for a STEP upload of one part, and `record.json`, written last so an interrupted add leaves no entry. A GLB sent from Autodesk Fusion is its own source and is kept once.
- Each model is one file in `models/records/`, named by the SHA-256 of its id and holding `{"model": …}`.

A model of one uploaded part has its mesh's id. Any other model (a STEP assembly, a design sent from Autodesk Fusion) gets a new random id.

The store verifies every mesh it adds, whoever prepared it: the id is the digest of the mesh, the mesh is a valid, self-contained GLB with the triangles its record states, and the source file has the size and digest its record states. It takes the mesh's appearance colour and its bodies' boxes from the mesh itself. A mesh it already holds is kept as stored. A stored entry that can no longer be read is never overwritten: adding a mesh of its id is refused with the reason. The library holds at most 500 models and 500 meshes. A model record that cannot be read, does not hold together, is not named by its file or is one of a machine definition's is left out and logged. Changes to the store run one at a time.

## A model

A model (`Model`, `crates/domain/src/models/composition/model.rs`) is its id, its name, its categories, its root node, its own materials, its appearance and its physical material. A node (`Node`, `node.rs`) is a model or one of the models it is made of: its name, what it draws (a mesh bundled with the app, one of the Models library or of the project, or a plain box), its appearance, where it is mounted in its parent, its joint, its named points and its children, each a node of its own. A model has at most 256 nodes, at most 16 deep; a name is at most 256 characters, and a node has at most 264 points.

A node's joint (`JointMotion`, `joint.rs`) is how it moves in its parent: **Rigid**, **Slider** along an axis (mm) or **Revolute** about an axis through its frame's origin (degrees), each between a minimum and a maximum; at 0 the node is where its model mounts it.

A point (`Point`, `point.rs`) is named and kept in its node's frame (mm), with a direction where it has one (an axis, a face's outward normal) and the Feature of Size it is the centre of: **Internal** for a hole or a slot, **External** for a pin. That is what a model drawn by a mesh alone says of its holes and pins; an exact body has them as its cylinders, whose faces say the same.

Every change to a model of the library is one `ModelEdit` (`model_edit.rs`), kept in the library at once and one step of Undo; names typed one after another are one step.

## A model's page

A model's page shows its tree at the left, its panel under the tree and its 3D view beside them (`crates/present/src/presenter/design.rs`, `crates/ui/src/pages/design`). **Search models and points** filters the tree.

The tree (`model_tree.rs`) is the model's row, and under it its **Points** group, then the models it is made of, each the same. A **Points** group lists the model's **Origin**, where it is mounted in its parent (the model itself at 0, 0, 0), and its named points with their positions. Each row is the same model icon, whatever the model's category. Row actions show on hover and repeat in the right-click menu:

- **Add Point** at the end of a **Points** group adds a point at the model's Origin, named Point and its number.
- **Remove** on a point's row removes the point, and on the row of a model below the root removes that model with everything below it.
- The model's own row has **Delete**, or for a model that comes with the app **Copy to My Models**.

A click on a row or in the 3D view selects it ([selecting in the 3D view](#selecting-in-the-3d-view)). A face, edge or vertex shows a read-only panel of what it is (**Plane**, **Cylinder**, **Cone**, **Sphere**, **Torus**, **Line**, **Circle**, **Arc**, **Vertex**) and its values, such as **Diameter**, **Feature of Size**, **Location**, **Direction**, **Normal** and **Area**.

The model panel (`ModelPanelVm`, `crates/present/src/presenter/model_panel.rs`) is the one panel of every model, on its page or in a setup:

- **Name**.
- **Categories**: **Machine** and **Fixture**, for the model itself, on its page.
- **Appearance** ([below](#appearance-and-physical-material)).
- **Size**: X, Y and Z, for a model that draws a plain box.
- **Joint**, for a model below the root: **Motion** (**Rigid**, **Slider** or **Revolute**), **Offset** and **Angle** (where it is mounted in its parent, mm and degrees), and for a Slider or a Revolute its **Axis** (**+X** to **−Z** of its own axes) and its **Minimum** and **Maximum**. A new Slider runs along +X from 0 to 100 mm, a new Revolute about +Z from −180° to 180°.

**Move (M)**, at the top of the view, drags the selected model in X and Y and sets its joint's **Offset** where it is dropped; X, Y or Z keep the move to that axis, and Esc ends it. The model itself has no joint to move.

The point panel (`PointPanelVm`, `point_panel.rs`) is the one panel of every point: its **Name**, its **Feature of Size** (**Internal** or **External**), its **Direction** (**+X** to **−Z** of its model's axes), its **Position** (X, Y and Z, mm, in its model's frame), and **Pick**, which puts the point where a click meets the model.


## Selecting in the 3D view

Every 3D view selects one way (`SelectionVm`, `crates/present/src/vm/selection.rs`; `crates/ui/src/viewport/select.rs`), whatever a click is for: what may be selected and what selecting does are all that differ.

- **Plainly**, a click selects what is under it as the view's **Selection Filters** allow: **Models**, **Faces**, **Edges** and **Vertices**, and in the project's view **Toolpaths** and **Diagnostics** too. A vertex near the pointer comes before its edge, an edge before its face, a face before its model; a kind that is off passes the click on, and with **Models** off a click that reaches no face, edge or vertex selects nothing. A face, an edge or a vertex is one of the model's body: its exact geometry (a STEP file's), as its mesh names it; a model whose mesh names none (most of those that come with the app, stock drawn as its box) has its box as its body, whose faces, edges and vertices are taken where the pointer meets them. The bed is never selected whole. In the project's view, selecting a face, an edge or a vertex selects its model in the tree too (`PrepareCmd::SelectEntity`); in a model's view it shows its panel.
- What is under the pointer is stroked in the hover's colour (a face filled lightly where it faces the eye, an edge's line, a vertex's dot), and what is selected in the selection's colour. The view's bottom right says what is selected and its measures: a face's **Area** (and a cylinder's or a sphere's **Diameter**), an edge's **Length** (and a circle's **Diameter**), a vertex's X, Y and Z (in the setup's table coordinates, or the model's frame).
- **For a point** (a probing's or a height map's start, a touch-off point, Go to Point, a model's point placed), pointing at a face, an edge or a model shows its points (`Geometry::points_of`): a face's vertices, the middles of its lines, the centres of its circles and of a plane's area; an edge's ends, a line's middle and a circle's centre; a model without its own faces its box's corners, edge middles, face centres and centre (`box_points`). The one nearest the pointer is ringed and named with where it is, and a click takes it; holding ⌘ keeps the points of what was under the pointer while it moves to one. Targets the purpose offers (a strategy's corners, holes and centres) are marked too and taken the same way. A click off a point takes nothing.
- **For what a purpose offers** (the edges an outline traces, what a probing's datum is, the points a model's joint goes on, the paths to suppress), a click takes the nearest of those.

A purpose shows its card at the bottom of the view, saying what a click takes; Escape ends it.

## Appearance and Physical Material

**Appearance** is how a model is drawn: a material of the model's own (**This Model**) or of the Materials library (**Materials Library**), each with its swatch. A model with none is drawn in its meshes' own colours. A model below the root is drawn in its own appearance, else in its nearest parent's, else in the model's. **Clear Material** takes the appearance off.

**Materials…** at the select's foot opens the Material editor (`crates/present/src/presenter/materials.rs`): the model's materials and the library's, each with **Add Material**, **Copy to Model** or **Copy to Library**, and **Remove**. Removing a library material asks first, and models drawn in it are drawn in their own colours. A material has a **Name**, **Colour**, **Metallic**, **Roughness**, **Opacity**, **Clearcoat**, **Clearcoat Roughness** and **Emission**. The Materials library is kept on this computer (`storage/materials.json` in the data folder) and starts with the metals, woods and plastics of a machine shop (`starter_materials`, `crates/domain/src/materials/library.rs`).

**Physical Material** is what a model is made of, apart from how it is drawn, as a CAM program names it ("Aluminum 6061", "PCB"). The stock's panel in a setup sets it, the stock being a model of the project. A stock whose physical material is a PCB blank's has its top drawn as copper over the laminate (`crates/adapters/src/outline_nodes.rs`).

## Machines and their definitions

A machine is a model in the Machine category whose root frame is the machine's coordinates (MCS). A setup's machine occurrence has no relation: its Origin is the machine's zero, and everything else in the assembly is placed relative to it. The setup panel's **Machine** offers the library's Machine models.

A machine definition (`MachineDefinition`, `crates/domain/src/machines/definition.rs`) is what a kind of machine is and comes with: its id, which never changes, its name and the machine models it is for, as machines announce them, its picture, its machine model, its accessories (the models made for it), the jaws of those that clamp, where a new setup's stock goes, which nodes of its machine are the table (whose frame setups read positions in, and whose points are the anchors) and the bed, its tool setter's top, where a manual tool change waits, Autodesk Fusion's table point, its work envelope, its tool numbers, its probing, its firmware, its camera, the simulator the app brings for it, its jog steps and speeds, its clearance retract, its CAM's markers, its G-code glossary, its alarms, its work offset NC, which table points are its anchors, and its program and diagnosis rules. Generic code holds no machine's numbers; it asks the definition. `MACHINE_DEFINITIONS` (`crates/domain/src/machines/catalog.rs`) lists the definitions the app knows: the Makera Z1's.

A setup's definition is its machine model's: the definition's own machine, or a copy that names it (`Model::definition`). Where something needs the definition of a setup on a machine no definition has, it is refused: "OpenSpindle doesn't know the setup's machine."

A setup's machine model is found by name, as a fixture is: an import from Autodesk Fusion takes the Machine model named as Fusion's machine, the user's own first, else the machine definition's ([Autodesk Fusion](fusion360.md)). Connecting a machine makes no model and moves no setup to another. Each read of its anchors updates the Anchor points of the user's own machine model its setups are on; the definition's own model, which comes with the app, stays as it is, and the Machine page's **Anchors** card offers **Copy to My Models** for it ([stored anchors](stored-anchors.md)).

### The Makera Z1

The Makera Z1's definition (`MAKERA_Z1`, `crates/domain/src/machines/makera_z1/definition.rs`) has the id `makera-z1` and is for the Z1 and the Z1 Pro. Its machine model, **Makera Z1 3 Axis** (`machine.rs`, `bed.rs`), is drawn in machined aluminium:

- **Table**, at Makera's factory Anchor 1 (machine X −192.4, Y −194.3), its top at machine Z 0, with the points **Anchor 1** (its Origin), **Anchor 2** and **Tool Change**. Under it:
  - **Z1 Bed**, the aluminium bed (206 × 206 mm, 10.2 mm thick, its top at the table's Z 0), its Anchor 1, 15 mm in from its front-left corner along X and Y, at the table's Origin. Its points are its top's corners and centre, **Table Origin** (Autodesk Fusion's table point O), and its 17 dowel holes and 46 M5 holes (Internal, facing up), each named by where it is on the table, such as "Dowel Hole X… Y…".
  - **Tool Setter**, at X 181, Y 181, its **Top** 16 mm above the table.
  - **Camera**, which slides along the table's Y through the work envelope as the gantry does, with its **Lens** and its **Target**.
  - **Work Envelope**, 200 × 200 × 100 mm from X −12, Y −12, with its **Front Left Bottom** and **Back Right Top**.

A new setup's stock rests by its bottom on the bed's top centre (Coplanar on the Primary datum), moved to the middle of the work envelope.

Its accessories (`crates/domain/src/machines/makera_z1/models/`), in the order the library lists them, are all in the Fixture category, their meshes bundled in `assets/models/`:

- **L-Bracket Thick** and **L-Bracket Thin** (`l_bracket.rs`), machined aluminium: arms 100 mm long and 15 mm wide, 15 or 5 mm tall, the frame at the outer corner. Their points are **Inner Corner** (X 15, Y 15), where the stock goes, **Outer Corner**, and two dowel holes and three screw holes on the underside (Internal, facing down). Each is solid in its two arms.
- **Top Clamp** (`top_clamp.rs`), machined aluminium: a 65 × 20 × 5 mm plate, its frame at its slot's centre on its underside. Its points are **Slot Center** (Internal), its two slot ends and the inner edges of its 1 mm and 3.5 mm steps, where the stock's top edge goes. It is solid in eight boxes.
- **Dowel Pin** (`dowel_pin.rs`), steel: 4 × 11 mm, 7 mm below the surface it stands in and 4 mm proud of it. Its one point is its **Center** there (External, facing −Z).
- **Makera Z1 Low Profile Vise** (`low_profile_vise.rs`), machined aluminium: the Autodesk Fusion design of it as **Send Fixture to OpenSpindle** sent it, made into `low_profile_vise_design.rs` by `cargo xtask kit-model`, with its parts' exact geometry from Fusion's STEP of it beside it (`low_profile_vise_design.json`): its faces, edges and vertices select as an added STEP file's do. It is made of **Plate**, **Fixed Jaw** and **Sliding Jaw**, each jaw with its **Jaw Grip**. The sliding jaw slides along +X from 0 to 152 mm (a Slider), closed on the fixed jaw's face at 0: `low_profile_vise.rs` gives it that slide in place of Fusion's and mounts it at 0, as far back from where the design has it as its face is from the fixed jaw's. Its points are its two locating pins (`mount-1`, `mount-2`; External, facing −Z), its **Underside**, its `floor` between the jaws (facing up), `attachment` on the plate's underside and its jaws' faces (`fixed-jaw` facing +X, `sliding-jaw` facing −X), on their grips' fronts. The definition names the sliding jaw as a jaw, which a setup can close on the stock.
- **MDF Bed** (`mdf_board.rs`): a 206 × 206 × 6 mm board of black MDF, centred on its Origin with its underside at Z 0. Its points are its top's corners and centre, its 36 M5 holes and 17 dowel holes on its top, over the bed's (Internal, facing up), and its **Underside**.

## On a setup

A setup uses a model as an occurrence: a use of it in the setup's assembly, with a name of its own, placed by a Joint to another occurrence's point or by Constraints, holding its model's jointed models at a value or in contact, and Grounded or Suppressed ([workspace model](workspace-model.md#setups)). **Add Fixture…** on the setup tree's **Models** group opens the library, titled **Add Model**, on its Fixtures; **Add** on a model adds an occurrence of it jointed to the table's Origin. An occurrence's row has the same model panel, its occurrence's fields beside its model's, and its model's fields edit the model in the library, which every setup that uses it follows.

## Projects and exported NC

- A saved project carries the models its setups use besides the machine definitions', at most 64, and every mesh they draw, at most 64: each mesh's record and GLB, without the uploaded file ([step-nc-projects.md](step-nc-projects.md#models)). In the file, a mesh of the Models library is named as the project's own, so the file never depends on the library. While a project is open, its copy of a library model follows the library's model of that id.
- An NC file that carries a setup ([setup definition](setup-definition.md)) carries the models its occurrences use besides the machine definitions', and refers to their meshes by id only.
