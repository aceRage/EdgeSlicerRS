//! "Fill bed with copies" (Jobs/FillBedJob.cpp, Plater.cpp
//! `fill_bed_with_instances`): as many copies of an object as its plate
//! holds beside what else stands there, packed as Arrange packs them or in
//! a grid.

use edge_arrange::{self as ea, FillObstacle, Params, Piece};
use edge_config::Settings;
use edge_geom::scaled;

use super::super::{Bed, Model, ModelCopy, ModelObject, fresh};
use super::{
    ArrangeOptions, Config, TowerFor, common_reach, ground_of, kept_clear, moved, skirt_distance,
    tower_ground, tower_piece, within_reach,
};
use crate::Failure;

/// How the copies are laid out (`fill_bed::Layout`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FillLayout {
    /// Wherever the arranger finds a place.
    #[default]
    Compact,
    /// By the box round one, in rows.
    Grid,
}

/// What the window "Fill bed with copies" asks for (`FillBedSettings`), in
/// mm.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FillOptions {
    /// Between neighbours; 0 is "auto", as arranging has it.
    pub gap: f64,
    pub rotate: bool,
    pub layout: FillLayout,
    /// From every edge of the bed.
    pub edge: f64,
    /// From the front edge, where that is kept clear by itself.
    pub front: Option<f64>,
    /// `gap` as it is, though supports would need more room.
    pub ignore_clearance: bool,
}

/// What a fill would come to, for the window to say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FillPlan {
    /// How many copies the plate would hold, those there counted.
    pub copies: usize,
    /// Whether that is counted out (a grid) or expected.
    pub exact: bool,
    /// More than the packer takes: a grid though "Compact" is asked for.
    pub grid_instead: bool,
    /// The room an object is given for its supports.
    pub clearance: f64,
    /// Printed one object after another, which needs room for the head.
    pub by_object: bool,
}

/// What a fill works with (`FillBedJob::prepare`).
struct Prepared {
    plate: usize,
    /// The copy filled with first, then the object's others on the plate.
    held: Vec<(usize, usize)>,
    pieces: Vec<Piece>,
    fixed: Vec<Piece>,
    params: Params,
    /// The bed the packer is given.
    bed: ea::Ground,
    /// The grid's places, where it is one.
    places: Option<Vec<(edge_geom::Point2, f64)>>,
    plan: FillPlan,
    /// The copies to hand the packer.
    more: usize,
}

impl Model {
    /// What the window opens with for a copy where nothing was filled
    /// before (`fill_bed_with_instances`): the spacing Arrange has, or the
    /// room the object is given; the bed's own margin; Arrange's "Auto
    /// rotate"; and 40 mm for the front edge once it is kept clear.
    pub fn fill_defaults(
        &self,
        settings: &Settings,
        options: &ArrangeOptions,
        copy: u64,
        shown: Option<u32>,
    ) -> Result<(FillOptions, f64), Failure> {
        let config = Config {
            own: Some(settings),
        };
        let (at, plate) = self.filled_plate(copy, shown)?;
        let piece = self.piece_on(at, plate, &config);
        let by_object = self.sequence_of(plate, &config) == "by object";
        let pieces = [piece];
        let mut params = self.params_for(&config, options, Some(plate), by_object, &pieces, false);
        let gap = if params.min_obj_distance == 0 {
            pieces[0].brim_width
        } else {
            params.min_obj_distance as f64 / 1e6
        };
        ea::update_arrange_params(&mut params, skirt_distance(&config), &pieces);
        let edge = params.bed_shrink_x.max(params.bed_shrink_y).max(0.0);
        let fill = FillOptions {
            gap,
            rotate: options.rotate,
            edge,
            ..FillOptions::default()
        };
        Ok((fill, edge.max(40.0)))
    }

    /// What [`Model::fill_bed`] would come to.
    pub fn fill_plan(
        &self,
        bed: &Bed,
        settings: &Settings,
        options: &ArrangeOptions,
        fill: &FillOptions,
        copy: u64,
        shown: Option<u32>,
    ) -> Result<FillPlan, Failure> {
        Ok(self
            .prepare_fill(bed, settings, options, fill, copy, shown)?
            .plan)
    }

