//! The most a filament flows at a layer height, as its own table says
//! (`filament_adaptive_flow_table`), after the reference's
//! `GCode/AdaptiveFlowTable.cpp`.

/// The rows: a layer height in mm and mm³/s, by height. Empty for no table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlowTable(Vec<[f64; 2]>);

/// The highest layer and the most flow a row can be of.
const MOST: [f64; 2] = [10.0, 1000.0];
/// The places a layer height and a flow are kept to.
const PLACES: [f64; 2] = [1e3, 1e4];

impl FlowTable {
    /// Out of "0.08=4.5 0.12=6". A text that is not all such rows is no
    /// table: a height twice, a number of 0 or less, anything else.
    pub fn read(text: &str) -> Self {
        Self::parsed(text).unwrap_or_default()
    }

    fn parsed(text: &str) -> Option<Self> {
        let number = |text: &str| -> Option<f64> {
            let plain = |byte: u8| byte.is_ascii_digit() || byte == b'.';
            text.bytes().all(plain).then(|| text.parse().ok())?
        };
        let mut table = Self::default();
        for word in text.split_whitespace() {
            let (height, flow) = word.split_once('=')?;
            let height = number(height)?;
            if table.find(height).is_some() || !table.set(height, number(flow)?) {
                return None;
            }
        }
        Some(table)
    }

    /// What is shown where a filament has no table of its own: the flow its
    /// fit gives a line this wide at a few layer heights, or its one limit
    /// at the height printed at (`default_adaptive_flow_rows`).
    pub fn of_filament(fit: &str, limit: f64, height: f64, width: f64, nozzle: f64) -> Self {
        let mut table = Self::default();
        if let Some(fit) = crate::settings::volumetric_fit(fit) {
            for tenths in 2..=7 {
                let height = 0.1 * f64::from(tenths) * nozzle;
                table.set(height, crate::settings::fitted(fit, height, width));
            }
        }
        if table.0.is_empty() {
            // A limit of 0 is none at all.
            table.set(
                if height > 0.0 { height } else { 0.2 },
                if limit > 0.0 { limit } else { MOST[1] },
            );
        }
        table
    }

    /// The rows, by layer height.
    pub fn rows(&self) -> &[[f64; 2]] {
        &self.0
    }

    /// The row of a layer height, when it has one.
    pub fn find(&self, height: f64) -> Option<usize> {
        self.0
            .iter()
            .position(|row| (row[0] - height).abs() < 0.0005)
    }

    /// Sets the flow of a layer height, in the places both are kept to.
    /// False, and nothing changed, for one no row can have.
    pub fn set(&mut self, height: f64, flow: f64) -> bool {
        let row = [0, 1].map(|at| ([height, flow][at] * PLACES[at]).round() / PLACES[at]);
        if [0, 1].iter().any(|&at| {
            let fits = row[at] >= 1.0 / PLACES[at] && row[at] <= MOST[at];
            !fits
        }) {
            return false;
        }
        match self.find(row[0]) {
            Some(found) => self.0[found][1] = row[1],
            None => {
                let at = self.0.partition_point(|other| other[0] < row[0]);
                self.0.insert(at, row);
            }
        }
        true
    }

    /// Takes a row out.
    pub fn remove(&mut self, row: usize) {
        if row < self.0.len() {
            self.0.remove(row);
        }
    }

    /// At a layer height: between two rows by the line through them, past
    /// them the nearest one's. None without a table.
    pub fn at(&self, height: f64) -> Option<f64> {
        let next = self.0.partition_point(|row| row[0] < height);
        Some(
            match (next.checked_sub(1).map(|at| self.0[at]), self.0.get(next)) {
                (None, next) => next?[1],
                (Some([_, flow]), None) => flow,
                (Some([low, less]), Some([high, more])) => {
                    less + (height - low) / (high - low) * (more - less)
                }
            },
        )
    }
}

/// As [`FlowTable::read`] takes it: "0.08=4.5 0.12=6".
impl std::fmt::Display for FlowTable {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (at, [height, flow]) in self.0.iter().enumerate() {
            write!(out, "{}{height}={flow}", if at > 0 { " " } else { "" })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_two_rows_the_flow_is_on_the_line_through_them() {
        let table = FlowTable::read(" 0.2=9 0.12=6\t0.08=4.5 ");
        for (height, flow) in [
            (0.05, 4.5),
            (0.08, 4.5),
            (0.1, 5.25),
            (0.12, 6.0),
            (0.16, 7.5),
            (0.2, 9.0),
            (0.28, 9.0),
        ] {
            assert!((table.at(height).unwrap() - flow).abs() < 1e-9, "{height}");
        }
    }

    #[test]
    fn what_is_not_all_rows_is_no_table() {
        for text in [
            "",
            "0.2",
            "0.2=",
            "0.2=0",
            "0=9",
            "0.2=9 0.2=8",
            "0.2=9 x",
            "0.2=-9",
            "0.2=1e1",
            "0.2=inf",
            "11=9",
            "0.2=1001",
        ] {
            assert_eq!(FlowTable::read(text).at(0.2), None, "{text}");
        }
    }

    #[test]
    fn a_table_is_edited_row_by_row_and_written_as_it_is_read() {
        let mut table = FlowTable::read("0.2=9 0.12=6");
        assert!(table.set(0.16, 7.123_46));
        assert!(table.set(0.2, 10.0));
        assert_eq!(table.to_string(), "0.12=6 0.16=7.1235 0.2=10");
        assert_eq!(FlowTable::read(&table.to_string()), table);
        for (height, flow) in [
            (0.0, 5.0),
            (11.0, 5.0),
            (0.2, 0.0),
            (0.2, 1001.0),
            (f64::NAN, 5.0),
        ] {
            assert!(!table.set(height, flow), "{height} {flow}");
        }
        table.remove(0);
        assert_eq!(table.rows(), [[0.16, 7.1235], [0.2, 10.0]]);
    }

    #[test]
    fn without_a_table_the_rows_are_the_fits_or_the_one_limit() {
        // 100·h² - 10·w² + 5·h·w + h + 20·w - 4 at 0.5 wide.
        let fitted = FlowTable::of_filament("100 -10 5 1 20 -4", 12.0, 0.2, 0.5, 0.4);
        let heights: Vec<f64> = fitted.rows().iter().map(|row| row[0]).collect();
        assert_eq!(heights, [0.08, 0.12, 0.16, 0.2, 0.24, 0.28]);
        assert!((fitted.at(0.2).unwrap() - 8.2).abs() < 1e-9);
        for (limit, height, shown) in [(12.0, 0.16, "0.16=12"), (0.0, 0.0, "0.2=1000")] {
            let plain = FlowTable::of_filament("", limit, height, 0.5, 0.4);
            assert_eq!(plain.to_string(), shown);
        }
    }
}
