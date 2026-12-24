//! The most a filament flows at a layer height, as its own table says
//! (`filament_adaptive_flow_table`), after the reference's
//! `GCode/AdaptiveFlowTable.cpp`.

/// The rows: a layer height in mm and mm³/s, by height. Empty for no table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlowTable(Vec<[f64; 2]>);

impl FlowTable {
    /// Out of "0.08=4.5 0.12=6". A text that is not all such rows is no
    /// table: a height twice, a number of 0 or less, anything else.
    pub fn read(text: &str) -> Self {
        Self::rows(text).map(Self).unwrap_or_default()
    }

    fn rows(text: &str) -> Option<Vec<[f64; 2]>> {
        // Digits and a point, and no more places than are stored.
        let number = |text: &str, places: f64, most: f64| {
            let plain = |byte: u8| byte.is_ascii_digit() || byte == b'.';
            let number: f64 = text.bytes().all(plain).then(|| text.parse().ok())??;
            let number = (number * places).round() / places;
            (number >= 1.0 / places && number <= most).then_some(number)
        };
        let mut rows: Vec<[f64; 2]> = Vec::new();
        for word in text.split_whitespace() {
            let (height, flow) = word.split_once('=')?;
            let row = [number(height, 1e3, 10.0)?, number(flow, 1e4, 1000.0)?];
            if rows.iter().any(|other| (other[0] - row[0]).abs() < 0.0005) {
                return None;
            }
            rows.push(row);
        }
        rows.sort_by(|a, b| a[0].total_cmp(&b[0]));
        Some(rows)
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
}
