//! Domain: models, validation, country table and the application service. No AWS, no HTTP.
//! Shapes must match docs/openapi.yaml.
pub mod cities;
pub mod countries;
pub mod error;
pub mod extract;
pub mod facts;
pub mod flags;
pub mod ground;
pub mod models;
pub mod pool;
pub mod ports;
pub mod store;
pub mod svc;
pub mod validate;

pub use error::{ApiError, ApiResult};
pub use models::*;
pub use svc::{App, Identity};
