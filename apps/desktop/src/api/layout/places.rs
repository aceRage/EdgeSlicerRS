//! Where the sidebar's sections are (the C++ application's
//! `SidebarSections`, newer than the pin): each in the sidebar or in a
//! column at the left or the right of the view, from top to bottom.
//!
//! Ours has one column to a side, its own Objects section, and no windows
//! for sections; the sidebar may be empty, where the reference's first
//! column takes another's place. Which of the columns there is room for is
//! the page's to say (ui/side-columns.js): what is kept here does not
//! change with the window.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

/// The sections that move, in the order the sidebar has them at first.
pub const MOVING: [&str; 4] = ["printer", "filament", "objects", "process"];
/// Where a section can be.
pub const PLACES: [&str; 3] = ["side", "left", "right"];
/// What the menu of a section's title does, in its order.
pub const MOVES: [&str; 5] = ["left", "right", "up", "down", "side"];

/// Which place holds which sections. Every section is in exactly one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places([Vec<&'static str>; 3]);

impl Default for Places {
    fn default() -> Self {
        Self([MOVING.to_vec(), Vec::new(), Vec::new()])
    }
}

fn section(name: &str) -> Result<&'static str, String> {
    MOVING
        .into_iter()
        .find(|section| *section == name)
        .ok_or_else(|| format!("no section {name:?} that moves"))
}

fn place(name: &str) -> Result<usize, String> {
    PLACES
        .iter()
        .position(|place| *place == name)
        .ok_or_else(|| format!("no place {name:?} for a section"))
}

/// Below the last section that usually stands above it.
fn usual_place(column: &[&str], section: &str) -> usize {
    let order = |name: &str| MOVING.iter().position(|each| *each == name);
    column
        .iter()
        .rposition(|each| order(each) < order(section))
        .map_or(0, |above| above + 1)
}

impl Places {
    /// As kept, with any of the sections missing, twice or unknown.
    pub fn from_kept(kept: &BTreeMap<String, Vec<String>>) -> Self {
        let mut places = Self(Default::default());
        for (at, name) in PLACES.iter().enumerate() {
            for name in kept.get(*name).into_iter().flatten() {
                if let Ok(section) = section(name)
                    && !places.0.iter().flatten().any(|each| *each == section)
                {
                    places.0[at].push(section);
                }
            }
        }
        for section in MOVING {
            if !places.0.iter().flatten().any(|each| *each == section) {
                let at = usual_place(&places.0[0], section);
                places.0[0].insert(at, section);
            }
        }
        places
    }

    /// What is kept of them: nothing while all is as at first.
    pub fn kept(&self) -> BTreeMap<String, Vec<String>> {
        if *self == Self::default() {
            return BTreeMap::new();
        }
        PLACES
            .iter()
            .zip(&self.0)
            .map(|(place, sections)| {
                let sections = sections.iter().map(|each| (*each).to_owned()).collect();
                ((*place).to_owned(), sections)
            })
            .collect()
    }

    /// The place a section is in, and where in it.
    fn find(&self, section: &str) -> (usize, usize) {
        self.0
            .iter()
            .enumerate()
            .find_map(|(place, sections)| {
                let at = sections.iter().position(|each| *each == section)?;
                Some((place, at))
            })
            .expect("every section is somewhere")
    }

    pub fn can_move(&self, section: &str, to: &str) -> bool {
        let (from, at) = self.find(section);
        match to {
            "up" => at > 0,
            "down" => at + 1 < self.0[from].len(),
            _ => PLACES[from] != to,
        }
    }

    /// What a title's menu does: to a place, where the section usually
    /// stands among the others there, or one up or down.
    fn shift(&mut self, name: &str, to: &str) -> Result<(), String> {
        let section = section(name)?;
        if !MOVES.contains(&to) {
            return Err(format!("no move {to:?} for a section"));
        }
        if !self.can_move(section, to) {
            return Ok(());
        }
        let (from, at) = self.find(section);
        match to {
            "up" => self.0[from].swap(at, at - 1),
            "down" => self.0[from].swap(at, at + 1),
            _ => {
                let into = place(to)?;
                self.0[from].remove(at);
                let at = usual_place(&self.0[into], section);
                self.0[into].insert(at, section);
            }
        }
        Ok(())
    }

    /// What a drag does: to a place, above the section `before`, or below
    /// all the others.
    fn drop_at(&mut self, name: &str, to: &str, before: Option<&str>) -> Result<(), String> {
        let (section, into) = (section(name)?, place(to)?);
        if before == Some(section) {
            return Ok(());
        }
        if let Some(before) = before
            && !self.0[into].contains(&before)
        {
            return Err(format!("the section {before:?} is not in {to:?}"));
        }
        let (from, at) = self.find(section);
        self.0[from].remove(at);
        let column = &mut self.0[into];
        let at = before.and_then(|before| column.iter().position(|each| *each == before));
        column.insert(at.unwrap_or(column.len()), section);
        Ok(())
    }

