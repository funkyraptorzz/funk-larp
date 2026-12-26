//! The renderer: what draws the game's frame (`docs/PC_RENDER.md`).
//!
//! The engine's own graphics functions are replaced as a whole: what they would have written as console commands is read from the
//! engine's state and recorded into D3D12 command lists of ours. No console command, table or descriptor is made or read on the way.
//!
//! * [`desc`]: a pipeline as the engine describes it (programs by hash, fixed-function state).
//! * [`plan`]: what a pipeline of ours wants set before a draw or dispatch, in root parameter order.
//! * [`pack`]: the finished PC programs and their binding data ([`bindings`]). [`rootsig`]: a pipeline's root signature and its plan, made
//!   of that data. [`pipelines`]: all of it for a description, and the pipeline state from a thread of its own ([`values`] and [`joined`]: which
//!   programs fit each other; [`formats`]: the engine's formats as the card has them). [`programs`]: the engine's pipeline objects.
//!   [`sun_tiles`]: two programs that run in another form than the rest.
//! * [`card`]: which card, and its device. [`space`]: the title's memory on the card, [`buffers`]: what the engine puts into it. [`textures`], [`targets`], [`views`]: what is
//!   drawn into and read from. [`files`]: the textures of the game's files. [`rays`]: the structures rays are traced through.
//! * [`device`]: what the engine takes for the console's device; [`objects`], [`resources`], [`samplers`]: what that gives it; [`sizes`], [`pace`],
//!   [`met`]: what it answers and hears.
//! * [`engine`]: what is read of the engine's state. [`recorder`]: draws, dispatches, clears, copies and queries, made of it; [`layouts`]: the
//!   barriers between them, [`far_windows`]: one the engine leaves out. [`submit`]: the lists on the card's queues. [`present`]: the end of a frame. [`screen`]: the window.
//! * [`hooks`]: the engine's functions that all this takes the place of, [`on256`]: numbers changed in others; [`start`]: how it gets there. [`sheet`]: what is in our textures,
//!   [`listing`]: what was drawn, [`crash`]: what the card was at when it stopped, [`driver`]: what the driver does about pipelines.
mod ahead;
pub mod bindings;
pub(crate) mod bright;
pub(crate) mod buffers;
mod cached;
pub(crate) mod card;
pub(crate) mod clock;
pub(crate) mod compiled;
mod crash;
mod driver;
mod driver_profile;
pub(crate) mod created;
pub mod desc;
mod device;
pub mod formats;
pub mod joined;
pub mod pack;
pub mod pipelines;
pub mod plan;
pub(crate) mod pool;
pub mod rootsig;
pub(crate) mod rr;
pub mod values;
pub(crate) mod decode;
mod ends;
pub(crate) mod engine;
mod far_windows;
mod fast;
mod fidelity;
mod field;
mod finished;
mod given_back;
pub(crate) mod files;
mod files_card;
mod files_tiles;
mod film;
pub mod framewarp;
pub mod frames;
pub(crate) mod handles;
mod hooks;
pub(crate) mod kept;
pub(crate) mod labels;
mod layouts;
pub(crate) mod libraries;
pub(crate) mod mapper;
mod met;
mod numbers;
mod nvidia;
mod objects;
mod on256;
mod own;
mod pace;
mod parts;
pub mod pictures;
mod present;
mod listing;
mod looks;
mod screen;
mod sheet;
pub(crate) mod places;
mod prepare;
pub(crate) mod programs;
pub(crate) mod rays;
pub(crate) mod read_back;
pub(crate) mod recorder;
mod rectangles;
mod rows;
pub(crate) mod records;
pub(crate) mod resources;
mod sampler_places;
mod samplers;
mod sizes;
pub(crate) mod sharpen;
pub(crate) mod slow;
pub(crate) mod space;
mod start;
mod stock;
pub(crate) mod submit;
mod sun_tiles;
pub(crate) mod targets;
pub(crate) mod textures;
mod tdr;
mod tokens;
mod tops;
mod trial;
mod turns;
pub(crate) mod views;
mod water;
#[cfg(test)]
pub(crate) mod testgpu;
#[cfg(test)]
mod barriers_cost;

