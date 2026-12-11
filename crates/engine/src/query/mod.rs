//! The query pipeline (`docs/ARCHITECTURE.md`, section 3.3): search text →
//! syntax tree → resolved tree → plan → parallel evaluation → [`ResultSet`].
//!
//! - [`lex`], [`parse`]: Everything's grammar (PARITY section 1); never fails.
//! - `plan`: compiled matchers, cost order, per-query path passes, refinement.
//! - `eval`: parallel chunked evaluation with cancellation.
//! - [`text`]: folding and pattern matching.
//! - [`value`]: function values (sizes, dates, attributes, comparisons).
//! - [`naive`]: a straightforward reference evaluator for tests.
//!
//! ```
//! use gf_engine::index::store::{Kind, Meta, Name, Store};
//! use gf_engine::query::{CancelToken, Query, SearchOptions};
//!
//! let mut store = Store::default();
//! let c = store.insert_root(Name::new("C:").unwrap(), &Meta::UNKNOWN).unwrap();
//! store.insert(c, Name::new("Report.pdf").unwrap(), Kind::File, &Meta::UNKNOWN).unwrap();
//! let q = Query::parse("report", &SearchOptions::default());
//! let results = q.search(&store, &CancelToken::never()).unwrap();
//! assert_eq!(results.len(), 1);
//! ```

pub mod advanced;
mod eval;
pub mod lex;
pub mod macros;
pub mod naive;
mod options;
pub mod parse;
pub(crate) mod plan;
mod result;
pub mod text;
pub mod value;

pub use eval::CHUNK;
#[doc(hidden)]
pub use eval::{ScanStrategy, set_scan_strategy};
pub use options::{Precedence, SearchOptions};
pub use result::{CancelToken, Cancelled, ResultSet, SearchEpoch};
pub use value::{DateContext, DateOrder};

pub(crate) use eval::derived_values;

/// A derived number that needs no pass ([`parse::NumberProperty::needs_pass`]
/// is false) for one live entry; [`value::UNKNOWN`] where it has none.
pub(crate) fn derived_value(
    store: &crate::index::store::Store,
    entry: crate::index::store::EntryId,
    property: parse::NumberProperty,
) -> u64 {
    eval::direct(store, entry.index(), property)
}

use crate::index::store::Store;
use parse::{Ast, Node};
use std::sync::Arc;

/// A parsed and planned query. Cheap to share across threads.
#[derive(Clone, Debug)]
pub struct Query {
    text: String,
    options: SearchOptions,
    ast: Ast,
    node: Node,
    /// The node the highlighter reads when it is not `node` (a filtered
    /// query highlights only the search box's terms).
    highlight: Option<Node>,
    reorder: bool,
    plan: plan::Plan,
}

impl Query {
    /// Parses, resolves and plans search text. Never fails: malformed syntax
    /// is literal text.
    /// Dates (`dm:today`) are read against the system clock and time zone.
    pub fn parse(text: &str, options: &SearchOptions) -> Self {
        let ast = parse::parse(text, options);
        let node = parse::resolve(&ast, options);
        Self::from_parts(text, options, ast, node)
    }

    /// [`Query::parse`] with dates read against `dates`.
    pub fn parse_at(text: &str, options: &SearchOptions, dates: &DateContext) -> Self {
        let ast = parse::parse(text, options);
        let node = parse::resolve_at(&ast, options, dates);
        Self::from_parts(text, options, ast, node)
    }

    fn from_parts(text: &str, options: &SearchOptions, ast: Ast, node: Node) -> Self {
        // `?no-reorder:` (SYN-011, MOD-036): the last one wins.
        let reorder = ast
            .globals
            .iter()
            .rev()
            .find(|m| m.kind == lex::ModifierKind::Reorder)
            .is_none_or(|m| m.on);
        let plan = plan::build(&node, reorder);
        Self {
            text: text.to_owned(),
            options: *options,
            ast,
            node,
            highlight: None,
            reorder,
            plan,
        }
    }

