# Vendored crates

Third-party crates kept here with local fixes, used through `[patch.crates-io]` in the
workspace `Cargo.toml`. Each keeps its original licence texts. When the upstream crate is
updated, copy its new release over the folder and apply its changes again.

## egui-wgpu 0.37.0 (MIT OR Apache-2.0, Emil Ernerfeldt and contributors)

The package as published on crates.io, with egui's licence texts (LICENSE-MIT, LICENSE-APACHE)
from github.com/emilk/egui at tag 0.37.0.

Its changes, and when each can be dropped: [egui-wgpu/PATCHES.md](egui-wgpu/PATCHES.md).

The idea for the first two changes comes from SolidCraft, which patches its egui-wgpu 0.36
the same way (github.com/bherbruck/solidcraft, vendor/egui-wgpu); the code and wording here are
our own.
