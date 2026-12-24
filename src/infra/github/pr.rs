//! Pull request operations.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::client::GitHubClient;
use super::error::{GitHubError, Result};
use super::merge_readiness::ready_to_merge_since;

/// Parameters for creating a pull request.
#[derive(Debug, Clone)]
pub struct CreatePrParams {
    pub owner: String,
    pub repo: String,
    pub title: String,
    pub body: String,
    pub head: String,
    pub base: Option<String>,
    pub draft: bool,
}

/// PR state from GitHub API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrState {
    Open,
    Closed,
    Merged,
}

/// PR information from GitHub API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrInfo {
    pub number: u64,
    pub title: String,
    pub state: PrState,
    pub url: String,
    /// GitHub's merge time, used to compare with persisted agent status timestamps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_at: Option<DateTime<Utc>>,
}

/// Information returned when GitHub creates a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedPullRequest {
    pub number: u64,
    pub url: String,
}

/// Aggregated check status for a pull request's latest commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrCiState {
    Waiting,
    InProgress,
    Successful,
    Failed,
    Unknown,
}

/// Pull request details used by the agent watch progress pane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrProgressInfo {
    pub pull_request: PrInfo,
    pub ci_state: PrCiState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mergeable: Option<PrMergeableState>,
    /// When the pull request left the open state, whether merged or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<DateTime<Utc>>,
    /// Since when nothing but the user's merge has been left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_to_merge_since: Option<DateTime<Utc>>,
}

/// GitHub's current mergeability assessment for a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PrMergeableState {
    Mergeable,
    Conflicting,
    Unknown,
}

/// Pull request details and head commit SHA used by the watch-web header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrHeadInfo {
    pub pull_request: PrInfo,
    pub head_sha: Option<String>,
}

/// Parameters for updating a pull request.
#[derive(Debug, Clone)]
pub struct UpdatePrParams {
    pub owner: String,
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub body: String,
}

/// Parameters for updating only a pull request body.
#[derive(Debug, Clone)]
pub struct UpdatePrBodyParams {
    pub owner: String,
    pub repo: String,
    pub number: u64,
    pub body: String,
}

/// Query parameter for batch PR lookup across repos and branches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchPrQuery {
    pub owner: String,
    pub repo: String,
    pub branch: String,
}

impl BranchPrQuery {
    /// Returns the map key used for this query.
    pub fn key(&self) -> (String, String, String) {
        (self.owner.clone(), self.repo.clone(), self.branch.clone())
    }
}

/// Trait for pull request operations.
pub trait PrClient: Send + Sync {
    /// Create a pull request and return its number and URL.
    async fn create_pull_request(&self, params: CreatePrParams) -> Result<CreatedPullRequest>;

    /// Update a pull request's title and body, return its URL.
    async fn update_pull_request(&self, params: UpdatePrParams) -> Result<String>;

    /// Get PR state for a branch. Returns None if no PR exists.
    async fn get_pr_for_branch(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
    ) -> Result<Option<PrInfo>>;

    /// Get an open PR for a branch. Returns None if no open PR exists.
    async fn get_open_pr_for_branch(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
    ) -> Result<Option<PrInfo>>;
}

/// Pull request body operations that do not alter its title.
pub trait PrBodyClient: Send + Sync {
    /// Get the body of a pull request.
    async fn get_pull_request_body(&self, owner: &str, repo: &str, number: u64) -> Result<String>;

    /// Update only a pull request's body, return its URL.
    async fn update_pull_request_body(&self, params: UpdatePrBodyParams) -> Result<String>;
}

/// REST API response for PR create/update/list.
#[derive(Debug, Deserialize)]
struct PrResponse {
    number: u64,
    title: Option<String>,
    state: Option<String>,
    html_url: Option<String>,
    merged_at: Option<String>,
    body: Option<String>,
    head: Option<PrHeadResponse>,
}

#[derive(Debug, Deserialize)]
struct PrHeadResponse {
    repo: Option<PrHeadRepoResponse>,
}

#[derive(Debug, Deserialize)]
struct PrHeadRepoResponse {
    full_name: String,
}