    /// The search text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The options it was parsed with.
    pub fn options(&self) -> &SearchOptions {
        &self.options
    }

    /// The syntax tree.
    pub fn ast(&self) -> &Ast {
        &self.ast
    }

    /// The resolved tree (every term with its final settings).
    pub fn node(&self) -> &Node {
        &self.node
    }

    /// The terms the highlighter marks: the resolved tree without an active
    /// filter's terms.
    pub fn highlight_node(&self) -> &Node {
        self.highlight.as_ref().unwrap_or(&self.node)
    }

    /// This query restricted to the results of `filter` (an active filter,
    /// FLT-006, D-051): both must match. The filter's terms are not
    /// highlighted. A filter that matches everything changes nothing.
    #[must_use]
    pub fn filtered(mut self, filter: &Query) -> Self {
        if filter.node == Node::All {
            return self;
        }
        let user = std::mem::replace(&mut self.node, Node::All);
        self.node = match &user {
            Node::All => filter.node.clone(),
            _ => Node::And(vec![user.clone(), filter.node.clone()]),
        };
        self.highlight.get_or_insert(user);
        self.reorder &= filter.reorder;
        self.plan = plan::build(&self.node, self.reorder);
        self
    }

    /// True if every match of this query is also a match of `previous`, so
    /// it may be evaluated over `previous`'s results (`repor` → `report`,
    /// `foo` → `foo bar`). Conservative.
    pub fn narrows(&self, previous: &Query) -> bool {
        plan::narrows(&self.node, &previous.node)
    }

    /// Evaluates the query over the whole store.
    pub fn search(&self, store: &Store, cancel: &CancelToken) -> Result<ResultSet, Cancelled> {
        eval::run(store, &self.plan, None, cancel)
    }

    /// Evaluates the query over `previous` only. The caller must know that
    /// this query [narrows](Query::narrows) the one that produced
    /// `previous`; if `previous` was computed on other store content, this
    /// falls back to a full search.
    pub fn search_within(
        &self,
        store: &Store,
        previous: &ResultSet,
        cancel: &CancelToken,
    ) -> Result<ResultSet, Cancelled> {
        let within = previous.is_current(store).then_some(previous);
        eval::run(store, &self.plan, within, cancel)
    }
}

/// What [`Searcher::search`] returns.
#[derive(Clone, Debug)]
pub enum SearchOutcome {
    /// The search finished.
    Complete {
        /// The results.
        results: Arc<ResultSet>,
        /// Evaluated over the previous search's results.
        refined: bool,
    },
    /// A newer search started first; there are no results.
    Cancelled,
}

impl SearchOutcome {
    /// The results, if complete.
    pub fn results(&self) -> Option<&Arc<ResultSet>> {
        match self {
            Self::Complete { results, .. } => Some(results),
            Self::Cancelled => None,
        }
    }
}

/// Search-as-you-type state: remembers the last complete search so the next
/// one can refine it (ARCHITECTURE 3.3, "Incremental refinement").
#[derive(Debug, Default)]
pub struct Searcher {
    last: Option<(Query, Arc<ResultSet>)>,
}

impl Searcher {
    /// A searcher with no history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `query`. When the last complete search ran on the same store
    /// content and `query` narrows it, only its results are evaluated.
    pub fn search(&mut self, store: &Store, query: Query, cancel: &CancelToken) -> SearchOutcome {
        let previous = self
            .last
            .as_ref()
            .filter(|(q, r)| r.is_current(store) && query.narrows(q))
            .map(|(_, r)| r.clone());
        let refined = previous.is_some();
        let run = eval::run(store, &query.plan, previous.as_deref(), cancel);
        match run {
            Ok(r) => {
                let results = Arc::new(r);
                self.last = Some((query, results.clone()));
                SearchOutcome::Complete { results, refined }
            }
            Err(Cancelled) => SearchOutcome::Cancelled,
        }
    }

    /// Forgets the last search.
    pub fn clear(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod function_tests;
#[cfg(test)]
mod modifier_tests;
#[cfg(test)]
mod tests;
