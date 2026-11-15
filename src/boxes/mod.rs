//! The dashboard's tiles. The graph tiles' state is plain data the root
//! view owns and renders; the process tile is a view of its own, because
//! it holds the keyboard focus.

pub mod cpu;
pub mod disk;
pub mod gpu;
pub mod mem;
pub mod net;
pub mod power;
pub mod proc;
