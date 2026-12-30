//! NVIDIA's DLSS and AMD's FSR (3.1 / 4) in the place of the game's own upscaler.
//!
//! The engine has two ways to make its picture as large as the screen: a temporal one of its own, and AMD's FidelityFX, which the smaller console takes.
//! For the second it calls a library through four functions and says all an upscaler wants to know. Here is what answers them.
//!
//! * [`ffx`]: what the game says, as values.
//! * [`ngx`]: NVIDIA's library (DLSS Super Resolution and Ray Reconstruction).
//! * [`fsr`]: AMD's FidelityFX loader (FSR 3.1 / FSR 4).
//! * [`game`]: all together, as the engine calls them.
mod ffx;
mod fsr;
mod game;
mod ngx;
pub(crate) mod nr;

pub(crate) use game::{answers, draws, frame, function, maker, missing, ngx_for_latewarp, on, pick, ready, render_size, size, start, takes_model, takes_sizes, wants_other_sizes};
pub(crate) use ngx::Latewarp;
