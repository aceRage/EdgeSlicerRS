use edge_extrusion::Role;
use edge_geom::Point2;

use crate::Sliced;

/// One line of a layer as it will be laid, for drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub role: Role,
    /// Line width in mm.
    pub width: f64,
    /// The filament it is printed in, by number from 1.
    pub filament: usize,
    /// Whether the last point joins back to the first.
    pub closed: bool,
    pub points: Vec<Point2>,
}

impl Sliced {
    /// Everything printed on layer `index`, tool by tool: prime tower,
    /// skirt and brim, supports, walls, fill. Moves between lines are not
    /// part of it, nor is the order of lines within each of those.
    pub fn strokes(&self, index: usize) -> Vec<Stroke> {
        // In a pass with other layers its turns stand among theirs.
        let turns = (self.entries.iter().enumerate()).filter(|(_, entry)| entry.layer == index);
        let mut strokes = Vec::new();
        for (turn, (at, entry)) in turns.enumerate() {
            let (filament, tower) = (&entry.filament, &entry.lines);
            let number = self.slots[*filament];
            // A ram is laid by the tool that had the turn before.
            // So is what it lays on the tower before it is put away.
            if let Some(before) = at.checked_sub(1).map(|at| &self.entries[at]) {
                let ram = entry.ram.iter().flat_map(|ram| &ram.lines);
                strokes.extend(entry.before.iter().chain(ram).map(|line| Stroke {
                    role: line.role,
                    width: line.flow.width,
                    filament: self.slots[before.filament],
                    closed: false,
                    points: line.points.clone(),
                }));
            }
            // A turn that flushes into supports lays nothing else.
            let own = (!entry.flushes).then(|| &self.walls_by[*filament][index]);
            let walls = own.map_or(&[][..], |own| &own.loops);
            // Skirt and brim go to whichever tool starts the layer.
            let around = if turn == 0 {
                self.around[index].as_slice()
            } else {
                &[]
            };
            let open = |line: &edge_extrusion::ExtrusionPath| Stroke {
                role: line.role,
                width: line.flow.width,
                filament: number,
                closed: false,
                points: line.points.clone(),
            };
            strokes.extend(tower.iter().map(open));
            strokes.extend(around.iter().chain(walls).map(|wall| Stroke {
                role: wall.role,
                width: wall.flow.width,
                filament: number,
                closed: true,
                points: wall.polygon.points.clone(),
            }));
            strokes.extend((self.cut_skirts.get(at)).into_iter().flatten().map(open));
            strokes.extend(
                self.supports_in(at)
                    .chain(match entry.flushes {
                        true => &[][..],
                        false => &self.fills_by[*filament][index],
                    })
                    .map(open),
            );
        }
        strokes
    }
}
