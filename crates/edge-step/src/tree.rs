//! The products of a file: which shapes each has, and where an assembly
//! puts it.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::StepError;
use crate::math::Placement;
use crate::part21::{Instance, Value};
use crate::shape::{Reader, Units, is_shape};

/// How deep assemblies may lie in one another, and how many bodies all of
/// them may come to: a few lines are enough to ask for more than there is
/// memory for.
const DEEPEST: usize = 64;
const MOST_BODIES: usize = 100_000;

/// What becomes one volume: a product with a shape of its own, where the
/// assemblies put it.
#[derive(Clone, Debug)]
pub struct Body {
    /// The product's name; empty when it has none.
    pub name: String,
    /// The shapes by number, each with the units it is written in and where
    /// it goes.
    pub shapes: Vec<(u64, Units, Placement)>,
}

/// Two representations and what says how the one lies in the other.
type Related = (u64, u64, u64);

struct Link {
    child: u64,
    /// The representations it ties and how, when it says so.
    placed: Option<Related>,
}

struct Tree<'a> {
    reader: Reader<'a>,
    /// The representations of each product definition.
    of_product: FxHashMap<u64, Vec<u64>>,
    /// Representations said to be the same shape.
    same: FxHashMap<u64, Vec<u64>>,
    /// Representations placed in another without a product saying so.
    nested: FxHashMap<u64, Vec<(u64, Placement)>>,
    links: FxHashMap<u64, Vec<Link>>,
    units: FxHashMap<u64, Units>,
    bodies: Vec<Body>,
}

/// The bodies of a file, in its order.
pub fn bodies(reader: Reader) -> Result<Vec<Body>, StepError> {
    let mut tree = Tree {
        reader,
        of_product: FxHashMap::default(),
        same: FxHashMap::default(),
        nested: FxHashMap::default(),
        links: FxHashMap::default(),
        units: FxHashMap::default(),
        bodies: vec![],
    };
    let data = reader.data;
    // An occurrence (`NEXT_ASSEMBLY_USAGE_OCCURRENCE`) is placed by the
    // relation of two representations that a
    // `CONTEXT_DEPENDENT_SHAPE_REPRESENTATION` ties to it.
    let mut placed: FxHashMap<u64, (u64, u64, u64)> = FxHashMap::default();
    let mut tied: FxHashSet<u64> = FxHashSet::default();
    for &id in &data.order {
        let Some(record) = data.instances[&id].record("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION")
        else {
            continue;
        };
        let (Some(relation), Some(shape)) = (at(&record.values, 0), at(&record.values, 1)) else {
            continue;
        };
        let occurrence = (reader.get(shape)?.record("PRODUCT_DEFINITION_SHAPE"))
            .and_then(|shape| at(&shape.values, 2));
        if let (Some(occurrence), Some(ties)) = (occurrence, relation_of(reader.get(relation)?)) {
            placed.insert(occurrence, ties);
            tied.insert(relation);
        }
    }
    let mut definitions = Vec::new();
    let mut children: FxHashSet<u64> = FxHashSet::default();
    for &id in &data.order {
        let found = &data.instances[&id];
        for record in &found.records {
            match &*record.name {
                "SHAPE_DEFINITION_REPRESENTATION" => {
                    let (Some(shape), Some(representation)) =
                        (at(&record.values, 0), at(&record.values, 1))
                    else {
                        continue;
                    };
                    let definition = (reader.get(shape)?.record("PRODUCT_DEFINITION_SHAPE"))
                        .and_then(|shape| at(&shape.values, 2));
                    if let Some(definition) = definition {
                        tree.of_product
                            .entry(definition)
                            .or_default()
                            .push(representation);
                    }
                }
                "SHAPE_REPRESENTATION_RELATIONSHIP" | "REPRESENTATION_RELATIONSHIP"
                    if !tied.contains(&id) =>
                {
                    tree.relate(found)?;
                }
                "NEXT_ASSEMBLY_USAGE_OCCURRENCE" => {
                    if let (Some(parent), Some(child)) =
                        (at(&record.values, 3), at(&record.values, 4))
                    {
                        children.insert(child);
                        tree.links.entry(parent).or_default().push(Link {
                            child,
                            placed: placed.get(&id).copied(),
                        });
                    }
                }
                name if name.starts_with("PRODUCT_DEFINITION")
                    && (name == "PRODUCT_DEFINITION"
                        || name == "PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS") =>
                {
                    definitions.push(id);
                }
                _ => {}
            }
        }
    }
    for &definition in &definitions {
        if !children.contains(&definition) {
            tree.walk(definition, Placement::HOME, &mut vec![])?;
        }
    }
    if tree.bodies.is_empty() {
        tree.loose()?;
    }
    Ok(tree.bodies)
}

fn at(values: &[Value], at: usize) -> Option<u64> {
    values.get(at).and_then(Value::reference)
}