impl PrClient for GitHubClient {
    async fn create_pull_request(&self, params: CreatePrParams) -> Result<CreatedPullRequest> {
        // If base is not specified, resolve it via the GitHub API (see find_base_branch).
        let base = match &params.base {
            Some(b) => b.clone(),
            None => crate::infra::git::find_base_branch(&params.owner, &params.repo, self).await,
        };

        let mut payload = serde_json::json!({
            "title": params.title,
            "body": params.body,
            "head": params.head,
            "base": base,
        });

        if params.draft {
            payload["draft"] = serde_json::json!(true);
        }

        let route = format!("/repos/{}/{}/pulls", params.owner, params.repo);
        let pr: PrResponse = self.rest_post(&route, &payload).await?;

        let url = pr.html_url.ok_or(GitHubError::MissingPrUrl)?;

        Ok(CreatedPullRequest {
            number: pr.number,
            url,
        })
    }

    async fn update_pull_request(&self, params: UpdatePrParams) -> Result<String> {
        let route = format!(
            "/repos/{}/{}/pulls/{}",
            params.owner, params.repo, params.number
        );
        let payload = serde_json::json!({
            "title": params.title,
            "body": params.body,
        });

        let pr: PrResponse = self.rest_patch(&route, &payload).await?;

        pr.html_url.ok_or_else(|| GitHubError::MissingPrUrl.into())
    }

    async fn get_pr_for_branch(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
    ) -> Result<Option<PrInfo>> {
        let route = format!("/repos/{owner}/{repo}/pulls");
        let head = format!("{owner}:{branch}");
        let pulls: Vec<PrResponse> = self
            .rest_get_with_query(&route, &[("head", &head), ("state", "all")])
            .await?;

        let Some(pr) = pulls.into_iter().next() else {
            return Ok(None);
        };

        Ok(Some(pr_info_from_response(pr)))
    }

    async fn get_open_pr_for_branch(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
    ) -> Result<Option<PrInfo>> {
        let route = format!("/repos/{owner}/{repo}/pulls");
        let head = format!("{owner}:{branch}");
        let pulls: Vec<PrResponse> = self
            .rest_get_with_query(&route, &[("head", &head), ("state", "open")])
            .await?;

        let expected_repository = format!("{owner}/{repo}");
        Ok(pulls
            .into_iter()
            .find(|pr| {
                pr.head
                    .as_ref()
                    .and_then(|head| head.repo.as_ref())
                    .is_some_and(|repo| repo.full_name.eq_ignore_ascii_case(&expected_repository))
            })
            .map(pr_info_from_response))
    }
}

fn pr_info_from_response(pr: PrResponse) -> PrInfo {
    let state = if pr.merged_at.is_some() {
        PrState::Merged
    } else {
        match pr.state.as_deref() {
            Some("open") => PrState::Open,
            Some("closed") => PrState::Closed,
            _ => PrState::Closed,
        }
    };

    PrInfo {
        number: pr.number,
        title: pr.title.unwrap_or_default(),
        state,
        url: pr.html_url.unwrap_or_default(),
        merged_at: parse_timestamp(pr.merged_at.as_deref()),
    }
}

impl PrBodyClient for GitHubClient {
    async fn get_pull_request_body(&self, owner: &str, repo: &str, number: u64) -> Result<String> {
        let route = format!("/repos/{owner}/{repo}/pulls/{number}");
        let pr: PrResponse = self.rest_get(&route).await?;
        Ok(pr.body.unwrap_or_default())
    }

    async fn update_pull_request_body(&self, params: UpdatePrBodyParams) -> Result<String> {
        let route = format!(
            "/repos/{}/{}/pulls/{}",
            params.owner, params.repo, params.number
        );
        let payload = serde_json::json!({ "body": params.body });
        let pr: PrResponse = self.rest_patch(&route, &payload).await?;
        pr.html_url.ok_or_else(|| GitHubError::MissingPrUrl.into())
    }
}

/// Maximum number of branch queries per single GraphQL request.
/// GitHub GraphQL API has complexity limits; 50 branches keeps us well within bounds.
const BATCH_SIZE: usize = 50;
pub(super) const PR_PROGRESS_FIELDS: &str = "number title state url mergedAt closedAt headRefOid mergeable isDraft createdAt reviewDecision reviewRequests(first: 100) { nodes { requestedReviewer { __typename } } } latestOpinionatedReviews(first: 100, writersOnly: true) { nodes { state submittedAt author { __typename } } } timelineItems(last: 1, itemTypes: [READY_FOR_REVIEW_EVENT]) { nodes { ... on ReadyForReviewEvent { createdAt } } } commits(last: 1) { nodes { commit { statusCheckRollup { state contexts(first: 100) { nodes { ... on CheckRun { completedAt } ... on StatusContext { createdAt } } } } } } }";

