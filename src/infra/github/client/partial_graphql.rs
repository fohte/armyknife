use super::super::error::{GitHubError, Result};
use super::{GitHubClient, GraphQLResponse, check_response};

impl GitHubClient {
    /// Execute a GraphQL query and return any available data, even when some
    /// fields reported errors. Callers must handle null fields individually.
    pub(in crate::infra::github) async fn graphql_with_partial_data<
        T: serde::de::DeserializeOwned,
    >(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<T> {
        Ok(self.graphql_with_not_found_paths(query, variables).await?.0)
    }

    /// Like [`Self::graphql_with_partial_data`], also returning the paths that
    /// GitHub reported as `NOT_FOUND`, which tells them apart from fields that
    /// are null because of another error.
    pub(in crate::infra::github) async fn graphql_with_not_found_paths<
        T: serde::de::DeserializeOwned,
    >(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<(T, Vec<Vec<serde_json::Value>>)> {
        let body = serde_json::json!({
            "query": query,
            "variables": variables,
        });
        let response = self.http.post(&self.graphql_url).json(&body).send().await?;
        let response: GraphQLResponse<T> = check_response(response).await?;

        let mut not_found = Vec::new();
        for error in response.errors.into_iter().flatten() {
            match error.path {
                Some(path) if error.kind.as_deref() == Some("NOT_FOUND") => not_found.push(path),
                // The caller only sees a null field, so the cause is kept here.
                path => {
                    tracing::warn!(error = %error.message, ?path, "GraphQL field lookup failed");
                }
            }
        }
        let data = response
            .data
            .ok_or_else(|| GitHubError::GraphQLError("No data in response".to_string()))?;

        Ok((data, not_found))
    }
}
