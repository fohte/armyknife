//! Sessions linked to the tq tasks asked for by `taskSessions`.

use std::collections::HashMap;

use anyhow::Context;
use axum::http::StatusCode;
use futures_util::stream::{self, StreamExt};
use serde::Serialize;

use super::super::session_enrichment::detected_tq_client;
use super::cache::{AnswerCache, Lookup};

const CONCURRENT_QUERIES: usize = 4;

/// What is cached: which sessions a task has, not their state, which changes too often.
#[derive(Debug, Clone)]
pub(super) struct TaskSessionIds {
    number: u32,
    session_ids: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct TaskSessions<V> {
    number: u32,
    sessions: Vec<V>,
}

pub(super) async fn ask_tq(number: u32) -> anyhow::Result<Vec<String>> {
    let client = detected_tq_client()
        .await
        .map_err(anyhow::Error::msg)?
        .context("tq is not installed")?;
    Ok(client.list_task_session_ids(number).await?)
}

/// `ask` is only called with `wait`, for the numbers the cache cannot answer. `sessions`
/// returns the views of the sessions that have a record.
pub(super) async fn lookup<V, A, S>(
    cache: &AnswerCache<u32, TaskSessionIds>,
    numbers: &[u32],
    wait: bool,
    ask: impl Fn(u32) -> A,
    sessions: impl FnOnce(Vec<String>) -> S,
    id_of: impl Fn(&V) -> &str,
) -> Result<Lookup<u32, TaskSessions<V>>, StatusCode>
where
    V: Clone,
    A: Future<Output = anyhow::Result<Vec<String>>>,
    S: Future<Output = Result<Vec<V>, StatusCode>>,
{
    let tasks = cache
        .lookup(numbers, wait, |unknown| fetch(unknown, ask))
        .await;
    let session_ids = tasks
        .found
        .iter()
        .flat_map(|task| task.session_ids.iter().cloned())
        .collect();
    let views = sessions(session_ids).await?;
    let found = tasks
        .found
        .into_iter()
        .map(|task| TaskSessions {
            number: task.number,
            sessions: views
                .iter()
                .filter(|view| {
                    task.session_ids
                        .iter()
                        .any(|id| id.eq_ignore_ascii_case(id_of(view)))
                })
                .cloned()
                .collect(),
        })
        .collect();
    Ok(Lookup {
        found,
        failed: tasks.failed,
    })
}

/// Leaves out a number tq could not answer for, including one that names no task.
async fn fetch<A>(numbers: Vec<u32>, ask: impl Fn(u32) -> A) -> HashMap<u32, Option<TaskSessionIds>>
where
    A: Future<Output = anyhow::Result<Vec<String>>>,
{
    let asked = stream::iter(numbers)
        .map(|number| {
            let answer = ask(number);
            async move { (number, answer.await) }
        })
        .buffer_unordered(CONCURRENT_QUERIES)
        .collect::<Vec<_>>()
        .await;
    asked
        .into_iter()
        .filter_map(|(number, answer)| match answer {
            Ok(session_ids) => {
                let task = TaskSessionIds {
                    number,
                    session_ids,
                };
                Some((number, Some(task)))
            }
            Err(error) => {
                tracing::warn!(%error, number, "failed to look up the sessions of a tq task");
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use rstest::rstest;

    use super::*;

    /// Task 1 has a recorded and an unrecorded session, task 2 has none, task 3 has only an
    /// unrecorded one, and tq fails for the others. A view is just a session ID here.
    #[rstest]
    #[case::with_wait(
        true,
        vec![1, 2, 3, 4, 5],
        vec!["RECORDED", "unrecorded", "unrecorded"],
        vec![(1, vec!["recorded"]), (2, vec![]), (3, vec![])],
        vec![4, 5],
    )]
    #[case::without_wait_tq_is_not_asked(false, vec![], vec![], vec![], vec![1, 2, 3, 4, 5])]
    #[tokio::test]
    async fn answers_each_task_with_its_recorded_sessions(
        #[case] wait: bool,
        #[case] expected_asked: Vec<u32>,
        #[case] expected_requested: Vec<&str>,
        #[case] found: Vec<(u32, Vec<&str>)>,
        #[case] failed: Vec<u32>,
    ) {
        let asked = Mutex::new(Vec::new());
        let requested = Mutex::new(Vec::new());

        let answer = lookup(
            &AnswerCache::default(),
            &[1, 2, 3, 4, 5],
            wait,
            |number| {
                asked.lock().unwrap().push(number);
                std::future::ready(match number {
                    1 => Ok(vec!["RECORDED".to_string(), "unrecorded".to_string()]),
                    2 => Ok(Vec::new()),
                    3 => Ok(vec!["unrecorded".to_string()]),
                    _ => Err(anyhow::anyhow!("Task not found")),
                })
            },
            |ids| {
                *requested.lock().unwrap() = ids;
                std::future::ready(Ok(vec!["recorded".to_string()]))
            },
            String::as_str,
        )
        .await;

        let found = found
            .into_iter()
            .map(|(number, sessions)| TaskSessions {
                number,
                sessions: sessions.into_iter().map(str::to_string).collect(),
            })
            .collect();
        assert_eq!(
            (
                answer,
                asked.into_inner().unwrap(),
                requested.into_inner().unwrap(),
            ),
            (
                Ok(Lookup { found, failed }),
                expected_asked,
                expected_requested.into_iter().map(str::to_string).collect(),
            ),
        );
    }
}