pub(crate) use fidelity::night;
pub(crate) use files::Landing;
pub(crate) use recorder::Recorder;
pub(crate) use samplers::soften;
pub(crate) use screen::screen_light;
pub use prepare::{compile_everything, compiles_by_hand, only_compiles};
pub use start::{Places, install};

/// Takes the low addresses this renderer needs, before anybody else is given any. Call first of all.
pub fn hold_low_addresses() {
    space::hold_low();
}

/// Makes the device this renderer draws with. An error says what the PC's cards lack. Call once, before anything else asks for a device.
pub fn card() -> Result<(), String> {
    card::make().map_err(|e| format!("PC renderer: {e}"))
}

/// A start with the player's things in `data`: whether the card stopped answering in the one before is known there. Call before [`card`].
pub fn card_begins(data: &std::path::Path) {
    crash::begins(data);
}

/// ... and the game begins now, with nothing before it any more.
pub fn card_counts() {
    crash::counts();
}

/// The card stopped answering.
pub(crate) fn card_stopped() {
    crash::stopped();
}

/// Wants pictures of everything this renderer draws into, at the end of the next frame: files whose names begin with `path`.
pub fn contact_sheet(path: &std::path::Path) {
    sheet::ask(path);
}

/// How many of the engine's pipelines are asked for and not made yet.
pub fn pipelines_waiting() -> u64 {
    hooks::pipelines_waiting()
}

/// How many bytes of the card's memory are in pictures that the engine gave up and that are not gone yet.
pub(crate) fn pictures_given_up() -> u64 {
    hooks::pictures_given_up()
}

/// The device this renderer draws with, once there is one.
pub(crate) fn device() -> Option<windows::Win32::Graphics::Direct3D12::ID3D12Device> {
    card::get().map(|card| card.device.clone())
}

/// Runs `f` with what records for the engine's open list `list`. `false`: nothing does.
pub(crate) fn for_list(list: usize, f: impl FnOnce(&mut Recorder)) -> bool {
    hooks::for_list(list, f)
}

/// Whether the card is through with every list that was begun before `when`.
pub(crate) fn through(when: std::time::Instant) -> bool {
    hooks::through(when)
}

/// Whether the light each point of the picture gives back is its own from here on (`engine/reflections.rs`), for the programs that ask.
pub(crate) fn reflections(each_its_own: bool) {
    fidelity::words::reflections(each_its_own);
}

/// What the card is called; none: there is no card yet.
pub(crate) fn card_name() -> Option<&'static str> {
    card::get().map(|card| &*card.name)
}

/// How many bytes of memory the card has (0: there is no card yet).
pub(crate) fn card_memory() -> u64 {
    card::get().map_or(0, |card| card.memory)
}

/// What the game has of the card's memory, and what Windows gives it.
pub(crate) fn card_memory_used() -> Option<[u64; 2]> {
    card::memory_used()
}

/// How busy the card is, in percent, if its driver says so.
pub(crate) fn card_busy() -> Option<f32> {
    driver_profile::busy()
}

/// Where so many bytes of the game's files go that somebody wants at this address.
pub(crate) fn landing(at: usize, bytes: usize) -> Landing {
    handles::files().map_or(Landing::There, |files| files.landing(at, bytes))
}

/// They are there, or (`ok`) will not come.
pub(crate) fn landed(landing: Landing, bytes: usize, ok: bool) {
    if let (Landing::Texture(buffer, from), Some(files)) = (landing, handles::files()) {
        files.bytes_landed(&buffer, from, bytes, ok);
    }
}

/// Streamed memory goes back to its pool, and others get it: nothing of it may be seen any more.
pub(crate) fn memory_goes(address: usize, bytes: usize) {
    hooks::streamed_out(address, bytes);
}
