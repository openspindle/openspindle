# Autodesk Fusion bridge

The OpenSpindle Bridge is a Python add-in installed in Autodesk Fusion. It sends a
document's setups to OpenSpindle: with **Send to OpenSpindle** in Fusion, or when you
click the document's tile on OpenSpindle's Home. Each setup is posted with the Makera
Z1 post through a temporary NC program and goes with its stock, work origin,
fixtures and model; the document needs no NC programs of its own. Fusion keeps
responsibility for CAM generation and the post processor; OpenSpindle imports the
resulting G-code into the workspace.

## Install

In OpenSpindle, choose **File → Connect Autodesk Fusion…** (or Home's **Connect
Autodesk Fusion**) and click **Install** on the **OpenSpindle Add-In** row. OpenSpindle copies the add-in that
comes with it into Fusion's add-ins folder as `OpenSpindleBridge`:
`~/Library/Application Support/Autodesk/Autodesk Fusion 360/API/AddIns` on macOS,
`%APPDATA%\Autodesk\Autodesk Fusion 360\API\AddIns` on Windows. Then restart
Fusion: the manifest's **Run on Startup** starts the bridge with it. The row says
**Installed** while the copy there matches OpenSpindle's file for file, and offers
**Update** when it differs (after OpenSpindle was updated), which replaces it
whole; a copy that fails leaves the old one in place.

To install it by hand instead:

1. Find the **OpenSpindleBridge** folder that comes with OpenSpindle. On macOS,
   in Finder, open **Applications**, right-click **OpenSpindle.app**, choose
   **Show Package Contents** and open **Contents → Resources → fusion360**. On
   Windows, it is in `%LOCALAPPDATA%\OpenSpindle\fusion360`.
   In Fusion, open **Utilities → Scripts and Add-Ins**, choose **+ → Script or
   add-in from device**, and select that folder. In older Fusion versions, use
   the **Add-Ins** tab and its **+** button.
2. Find **OpenSpindleBridge** and click **Run**. Keep **Run on Startup** on (the
   manifest's default) so the bridge starts with Fusion; for an add-in added
   before, turn it on there.

Use one of the two: an add-in added from OpenSpindle's own folder and a copy in
Fusion's add-ins folder are the same add-in twice.

Fusion supplies Python and the Autodesk API. No separate Python installation or
third-party packages are required. Use a current Fusion release on Windows or macOS.

## Connect and import

1. Keep the OpenSpindle app open, then choose **OpenSpindle → Connect to
   OpenSpindle** in Fusion. Fusion displays a six-digit connection code.
2. OpenSpindle opens **Autodesk Fusion wants to connect**. Enter the six-digit code
   and click **Connect**; the dialog closes once Fusion is connected.
3. In Fusion's **Manufacture** workspace, generate the toolpaths. Choose **Send to
   OpenSpindle** on the CAM browser's setups (or a setup's right-click menu): the
   selected setups, or with none selected every setup of the document with
   toolpaths. Or click the document's tile under **Autodesk Fusion Documents** on
   OpenSpindle's Home, which asks the bridge to send every setup of it with
   toolpaths in the same way, opening the document in Fusion first when it is not
   open. OpenSpindle asks whether to import the setups into a new project or update
   the project the document links.

Connecting once is enough: OpenSpindle and the bridge both keep the connection
across their restarts, until **Disconnect** on OpenSpindle's Home.

The code can be used once and expires after two minutes. If it expires or five
incorrect codes are entered, choose **Connect to OpenSpindle** again in Fusion.
Each click replaces any previous connection request. The Fusion code dialog
closes by itself once OpenSpindle connects.

A send posts each setup in turn: one NC program of the whole setup, or one per
operation for a setup that changes tools (Fusion for Personal Use posts no tool
change), with the post settings and cascading post of the document's own Z1 NC
program when it has one, **Split file** set to **No splitting**, and returns the NC
directly to OpenSpindle, then meshes the setup's model for OpenSpindle to show on
the setup. A document without a setup with toolpaths is refused: "This document has
no setup with toolpaths to send to OpenSpindle." After changing toolpaths, generate
them in Fusion and choose **Update from Autodesk Fusion** on the operation or setup
in OpenSpindle, which has the bridge send that setup again. Nothing updates
automatically. Importing does not run a machine program.

The NC output must be UTF-8 or ASCII text with an `.nc`, `.cnc`, `.gcode`, `.tap`,
or `.ngc` extension, at most 10 MiB. When a post writes several files (apart from
the post log), the bridge takes the one named after the NC program if it holds the
whole program; posts with separate subprogram files are rejected. A send holds at
most 64 NC programs. While Fusion is closed or the add-in stopped, OpenSpindle
cannot list documents or take sends; it stays connected for when the add-in runs
again. Imported setups remain usable.

