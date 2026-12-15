//! Desktop video backend using libmpv.

pub mod compositor;
mod events;
mod frame_size;
pub mod frame_upload;
#[cfg(target_os = "linux")]
pub(crate) mod isolated;
pub(crate) mod libmpv;
mod local_stream;
pub mod mpv_player;
mod software_decoders;
#[cfg(test)]
mod tests;
mod untrusted;

pub use mpv_player::{create_mpv_player, create_mpv_player_paused};
