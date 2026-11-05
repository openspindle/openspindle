# OpenSpindle patches to egui-wgpu 0.37.0

The crate as published on crates.io (0.37.0), with egui's licence texts added from egui's
repository at tag 0.37.0 (LICENSE-MIT, LICENSE-APACHE: the published package carries neither). Only the three files below differ;
`diff -r` against the registry copy shows exactly these changes.

1. **A refused staging buffer skips the frame** (`src/renderer.rs`). `update_buffers` panicked
   when `Queue::write_buffer_with` returned `None` for the frame's index or vertex data (the
   device lost, or out of memory). It now logs a warning, sets `frame_dropped`, and `render`
   draws nothing that frame, so the app keeps running and the 3D view can say the device stopped.
   Drop when upstream egui-wgpu handles a failed `write_buffer_with` without panicking.
2. **No multisampling on OpenGL** (`src/lib.rs`). `RenderState::create` uses 1 sample when the
   chosen adapter's backend is GL: Mesa's multisample resolve showed black frames there
   (SolidCraft saw it; not reproduced here, as macOS has no GL backend in this build).
3. **`RenderState::msaa_samples`** (`src/lib.rs`, `src/winit.rs`). The count the window draws
   with, after change 2: the painter's depth and multisample targets use it, and the app builds
   the viewer's pipelines for it. Drop 2 and 3 together, once upstream either exposes the
   effective sample count or lets the app choose it after seeing the adapter.

To update: copy the new release over this folder (keeping the licences and this file), apply
the changes again, and check that `Cargo.lock` holds one egui-wgpu.
