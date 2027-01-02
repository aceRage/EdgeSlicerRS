//! The Library: the model files in the folders a person picked, found,
//! remembered and searched (Utils/LibraryIndex.cpp).
//!
//! No window here and no thread of one. [`scan`] walks the folders on
//! threads of its own, opens only the 3MF files whose size or date changed
//! since the last scan, and can be stopped; [`Index`] is what is kept of it
//! in the data folder; [`Listing`] is what is shown of it, sorted, filtered
//! and searched.
//!
//! Nothing outside the folders is read and nothing in them is written. What
//! differs from the reference on purpose:
//!
//! - A folder that could be listed only in part says so, and keeps the files
//!   last seen in the part that could not be read. (There they leave the
//!   index, and are new when they return.)
//! - Where the limit on files cuts a folder off, the folder says so.
//! - No link is followed, to a folder or to a file: a file it leads to may
//!   be outside the folders. How many there are is said.
//! - A disk that does not answer holds the scan up for a while, not for ever.
//! - A 3MF that the disk failed to give is asked for again by the next scan.
//! - Covers are made when they are first looked at ([`cover`]) and kept up to
//!   a limit ([`Covers`]), not all of them by the scan.
//! - Hidden files stay in the index, so those shown again are not new.

mod cover;
mod find;
mod folder;
mod index;
mod scan;

pub use cover::{Covers, cover, draw};
pub use find::{Found, Group, Listing, Query, Row, Sort, Value, natural};
pub use folder::{Folder, folders_from_json, folders_to_json, leaf};
pub use index::{Entry, FolderState, INDEX, Index, Kept, Reach, file_id, file_type};
pub use scan::{Disk, Item, Kind, Limits, Progress, Real, scan, scan_on};
