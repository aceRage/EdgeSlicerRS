//! Printer, process and filament presets in the reference slicer's on-disk
//! format, resolved through inheritance into flat settings.

pub mod bambu;
pub mod bundle;
pub mod carry;
mod defaults;
pub mod extruders;
pub mod filaments;
mod legacy;
pub mod mixed;
mod names;
pub mod object_own;
mod preset_options;
pub mod print_mode;
mod ranges;
mod settings;
pub mod user;
pub mod variants;
mod vendor;

use std::{io, path::PathBuf};

pub use defaults::{
    deserialized, reference_defaults, reference_knows, reference_producer, serialized, unescaped,
};
pub use legacy::{renamed, settle_nil, stands_for, unread};
pub use names::{Choice, UnknownName, choice_of, unknown_name};
pub use preset_options::preset_options;
pub use print_mode::{PrintMode, PrintModeKind};
pub use ranges::{OutOfRange, Range, out_of_range, range_of};
pub use settings::{FloatOrPercent, Reads, Settings, Value, float_number, plain_number};
pub use user::{UserPreset, UserPresets};
pub use vendor::{Kind, Vendor};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{path} is not valid preset JSON: {reason}")]
    Json { path: PathBuf, reason: String },
    #[error("vendor {vendor} has no {kind} preset named \"{name}\"")]
    UnknownPreset {
        vendor: String,
        kind: Kind,
        name: String,
    },
    #[error("preset \"{name}\" inherits from itself: {chain}")]
    InheritanceCycle { name: String, chain: String },
    #[error("{path} includes \"{include}\", which was not found")]
    MissingInclude { path: PathBuf, include: String },
    #[error("setting {key} is {found:?}, expected {expected}")]
    BadValue {
        key: String,
        found: String,
        expected: &'static str,
    },
}
