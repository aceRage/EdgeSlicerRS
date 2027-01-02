//! The pictures a project's file holds of its plates: what a list of
//! projects, another slicer and the system's file manager show it by.
//!
//! The reference draws every plate's anew for each save (Plater.cpp
//! `export_3mf`, `generate_thumbnail`). Here whoever has a 3D view draws
//! those that are missing and hands them over; a save without one (the
//! command line, an agent's) writes the pictures that still show their
//! plates and leaves out the others, so a file never shows a plate as it
//! no longer is.

use std::{collections::BTreeMap, sync::Arc};

use edge_3mf::{Pictures, PlateKept};
use edge_config::Settings;

use crate::{Model, Saving, model::PlateStamp};

/// What the colours on a picture follow: each filament's, and the mixes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Colours {
    filaments: Vec<String>,
    mixed: String,
}

impl Colours {
    fn of(settings: Option<&Settings>) -> Self {
        let Some(settings) = settings else {
            return Self::default();
        };
        Self {
            filaments: (settings.texts("filament_colour"))
                .map(<[String]>::to_vec)
                .unwrap_or_default(),
            mixed: (settings.text("mixed_filament_definitions"))
                .unwrap_or_default()
                .to_owned(),
        }
    }

    /// Whether what was drawn in these colours looks the same in `now`'s. A
    /// filament more or fewer at the end changes nothing: what is set to
    /// one that goes is set to another, which is an edit of its own.
    fn shown_in(&self, now: &Self) -> bool {
        self.mixed == now.mixed
            && self.filaments.is_empty() == now.filaments.is_empty()
            && (self.filaments.iter().zip(&now.filaments))
                .all(|(was, is)| was.eq_ignore_ascii_case(is))
    }
}

/// The pictures drawn of one plate, and what it was then.
#[derive(Clone, Debug)]
struct Drawn {
    stamp: PlateStamp,
    colours: Colours,
    pictures: Arc<Pictures>,
}

/// What a model knows of the pictures of its plates.
#[derive(Clone, Debug, Default)]
pub(crate) struct Covers {
    /// The colours its file's pictures are in.
    read: Colours,
    /// Those drawn here, by plate.
    drawn: BTreeMap<u32, Drawn>,
}

impl Covers {
    pub(crate) fn read(settings: Option<&Settings>) -> Self {
        Self {
            read: Colours::of(settings),
            drawn: BTreeMap::new(),
        }
    }
}

impl Model {
    /// The settings it is saved with.
    fn saved_settings<'a>(&'a self, saving: &'a Saving) -> Option<&'a Settings> {
        match saving {
            Saving::Own => self.settings().map(AsRef::as_ref),
            Saving::Settings { settings, .. } => Some(settings),
            Saving::None => None,
        }
    }

    /// What the picture of plate `id` shows; a model without plates is
    /// plate 1.
    fn cover_stamp(&self, id: u32) -> PlateStamp {
        self.stamp((!self.plates().is_empty()).then_some(id))
    }

    fn drawn_cover(&self, id: u32, colours: &Colours) -> Option<&Arc<Pictures>> {
        let drawn = self.covers.drawn.get(&id)?;
        (drawn.colours.shown_in(colours) && drawn.stamp == self.cover_stamp(id))
            .then_some(&drawn.pictures)
    }

    /// Whether the file's own pictures of a plate still show it.
    fn read_cover_holds(&self, id: u32, colours: &Colours) -> bool {
        let plate = self.plates().iter().find(|plate| plate.id() == id);
        plate.is_some_and(|plate| {
            plate.read.as_ref() == Some(&self.stamp(Some(id))) && self.covers.read.shown_in(colours)
        })
    }

    /// What plate `id` of `standing` (this model with every copy on a
    /// plate) holds beyond its copies, with the pictures that show it as it
    /// is, saved with `settings`.
    pub(crate) fn plate_with_cover(
        &self,
        standing: &Model,
        id: u32,
        settings: Option<&Settings>,
    ) -> Option<Arc<PlateKept>> {
        let plate = standing.plates().iter().find(|plate| plate.id() == id)?;
        let colours = Colours::of(settings);
        if let Some(pictures) = self.drawn_cover(id, &colours) {
            let kept = match &plate.kept {
                Some(kept) => kept.with_drawn(pictures),
                None => PlateKept::fresh(id, plate.first_layer_sequence()).with_drawn(pictures),
            };
            return Some(Arc::new(kept));
        }
        plate.kept.as_ref().map(|kept| {
            if !kept.has_pictures() || standing.read_cover_holds(id, &colours) {
                kept.clone()
            } else {
                Arc::new(kept.without_pictures())
            }
        })
    }

    /// The plates with something to print on them that have no picture
    /// showing them as they are, saved as `saving` says: those to draw.
    pub fn plates_to_draw(&self, saving: &Saving) -> Vec<u32> {
        let colours = Colours::of(self.saved_settings(saving));
        if self.plates().is_empty() {
            let bare = !self.cover_stamp(1).is_empty() && self.drawn_cover(1, &colours).is_none();
            return if bare { vec![1] } else { Vec::new() };
        }
        (self.plates().iter())
            .filter(|plate| !self.cover_stamp(plate.id()).is_empty())
            .filter(|plate| {
                let id = plate.id();
                let read = plate.kept.as_ref().is_some_and(|kept| kept.has_cover())
                    && self.read_cover_holds(id, &colours);
                !read && self.drawn_cover(id, &colours).is_none()
            })
            .map(|plate| plate.id())
            .collect()
    }

    /// Takes the pictures `drawn` of its plates as they are now, in the
    /// colours `saving` saves it with: a save writes them for as long as
    /// they show the plates.
    pub fn set_covers(&mut self, drawn: BTreeMap<u32, Pictures>, saving: &Saving) {
        let colours = Colours::of(self.saved_settings(saving));
        for (id, pictures) in drawn {
            let stamp = self.cover_stamp(id);
            if pictures.plate.is_empty() || stamp.is_empty() {
                continue;
            }
            self.covers.drawn.insert(
                id,
                Drawn {
                    stamp,
                    colours: colours.clone(),
                    pictures: Arc::new(pictures),
                },
            );
        }
    }

    /// Tells one look of its plates from another, while the app runs: what
    /// was drawn between two equal answers shows the model as it is.
    pub fn covers_token(&self, saving: &Saving) -> String {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        let stamps: Vec<PlateStamp> = if self.plates().is_empty() {
            vec![self.cover_stamp(1)]
        } else {
            (self.plates().iter())
                .map(|plate| self.cover_stamp(plate.id()))
                .collect()
        };
        format!("{stamps:?}{:?}", Colours::of(self.saved_settings(saving))).hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }
}
