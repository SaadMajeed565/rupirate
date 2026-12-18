//! Query Builder - allow-listed API query parameters as model
//! queries.
//!
//! An endpoint declares what clients may ask for, one concept class
//! per parameter kind: [`AllowedFilter`] (exact, partial, operator,
//! callback, relation), [`AllowedSort`], [`AllowedInclude`]
//! (relation, count, exists, nested), and [`AllowedField`] for
//! sparse fieldsets, and [`AllowedAppend`] for computed attributes. [`QueryBuilder`] validates the request's
//! `?filter[]=&sort=&include=&fields[]=&append=` parameters against that
//! allow-list: an unlisted name is a typed `400` naming what is
//! allowed, and never reaches SQL, then applies them on top of the
//! framework's own query builder. In the shape of Spatie's
//! `laravel-query-builder`, rebuilt natively in Rust so the
//! allow-list is typed columns and relation methods, not strings.

pub mod append;
pub mod config;
pub mod error;
pub mod field;
pub mod filter;
pub mod include;
pub mod params;
pub mod provider;
pub mod query_builder;
pub mod sort;

pub use append::AllowedAppend;
pub use config::QueryBuilderConfig;
pub use error::{QueryBuilderError, QueryBuilderResult};
pub use field::AllowedField;
pub use filter::{AllowedFilter, FilterValue, FilterValueType, Operator};
pub use include::AllowedInclude;
pub use params::{Limits, ParameterNames, QueryParams};
pub use provider::QueryBuilderServiceProvider;
pub use query_builder::{QueryBuilder, QueryBuilders};
pub use sort::{AllowedSort, SortDirection};
