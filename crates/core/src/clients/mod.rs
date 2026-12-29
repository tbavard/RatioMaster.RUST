//! Client emulation: profiles, identities and listening ports.

pub mod catalog;
pub mod identity;
pub mod memory_scan;
pub mod ports;
pub mod profile;

pub use catalog::{ClientCatalog, ClientFamily, DEFAULT_CLIENT_NAME};
pub use identity::ClientIdentity;
pub use profile::ClientProfile;
