#![recursion_limit = "256"]

pub mod admin;
pub mod app;
pub mod auth;
pub mod components;
pub mod config;
pub mod deadlock_app;
pub mod document;
pub mod engagement;
pub mod error;
pub mod flash;
pub mod font;
pub mod form;
pub mod guild;
pub mod nav;
pub mod pages;
pub mod privacy;
pub mod rest;
mod router;
pub mod session_pruning;
pub mod shell;
pub mod state;
pub mod util;

pub use router::router;
