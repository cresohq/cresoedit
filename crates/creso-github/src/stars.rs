//! Star count of the project's GitHub repository (the GitHub Stars extension).
//!
//! The repository is found from the local Git remotes ([`select_repository`]), the count is
//! read with one `gh api` call ([`GhCli::star_count`](crate::GhCli::star_count)), and
//! [`StarTracker`] decides when to read it again.

mod fetch;
mod remote;
#[cfg(test)]
mod tests;
mod tracker;

pub use fetch::{StarsFailure, parse_star_count};
pub use remote::{GithubRepo, parse_remote_url, select_repository};
pub use tracker::{FetchTicket, REFRESH_INTERVAL, StarTracker, StarsDisplay};
