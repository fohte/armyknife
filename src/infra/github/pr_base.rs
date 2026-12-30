use serde::Deserialize;

use super::client::GitHubClient;
use super::error::Result;

#[derive(Debug, Deserialize)]
struct OpenPullRequestBaseResponse {
    head: Option<OpenPullRequestHeadResponse>,
    base: Option<OpenPullRequestBaseBranchResponse>,
}

#[derive(Debug, Deserialize)]
struct OpenPullRequestHeadResponse {
    repo: Option<OpenPullRequestHeadRepositoryResponse>,
}

#[derive(Debug, Deserialize)]
struct OpenPullRequestHeadRepositoryResponse {
    full_name: String,
}

#[derive(Debug, Deserialize)]
struct OpenPullRequestBaseBranchResponse {
    #[serde(rename = "ref")]
    branch: String,
}

impl GitHubClient {
    /// Get the base branch of the first open PR for a branch in this repository.
    pub(crate) async fn get_open_pr_base_for_branch(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
    ) -> Result<Option<String>> {
        let route = format!("/repos/{owner}/{repo}/pulls");
        let head = format!("{owner}:{branch}");
        let pulls: Vec<OpenPullRequestBaseResponse> = self
            .rest_get_with_query(&route, &[("head", &head), ("state", "open")])
            .await?;

        let expected_repository = format!("{owner}/{repo}");
        pulls
            .into_iter()
            .find(|pull_request| {
                pull_request
                    .head
                    .as_ref()
                    .and_then(|head| head.repo.as_ref())
                    .is_some_and(|repo| repo.full_name.eq_ignore_ascii_case(&expected_repository))
            })
            .map(|pull_request| {
                pull_request.base.map(|base| base.branch).ok_or_else(|| {
                    anyhow::anyhow!("Open pull request response is missing base.ref")
                })
            })
            .transpose()
    }
}
