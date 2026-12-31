//! Finding library shapes by name, by other words for the same thing and by pack name.

use super::{PACKS, ShapeDef};

/// The shapes every word of `query` appears in (case ignored), best first: the query is the
/// name, the name starts with the first word, the name contains it, then the rest. Ties keep
/// the catalogue's order. A query with no words finds nothing.
pub fn search(query: &str) -> Vec<&'static ShapeDef> {
    rank(
        query,
        PACKS
            .iter()
            .flat_map(|p| p.shapes.iter().map(|s| (s, p.name))),
    )
}

/// [`search`] over `(shape, pack name)` pairs.
fn rank<'a>(
    query: &str,
    shapes: impl Iterator<Item = (&'a ShapeDef, &'a str)>,
) -> Vec<&'a ShapeDef> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let Some(first) = words.first() else {
        return Vec::new();
    };
    let whole = words.join(" ");
    let mut found: Vec<(u8, &ShapeDef)> = shapes
        .filter_map(|(shape, pack)| {
            let name = shape.name.to_lowercase();
            let text = format!("{name} {} {}", shape.words, pack).to_lowercase();
            if !words.iter().all(|w| text.contains(w)) {
                return None;
            }
            let rank = if name == whole {
                0
            } else if name.starts_with(first) {
                1
            } else if name.contains(first) {
                2
            } else {
                3
            };
            Some((rank, shape))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, shape)| shape).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(query: &str) -> Vec<&'static str> {
        search(query).into_iter().map(|s| s.name).collect()
    }

    #[test]
    fn matches_name_words_and_pack() {
        for query in [
            "database",
            "cylinder",
            "sql storage",
            "DaTaBaSe",
            "  data   base  ",
        ] {
            assert!(names(query).contains(&"Database"), "{query}");
        }
        assert!(names("multi document").contains(&"Multi-document"));
        assert!(names("flowchart").len() >= 12);
    }

    #[test]
    fn nothing_for_spaces_plurals_or_nonsense() {
        for query in ["", "   ", "databases", "zzz"] {
            assert!(names(query).is_empty(), "{query}");
        }
    }

    #[test]
    fn a_shape_named_by_the_query_comes_first() {
        assert_eq!(names("database")[0], "Database");
        assert_eq!(names("decision")[0], "Decision");
        assert_eq!(names("data")[..2], ["Data", "Database"]);
    }

    #[test]
    fn ranks_exact_then_prefix_then_inside_then_other_words() {
        const fn def(name: &'static str, words: &'static str) -> ShapeDef {
            ShapeDef {
                name,
                words,
                ..ShapeDef::DEFAULT
            }
        }
        let shapes = [
            def("Cylinder", "data"),
            def("Stored data", ""),
            def("Database", ""),
            def("Big data", ""),
            def("Data", ""),
            def("Datum data", ""),
        ];
        let found = rank("data", shapes.iter().map(|s| (s, "Pack")));
        let names: Vec<_> = found.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "Data",
                "Database",
                "Stored data",
                "Big data",
                "Datum data",
                "Cylinder"
            ]
        );
    }
}
