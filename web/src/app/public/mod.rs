use topcoat::router::segment;
mod invite;
pub(crate) mod landing;
pub mod layout;
mod legal;
mod login;
mod privacy;
mod terms;

segment!(kind: Group);

pub const ADULT_INVITE_TITLE: &str = "Add Maria - Zayden";
pub const LANDING_TITLE: &str = "Zayden — the all-in-one Discord bot";
pub const LOGIN_TITLE: &str = "Sign In - Zayden Dashboard";
pub const PRIVACY_TITLE: &str = "Privacy Policy - Zayden";
pub const TERMS_TITLE: &str = "Terms of Service - Zayden";
