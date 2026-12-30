//! GitHub API client module using reqwest.
//!
//! Provides GitHubClient for GitHub operations,
//! with authentication via `gh auth token`.

mod client;
pub(crate) mod error;
mod event_streams;
mod issue_or_pr;
mod merge_readiness;
#[cfg(test)]
pub(crate) mod mock;
pub(crate) mod post_attempt;
mod pr;
mod pr_base;
mod pr_merge;
mod pr_number;
mod pr_stack;
mod repo;
mod repository_labels;
mod repository_pull_requests;
mod retry_timestamp;
mod review_state;

pub use client::GitHubClient;
pub use error::GitHubError;
pub use event_streams::{EventStream, StreamEvent};
pub use issue_or_pr::{IssueOrPr, IssueOrPrKind, IssueOrPrState};
#[cfg(test)]
pub use mock::{GitHubMockServer, RemoteComment, RemoteTimelineEvent};
pub use pr::{
    BranchPrQuery, CreatePrParams, CreatedPullRequest, PrBodyClient, PrCiState, PrClient,
    PrHeadInfo, PrInfo, PrMergeableState, PrProgressInfo, PrState, UpdatePrBodyParams,
    UpdatePrParams,
};
pub use pr_merge::{AsyncMergeFallback, AsyncMergeResult, MergeResult};
pub use pr_number::PrNumberQuery;
pub use pr_stack::{PrStackClient, PullRequestStack, PullRequestStackEntry};
pub use repo::RepoClient;
pub use repository_pull_requests::OpenPullRequest;
pub(crate) use retry_timestamp::created_at_is_at_or_after_attempt;
pub use review_state::IssueOrPrProgress;
