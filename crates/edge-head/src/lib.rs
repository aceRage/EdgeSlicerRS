//! The print head as a body: its shape round the nozzle's tip where that is
//! known ([`clearance`]), and whether it meets plastic already laid
//! ([`collision`]).

pub mod clearance;
pub mod collision;

pub use clearance::Head;
