//! Top-level tables the core does not own.
//!
//! An optional extension keeps its settings in a table of the configuration
//! file, for example `[agents]`. The core never interprets such a table. It
//! keeps a bounded copy so the extension can read its own table with its own
//! strict schema, and a table that does not fit that schema disables the
//! extension instead of failing the whole configuration.
//!
//! Only tables are kept: a stray key of any other type is not an extension's
//! table and is ignored as before.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};

/// Most tables kept. A configuration has a handful of extensions; the rest of
/// an unusually large file is ignored rather than copied.
pub const MAX_EXTENSION_TABLES: usize = 32;

/// The unrecognised top-level tables of a configuration, by name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtensionTables(BTreeMap<String, toml::Table>);

impl ExtensionTables {
    /// The table called `name`, if the configuration has one.
    pub fn get(&self, name: &str) -> Option<&toml::Table> {
        self.0.get(name)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}

impl<'de> Deserialize<'de> for ExtensionTables {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Tables;

        impl<'de> Visitor<'de> for Tables {
            type Value = ExtensionTables;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("the remaining top-level entries of a configuration")
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                mut entries: A,
            ) -> Result<Self::Value, A::Error> {
                let mut tables = BTreeMap::new();
                while let Some((name, value)) =
                    entries.next_entry::<String, toml::Value>()?
                {
                    // Always drain the entry; keep it only when it is a table
                    // and there is still room.
                    if let toml::Value::Table(table) = value {
                        if tables.len() < MAX_EXTENSION_TABLES {
                            tables.insert(name, table);
                        }
                    }
                }
                Ok(ExtensionTables(tables))
            }
        }

        deserializer.deserialize_map(Tables)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, serde::Deserialize)]
    struct Document {
        #[serde(default)]
        known: bool,
        #[serde(flatten)]
        rest: ExtensionTables,
    }

    fn parse(text: &str) -> Document {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn unrecognised_tables_are_kept_and_recognised_keys_are_not() {
        let document = parse("known = true\n[agents]\nenabled = true\n[other]\nx = 1\n");
        assert!(document.known);
        let names: Vec<_> = document.rest.names().collect();
        assert_eq!(names, ["agents", "other"]);
        assert_eq!(
            document
                .rest
                .get("agents")
                .and_then(|t| t["enabled"].as_bool()),
            Some(true)
        );
        assert!(document.rest.get("known").is_none());
        assert!(document.rest.get("missing").is_none());
    }

    #[test]
    fn stray_keys_that_are_not_tables_are_ignored() {
        let document = parse("surprise = 1\nname = 'x'\nlist = [1, 2]\n[agents]\n");
        assert_eq!(document.rest.len(), 1);
        assert!(document.rest.get("agents").is_some());
    }

    #[test]
    fn a_configuration_without_extensions_has_none() {
        assert!(parse("").rest.is_empty());
        assert_eq!(ExtensionTables::default(), parse("known = false").rest);
    }

    #[test]
    fn the_number_of_kept_tables_is_bounded() {
        let mut text = String::new();
        for index in 0..MAX_EXTENSION_TABLES + 10 {
            text.push_str(&format!("[table-{index:03}]\nvalue = {index}\n"));
        }
        let document = parse(&text);
        assert_eq!(document.rest.len(), MAX_EXTENSION_TABLES);
    }

    #[test]
    fn a_table_keeps_its_nested_structure_for_the_extension_to_read() {
        let document =
            parse("[agents]\nenabled = true\n[agents.nested]\nlist = [1, 2]\n");
        let table = document.rest.get("agents").unwrap();
        assert_eq!(table["nested"]["list"].as_array().map(Vec::len), Some(2));
    }
}