#[derive(Clone, Copy)]
enum BranchPrQueryFields {
    Basic,
    Head,
    Progress,
}

impl BranchPrQueryFields {
    fn selection(self) -> &'static str {
        match self {
            Self::Basic => "number title state url mergedAt",
            Self::Head => "number title state url mergedAt headRefOid",
            Self::Progress => PR_PROGRESS_FIELDS,
        }
    }
}

impl GitHubClient {
    /// Fetch PR status for multiple repo/branch combinations in a single GraphQL call.
    ///
    /// Uses aliased GraphQL queries to batch multiple repository+branch lookups,
    /// avoiding N+1 REST API calls when checking many branches at once.
    /// Returns a map from (owner, repo, branch) to the most recent PR info (if any).
    pub async fn get_prs_for_branches_batch(
        &self,
        queries: &[BranchPrQuery],
    ) -> Result<HashMap<(String, String, String), Option<PrInfo>>> {
        let progress = self
            .query_prs_batch(queries, BranchPrQueryFields::Basic)
            .await?;
        Ok(progress
            .into_iter()
            .map(|(key, info)| (key, info.map(|info| info.pull_request)))
            .collect())
    }

    /// Fetch PR details and head commit SHA for multiple repo/branch pairs.
    pub async fn get_prs_with_head_sha_for_branches_batch(
        &self,
        queries: &[BranchPrQuery],
    ) -> Result<HashMap<(String, String, String), Option<PrHeadInfo>>> {
        let progress = self
            .query_prs_batch(queries, BranchPrQueryFields::Head)
            .await?;
        Ok(progress
            .into_iter()
            .map(|(key, info)| {
                (
                    key,
                    info.map(|info| PrHeadInfo {
                        pull_request: info.pull_request,
                        head_sha: info.head_sha,
                    }),
                )
            })
            .collect())
    }

    /// Fetch PR and latest-commit check status for multiple repo/branch pairs.
    pub async fn get_pr_progress_for_branches_batch(
        &self,
        queries: &[BranchPrQuery],
    ) -> Result<HashMap<(String, String, String), Option<PrProgressInfo>>> {
        self.query_prs_batch(queries, BranchPrQueryFields::Progress)
            .await
    }

    async fn query_prs_batch(
        &self,
        queries: &[BranchPrQuery],
        fields: BranchPrQueryFields,
    ) -> Result<HashMap<(String, String, String), Option<PrProgressInfo>>> {
        if queries.is_empty() {
            return Ok(HashMap::new());
        }

        let mut all_results: HashMap<(String, String, String), Option<PrProgressInfo>> =
            HashMap::new();

        // Split into chunks to stay within GraphQL complexity limits
        for chunk in queries.chunks(BATCH_SIZE) {
            let chunk_results = self.execute_batch_query(chunk, fields).await?;
            all_results.extend(chunk_results);
        }

        Ok(all_results)
    }

