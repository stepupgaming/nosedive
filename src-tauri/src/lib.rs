//! Nosedive: talk to the computer, and Qwen4 acts as you finish speaking. It hears the sound itself, through Basalt.

pub mod actions;
mod app;
pub mod draw;
pub mod engine;
mod eyes;
pub mod keys;
pub mod levels;
pub mod listener;
pub mod look;
pub mod mic;
pub mod prompt;
pub mod screen;
pub mod setup;
pub mod win;
pub mod words;

pub use app::run;
