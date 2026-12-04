#![expect(
    clippy::empty_enums,
    reason = "path_param! expands to a variantless marker enum"
)]

pub mod d2;
pub(crate) mod error;
pub mod gate;
pub mod gifs;
pub mod prompts;
pub mod servers;
pub mod status;

pub const GIFS_TITLE: &str = "GIF reports - Zayden Dashboard";
pub const PROMPTS_TITLE: &str = "Prompt review - Zayden Dashboard";
pub const SERVERS_TITLE: &str = "All bot servers - Zayden Dashboard";
pub const STATUS_TITLE: &str = "Bot status - Zayden Dashboard";
pub const LOADOUTS_TITLE: &str = "Loadout builder - Zayden Dashboard";
