//! Behaviours shared by kit parts, apart from how any part looks: the way
//! [`chrome::press`](crate::chrome) holds the one press rule, these hold
//! the one arrow-key walk ([`Roving`]) and the one floating-layer policy
//! ([`Popup`]). A part builds its look, then wires itself to these, so two
//! parts that walk or dismiss alike cannot drift apart.

mod popup;
mod roving;

pub use popup::Popup;
pub use roving::{Ends, Rove, Roving, Walk};