    /// Build and execute a single batched GraphQL query for a chunk of branch queries.
    ///
    /// Uses GraphQL variables for all user-supplied strings (owner, repo, branch)
    /// to avoid injection risks from string interpolation.
    async fn execute_batch_query(
        &self,
        queries: &[BranchPrQuery],
        fields: BranchPrQueryFields,
    ) -> Result<HashMap<(String, String, String), Option<PrProgressInfo>>> {
        // Group queries by (owner, repo) so each repo appears once in the GraphQL query
        let mut repo_branches: HashMap<(String, String), Vec<(usize, String)>> = HashMap::new();
        for (i, q) in queries.iter().enumerate() {
            repo_branches
                .entry((q.owner.clone(), q.repo.clone()))
                .or_default()
                .push((i, q.branch.clone()));
        }

        // Build the GraphQL query with aliases and variables
        let mut variable_defs = Vec::new();
        let mut variables = serde_json::Map::new();
        let mut query_parts = Vec::new();
        // Track alias -> (owner, repo, branch) for response parsing
        let mut alias_map: HashMap<String, HashMap<String, (String, String, String)>> =
            HashMap::new();

        for (repo_idx, ((owner, repo), branches)) in repo_branches.iter().enumerate() {
            let repo_alias = format!("repo{repo_idx}");
            let owner_var = format!("owner_{repo_idx}");
            let repo_var = format!("repoName_{repo_idx}");

            variable_defs.push(format!("${owner_var}: String!"));
            variable_defs.push(format!("${repo_var}: String!"));
            variables.insert(owner_var.clone(), serde_json::Value::String(owner.clone()));
            variables.insert(repo_var.clone(), serde_json::Value::String(repo.clone()));

            let mut branch_parts = Vec::new();
            let mut branch_alias_map = HashMap::new();
            let pr_fields = fields.selection();

            for (branch_idx, (_, branch)) in branches.iter().enumerate() {
                let branch_alias = format!("branch{branch_idx}");
                let branch_var = format!("branch{repo_idx}_{branch_idx}");

                variable_defs.push(format!("${branch_var}: String!"));
                variables.insert(
                    branch_var.clone(),
                    serde_json::Value::String(branch.clone()),
                );

                branch_parts.push(format!(
                    "{branch_alias}: pullRequests(headRefName: ${branch_var}, states: [OPEN, CLOSED, MERGED], first: 1, orderBy: {{field: CREATED_AT, direction: DESC}}) {{ nodes {{ {pr_fields} }} }}"
                ));
                branch_alias_map
                    .insert(branch_alias, (owner.clone(), repo.clone(), branch.clone()));
            }

            let branch_query = branch_parts.join("\n    ");
            query_parts.push(format!(
                "{repo_alias}: repository(owner: ${owner_var}, name: ${repo_var}) {{\n    {branch_query}\n  }}"
            ));
            alias_map.insert(repo_alias, branch_alias_map);
        }

        let query = format!(
            "query({}) {{\n  {}\n}}",
            variable_defs.join(", "),
            query_parts.join("\n  ")
        );

        // Execute and parse. Use serde_json::Value since response structure is dynamic.
        let response: serde_json::Value = self
            .graphql::<serde_json::Value>(&query, serde_json::Value::Object(variables))
            .await?;

        let mut results: HashMap<(String, String, String), Option<PrProgressInfo>> = HashMap::new();

        for (repo_alias, branch_aliases) in &alias_map {
            let repo_data = response.get(repo_alias);

            for (branch_alias, key) in branch_aliases {
                let pr_info = repo_data
                    .and_then(|r| r.get(branch_alias))
                    .and_then(|pr_connection| pr_connection.get("nodes"))
                    .and_then(|nodes| nodes.as_array())
                    .and_then(|nodes| nodes.first())
                    .and_then(parse_pr_progress_node);

                results.insert(key.clone(), pr_info);
            }
        }

        // Ensure all queried branches have an entry (even if repo was missing from response)
        for q in queries {
            results.entry(q.key()).or_insert(None);
        }

        Ok(results)
    }
}

/// Parse a single PR node from the GraphQL response into PrInfo.
fn parse_pr_node(node: &serde_json::Value) -> Option<PrInfo> {
    let number = node.get("number")?.as_u64()?;
    let title = node.get("title")?.as_str()?.to_string();
    let state_str = node.get("state")?.as_str()?;
    let url = node.get("url")?.as_str()?.to_string();
    let merged_at = node.get("mergedAt").and_then(|v| v.as_str());

    let state = if merged_at.is_some() {
        PrState::Merged
    } else {
        match state_str {
            "OPEN" => PrState::Open,
            "CLOSED" => PrState::Closed,
            "MERGED" => PrState::Merged,
            _ => PrState::Closed,
        }
    };

    Some(PrInfo {
        number,
        title,
        state,
        url,
        merged_at: parse_timestamp(merged_at),
    })
}

fn parse_timestamp(value: Option<&str>) -> Option<DateTime<Utc>> {
    value
        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
        .map(|value| value.with_timezone(&Utc))
}

