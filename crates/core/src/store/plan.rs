//! What a statement does, for the tests that count its work.

use super::{Db, STEPS, migrate};
use std::path::Path;

impl Db {
    /// A journal with nothing in it, for the tests of a query.
    pub fn empty() -> Self {
        let db = Self::open(Path::new(":memory:"), "").unwrap();
        migrate(&db, STEPS).unwrap();
        db
    }

    /// Whether a statement opens the rows of a table, or has all it needs from the indexes.
    pub fn opens(&self, sql: &str, table: &str) -> bool {
        let root = self.one::<i64>("SELECT rootpage FROM sqlite_schema WHERE name = ?1", [table]).unwrap();
        let mut plan = self.0.prepare(&format!("EXPLAIN {sql}")).unwrap();
        let step = |row: &rusqlite::Row| Ok((row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?));
        let steps = plan.raw_query().mapped(step).collect::<rusqlite::Result<Vec<_>>>().unwrap();
        let on = |of: i64| steps.iter().any(|(name, on, page)| name == "OpenRead" && *on == of && Some(*page) == root);
        steps.iter().any(|(name, of, _)| name == "Column" && on(*of))
    }

    /// How a statement finds its rows, in the words of SQLite.
    pub fn plan(&self, sql: &str) -> String {
        let mut plan = self.0.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        plan.raw_query().mapped(|row| row.get::<_, String>(3)).collect::<rusqlite::Result<Vec<_>>>().unwrap().join("; ")
    }
}