/// The two representations of a relation and what turns one into the other.
fn relation_of(found: &Instance) -> Option<Related> {
    let record = (found.record("REPRESENTATION_RELATIONSHIP"))
        .or_else(|| found.record("SHAPE_REPRESENTATION_RELATIONSHIP"))
        .filter(|record| record.values.len() >= 4)?;
    let turned = found
        .record("REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION")
        .and_then(|record| record.values.last()?.reference())?;
    Some((at(&record.values, 2)?, at(&record.values, 3)?, turned))
}

impl Tree<'_> {
    fn relate(&mut self, found: &Instance) -> Result<(), StepError> {
        if let Some((first, second, how)) = relation_of(found) {
            // The first lies in the second.
            if let Some(place) = self.between(first, second, how)? {
                let held = self.nested.entry(second).or_default();
                held.push((first, place));
            }
            return Ok(());
        }
        let record = (found.records.iter()).find(|record| record.values.len() >= 4);
        let Some(record) = record else {
            return Ok(());
        };
        if let (Some(a), Some(b)) = (at(&record.values, 2), at(&record.values, 3)) {
            // Only representations: a relation of anything else is no
            // concern of the shape's.
            if self.items(a).is_some() && self.items(b).is_some() {
                self.same.entry(a).or_default().push(b);
                self.same.entry(b).or_default().push(a);
            } else {
                self.reader.get(a)?;
                self.reader.get(b)?;
            }
        }
        Ok(())
    }

    /// The items of a representation and its context.
    fn items(&self, id: u64) -> Option<(Vec<u64>, Option<u64>)> {
        let found = self.reader.get(id).ok()?;
        found.records.iter().find_map(|record| {
            if !record.name.ends_with("REPRESENTATION") {
                return None;
            }
            let [_, Value::List(items), context, ..] = &record.values[..] else {
                return None;
            };
            Some((
                items.iter().filter_map(Value::reference).collect(),
                context.reference(),
            ))
        })
    }

    fn units(&mut self, context: Option<u64>) -> Result<Units, StepError> {
        let Some(context) = context else {
            return Ok(Units::PLAIN);
        };
        if let Some(&held) = self.units.get(&context) {
            return Ok(held);
        }
        let units = self.reader.units(context)?;
        self.units.insert(context, units);
        Ok(units)
    }

    fn units_of(&mut self, representation: u64) -> Result<Units, StepError> {
        let context = self.items(representation).and_then(|(_, context)| context);
        self.units(context)
    }

    /// Where the first of two representations lies in the second, by the
    /// transformation between them.
    fn between(
        &mut self,
        first: u64,
        second: u64,
        how: u64,
    ) -> Result<Option<Placement>, StepError> {
        let found = self.reader.get(how)?;
        if let Some(record) = found.record("ITEM_DEFINED_TRANSFORMATION") {
            let (Some(from), Some(to)) = (at(&record.values, 2), at(&record.values, 3)) else {
                return Ok(None);
            };
            // Each placement is written in the units of its own side.
            let units = [self.units_of(first)?, self.units_of(second)?];
            let from = self.reader.placement(from, units[0])?;
            let to = self.reader.placement(to, units[1])?;
            return Ok(from.inverse().map(|back| to.after(&back)));
        }
        let units = self.units_of(second)?;
        self.reader.placement(how, units).map(Some)
    }

    /// Every representation said to be the same as one, itself first.
    fn all_same(&self, representation: u64) -> Vec<u64> {
        let mut found = vec![representation];
        let mut seen: FxHashSet<u64> = found.iter().copied().collect();
        let mut next = 0;
        while next < found.len() {
            for &other in self.same.get(&found[next]).into_iter().flatten() {
                if seen.insert(other) {
                    found.push(other);
                }
            }
            next += 1;
        }
        found
    }

    /// The shapes of a representation and of what lies in it.
    fn shapes(
        &mut self,
        representation: u64,
        place: Placement,
        above: &mut Vec<u64>,
        found: &mut Vec<(u64, Units, Placement)>,
    ) -> Result<(), StepError> {
        for representation in self.all_same(representation) {
            if above.contains(&representation) {
                return Err(StepError::Text(format!(
                    "#{representation} is a part of itself"
                )));
            }
            if above.len() > DEEPEST || found.len() > MOST_BODIES {
                return Err(StepError::TooMuch);
            }
            above.push(representation);
            let Some((items, context)) = self.items(representation) else {
                above.pop();
                continue;
            };
            let units = self.units(context)?;
            for item in items {
                let instance = self.reader.get(item)?;
                let Some(mapped) = instance.record("MAPPED_ITEM") else {
                    found.push((item, units, place));
                    continue;
                };
                // `name, source, target`: the source's origin goes where the
                // target is.
                let last = mapped.values.len();
                let (Some(source), Some(target)) = (
                    last.checked_sub(2).and_then(|k| at(&mapped.values, k)),
                    last.checked_sub(1).and_then(|k| at(&mapped.values, k)),
                ) else {
                    continue;
                };
                let Some(map) = self.reader.get(source)?.record("REPRESENTATION_MAP") else {
                    continue;
                };
                let (Some(origin), Some(inner)) = (at(&map.values, 0), at(&map.values, 1)) else {
                    continue;
                };
                let inner_units = self.units_of(inner)?;
                let origin = self.reader.placement(origin, inner_units)?;
                let target = self.reader.placement(target, units)?;
                if let Some(back) = origin.inverse() {
                    let place = place.after(&target.after(&back));
                    self.shapes(inner, place, above, found)?;
                }
            }
            let nested = self
                .nested
                .get(&representation)
                .cloned()
                .unwrap_or_default();
            for (inner, within) in nested {
                self.shapes(inner, place.after(&within), above, found)?;
            }
            above.pop();
        }
        Ok(())
    }

    fn walk(
        &mut self,
        definition: u64,
        place: Placement,
        above: &mut Vec<u64>,
    ) -> Result<(), StepError> {
        if above.contains(&definition) {
            return Err(StepError::Text(format!(
                "#{definition} is a part of itself"
            )));
        }
        if above.len() > DEEPEST || self.bodies.len() > MOST_BODIES {
            return Err(StepError::TooMuch);
        }
        above.push(definition);
        let own = self
            .of_product
            .get(&definition)
            .cloned()
            .unwrap_or_default();
        let mut shapes = Vec::new();
        // A product may name its shape twice, by representations that are
        // said to be the same one.
        let mut seen: FxHashSet<u64> = FxHashSet::default();
        for &representation in &own {
            if !seen.contains(&representation) {
                seen.extend(self.all_same(representation));
                self.shapes(representation, place, &mut vec![], &mut shapes)?;
            }
        }
        self.keep_shapes(&mut shapes);
        if !shapes.is_empty() {
            let name = self.name(definition);
            self.bodies.push(Body { name, shapes });
        }
        let links: Vec<(u64, Option<Related>)> = (self.links.get(&definition))
            .into_iter()
            .flatten()
            .map(|link| (link.child, link.placed))
            .collect();
        for (child, placed) in links {
            let mut within = Placement::HOME;
            if let Some((first, second, how)) = placed
                && let Some(found) = self.between(first, second, how)?
            {
                // The first is the child's, or, as a few write it, the
                // assembly's.
                let of = |tree: &Self, definition: u64| -> Vec<u64> {
                    (tree.of_product.get(&definition).into_iter().flatten())
                        .flat_map(|&representation| tree.all_same(representation))
                        .collect()
                };
                let backwards = !of(self, child).contains(&first)
                    && of(self, child).contains(&second)
                    && of(self, definition).contains(&first);
                within = if backwards {
                    found.inverse().unwrap_or(found)
                } else {
                    found
                };
            }
            self.walk(child, place.after(&within), above)?;
        }
        above.pop();
        Ok(())
    }

    /// Leaves out items that have no surface; one that is some solid this
    /// reader does not know stays, for its error.
    fn keep_shapes(&self, shapes: &mut Vec<(u64, Units, Placement)>) {
        shapes.retain(|(id, _, _)| {
            let Ok(found) = self.reader.get(*id) else {
                return true;
            };
            found
                .records
                .iter()
                .any(|record| is_shape(&record.name) || crate::shape::is_unread(&record.name))
        });
    }

    fn name(&self, definition: u64) -> String {
        // The definition's formation, and that one's product.
        let product = (self.reader.get(definition).ok())
            .and_then(|found| {
                found
                    .records
                    .iter()
                    .find_map(|record| at(&record.values, 2))
            })
            .and_then(|formation| self.reader.get(formation).ok())
            .and_then(|found| {
                found
                    .records
                    .iter()
                    .find_map(|record| at(&record.values, 2))
            })
            .and_then(|product| self.reader.get(product).ok())
            .and_then(|found| found.record("PRODUCT"));
        let text = |at: usize| {
            product
                .and_then(|product| product.values.get(at)?.text())
                .filter(|text| !text.is_empty())
        };
        text(1).or_else(|| text(0)).unwrap_or_default().to_owned()
    }

    /// The shapes of a file without products: of every representation that
    /// lies in no other.
    fn loose(&mut self) -> Result<(), StepError> {
        let reader = self.reader;
        let mut inner: FxHashSet<u64> = FxHashSet::default();
        for found in reader.data.instances.values() {
            if let Some(map) = found.record("REPRESENTATION_MAP") {
                inner.extend(at(&map.values, 1));
            }
        }
        inner.extend(self.nested.values().flatten().map(|&(id, _)| id));
        let mut seen: FxHashSet<u64> = FxHashSet::default();
        for &id in &reader.data.order {
            if inner.contains(&id) || seen.contains(&id) || self.items(id).is_none() {
                continue;
            }
            seen.extend(self.all_same(id));
            let mut shapes = Vec::new();
            self.shapes(id, Placement::HOME, &mut vec![], &mut shapes)?;
            self.keep_shapes(&mut shapes);
            if !shapes.is_empty() {
                self.bodies.push(Body {
                    name: String::new(),
                    shapes,
                });
            }
        }
        Ok(())
    }
}