pub(super) fn parse_pr_progress_node(node: &serde_json::Value) -> Option<PrProgressInfo> {
    let pull_request = parse_pr_node(node)?;
    let ci_state = node
        .get("commits")
        .and_then(|commits| commits.get("nodes"))
        .and_then(serde_json::Value::as_array)
        .and_then(|nodes| nodes.first())
        .and_then(|node| node.get("commit"))
        .and_then(|commit| commit.get("statusCheckRollup"))
        .and_then(|rollup| rollup.get("state"))
        .and_then(serde_json::Value::as_str)
        .map_or(PrCiState::Unknown, |state| match state {
            "EXPECTED" => PrCiState::Waiting,
            "PENDING" => PrCiState::InProgress,
            "SUCCESS" => PrCiState::Successful,
            "FAILURE" | "ERROR" => PrCiState::Failed,
            _ => PrCiState::Unknown,
        });

    let mut progress = PrProgressInfo {
        pull_request,
        ci_state,
        head_sha: node
            .get("headRefOid")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        mergeable: node
            .get("mergeable")
            .and_then(serde_json::Value::as_str)
            .and_then(|state| match state {
                "MERGEABLE" => Some(PrMergeableState::Mergeable),
                "CONFLICTING" => Some(PrMergeableState::Conflicting),
                "UNKNOWN" => Some(PrMergeableState::Unknown),
                _ => None,
            }),
        closed_at: parse_timestamp(node.get("closedAt").and_then(serde_json::Value::as_str)),
        ready_to_merge_since: None,
    };
    progress.ready_to_merge_since = ready_to_merge_since(node, &progress);
    Some(progress)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use chrono::{DateTime, Utc};
    use rstest::rstest;
    use serde_json::json;

    use super::{
        BranchPrQuery, PrBodyClient, PrCiState, PrHeadInfo, PrInfo, PrMergeableState,
        PrProgressInfo, PrState, UpdatePrBodyParams, parse_pr_node, parse_pr_progress_node,
    };

    fn expected_timestamp(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value)
            .expect("test timestamp should be valid")
            .with_timezone(&Utc)
    }

    #[tokio::test]
    async fn batch_lookup_requests_and_returns_pull_request_title() {
        let mock = crate::infra::github::mock::GitHubMockServer::start().await;
        mock.graphql_batch_pull_request(json!({
            "number": 42,
            "title": "A merged change",
            "state": "MERGED",
            "url": "https://github.com/owner/repo/pull/42",
            "mergedAt": "2025-01-01T00:00:00Z",
        }))
        .await;

        let client = mock.client();
        let query = BranchPrQuery {
            owner: "owner".to_string(),
            repo: "repo".to_string(),
            branch: "feature".to_string(),
        };
        let actual = client
            .get_prs_for_branches_batch(std::slice::from_ref(&query))
            .await
            .expect("batch lookup");

        assert_eq!(
            actual,
            HashMap::from([(
                query.key(),
                Some(PrInfo {
                    number: 42,
                    title: "A merged change".to_string(),
                    state: PrState::Merged,
                    url: "https://github.com/owner/repo/pull/42".to_string(),
                    merged_at: Some(expected_timestamp("2025-01-01T00:00:00Z")),
                }),
            )]),
        );
    }

    #[tokio::test]
    async fn batch_progress_lookup_returns_latest_commit_check_state() {
        let mock = crate::infra::github::mock::GitHubMockServer::start().await;
        mock.graphql_batch_pull_request_with_ci(json!({
            "number": 7,
            "title": "Example change",
            "state": "OPEN",
            "url": "https://github.com/example-org/example-project/pull/7",
            "mergedAt": null,
            "headRefOid": "head-sha",
            "mergeable": "CONFLICTING",
            "commits": {
                "nodes": [{
                    "commit": {
                        "statusCheckRollup": {"state": "PENDING"}
                    }
                }]
            }
        }))
        .await;

        let client = mock.client();
        let query = BranchPrQuery {
            owner: "example-org".to_string(),
            repo: "example-project".to_string(),
            branch: "example-branch".to_string(),
        };
        let actual = client
            .get_pr_progress_for_branches_batch(std::slice::from_ref(&query))
            .await
            .expect("batch progress lookup");

        assert_eq!(
            actual,
            HashMap::from([(
                query.key(),
                Some(PrProgressInfo {
                    pull_request: PrInfo {
                        number: 7,
                        title: "Example change".to_string(),
                        state: PrState::Open,
                        url: "https://github.com/example-org/example-project/pull/7".to_string(),
                        merged_at: None,
                    },
                    ci_state: PrCiState::InProgress,
                    head_sha: Some("head-sha".to_string()),
                    mergeable: Some(PrMergeableState::Conflicting),
                    closed_at: None,
                    ready_to_merge_since: None,
                }),
            )]),
        );
    }

    #[tokio::test]
    async fn batch_head_lookup_returns_head_sha_without_ci_query() {
        let mock = crate::infra::github::mock::GitHubMockServer::start().await;
        mock.graphql_batch_pull_request(json!({
            "number": 31,
            "title": "Sample change",
            "state": "OPEN",
            "url": "https://github.com/sample-owner/sample-repo/pull/31",
            "mergedAt": null,
            "headRefOid": "sample-head-sha",
        }))
        .await;

        let client = mock.client();
        let query = BranchPrQuery {
            owner: "sample-owner".to_string(),
            repo: "sample-repo".to_string(),
            branch: "sample-branch".to_string(),
        };
        let actual = client
            .get_prs_with_head_sha_for_branches_batch(std::slice::from_ref(&query))
            .await
            .expect("batch head lookup");
        let requests = mock.received_requests().await;
        let request_body = serde_json::from_slice::<serde_json::Value>(&requests[0].body)
            .expect("request body should be valid JSON");

        assert_eq!(
            (actual, request_body),
            (
                HashMap::from([(
                    query.key(),
                    Some(PrHeadInfo {
                        pull_request: PrInfo {
                            number: 31,
                            title: "Sample change".to_string(),
                            state: PrState::Open,
                            url: "https://github.com/sample-owner/sample-repo/pull/31".to_string(),
                            merged_at: None,
                        },
                        head_sha: Some("sample-head-sha".to_string()),
                    }),
                )]),
                json!({
                    "query": "query($owner_0: String!, $repoName_0: String!, $branch0_0: String!) {\n  repo0: repository(owner: $owner_0, name: $repoName_0) {\n    branch0: pullRequests(headRefName: $branch0_0, states: [OPEN, CLOSED, MERGED], first: 1, orderBy: {field: CREATED_AT, direction: DESC}) { nodes { number title state url mergedAt headRefOid } }\n  }\n}",
                    "variables": {
                        "owner_0": "sample-owner",
                        "repoName_0": "sample-repo",
                        "branch0_0": "sample-branch",
                    },
                }),
            ),
        );
    }

    #[tokio::test]
    async fn body_update_sends_only_the_body_field() {
        let mock = crate::infra::github::mock::GitHubMockServer::start().await;
        mock.repo("acme", "notify-api")
            .pull_request(17)
            .update_body_matching("Updated series section")
            .await;

        let client = mock.client();
        let actual = client
            .update_pull_request_body(UpdatePrBodyParams {
                owner: "acme".to_string(),
                repo: "notify-api".to_string(),
                number: 17,
                body: "Updated series section".to_string(),
            })
            .await
            .expect("body update");

        assert_eq!(actual, "https://github.com/acme/notify-api/pull/17");
    }

    #[rstest]
    #[case::body(Some("Existing body"), "Existing body")]
    #[case::null_body(None, "")]
    #[tokio::test]
    async fn body_lookup_returns_the_pull_request_body(
        #[case] body: Option<&str>,
        #[case] expected: &str,
    ) {
        let mock = crate::infra::github::mock::GitHubMockServer::start().await;
        mock.repo("acme", "notify-api")
            .pull_request(17)
            .get_body(body)
            .await;

        let client = mock.client();
        let actual = client
            .get_pull_request_body("acme", "notify-api", 17)
            .await
            .expect("body lookup");

        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::merged(
        json!({
            "number": 42,
            "title": "A merged change",
            "state": "MERGED",
            "url": "https://github.com/owner/repo/pull/42",
            "mergedAt": "2026-10-04T00:00:00Z",
        }),
        Some(PrInfo {
            number: 42,
            title: "A merged change".to_string(),
            state: PrState::Merged,
            url: "https://github.com/owner/repo/pull/42".to_string(),
            merged_at: Some(expected_timestamp("2026-10-04T00:00:00Z")),
        }),
    )]
    #[case::closed_unmerged(
        json!({
            "number": 43,
            "title": "A closed change",
            "state": "CLOSED",
            "url": "https://github.com/owner/repo/pull/43",
            "mergedAt": null,
        }),
        Some(PrInfo {
            number: 43,
            title: "A closed change".to_string(),
            state: PrState::Closed,
            url: "https://github.com/owner/repo/pull/43".to_string(),
            merged_at: None,
        }),
    )]
    fn parses_pull_request_title_and_state(
        #[case] input: serde_json::Value,
        #[case] expected: Option<PrInfo>,
    ) {
        assert_eq!(parse_pr_node(&input), expected);
    }

    #[rstest]
    #[case::waiting("EXPECTED", PrCiState::Waiting)]
    #[case::in_progress("PENDING", PrCiState::InProgress)]
    #[case::successful("SUCCESS", PrCiState::Successful)]
    #[case::failure("FAILURE", PrCiState::Failed)]
    #[case::error("ERROR", PrCiState::Failed)]
    fn parses_supported_ci_states(#[case] state: &str, #[case] expected: PrCiState) {
        let input = json!({
            "number": 7,
            "title": "Example change",
            "state": "OPEN",
            "url": "https://github.com/example-org/example-project/pull/7",
            "mergedAt": null,
            "headRefOid": "head-sha",
            "commits": {
                "nodes": [{
                    "commit": {
                        "statusCheckRollup": {"state": state}
                    }
                }]
            }
        });

        assert_eq!(
            parse_pr_progress_node(&input),
            Some(PrProgressInfo {
                pull_request: PrInfo {
                    number: 7,
                    title: "Example change".to_string(),
                    state: PrState::Open,
                    url: "https://github.com/example-org/example-project/pull/7".to_string(),
                    merged_at: None,
                },
                ci_state: expected,
                head_sha: Some("head-sha".to_string()),
                mergeable: None,
                closed_at: None,
                ready_to_merge_since: None,
            }),
        );
    }

    #[rstest]
    #[case::merged("MERGED", Some("2026-01-02T03:04:05Z"), PrState::Merged)]
    #[case::closed_without_merge("CLOSED", None, PrState::Closed)]
    fn parses_close_time(
        #[case] state: &str,
        #[case] merged_at: Option<&str>,
        #[case] expected_state: PrState,
    ) {
        let input = json!({
            "number": 7,
            "title": "Example change",
            "state": state,
            "url": "https://github.com/example-org/example-project/pull/7",
            "mergedAt": merged_at,
            "closedAt": "2026-01-02T03:04:05Z",
        });

        assert_eq!(
            parse_pr_progress_node(&input),
            Some(PrProgressInfo {
                pull_request: PrInfo {
                    number: 7,
                    title: "Example change".to_string(),
                    state: expected_state,
                    url: "https://github.com/example-org/example-project/pull/7".to_string(),
                    merged_at: merged_at.map(expected_timestamp),
                },
                ci_state: PrCiState::Unknown,
                head_sha: None,
                mergeable: None,
                closed_at: Some(expected_timestamp("2026-01-02T03:04:05Z")),
                ready_to_merge_since: None,
            }),
        );
    }

    #[rstest]
    #[case::mergeable("MERGEABLE", PrMergeableState::Mergeable)]
    #[case::conflicting("CONFLICTING", PrMergeableState::Conflicting)]
    #[case::unknown("UNKNOWN", PrMergeableState::Unknown)]
    fn parses_mergeability(#[case] mergeable: &str, #[case] expected: PrMergeableState) {
        let input = json!({
            "number": 7,
            "title": "Example change",
            "state": "OPEN",
            "url": "https://github.com/example-org/example-project/pull/7",
            "mergedAt": null,
            "headRefOid": "head-sha",
            "mergeable": mergeable,
            "commits": {
                "nodes": [{
                    "commit": {
                        "statusCheckRollup": {"state": "SUCCESS"}
                    }
                }]
            },
        });

        assert_eq!(
            parse_pr_progress_node(&input),
            Some(PrProgressInfo {
                pull_request: PrInfo {
                    number: 7,
                    title: "Example change".to_string(),
                    state: PrState::Open,
                    url: "https://github.com/example-org/example-project/pull/7".to_string(),
                    merged_at: None,
                },
                ci_state: PrCiState::Successful,
                head_sha: Some("head-sha".to_string()),
                mergeable: Some(expected),
                closed_at: None,
                ready_to_merge_since: None,
            }),
        );
    }
}