    /// Fills a copy's plate (for one beside the plates, the plate `shown`)
    /// with copies of it, each an object of its own as "Clone" makes them,
    /// round everything else that stands there. The object's own copies on
    /// the plate are laid out with the new ones. Answers the new copies;
    /// where there is room for none, nothing is moved.
    pub fn fill_bed(
        &mut self,
        bed: &Bed,
        settings: &Settings,
        options: &ArrangeOptions,
        fill: &FillOptions,
        copy: u64,
        shown: Option<u32>,
    ) -> Result<Vec<u64>, Failure> {
        self.settle(Some(bed));
        let Prepared {
            plate,
            held,
            mut pieces,
            fixed,
            params,
            bed,
            places,
            more,
            ..
        } = self.prepare_fill(bed, settings, options, fill, copy, shown)?;
        let own = &self.objects[held[0].0];
        let (local, printable) = (own.copies[held[0].1].local, own.copies[held[0].1].printable);
        let source = ModelObject {
            id: 0,
            name: own.name.clone(),
            filament: own.filament,
            shape: own.shape.clone(),
            copies: Vec::new(),
            kept: own.kept.clone(),
        };
        // Where each goes, in the order they are placed, with the number
        // its name gets: those there first, then the new ones.
        let mut standing = Vec::new();
        let mut new = Vec::new();
        if let Some(places) = places {
            for (k, (place, turn)) in places.iter().enumerate() {
                let there = local.then(&moved(*place, *turn));
                match held.get(k) {
                    Some(at) => standing.push((*at, there)),
                    None => new.push((there, k as i32 + 1)),
                }
            }
        } else {
            let template = Piece {
                priority: 0,
                ..pieces[0].clone()
            };
            pieces.extend(std::iter::repeat_n(template, more));
            ea::arrange(&mut pieces, &fixed, bed, &params);
            let mut placed: Vec<usize> =
                (0..pieces.len()).filter(|k| pieces[*k].bed == 0).collect();
            placed.sort_by_key(|k| pieces[*k].item_id);
            for k in placed {
                let piece = &pieces[k];
                let (moved, number) = (moved(piece.translation, piece.rotation), piece.item_id);
                if let Some(at) = held.get(k) {
                    standing.push((*at, self.objects[at.0].copies[at.1].local.then(&moved)));
                } else {
                    new.push((local.then(&moved), number));
                }
            }
        }
        if new.is_empty() || standing.len() < held.len() {
            return Ok(Vec::new());
        }
        for (at, there) in standing {
            let id = self.objects[at.0].copies[at.1].id;
            if self.plate_of(id) != Some(plate) {
                self.assign(id, Some(plate));
            }
            self.stand(at, Some(plate), there);
        }
        let mut added = Vec::new();
        for (there, number) in new {
            let id = fresh();
            self.objects.push(ModelObject {
                id: fresh(),
                name: format!("{} {number}", source.name),
                copies: vec![ModelCopy {
                    id,
                    world: there,
                    local: there,
                    reach: None,
                    printable,
                }],
                ..source.clone()
            });
            self.plates[plate].order.push(id);
            self.stand((self.objects.len() - 1, 0), Some(plate), there);
            added.push(id);
        }
        Ok(added)
    }

    /// Where a copy is, and the plate it is filled on.
    fn filled_plate(
        &self,
        copy: u64,
        shown: Option<u32>,
    ) -> Result<((usize, usize), usize), Failure> {
        let at = self.copy_at(copy)?;
        let plate = self
            .plate_of(copy)
            .or_else(|| shown.and_then(|id| self.plate_index(id)))
            .unwrap_or(0);
        Ok((at, plate))
    }

    fn piece_on(&self, at: (usize, usize), plate: usize, config: &Config<'_>) -> Piece {
        let bed_type = self.plates[plate]
            .settings()
            .bed_type
            .unwrap_or_else(|| config.text("curr_bed_type"));
        self.piece_of(at, config, &bed_type)
    }

