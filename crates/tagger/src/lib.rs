pub mod client;
pub mod scorer;
pub mod tagger;

pub use client::{DiscogsConfig, DiscogsHttpClient};
pub use scorer::{AUTO_ACCEPT_THRESHOLD, DURATION_TOLERANCE_MS, DefaultReleaseMatcher};
pub use tagger::{AutoTagger, build_release_patches};
