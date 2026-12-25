//! A field as a project's file keeps it (AirbrushField.cpp `to_blob`,
//! `from_blob`): the reference's own form, version 1.2, so that each
//! program reads the other's.

use super::{Codes, Field, MAX_SLOTS, Record};

const MAGIC: &[u8; 4] = b"EABF";
const MAJOR: u16 = 1;
const MINOR: u16 = 2;

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn text(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u32).to_le_bytes());
    out.extend(s.as_bytes());
}

/// A paint: where each triangle's bits begin, then the bits, eight a byte.
fn paint(out: &mut Vec<u8>, codes: &Codes) {
    out.extend((codes.len() as u32).to_le_bytes());
    let mut start = 0_u32;
    for (triangle, code) in codes {
        out.extend(triangle.to_le_bytes());
        out.extend(start.to_le_bytes());
        start += 4 * code.len() as u32;
    }
    out.extend(start.to_le_bytes());
    let mut half = None;
    for (_, code) in codes {
        for digit in code.bytes().rev() {
            let digit = char::from(digit).to_digit(16).unwrap_or(0) as u8;
            match half.take() {
                None => half = Some(digit),
                Some(low) => out.push(low | (digit << 4)),
            }
        }
    }
    out.extend(half);
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take::<1>().map(|[b]| b)
    }
    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_le_bytes)
    }
    fn f64s(&mut self) -> Option<[f64; 3]> {
        let mut out = [0.0; 3];
        for slot in &mut out {
            *slot = f64::from_le_bytes(self.take()?);
        }
        Some(out)
    }
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            v |= u64::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        if n > self.0.len() {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(String::from_utf8_lossy(head).into_owned())
    }
    /// A paint of a mesh of `facets` triangles; none for a damaged one.
    fn paint(&mut self, facets: u32) -> Option<Codes> {
        let n = self.u32()? as usize;
        if n * 8 > self.0.len() {
            return None;
        }
        let mut starts = Vec::with_capacity(n + 1);
        let mut last = None;
        for _ in 0..n {
            let (triangle, start) = (self.u32()?, self.u32()? as usize);
            if triangle >= facets || last.is_some_and(|last| triangle <= last) || start % 4 != 0 {
                return None;
            }
            last = Some(triangle);
            starts.push((triangle, start / 4));
        }
        let bits = self.u32()? as usize;
        let bytes = bits.div_ceil(8);
        if bytes > self.0.len() || !bits.is_multiple_of(4) {
            return None;
        }
        let (head, rest) = self.0.split_at(bytes);
        self.0 = rest;
        let digits = bits / 4;
        let digit = |at: usize| (head[at / 2] >> (4 * (at % 2))) & 15;
        let mut out = Vec::with_capacity(n);
        for (k, (triangle, start)) in starts.iter().enumerate() {
            let end = starts.get(k + 1).map_or(digits, |(_, next)| *next);
            if *start > end || end > digits {
                return None;
            }
            let code: String = (*start..end)
                .rev()
                .map(|at| char::from(b"0123456789ABCDEF"[usize::from(digit(at))]))
                .collect();
            crate::selector::code::parse(&code)?;
            out.push((*triangle, code));
        }
        Some(out)
    }
}

impl Field {
    /// As a project keeps it.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend(MAJOR.to_le_bytes());
        out.extend(MINOR.to_le_bytes());
        out.extend(self.cell.to_le_bytes());
        for v in self.origin {
            out.extend(v.to_le_bytes());
        }
        out.push(self.slots.len() as u8);
        for slot in &self.slots {
            out.extend(i32::from(*slot).to_le_bytes());
        }
        out.push(u8::from(self.anchor.is_some()));
        for v in self.anchor.unwrap_or_default().as_flattened() {
            out.extend(v.to_le_bytes());
        }
        text(&mut out, &self.params);
        let record = &self.record;
        out.extend(record.facets.to_le_bytes());
        out.extend(record.paint_hash.to_le_bytes());
        out.extend((record.owned.len() as u32).to_le_bytes());
        // Each number as how far it is past the one before.
        let mut last = -1;
        for triangle in &record.owned {
            let triangle = i64::from(*triangle);
            varint(&mut out, (triangle - last) as u64);
            last = triangle;
        }
        paint(&mut out, &record.under);
        let mut cells: Vec<_> = self.cells.iter().collect();
        cells.sort_unstable_by_key(|(key, _)| **key);
        out.extend((cells.len() as u32).to_le_bytes());
        let mut last = 0;
        for (key, weights) in cells {
            varint(&mut out, key - last);
            last = *key;
            out.extend(&weights[..self.slots.len()]);
        }
        if record.facets > 0 && record.baked_known {
            text(&mut out, &self.recipe);
            out.push(1);
            paint(&mut out, &record.baked);
        } else if !self.recipe.is_empty() {
            text(&mut out, &self.recipe);
        }
        out
    }

    /// Read back; none for anything damaged, cut short or of a newer kind.
    pub fn from_bytes(bytes: &[u8]) -> Option<Field> {
        let mut r = Reader(bytes);
        if &r.take::<4>()? != MAGIC || r.u16()? != MAJOR {
            return None;
        }
        // The minor version only ever adds.
        r.u16()?;
        let cell = f32::from_le_bytes(r.take()?);
        if !(cell > 0.001 && cell < 100.0) {
            return None;
        }
        let origin = r.f64s()?;
        if origin.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let n = usize::from(r.byte()?);
        if n > MAX_SLOTS {
            return None;
        }
        let mut slots = Vec::with_capacity(n);
        for _ in 0..n {
            let slot = u8::try_from(r.u32()?).ok().filter(|slot| *slot > 0)?;
            slots.push(slot);
        }
        let anchored = r.byte()? != 0;
        let anchor = [r.f64s()?, r.f64s()?];
        let anchor =
            (anchored && anchor.as_flattened().iter().all(|v| v.is_finite())).then_some(anchor);
        let params = r.text()?;
        let (facets, paint_hash) = (r.u32()?, r.u64()?);
        let count = r.u32()?;
        if count > facets || count as usize > r.0.len() {
            return None;
        }
        let mut owned = Vec::with_capacity(count as usize);
        let mut last = -1_i64;
        for _ in 0..count {
            let step = i64::try_from(r.varint()?).ok().filter(|step| *step > 0)?;
            last = last
                .checked_add(step)
                .filter(|at| *at < i64::from(facets))?;
            owned.push(last as u32);
        }
        let under = r.paint(facets)?;
        let count = r.u32()? as usize;
        if count.saturating_mul(1 + n) > r.0.len() {
            return None;
        }
        let mut field = Field {
            cell,
            origin,
            slots,
            anchor,
            params,
            record: Record {
                owned,
                under,
                paint_hash,
                facets,
                ..Record::default()
            },
            ..Field::default()
        };
        let mut key = 0_u64;
        for at in 0..count {
            let step = r.varint()?;
            if at > 0 && step == 0 {
                return None;
            }
            key = key.checked_add(step)?;
            let mut weights = [0; MAX_SLOTS];
            for weight in &mut weights[..n] {
                *weight = r.byte()?;
            }
            if weights.iter().map(|w| u32::from(*w)).sum::<u32>() > 255 || key & 7 > 5 {
                return None;
            }
            field.set(key, weights);
        }
        // What later versions added: damage there loses only that.
        if let Some(recipe) = r.text() {
            field.recipe = recipe;
            if facets > 0
                && r.byte() == Some(1)
                && let Some(baked) = r.paint(facets)
            {
                field.record.baked = baked;
                field.record.baked_known = true;
            }
        }
        Some(field)
    }
}
