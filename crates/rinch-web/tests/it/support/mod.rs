//! What the modules of the program share. The program's root brings each in
//! by its own name (`crate::engine`, `crate::clipboard`, `crate::page_frame`).

pub mod clipboard;
pub mod cut;
pub mod engine;
pub mod page_frame;
pub mod turn;
