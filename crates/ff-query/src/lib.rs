//! Everything-compatible + modern DSL query parser for FastFinder.

pub mod ast;
pub mod parser;

pub use ast::{Clause, OrGroup, Query, SizeFilter, Term, TimeFilter};
pub use parser::parse_query;
