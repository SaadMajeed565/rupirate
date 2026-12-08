//! A sheet of rows, each row a list of cell values as strings.

use std::collections::HashMap;

/// A sheet of rows, each row a list of cell values as strings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sheet {
    /// The sheet's name (CSV files always use `"Sheet1"`).
    pub name: String,
    /// Rows of cell values.
    pub rows: Vec<Vec<String>>,
}

impl Sheet {
    /// Create a sheet from rows.
    pub fn new(name: impl Into<String>, rows: Vec<Vec<String>>) -> Self {
        Self {
            name: name.into(),
            rows,
        }
    }

    /// Interpret the first row as headers and return the remaining rows
    /// as maps from header name to cell value.
    ///
    /// Rows shorter than the header row get empty strings for the missing
    /// cells; cells past the last header are dropped. When a header name
    /// repeats, the last column with that name wins.
    pub fn rows_as_maps(&self) -> Vec<HashMap<String, String>> {
        let mut out = Vec::new();
        let mut rows = self.rows.iter();
        let Some(headers) = rows.next() else {
            return out;
        };
        for row in rows {
            let mut map = HashMap::new();
            for (i, header) in headers.iter().enumerate() {
                let value = row.get(i).cloned().unwrap_or_default();
                map.insert(header.clone(), value);
            }
            out.push(map);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rows() -> Vec<Vec<String>> {
        vec![
            vec!["name".to_string(), "age".to_string(), "city".to_string()],
            vec!["Ada".to_string(), "36".to_string(), "London".to_string()],
            vec![
                "Grace".to_string(),
                "28".to_string(),
                "New York".to_string(),
            ],
        ]
    }

    #[test]
    fn rows_as_maps_uses_the_first_row_as_headers() {
        let sheet = Sheet::new("S", sample_rows());
        let maps = sheet.rows_as_maps();
        assert_eq!(maps.len(), 2);
        assert_eq!(maps[0]["name"], "Ada");
        assert_eq!(maps[0]["age"], "36");
        assert_eq!(maps[1]["city"], "New York");
    }

    #[test]
    fn rows_as_maps_on_an_empty_sheet_is_empty() {
        assert!(Sheet::new("S", vec![]).rows_as_maps().is_empty());
    }

    #[test]
    fn rows_as_maps_pads_short_rows_and_drops_extra_cells() {
        let sheet = Sheet::new(
            "S",
            vec![
                vec!["a".to_string(), "b".to_string()],
                vec!["1".to_string()],
                vec!["2".to_string(), "3".to_string(), "4".to_string()],
            ],
        );
        let maps = sheet.rows_as_maps();
        assert_eq!(maps[0]["a"], "1");
        assert_eq!(maps[0]["b"], "");
        assert_eq!(maps[1]["a"], "2");
        assert_eq!(maps[1]["b"], "3");
        assert!(!maps[1].contains_key("4"));
    }

    #[test]
    fn rows_as_maps_with_duplicate_headers_keeps_the_last_value() {
        let sheet = Sheet::new(
            "S",
            vec![
                vec!["a".to_string(), "a".to_string()],
                vec!["1".to_string(), "2".to_string()],
            ],
        );
        let maps = sheet.rows_as_maps();
        assert_eq!(maps[0]["a"], "2");
    }
}