OpenSpindle reads a program's stock, work offset and fixtures only from the markers of
its own cascading post, `post/OpenSpindle.cps`. The add-in installs it in Fusion's local post
library (**Posts**, in the "Fusion 360 CAM" folder) when it starts; a send chooses it as
the cascading post of the NC program it makes where the document's Z1 NC program chooses
none. It writes no NC, but a sidecar,
`<Fusion 360 CAM>/OpenSpindle/<document>/<program>.openspindle`, holding the `TREE_FIXTURE`,
`TREE_NODE` and `TREE_JOINT` markers of the setup's fixtures (with the stock and work origin
markers) in the WCS, which OpenSpindle reads as if it ended the NC
([docs/fusion360.md](../../docs/fusion360.md#stock-and-fixtures)). A fixture is a
Fixture-category model of the Models library, found by its name with Fusion's version
(" v8"), occurrence number (":1") and copy number (" (1)") taken off, and placed at Fusion's
frame. Before posting, the add-in writes what Fusion gives a post of none of this, the setup's
fixtures with their occurrences and joints, its **Part Position** distances and what its
parameters say of its stock and WCS, in millimetres, where the post reads it, and turns the
cascading post on for that post when it is chosen but off. The add-in still writes
`openspindle-setup.json` into the temporary folder, for Makera's Z1 post; other posts ignore
it.

The setup's model (its **Model** bodies) is meshed at Fusion's normal quality
and moved into the setup's WCS (Fusion gives the WCS origin in millimetres and
the design's geometry in centimetres): at most 30 MiB of mesh. A body that
cannot be meshed is logged and left out. The WCS goes along, its origin as
Fusion gives it and its axes as unit vectors, so that OpenSpindle shows one
part on every setup of the design, each moved into its own WCS.

Finish any active Fusion edit or command before sending. To post a setup of another
open document, the add-in temporarily activates that document and restores the
previous one afterward. It never cancels an unrelated command to start a post.

The bridge rejects toolpath errors, out-of-date toolpaths, and duplicate tool
numbers during posting instead of silently omitting affected operations. The
temporary NC program is removed after posting. Fusion may mark the document as
modified because the API makes and removes it.

## Connection details

The add-in listens only on `127.0.0.1:38764`. While a connection request is pending,
it announces that request to OpenSpindle on `127.0.0.1:38765` once per second. The
announcement contains only a request ID and expiry time. It never contains the
code, a token, or program contents, and it is never sent onto the local network.

After checking the one-time code, the bridge gives that OpenSpindle a bearer
token of its own. That token authorizes listing the active project's designs, asking
for a design's setups to be sent, and reading the sends. Both keep it across restarts:
OpenSpindle encrypted with the system's key store, the bridge only as a SHA-256
hash, in `pairings.json` in **OpenSpindle Bridge** under the user's application
data (`~/Library/Application Support` on macOS, `%APPDATA%` on Windows), readable
by the user only. The bridge keeps the four newest tokens; a fifth pairing forgets
the oldest. Existing connections keep working if a new code is requested or
entered incorrectly. When the file cannot be written, a connection lasts until
the add-in stops. OpenSpindle cannot remotely
generate toolpaths or execute a machine program. HTTP requests queue listing, sending
and posting on Fusion's main thread using custom events; the worker threads only
use the documented thread-safe event signal, never document or CAM APIs.

Pending work is bounded and discarded if its caller disconnects or times out
before execution. A post already running in Fusion cannot be interrupted by the
HTTP client; its output is discarded after cancellation and the add-in still
removes its temporary NC program. Posting requests are never retried automatically.

If startup reports that the port is in use, stop the bridge in other Fusion
instances before starting it here. If OpenSpindle cannot connect, check that the
add-in is running, open OpenSpindle, and choose **Connect to OpenSpindle** in Fusion.
Each post leaves lines starting `OpenSpindle:` in Fusion's log: the setup handed to
the post, the OpenSpindle markers the post wrote, and the model sent (its bodies,
size, the WCS origin as Fusion gives it and the model's box in the WCS).
If a send fails, address the setup's posting or toolpath errors in Fusion, and send
it again. After updating the add-in, stop it and run it again in
Fusion. Stopping the add-in closes its local listeners and removes its toolbar.
Startup also removes any leftover OpenSpindle panels, tab, and commands
from an earlier session, so a failed start does not require restarting Fusion to
clear a duplicate toolbar ID.

Pairing uses `/v1/` routes and announcement `version: 1`; everything else uses
`/v3/` routes, which an older add-in does not have: OpenSpindle reads its 404 as an
add-in to update.

- UDP announcements are `{ type: "openspindle.fusion.pairing", version: 1,
  requestId, expiresAt }`, where `requestId` is a UUID and `expiresAt` is Unix
  time in milliseconds; a send's are of type `openspindle.fusion.send`, with its
  request ID and expiry.
- `GET /v1/pairing` returns `{ requestId, expiresAt }` for a pending request,
  or 404 when none is available. It does not require a bearer token.
- `POST /v1/pairing` accepts exactly `{ requestId, code }` as an
  `application/json` body of at most 1 KiB. A correct six-digit code returns
  `{ token }` and consumes the request. A wrong code returns 401; the fifth wrong
  attempt locks the request and returns 429. An expired, consumed, or replaced
  request returns 410. A locked request also returns 429 until expiry.
- `DELETE /v1/pairing` with the bearer token and no body makes the bridge forget
  that token, returning `{}`; OpenSpindle sends it on **Disconnect** and when it
  replaces its token by connecting again.
- `GET /v3/documents` returns `{ documents: [{ id, name, projectName, open,
  setupCount, updatedAt }] }`: the designs of Fusion's active project, without
  opening any; `setupCount` only for an open one.
- `POST /v3/documents/{id}/send` with an `application/json` body of `{}` opens the
  design if need be, makes it active, and sends every setup of it with toolpaths,
  as **Send to OpenSpindle** does with none selected; it returns `{}`, and the send
  is announced as any other. It refuses a design without a setup with toolpaths
  (422) and one moved or deleted (410).
- `POST /v3/documents/{id}/setups/{setup}/send` with a body of `{}` sends that setup
  again (Update from Autodesk Fusion).
- `GET /v3/documents/{id}/thumbnail?width=…&height=…` returns `{ id, png }`, the
  design drawn at that size when it is open, else its stored thumbnail.
- `GET /v3/sends/{id}` says what a send is: its setups and document, or a fixture.
  `POST /v3/sends/{id}/post` and `/part` (with `{}` or `{ "setup": i }`) return a
  setup's NC (`{ id, name, documentName, documentId, operationId, setupId,
  setupName, fileName, contents, sidecar?, operations }`) and its model. `operations` are the
  operations the NC posts, in their order: each its name as the Z1 post heads its toolpath (without
  parentheses) and its `feeds` (`spindleSpeed`, `rampSpindleSpeed` in rpm; `cutting`, `leadIn`,
  `leadOut`, `transition`, `ramp`, `plunge` in mm/min), each null where Fusion has none of that
  type; `/link` keeps the
  project it went to in the document; `/tree` returns a sent fixture's tree (version 2): its
  nodes with their bodies meshed in their own frames, their `os:` points and its joints, and
  `step`, the sent component as Fusion exports it to STEP (base64), from which OpenSpindle takes
  each part's exact faces, edges and vertices. `step` is null when something of the design is
  hidden (its STEP would hold bodies the tree does not mesh), when Fusion does not export it, or
  when it does not fit with the meshes in 30 MiB.
- `/v3/` requests require `Authorization: Bearer <token>`; an unknown token
  returns 401, which makes OpenSpindle drop it and ask to connect again. All HTTP requests
  require exactly `Host: 127.0.0.1:38764`. Requests with an `Origin` header are
  rejected, and the server does not enable CORS.

## Autodesk API references

- [NCProgram.postProcess](https://help.autodesk.com/cloudhelp/ENU/Fusion-360-API/files/cam_NCProgram_postProcess.htm)
  generates machine-specific NC code from an existing NC program.
- [Post-process execution behavior](https://help.autodesk.com/cloudhelp/ENU/Fusion-360-API/files/cam_PostProcessExecutionBehaviors.htm)
  defines the strict failure option used by the bridge.
- [Post Toolpaths sample](https://help.autodesk.com/cloudhelp/ENU/Fusion-360-API/files/PostToolpaths_Sample_Sample.htm)
  demonstrates the output-folder and filename parameters.
- [Managing scripts and add-ins](https://help.autodesk.com/cloudhelp/ENU/Fusion-360-API/files/WritingDebugging_UM.htm)
  covers folder installation, manifests, and start/stop behavior.
- [Fusion threading guidance](https://help.autodesk.com/cloudhelp/ENU/Fusion-360-API/files/Threading_UM.htm)
  requires Autodesk API calls to stay on Fusion's main thread.
- [Custom event sample](https://help.autodesk.com/cloudhelp/ENU/Fusion-360-API/files/CustomEventSample_Sample.htm)
  demonstrates signaling the main thread from a worker thread.

This integration imports posted machine instructions, and the setup's model as a
mesh to show. It does not transfer editable Fusion CAM operations or native
toolpath geometry. A setup gets its stock and fixtures only as OpenSpindle's cascading
post describes them in its markers, the fixtures being models of the Models library
found by name
([docs/fusion360.md](../../docs/fusion360.md#stock-and-fixtures)).
