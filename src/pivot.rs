//! Adds up the leaves of a pivot into its lines: a line for each value of each level of
//! its rows, with a cell for each value of its columns, and the totals of both.
//!
//!   leaf      a row of the dataset grouped by every row and column of the pivot, with
//!             the parts of each measure that add up across leaves; see `leaves()` in
//!             prelude.lua, e.g. { region = "EMEA", year = 2026, _s1 = 1200, _n1 = 30 }
//!   path      the values of a line's levels of rows, e.g. ["EMEA", "UK"]; the grand
//!             total's path is empty
//!   column    the values of a cell's columns, e.g. [2026]; `None` is the total across
//!
//! A sum or count adds up the leaves under a cell. An average at any level divides the
//! sum of the leaves under it by their count.

use std::cmp::Ordering;
use std::collections::HashMap;

use serde_json::{Map, Value as Json};

use crate::report::{How, Pivot};

#[derive(Clone, Copy, Default)]
struct Parts {
    sum: f64,
    count: f64,
    low: Option<f64>,
    high: Option<f64>,
}

impl Parts {
    /// The parts of measure `place`, 1-based, of `leaf`.
    /// NOTE: kept in step with `leaves()` in prelude.lua, which names these columns.
    fn leaf(leaf: &Map<String, Json>, place: usize) -> Parts {
        let number = |prefix: &str| leaf.get(&format!("{prefix}{place}")).and_then(Json::as_f64);
        Parts {
            sum: number("_s").unwrap_or(0.0),
            count: number("_n").unwrap_or(0.0),
            low: number("_lo"),
            high: number("_hi"),
        }
    }

    fn add(&mut self, other: &Parts) {
        self.sum += other.sum;
        self.count += other.count;
        self.low = match (self.low, other.low) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.high = match (self.high, other.high) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
    }

    fn value(&self, how: How) -> Option<f64> {
        match how {
            How::Sum => Some(self.sum),
            How::Count => Some(self.count),
            How::Avg => (self.count > 0.0).then(|| self.sum / self.count),
            How::Min => self.low,
            How::Max => self.high,
        }
    }
}

pub struct Line {
    pub path: Vec<Json>,
    /// The cells by column, then by measure, with the total across last if the pivot
    /// has columns and totals.
    pub cells: Vec<Option<f64>>,
    /// Whether no level of rows is under it.
    pub leaf: bool,
}

pub struct Cells {
    /// The values of the columns, in order.
    pub columns: Vec<Vec<Json>>,
    /// Whether the cells of each line end with the total across its columns.
    pub across: bool,
    /// The lines, each followed by those under it, and the grand total last.
    pub lines: Vec<Line>,
}

/// Orders values for lines and columns: numbers by size, then text in byte order, then
/// nulls.
pub fn order(a: &Json, b: &Json) -> Ordering {
    match (a, b) {
        (Json::Number(a), Json::Number(b)) => a.as_f64().partial_cmp(&b.as_f64()).unwrap_or(Ordering::Equal),
        (Json::Null, Json::Null) => Ordering::Equal,
        (Json::Null, _) => Ordering::Greater,
        (_, Json::Null) => Ordering::Less,
        (Json::Number(_), _) => Ordering::Less,
        (_, Json::Number(_)) => Ordering::Greater,
        (a, b) => text(a).cmp(&text(b)),
    }
}

fn text(value: &Json) -> String {
    match value {
        Json::String(text) => text.clone(),
        Json::Null => String::new(),
        other => other.to_string(),
    }
}

fn key(values: &[Json]) -> String {
    Json::Array(values.to_vec()).to_string()
}

