# Vendored crates

## iced_wgpu

iced_wgpu 0.14.0 from crates.io, patched in through `[patch.crates-io]` in
the workspace `Cargo.toml`. The only change is the surface format choice
in `src/window/compositor.rs` (marked `Meld:`).

iced's default `web-colors` feature writes sRGB-encoded colors, and
iced_wgpu takes the first non-sRGB format the surface lists. Since
NVIDIA 620 on Hyprland 0.57 that is `Rgba16Float`, which the compositor
reads as linear light and encodes again, so every color looks washed
out (#2b2b2b shows as #737373). The patch prefers `Bgra8Unorm` or
`Rgba8Unorm`, and falls back to the old choice.

Drop this directory and the patch once iced chooses 8-bit formats
itself.
