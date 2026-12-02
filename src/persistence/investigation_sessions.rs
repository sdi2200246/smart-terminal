use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use crate::core::{InvestigationSession, InvestigationSessionStore, PersistenceError};
use crate::persistence::ProjectRootResolver;

const INVESTIGATION_SESSIONS_DIR: &str = "investigator-conversations";
const INDEX_FILENAME: &str = "index.json";

pub struct FileInvestigationSessionStore {
    root: PathBuf,
    resolver: ProjectRootResolver,
}

impl FileInvestigationSessionStore {
    pub fn project_local() -> Self {
        let memory_root = crate::persistence::project_memory_root();
        Self::for_project_memory_root(&memory_root)
    }

    pub fn for_project_memory_root(memory_root: &Path) -> Self {
        Self {
            root: memory_root.join(INVESTIGATION_SESSIONS_DIR),
            resolver: ProjectRootResolver::new(memory_root.join(INDEX_FILENAME)),
        }
    }

    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let resolver = ProjectRootResolver::new(root.join(INDEX_FILENAME));
        Self { root, resolver }
    }

    fn session_path(&self, project_key: &str) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        project_key.hash(&mut hasher);
        self.root.join(format!("{:016x}.json", hasher.finish()))
    }

    fn load_by_key(
        &self,
        project_key: &str,
    ) -> Result<Option<InvestigationSession>, PersistenceError> {
        let path = self.session_path(project_key);
        match fs::read_to_string(path) {
            Ok(contents) => Ok(Some(serde_json::from_str(&contents)?)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn save_by_key(
        &self,
        project_key: &str,
        session: &InvestigationSession,
    ) -> Result<(), PersistenceError> {
        fs::create_dir_all(&self.root)?;
        let path = self.session_path(project_key);
        let temporary = path.with_extension("tmp");
        let contents = serde_json::to_vec_pretty(session)?;
        fs::write(&temporary, contents)?;
        fs::rename(temporary, path)?;
        Ok(())
    }

    fn clear_by_key(&self, project_key: &str) -> Result<(), PersistenceError> {
        let path = self.session_path(project_key);
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn resolve_and_migrate(&self, cwd: &Path) -> Result<(PathBuf, Vec<PathBuf>), PersistenceError> {
        let project_root = self.resolver.resolve_root(cwd)?;
        let historical_roots = self.resolver.historical_roots_for(&project_root)?;
        self.migrate_roots(&historical_roots, &project_root)?;
        Ok((project_root, historical_roots))
    }

    pub fn migrate_roots(
        &self,
        child_roots: &[PathBuf],
        parent_root: &Path,
    ) -> Result<(), PersistenceError> {
        let mut child_roots = child_roots.to_vec();
        child_roots.sort();

        let mut merged = self
            .load_by_key(&parent_root.to_string_lossy())?
            .unwrap_or_default();
        for child_root in &child_roots {
            if merged.absorbed_roots.contains(child_root) {
                continue;
            }
            if let Some(child_session) = self.load_by_key(&child_root.to_string_lossy())? {
                merged.merge_history(child_session);
                merged.absorbed_roots.push(child_root.clone());
            }
        }
        if !merged.is_empty() {
            self.save_by_key(&parent_root.to_string_lossy(), &merged)?;
        }
        self.clear_roots(&child_roots)?;
        Ok(())
    }

    pub fn clear_roots(&self, child_roots: &[PathBuf]) -> Result<(), PersistenceError> {
        for child_root in child_roots {
            self.clear_by_key(&child_root.to_string_lossy())?;
        }
        Ok(())
    }
}

impl InvestigationSessionStore for FileInvestigationSessionStore {
    fn load(&self, cwd: &Path) -> Result<Option<InvestigationSession>, PersistenceError> {
        let (project_root, _) = self.resolve_and_migrate(cwd)?;
        self.load_by_key(&project_root.to_string_lossy())
    }

    fn save(&self, cwd: &Path, session: &InvestigationSession) -> Result<(), PersistenceError> {
        let (project_root, _) = self.resolve_and_migrate(cwd)?;
        self.save_by_key(&project_root.to_string_lossy(), session)
    }

    fn clear(&self, cwd: &Path) -> Result<(), PersistenceError> {
        let (project_root, historical_roots) = self.resolve_and_migrate(cwd)?;
        self.clear_roots(&historical_roots)?;
        self.clear_by_key(&project_root.to_string_lossy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{ConversationEvent, CoreAgentSession};
    use tempfile::TempDir;

    #[test]
    fn stores_distinct_project_sessions_and_can_clear_them() {
        let temporary = TempDir::new().unwrap();
        let store = FileInvestigationSessionStore::new(temporary.path());
        let mut planner = CoreAgentSession::new().with_user("Question");
        planner
            .events
            .push(crate::core::session::ConversationEvent::ToolCalls(vec![
                crate::core::session::ToolCall::new(
                    "inspect",
                    serde_json::json!({"path": "."}),
                    "call-1",
                )
                .with_thinking_state(Some("gemini-signature".into())),
            ]));
        let session = InvestigationSession {
            planner: Some(planner),
            executor: Some(CoreAgentSession::new().with_user("Question and plan")),
            absorbed_roots: Vec::new(),
        };

        store.save(Path::new("/project/a"), &session).unwrap();
        let loaded = store.load(Path::new("/project/a")).unwrap().unwrap();
        let loaded_planner = loaded.planner.as_ref().unwrap();
        match &loaded_planner.events[1] {
            ConversationEvent::ToolCalls(calls) => {
                assert_eq!(calls[0].thinking_state.as_deref(), Some("gemini-signature"))
            }

            _ => panic!("expected persisted tool call"),
        }
        assert!(loaded.executor.is_some());
        assert!(store.load(Path::new("/project/b")).unwrap().is_none());

        store.clear(Path::new("/project/a")).unwrap();
        assert!(store.load(Path::new("/project/a")).unwrap().is_none());
    }

    #[test]
    fn preserves_json_errors_when_loading_invalid_sessions() {
        let temporary = TempDir::new().unwrap();
        let store = FileInvestigationSessionStore::new(temporary.path());
        let path = store.session_path("/project");
        fs::write(path, "{").unwrap();

        assert!(matches!(
            store.load(Path::new("/project")),
            Err(PersistenceError::Parse(_))
        ));
    }

    #[test]
    fn preserves_io_errors_when_saving_under_a_file() {
        let temporary = TempDir::new().unwrap();
        let root = temporary.path().join("not-a-directory");
        fs::write(&root, "file").unwrap();
        let store = FileInvestigationSessionStore::new(root);

        assert!(matches!(
            store.save(Path::new("/project"), &InvestigationSession::default()),
            Err(PersistenceError::Io(_))
        ));
    }

    #[test]
    fn migrates_child_sessions_into_the_parent_session_and_clears_children() {
        let temporary = TempDir::new().unwrap();
        let store = FileInvestigationSessionStore::new(temporary.path());
        let parent = PathBuf::from("/project");
        let child = PathBuf::from("/project/child");
        store
            .save(
                &parent,
                &InvestigationSession {
                    planner: Some(CoreAgentSession::new().with_user("parent question")),
                    ..InvestigationSession::default()
                },
            )
            .unwrap();
        store
            .save(
                &child,
                &InvestigationSession {
                    planner: Some(CoreAgentSession::new().with_user("child question")),
                    ..InvestigationSession::default()
                },
            )
            .unwrap();

        store
            .migrate_roots(std::slice::from_ref(&child), &parent)
            .unwrap();
        store
            .migrate_roots(std::slice::from_ref(&child), &parent)
            .unwrap();
        store.clear_roots(std::slice::from_ref(&child)).unwrap();

        let migrated = store.load(&parent).unwrap().unwrap();
        let planner_events = &migrated.planner.unwrap().events;
        assert!(matches!(
            &planner_events[0],
            ConversationEvent::User(question)
                if question == "parent question"
        ));
        assert!(matches!(
            &planner_events[1],
            ConversationEvent::User(question)
                if question == "child question"
        ));
        assert_eq!(migrated.absorbed_roots, vec![child.clone()]);
        assert!(store.load(&child).unwrap().is_none());
    }

    #[test]
    fn clearing_parent_removes_sessions_at_historical_child_roots() {
        use crate::core::Memory;
        use crate::persistence::NextCmdMemory;

        let temporary = TempDir::new().unwrap();
        let mut memory = NextCmdMemory::new(temporary.path());
        let child = PathBuf::from("/project/child");
        let parent = PathBuf::from("/project");
        memory.register(&child).unwrap();
        let store = FileInvestigationSessionStore::for_project_memory_root(temporary.path());
        store
            .save(
                &child,
                &InvestigationSession {
                    planner: Some(CoreAgentSession::new().with_user("child session")),
                    ..InvestigationSession::default()
                },
            )
            .unwrap();

        memory.register(&parent).unwrap();
        store
            .save_by_key(
                &child.to_string_lossy(),
                &InvestigationSession {
                    planner: Some(CoreAgentSession::new().with_user("stale child session")),
                    ..InvestigationSession::default()
                },
            )
            .unwrap();

        store.clear(&parent).unwrap();

        assert!(
            store
                .load_by_key(&parent.to_string_lossy())
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .load_by_key(&child.to_string_lossy())
                .unwrap()
                .is_none()
        );
    }
}
