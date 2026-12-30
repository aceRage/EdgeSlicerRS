//! What each tool does, by the family the reference keeps it in
//! (src/slic3r/GUI/Mcp/Tools).

mod app;

use super::catalogue::Entry;

/// Every tool there is here.
pub const ALL: &[&[Entry]] = &[app::TOOLS];
