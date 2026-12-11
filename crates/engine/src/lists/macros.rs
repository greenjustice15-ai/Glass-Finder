//! User macros (`Macros.csv`, Everything 1.5): a name and the search it
//! stands for. `$param:` in the search is the value written after the macro
//! (`mymacro:value`). Expansion: [`crate::query::macros`].

use super::{Table, text};

/// A user macro.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserMacro {
    /// The name, without the colon.
    pub name: String,
    /// The search text; may contain `$param:`.
    pub search: String,
}

/// The macro list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserMacros(pub Vec<UserMacro>);

impl UserMacros {
    /// Reads `Macros.csv` (columns `Name` and `Search`).
    pub fn read(data: &[u8]) -> Self {
        let t = Table::read(data);
        let (Some(name), search) = (t.column(&["Name", "Macro"]), t.column(&["Search"])) else {
            return Self::default();
        };
        Self(
            t.rows
                .iter()
                .map(|r| UserMacro {
                    name: text(r, Some(name)),
                    search: text(r, search),
                })
                .filter(|m| !m.name.trim().is_empty())
                .collect(),
        )
    }

    /// Writes `Macros.csv`.
    pub fn write(&self) -> Vec<u8> {
        Table {
            header: vec!["Name".into(), "Search".into()],
            rows: self
                .0
                .iter()
                .map(|m| vec![m.name.clone(), m.search.clone()])
                .collect(),
        }
        .write(&[0, 1])
    }
}
