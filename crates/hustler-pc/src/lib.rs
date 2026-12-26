//! The game on a PC.
//!
//! The game's program was built for a console: its engine speaks to that one's graphics chip, memory, files, sound and system. Here is what stands in
//! the place of all these parts, inside the program: PC code that does what the engine asks for with Windows, Direct3D 12 and nothing else. Nothing is
//! translated on the way (but the few shaders Fidelity changed, once, `docs/FIDELITY.md`), and nothing here knows what the console would have done with
//! an answer.
//!
//! * [`start`]: from Windows' first call into our library to the engine's own entry point.
//! * [`render`]: everything that is drawn (`docs/PC_RENDER.md`).
//! * [`system`]: memory, files, saves, the user, the window, threads, the network (`docs/PC_SYSTEM.md`). Input and sound are crates of their own
//!   (`hustler-input`, `hustler-sound`).
//! * [`engine`]: what is changed in the engine itself: mistakes of its own, sizes, and what the settings ask of it. [`settings`]: the player's file.
//!   [`scale`]: the size it draws in.
//! * `dlss`: NVIDIA's upscaler in the place of the engine's.
//! * `streamline`: NVIDIA's Reflex and frame generation.
//! * [`panels`]: figures and the settings' menu over the picture.
//! * [`scene`]: scripted scenes for tests. [`mods`]: libraries of others beside the program.
//!
//! [`title`] names the build all addresses are of; [`d3d`] is what every caller of Direct3D shares.
pub mod d3d;
mod dlss;
pub mod engine;
mod fidelity;
pub mod mods;
pub mod panels;
mod question;
pub mod render;
pub mod scale;
pub mod scene;
mod session;
mod streamline;
pub mod settings;
pub mod start;
mod switches;
pub mod system;
pub mod title;
mod wide;
