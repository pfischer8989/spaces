//! Reverb DSP: the four machines (the MVP's Atrium, Steel and Nebula, then
//! Slag) and the engine that runs them behind the shared controls.
//!
//! Everything here is sized when it is built (in the plugin's `init` and
//! `reset`) and allocates nothing while it runs. Every machine acts on the
//! wet signal only; the dry guitar never passes through this module.

pub mod engine;
pub mod fdn;
pub mod parts;
pub mod plate;
