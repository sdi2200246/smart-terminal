use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

pub type TaskID = String;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobState {
    Running,
    Completed(String),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitOutcome {
    Completed(String),
    Failed(String),
    Pending,
    NotFound,
}

#[derive(Clone)]
pub struct JobStore {
    inner: Arc<RwLock<HashMap<TaskID, JobState>>>,
}

impl Default for JobStore {
    fn default() -> Self {
        Self::new()
    }
}

impl JobStore {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn set(&self, id: TaskID, state: JobState) {
        let mut map = self.inner.write().await;
        map.insert(id, state);
    }

    pub async fn get(&self, id: &str) -> Option<JobState> {
        let map = self.inner.read().await;
        map.get(id).cloned()
    }

    /// Removes and returns finished (`Completed` or `Failed`) jobs.
    /// When `id` is `Some`, only that job is checked; when `None`, all finished jobs are drained sorted by `TaskID`.
    pub async fn take_if_finished(&self, id: Option<&str>) -> Vec<(TaskID, JobState)> {
        let mut map = self.inner.write().await;
        if let Some(id) = id {
            let finished = matches!(map.get(id), Some(state) if *state != JobState::Running);
            return if finished {
                map.remove(id)
                    .map(|state| vec![(id.to_string(), state)])
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
        }
        let finished_ids: Vec<TaskID> = map
            .iter()
            .filter_map(|(id, state)| (*state != JobState::Running).then(|| id.clone()))
            .collect();
        let mut finished: Vec<(TaskID, JobState)> = finished_ids
            .into_iter()
            .filter_map(|id| map.remove(&id).map(|state| (id, state)))
            .collect();
        finished.sort_by(|a, b| a.0.cmp(&b.0));
        finished
    }

    pub async fn wait_finished(&self, id: &str, timeout: Duration) -> WaitOutcome {
        let start = Instant::now();
        loop {
            match self.get(id).await {
                None => return WaitOutcome::NotFound,
                Some(JobState::Running) => {
                    if start.elapsed() >= timeout {
                        return WaitOutcome::Pending;
                    }
                }
                Some(_) => {
                    return match self.take_if_finished(Some(id)).await.into_iter().next() {
                        Some((_, JobState::Completed(out))) => WaitOutcome::Completed(out),
                        Some((_, JobState::Failed(err))) => WaitOutcome::Failed(err),
                        _ => WaitOutcome::NotFound,
                    };
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn set_then_get_returns_stored_state() {
        let store = JobStore::new();
        store.set("job-1".into(), JobState::Running).await;
        assert_eq!(store.get("job-1").await, Some(JobState::Running));

        store
            .set("job-1".into(), JobState::Completed("done".into()))
            .await;
        assert_eq!(
            store.get("job-1").await,
            Some(JobState::Completed("done".into()))
        );
    }

    #[tokio::test]
    async fn take_if_finished_removes_completed_and_failed() {
        let store = JobStore::new();
        store
            .set("job-ok".into(), JobState::Completed("output".into()))
            .await;
        store
            .set("job-err".into(), JobState::Failed("boom".into()))
            .await;

        assert_eq!(
            store.take_if_finished(Some("job-ok")).await,
            vec![("job-ok".into(), JobState::Completed("output".into()))]
        );
        assert!(store.take_if_finished(Some("job-ok")).await.is_empty());

        assert_eq!(
            store.take_if_finished(Some("job-err")).await,
            vec![("job-err".into(), JobState::Failed("boom".into()))]
        );
        assert!(store.take_if_finished(Some("job-err")).await.is_empty());
    }

    #[tokio::test]
    async fn take_if_finished_leaves_running_job_in_place() {
        let store = JobStore::new();
        store.set("job-run".into(), JobState::Running).await;

        assert!(store.take_if_finished(Some("job-run")).await.is_empty());
        assert_eq!(store.get("job-run").await, Some(JobState::Running));
    }

    #[tokio::test]
    async fn wait_finished_returns_pending_on_timeout() {
        let store = JobStore::new();
        store.set("job-slow".into(), JobState::Running).await;

        let outcome = store
            .wait_finished("job-slow", Duration::from_millis(60))
            .await;
        assert_eq!(outcome, WaitOutcome::Pending);
        assert_eq!(store.get("job-slow").await, Some(JobState::Running));
    }

    #[tokio::test]
    async fn wait_finished_returns_finished_and_evicts() {
        let store = JobStore::new();
        store
            .set("job-1".into(), JobState::Completed("res".into()))
            .await;
        store
            .set("job-2".into(), JobState::Failed("err".into()))
            .await;

        assert_eq!(
            store
                .wait_finished("job-1", Duration::from_millis(50))
                .await,
            WaitOutcome::Completed("res".into())
        );
        assert_eq!(
            store
                .wait_finished("job-1", Duration::from_millis(50))
                .await,
            WaitOutcome::NotFound
        );

        assert_eq!(
            store
                .wait_finished("job-2", Duration::from_millis(50))
                .await,
            WaitOutcome::Failed("err".into())
        );
        assert_eq!(
            store
                .wait_finished("job-2", Duration::from_millis(50))
                .await,
            WaitOutcome::NotFound
        );
    }

    #[tokio::test]
    async fn wait_finished_unknown_id_returns_not_found() {
        let store = JobStore::new();
        assert_eq!(
            store
                .wait_finished("missing", Duration::from_millis(50))
                .await,
            WaitOutcome::NotFound
        );
    }

    #[tokio::test]
    async fn take_if_finished_none_drains_completed_and_failed_and_leaves_running() {
        let store = JobStore::new();
        store.set("job-run".into(), JobState::Running).await;
        store
            .set("job-ok".into(), JobState::Completed("done".into()))
            .await;
        store
            .set("job-err".into(), JobState::Failed("boom".into()))
            .await;

        let first = store.take_if_finished(None).await;
        assert_eq!(
            first,
            vec![
                ("job-err".into(), JobState::Failed("boom".into())),
                ("job-ok".into(), JobState::Completed("done".into())),
            ]
        );

        assert!(store.take_if_finished(None).await.is_empty());
        assert_eq!(store.get("job-ok").await, None);
        assert_eq!(store.get("job-err").await, None);
        assert_eq!(store.get("job-run").await, Some(JobState::Running));
    }
}