pub fn cells(pivot: &Pivot, leaves: &[Map<String, Json>]) -> Cells {
    let measures = pivot.values.len();
    let value = |leaf: &Map<String, Json>, name: &String| leaf.get(name).cloned().unwrap_or(Json::Null);
    let mut columns: Vec<Vec<Json>> = Vec::new();
    let mut known = HashMap::new();
    // The parts of each measure, by the key of a line's path, then of a column.
    let mut sums: HashMap<(String, Option<String>), Vec<Parts>> = HashMap::new();
    let mut paths: Vec<Vec<Json>> = Vec::new();
    let mut seen = HashMap::new();
    for leaf in leaves {
        let column: Vec<Json> = pivot.columns.iter().map(|name| value(leaf, name)).collect();
        let column_key = key(&column);
        if !known.contains_key(&column_key) {
            known.insert(column_key.clone(), ());
            columns.push(column);
        }
        let parts: Vec<Parts> = (1..=measures).map(|place| Parts::leaf(leaf, place)).collect();
        let path: Vec<Json> = pivot.rows.iter().map(|name| value(leaf, name)).collect();
        for depth in 0..=path.len() {
            let prefix = &path[..depth];
            let prefix_key = key(prefix);
            if seen.insert(prefix_key.clone(), ()).is_none() {
                paths.push(prefix.to_vec());
            }
            for column in [Some(column_key.clone()), None] {
                let cell = sums
                    .entry((prefix_key.clone(), column))
                    .or_insert_with(|| vec![Parts::default(); measures]);
                for (sum, part) in cell.iter_mut().zip(&parts) {
                    sum.add(part);
                }
            }
        }
    }
    columns.sort_by(|a, b| {
        a.iter()
            .zip(b)
            .map(|(a, b)| order(a, b))
            .find(|ordering| *ordering != Ordering::Equal)
            .unwrap_or(Ordering::Equal)
    });
    // Each path comes before the paths under it, and siblings in order.
    paths.sort_by(|a, b| {
        for (a, b) in a.iter().zip(b) {
            match order(a, b) {
                Ordering::Equal => continue,
                ordering => return ordering,
            }
        }
        a.len().cmp(&b.len())
    });
    let across = !pivot.columns.is_empty() && pivot.totals;
    let line = |path: &[Json]| {
        let path_key = key(path);
        let mut cells = Vec::new();
        let mut wanted: Vec<Option<String>> = if pivot.columns.is_empty() {
            vec![None]
        } else {
            columns.iter().map(|column| Some(key(column))).collect()
        };
        if across {
            wanted.push(None);
        }
        for column in wanted {
            let parts = sums.get(&(path_key.clone(), column));
            for (place, (_, how)) in pivot.values.iter().enumerate() {
                cells.push(parts.and_then(|parts| parts[place].value(*how)));
            }
        }
        Line {
            path: path.to_vec(),
            cells,
            leaf: path.len() == pivot.rows.len(),
        }
    };
    let mut lines: Vec<Line> = paths
        .iter()
        .filter(|path| !path.is_empty())
        .map(|path| line(path))
        .collect();
    if pivot.totals || pivot.rows.is_empty() {
        lines.push(line(&[]));
    }
    Cells { columns, across, lines }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn leaf(region: &str, country: &str, year: i64, sum: f64, count: f64) -> Map<String, Json> {
        let Json::Object(map) = json!({ "region": region, "country": country, "year": year, "_s1": sum, "_n1": count, "_s2": sum, "_n2": count })
        else {
            unreachable!()
        };
        map
    }

    fn pivot() -> Pivot {
        Pivot {
            from: "data".to_string(),
            rows: vec!["region".to_string(), "country".to_string()],
            columns: vec!["year".to_string()],
            values: vec![("amount".to_string(), How::Sum), ("amount".to_string(), How::Avg)],
            totals: true,
            heat: false,
            open: 1,
        }
    }

    #[test]
    fn levels_add_up_and_averages_weigh_their_counts() {
        let leaves = vec![
            leaf("EMEA", "UK", 2025, 100.0, 4.0),
            leaf("EMEA", "FR", 2025, 50.0, 1.0),
            leaf("EMEA", "UK", 2026, 30.0, 1.0),
            leaf("APAC", "JP", 2026, 10.0, 2.0),
        ];
        let cells = cells(&pivot(), &leaves);
        assert_eq!(cells.columns, vec![vec![json!(2025)], vec![json!(2026)]]);
        let paths: Vec<String> = cells.lines.iter().map(|line| key(&line.path)).collect();
        assert_eq!(
            paths,
            [
                "[\"APAC\"]",
                "[\"APAC\",\"JP\"]",
                "[\"EMEA\"]",
                "[\"EMEA\",\"FR\"]",
                "[\"EMEA\",\"UK\"]",
                "[]"
            ]
        );
        let emea = &cells.lines[2];
        // 2025 sum, avg; 2026 sum, avg; total sum, avg.
        assert_eq!(
            emea.cells,
            vec![Some(150.0), Some(30.0), Some(30.0), Some(30.0), Some(180.0), Some(30.0)]
        );
        let total = cells.lines.last().unwrap();
        assert_eq!(total.cells[4], Some(190.0));
        assert_eq!(total.cells[5], Some(190.0 / 8.0));
        assert!(!emea.leaf && cells.lines[3].leaf);
    }

    #[test]
    fn a_cell_with_no_leaves_is_empty() {
        let leaves = vec![leaf("EMEA", "UK", 2025, 1.0, 1.0), leaf("APAC", "JP", 2026, 2.0, 1.0)];
        let cells = cells(&pivot(), &leaves);
        let apac = &cells.lines[0];
        assert_eq!(apac.cells[0], None);
        assert_eq!(apac.cells[2], Some(2.0));
    }
}
