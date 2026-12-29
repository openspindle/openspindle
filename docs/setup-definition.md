# OpenSpindle setup definition

An NC file can carry a setup of OpenSpindle's, with its editable operations, in semicolon comments before the program body (`crates/formats/src/setup_envelope.rs`):

```text
;@OPENSPINDLE|BEGIN|v=33|encoding=base64-json|bytes=<UTF-8 byte count>|checksum=<8 lowercase hex digits>
;@OPENSPINDLE|DATA|<base64, up to 120 characters per line>
;@OPENSPINDLE|END
<NC body>
```

The payload is UTF-8 JSON, base64 encoded (`crates/formats/src/base64_json.rs`). The checksum is Adler-32 of the decoded bytes, used to detect corruption, not to authenticate. The envelope's lines end in CRLF where the body has CRLF line endings, else in LF; the body itself is never changed. Firmware ignores the comments, and they configure nothing on the machine.

`read_envelope` reads the leading block exactly; a file that does not begin with `;@OPENSPINDLE|` is a plain program. A header of another form, a data line that is not base64 of 1 to 120 characters, a block without its END line, setup data over 32 MiB, or data whose byte count or checksum does not match fails the import. So does an envelope of any version other than `SETUP_ENVELOPE_VERSION`: "It was exported by a newer version of OpenSpindle" or "…by an earlier version of OpenSpindle, which this version cannot read." The whole file is at most 20 MiB, as every NC program to import is.

## Version 33

The payload (`SetupEnvelope`) holds a setup of the [workspace model](workspace-model.md#setups):

- `schemaVersion: 33` and the setup's `name` (empty for a setup without one);
- `assembly`: its machine's occurrence, the occurrences placed on it with their relations and flags, its roles (`wcs`, `stock`, `part`) and the machine it is set up for;
- `assists`: its **Vacuum**, **Air Blow**, **Bed Cleaning** and **Anti-Static**;
- `models`: the models its occurrences are of besides the machine definitions' own (its stock's, its fixtures', its part's, a copy of a machine model), at most 128; absent for none;
- `tools`: its tool table (T number → library tool id), at most 100 entries;
- `operations`: every operation with its source (NC, with the Autodesk Fusion setup it was sent from; PCB source files and settings; or a probing operation's task, probe number and parameters), its tool bindings, Pause Before, and whether it is suppressed, with a PCB operation's suppressed paths, at most 100;
- `groups`: named selections of program sections, by stable section id, at most 500;
- `bodyChecksum`: the Adler-32 of the NC body, eight lowercase hex digits.

Frames are stored exactly, as in [projects](step-nc-projects.md#project-document).

## Importing

`import_program` (`crates/formats/src/import/program.rs`) makes a setup of its own of a file that carries one, with its stock, fixtures, work origin and part where it had them, its operations, tool table and groups; it is set up for the project's machine, and the project keeps the models its occurrences are of. When the body's checksum no longer matches (the NC was edited after it was written), the setup's assembly, name and assists are kept but the body becomes a single program, with a notice on the setup.

Library tools are referred to by id: a tool that is not in the importing project's library leaves its entry dangling, which blocks Run and offers to assign another tool. The models name their meshes by id, and the file carries no meshes.