    fn prepare_fill(
        &self,
        bed: &Bed,
        settings: &Settings,
        options: &ArrangeOptions,
        fill: &FillOptions,
        copy: u64,
        shown: Option<u32>,
    ) -> Result<Prepared, Failure> {
        let config = Config {
            own: Some(settings),
        };
        let (at, plate) = self.filled_plate(copy, shown)?;
        // The object's printing copies here, this one first; everything
        // else that stands here stays. The C++ takes the object's copies
        // off its other plates too.
        let mut held = vec![at];
        let mut pieces = vec![self.piece_on(at, plate, &config)];
        let mut fixed = Vec::new();
        for id in &self.plates[plate].order {
            let Some(other) = self.find(*id).filter(|other| *other != at) else {
                continue;
            };
            let piece = self.piece_on(other, plate, &config);
            if other.0 == at.0 && self.objects[other.0].copies[other.1].printable {
                held.push(other);
                pieces.push(piece);
            } else {
                fixed.push(piece);
            }
        }
        for piece in &mut pieces {
            piece.priority = 1;
        }
        let by_object = self.sequence_of(plate, &config) == "by object";
        let mut params = self.params_for(&config, options, Some(plate), by_object, &pieces, false);
        if fill.gap > 0.0 {
            params.min_obj_distance = scaled(fill.gap);
        }
        params.allow_rotations = fill.rotate;
        params.do_final_align = !config.text("printer_model").starts_with("Bambu Lab");

        // The prime tower, where the plate has one.
        let filaments = self.filaments_on(plate);
        if config.flag("enable_prime_tower") && !by_object && filaments.len() > 1 {
            let tallest = pieces.iter().map(|p| p.height).fold(0.0, f64::max);
            let tower = TowerFor::of(plate, &filaments, filaments.len(), tallest);
            if let Some((outline, _)) = tower_ground(&config, &tower, bed, None)? {
                fixed.push(tower_piece(outline, 0));
            }
        }
        let common = common_reach(&config, options, bed)?;
        fixed.extend(kept_clear(&config, options, &common, 1, &mut params)?);

        // The distance that will really be kept.
        let whole = [bed.min[0], bed.min[1], bed.max[0], bed.max[1]];
        let skirt = skirt_distance(&config);
        let mut tried = params.clone();
        ea::update_arrange_params(&mut tried, skirt, &pieces);
        let shrunk = ea::shrunk_bed(whole, &tried);
        ea::update_selected_items_inflation(&mut pieces, shrunk, &mut tried);
        let clearance = pieces.iter().map(|p| p.brim_width).fold(0.0, f64::max);
        let kept = if fill.ignore_clearance {
            0.0
        } else {
            clearance
        };
        let gap = (tried.min_obj_distance as f64 / 1e6).max(kept);
        if fill.gap > 0.0 {
            params.min_obj_distance = scaled(gap);
        }

        let inside = |params: &Params| {
            let ground = ea::fill_bed(
                ea::shrunk_bed(whole, params),
                fill.edge,
                fill.front,
                [params.bed_shrink_x, params.bed_shrink_y],
            );
            let bounds = within_reach(ground, &common, params);
            let margin = params.bed_shrink_x.max(params.bed_shrink_y);
            ground_of(&config, bounds, margin.max(fill.edge))
        };
        let ground = inside(&tried);
        let occupied: f64 = fixed
            .iter()
            .map(|p| p.outline.signed_area_mm2().abs())
            .sum();
        let free = (ground.area() / 1e12 - occupied).max(0.0);
        let outline = &pieces[0].outline;
        let round = ea::Bbox::of(&outline.points);
        let estimate = |free: f64| {
            let (width, depth) = (round.width() as f64 / 1e6, round.height() as f64 / 1e6);
            ea::fill_estimate(width, depth, gap, free)
        };
        let taken = pieces.len() as f64 * outline.signed_area_mm2().abs();
        let raw = estimate((free - taken).max(0.0));
        let grid_instead = fill.layout == FillLayout::Compact && raw > ea::FILL_CAP;
        let grid = fill.layout == FillLayout::Grid || grid_instead;
        let places = if grid {
            let mut around = fixed.clone();
            ea::update_unselected_items_inflation(&mut around, &tried);
            let around: Vec<FillObstacle> = around
                .iter()
                .map(|piece| FillObstacle {
                    outline: piece.transformed(),
                    inflation: piece.inflation,
                })
                .collect();
            Some(ea::fill_grid(
                outline,
                &ground,
                scaled(gap),
                fill.rotate,
                &around,
            ))
        } else {
            None
        };
        let plan = FillPlan {
            copies: places.as_ref().map_or_else(|| estimate(free), Vec::len),
            exact: fill.layout == FillLayout::Grid,
            grid_instead,
            clearance,
            by_object,
        };

        // As the packer is given them.
        ea::update_arrange_params(&mut params, skirt, &pieces);
        let shrunk = ea::shrunk_bed(whole, &params);
        ea::update_selected_items_inflation(&mut pieces, shrunk, &mut params);
        if fill.ignore_clearance && params.min_obj_distance == 0 {
            for piece in &mut pieces {
                piece.inflation = 0;
            }
        }
        ea::update_unselected_items_inflation(&mut fixed, &params);
        Ok(Prepared {
            plate,
            more: ea::fill_overshoot(raw).min(ea::FILL_CAP.saturating_sub(pieces.len())),
            held,
            pieces,
            fixed,
            bed: inside(&params),
            params,
            places,
            plan,
        })
    }
}
