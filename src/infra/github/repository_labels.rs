use serde::Deserialize;

use super::client::GitHubClient;
use super::error::Result;

#[derive(Debug, Deserialize)]
struct RepositoryLabel {
    name: String,
}

impl GitHubClient {
    /// List all labels in a repository in GitHub's response order.
    pub async fn get_repository_labels(&self, owner: &str, repo: &str) -> Result<Vec<String>> {
        let route = format!("/repos/{owner}/{repo}/labels");
        let mut page = 1;
        let mut labels = Vec::new();
        loop {
            let page_string = page.to_string();
            let page_labels: Vec<RepositoryLabel> = self
                .rest_get_with_query(&route, &[("per_page", "100"), ("page", &page_string)])
                .await?;
            let last_page = page_labels.len() < 100;
            labels.extend(page_labels.into_iter().map(|label| label.name));
            if last_page {
                return Ok(labels);
            }
            page += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::infra::github::mock::GitHubMockServer;
    use rstest::rstest;

    #[rstest]
    #[tokio::test]
    async fn returns_all_repository_labels_across_pages() {
        let mock = GitHubMockServer::start().await;
        let first_page = (0..100)
            .map(|index| format!("fixture-label-{index}"))
            .collect::<Vec<_>>();
        let first_page_refs = first_page.iter().map(String::as_str).collect::<Vec<_>>();
        let second_page = ["fixture-extra-label-a", "fixture-extra-label-b"];
        mock.repo("sample-owner", "sample-repo")
            .repository_labels_page(1, &first_page_refs)
            .await;
        mock.repo("sample-owner", "sample-repo")
            .repository_labels_page(2, &second_page)
            .await;

        let labels = mock
            .client()
            .get_repository_labels("sample-owner", "sample-repo")
            .await
            .unwrap();

        let expected = first_page
            .into_iter()
            .chain(second_page.into_iter().map(str::to_owned))
            .collect::<Vec<_>>();
        assert_eq!(labels, expected);
    }
}
