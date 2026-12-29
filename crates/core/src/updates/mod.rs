//! Release discovery on GitHub.

pub mod github;
pub mod semver;

pub use github::{
    GitHubReleaseClient, HttpGet, HttpResponse, ReleaseAsset, ReleaseInfo, UpdateError, UpdatePlatform, check,
};
pub use semver::SemanticVersion;