    /// `layout_set`'s `move`: `{ section, to }` with one of [`MOVES`], or
    /// with `before` (a section or null) exactly there.
    pub fn change(&mut self, asked: &Value) -> Result<(), String> {
        let word = |name: &str| {
            asked[name]
                .as_str()
                .ok_or_else(|| format!("a move needs its {name}"))
        };
        let (section, to) = (word("section")?, word("to")?);
        match asked.get("before") {
            None => self.shift(section, to),
            Some(Value::Null) => self.drop_at(section, to, None),
            Some(before) => {
                let before = before.as_str().ok_or("before must be a section or null")?;
                self.drop_at(section, to, Some(before))
            }
        }
    }

    /// `layout`'s `places`: `{ side: [section, …], left: […], right: […] }`.
    pub fn json(&self) -> Value {
        json!({ "side": self.0[0], "left": self.0[1], "right": self.0[2] })
    }

    /// `layout`'s `moves`: what each section's menu can do now.
    pub fn moves_json(&self) -> Value {
        let moves = MOVING.into_iter().map(|section| {
            let can: Vec<&str> = MOVES
                .into_iter()
                .filter(|to| self.can_move(section, to))
                .collect();
            (section.to_owned(), json!(can))
        });
        Value::Object(moves.collect::<Map<_, _>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(places: &mut Places, asked: Value) -> Value {
        places.change(&asked).unwrap();
        places.json()
    }

    #[test]
    fn a_section_goes_to_a_column_and_back_to_its_usual_place() {
        let mut places = Places::default();
        assert!(places.kept().is_empty());
        let now = moved(&mut places, json!({ "section": "filament", "to": "left" }));
        assert_eq!(
            now,
            json!({ "side": ["printer", "objects", "process"], "left": ["filament"], "right": [] })
        );
        // Above what usually stands below it.
        let now = moved(&mut places, json!({ "section": "printer", "to": "left" }));
        assert_eq!(now["left"], json!(["printer", "filament"]));
        // Again: nothing.
        assert_eq!(
            moved(&mut places, json!({ "section": "printer", "to": "left" })),
            now
        );
        moved(&mut places, json!({ "section": "printer", "to": "side" }));
        moved(&mut places, json!({ "section": "filament", "to": "side" }));
        assert_eq!(places, Places::default());
        assert!(places.kept().is_empty());
    }

    #[test]
    fn a_section_moves_up_and_down_within_its_column() {
        let mut places = Places::default();
        assert!(!places.can_move("printer", "up"));
        assert!(!places.can_move("process", "down"));
        assert!(!places.can_move("process", "side"));
        let now = moved(&mut places, json!({ "section": "objects", "to": "up" }));
        assert_eq!(
            now["side"],
            json!(["printer", "objects", "filament", "process"])
        );
        // Past the first one: nothing.
        moved(&mut places, json!({ "section": "objects", "to": "up" }));
        let now = moved(&mut places, json!({ "section": "objects", "to": "up" }));
        assert_eq!(
            now["side"],
            json!(["objects", "printer", "filament", "process"])
        );
        assert_eq!(
            places.moves_json()["objects"],
            json!(["left", "right", "down"])
        );
    }

    #[test]
    fn a_drop_puts_a_section_where_it_was_let_go() {
        let mut places = Places::default();
        let now = moved(
            &mut places,
            json!({ "section": "process", "to": "side", "before": "printer" }),
        );
        assert_eq!(
            now["side"],
            json!(["process", "printer", "filament", "objects"])
        );
        let now = moved(
            &mut places,
            json!({ "section": "process", "to": "right", "before": null }),
        );
        assert_eq!(now["right"], json!(["process"]));
        moved(
            &mut places,
            json!({ "section": "printer", "to": "right", "before": null }),
        );
        let now = moved(
            &mut places,
            json!({ "section": "printer", "to": "right", "before": "printer" }),
        );
        assert_eq!(now["right"], json!(["process", "printer"]));
        let before = places.clone();
        for wrong in [
            json!({ "section": "nozzles", "to": "left" }),
            json!({ "section": "printer", "to": "window" }),
            json!({ "section": "printer", "to": "up", "before": null }),
            json!({ "section": "printer", "to": "left", "before": "objects" }),
            json!({ "section": "printer", "to": "left", "before": 1 }),
            json!({ "section": "printer" }),
        ] {
            assert!(places.change(&wrong).is_err(), "{wrong}");
        }
        assert_eq!(places, before);
    }

    #[test]
    fn what_was_kept_is_mended() {
        let kept = |text: &str| Places::from_kept(&serde_json::from_str(text).unwrap());
        assert_eq!(kept("{}"), Places::default());
        let places = kept(
            r#"{ "right": ["process", "stage", "process"], "left": ["process", "objects"], "top": ["printer"] }"#,
        );
        assert_eq!(
            places.json(),
            json!({ "side": ["printer", "filament"], "left": ["process", "objects"], "right": [] })
        );
        assert_eq!(Places::from_kept(&places.kept()), places);
    }
}
