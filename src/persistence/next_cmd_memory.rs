use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use crate::core::{Conversation, FolderIndex, Interaction, Memory, PersistenceError};
use crate::persistence::ProjectRootResolver;

const INDEX_FILENAME: &str = "index.json";

pub struct NextCmdMemory {
    root: PathBuf,
    cwd: Option<PathBuf>,
    conversation: Option<Conversation>,
}

impl NextCmdMemory {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            cwd: None,
            conversation: None,
        }
    }

    pub fn project_local() -> Self {
        Self::new(crate::persistence::project_memory_root())
    }

    pub fn with_conversation(
        root: impl Into<PathBuf>,
        cwd: impl Into<PathBuf>,
        conv: Conversation,
    ) -> Self {
        Self {
            root: root.into(),
            cwd: Some(cwd.into()),
            conversation: Some(conv),
        }
    }

    fn index_path(&self) -> PathBuf {
        self.root.join(INDEX_FILENAME)
    }

    fn conv_path(&self, filename: &str) -> PathBuf {
        self.root.join(filename)
    }

    fn load_conversation(&self, path: &Path) -> Result<Conversation, PersistenceError> {
        match fs::read_to_string(path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(Conversation::default())
            }
            Err(error) => Err(error.into()),
        }
    }

    fn load_index(&self) -> Result<FolderIndex, PersistenceError> {
        let raw = match fs::read_to_string(self.index_path()) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(FolderIndex::default());
            }
            Err(error) => return Err(error.into()),
        };
        Ok(serde_json::from_str(&raw)?)
    }

    fn save_index(&self, index: &FolderIndex) -> Result<(), PersistenceError> {
        let json = serde_json::to_string_pretty(index)?;
        atomic_write(&self.index_path(), &json)
    }

    fn persist(&self) -> Result<(), PersistenceError> {
        let cwd = self.cwd.as_ref().ok_or(PersistenceError::NotLoaded)?;
        let conv = self
            .conversation
            .as_ref()
            .ok_or(PersistenceError::NotLoaded)?;

        let resolved = ProjectRootResolver::new(self.index_path())
            .resolve_registered_root(cwd)?
            .ok_or(PersistenceError::NotRegistered)?;
        let path = self.conv_path(&resolved.memory_filename);

        let json = serde_json::to_string_pretty(conv)?;
        atomic_write(&path, &json)
    }
}

impl Memory for NextCmdMemory {
    fn load(&mut self, cwd: &Path) -> Result<bool, PersistenceError> {
        let resolved = ProjectRootResolver::new(self.index_path()).resolve_registered_root(cwd)?;
        let Some(resolved) = resolved else {
            self.cwd = Some(cwd.to_path_buf());
            self.conversation = None;
            return Ok(false);
        };
        let path = self.conv_path(&resolved.memory_filename);
        let conv = self.load_conversation(&path)?;
        self.cwd = Some(cwd.to_path_buf());
        self.conversation = Some(conv);
        Ok(true)
    }

    fn current(&self) -> Option<&Conversation> {
        self.conversation.as_ref()
    }

    fn append(&mut self, entry: Interaction) -> Result<(), PersistenceError> {
        let conv = self
            .conversation
            .as_mut()
            .ok_or(PersistenceError::NotRegistered)?;
        conv.push(entry);
        self.persist()
    }

    fn mark_last_used(&mut self, predicted_cmd: &str) -> Result<bool, PersistenceError> {
        let target = predicted_cmd.trim();
        if target.is_empty() {
            return Ok(false);
        }
        let Some(conv) = self.conversation.as_mut() else {
            return Ok(false);
        };
        let Some(entry) = conv
            .interactions
            .iter_mut()
            .rev()
            .find(|e| e.predicted_cmd.trim() == target)
        else {
            return Ok(false);
        };
        if entry.used {
            return Ok(false);
        }
        entry.used = true;
        self.persist()?;
        Ok(true)
    }

    fn register(&mut self, cwd: &Path) -> Result<(), PersistenceError> {
        let mut index = self.load_index()?;
        let cwd_owned = cwd.to_path_buf();

        if let Some(filename) = index.folders.get(&cwd_owned).cloned() {
            let conv_path = self.conv_path(&filename);
            let conv = self.load_conversation(&conv_path)?;
            self.cwd = Some(cwd_owned);
            self.conversation = Some(conv);
            return Ok(());
        }

        if let Some(existing) = index.ancestor_of(&cwd_owned) {
            return Err(PersistenceError::OverlapsExisting(existing));
        }

        let descendants = index.descendants_of(&cwd_owned);
        index.reparent_roots(&descendants, &cwd_owned);
        for desc in &descendants {
            if let Some(filename) = index.folders.remove(desc) {
                let path = self.conv_path(&filename);
                if path.exists() {
                    fs::remove_file(path)?;
                }
            }
        }

        let filename = slugify(&cwd_owned);
        index.folders.insert(cwd_owned.clone(), filename.clone());
        self.save_index(&index)?;

        let conv_path = self.conv_path(&filename);
        if !conv_path.exists() {
            let empty = serde_json::to_string_pretty(&Conversation::default())?;
            atomic_write(&conv_path, &empty)?;
        }

        self.cwd = Some(cwd_owned);
        self.conversation = Some(Conversation::default());
        Ok(())
    }

    fn unregister(&mut self, cwd: &Path) -> Result<(), PersistenceError> {
        let mut index = self.load_index()?;
        if let Some(filename) = index.folders.remove(cwd) {
            self.save_index(&index)?;
            let path = self.conv_path(&filename);
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
        self.cwd = None;
        self.conversation = None;
        Ok(())
    }

    fn clear(&mut self) -> Result<(), PersistenceError> {
        let conv = self
            .conversation
            .as_mut()
            .ok_or(PersistenceError::NotLoaded)?;
        conv.clear();
        self.persist()
    }
}

fn atomic_write(path: &Path, contents: &str) -> Result<(), PersistenceError> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, contents)?;
    fs::rename(tmp, path)?;
    Ok(())
}

fn slugify(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("root")
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>();

    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    let hash = hasher.finish();

    format!("{}-{:x}.json", name, hash & 0xFFFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn fresh() -> (NextCmdMemory, TempDir) {
        let tmp = TempDir::new().unwrap();
        let mem = NextCmdMemory::new(tmp.path());
        (mem, tmp)
    }

    fn entry(input: &str, cmd: &str) -> Interaction {
        Interaction {
            user_input: input.into(),
            predicted_cmd: cmd.into(),
            timestamp: 0,
            used: false,
        }
    }

    #[test]
    fn mark_last_used_flips_flag_and_persists() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().to_path_buf();

        let mut mem = NextCmdMemory::new(&root);
        mem.register(Path::new("/proj/foo")).unwrap();
        mem.append(entry("git st", "git status")).unwrap();
        mem.append(entry("list", "ls -la")).unwrap();

        let updated = mem.mark_last_used("git status").unwrap();
        assert!(updated);
        assert!(mem.current().unwrap().interactions[0].used);
        assert!(!mem.current().unwrap().interactions[1].used);

        let mut reloaded = NextCmdMemory::new(&root);
        assert!(reloaded.load(Path::new("/proj/foo")).unwrap());
        assert!(reloaded.current().unwrap().interactions[0].used);
        assert!(!reloaded.current().unwrap().interactions[1].used);
    }

    #[test]
    fn mark_last_used_ignores_non_matching_already_used_or_unloaded() {
        let (mut mem, _tmp) = fresh();
        assert!(!mem.mark_last_used("git status").unwrap());

        mem.register(Path::new("/proj/foo")).unwrap();
        mem.append(entry("git st", "git status")).unwrap();

        assert!(!mem.mark_last_used("ls -la").unwrap());
        assert!(!mem.current().unwrap().interactions[0].used);

        assert!(mem.mark_last_used("  git status  ").unwrap());
        assert!(!mem.mark_last_used("git status").unwrap());
    }

    #[test]
    fn load_unregistered_returns_false() {
        let (mut mem, _tmp) = fresh();
        let loaded = mem.load(Path::new("/random")).unwrap();
        assert!(!loaded);
        assert!(mem.current().is_none());
    }

    #[test]
    fn register_then_current_returns_empty() {
        let (mut mem, _tmp) = fresh();
        mem.register(Path::new("/proj/foo")).unwrap();
        assert!(mem.current().unwrap().interactions.is_empty());
    }

    #[test]
    fn append_updates_in_memory_state() {
        let (mut mem, _tmp) = fresh();
        mem.register(Path::new("/proj/foo")).unwrap();
        mem.append(entry("ls", "ls -la")).unwrap();
        mem.append(entry("git st", "git status")).unwrap();

        let conv = mem.current().unwrap();
        assert_eq!(conv.interactions.len(), 2);
        assert_eq!(conv.interactions[1].predicted_cmd, "git status");
    }

    #[test]
    fn append_persists_to_disk_across_instances() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().to_path_buf();

        {
            let mut mem = NextCmdMemory::new(&root);
            mem.register(Path::new("/proj/foo")).unwrap();
            mem.append(entry("hello", "echo hello")).unwrap();
        }

        let mut mem2 = NextCmdMemory::new(&root);
        let loaded = mem2.load(Path::new("/proj/foo")).unwrap();
        assert!(loaded);
        let conv = mem2.current().unwrap();
        assert_eq!(conv.interactions.len(), 1);
        assert_eq!(conv.interactions[0].predicted_cmd, "echo hello");
    }

    #[test]
    fn append_before_register_errors() {
        let (mut mem, _tmp) = fresh();
        let result = mem.append(entry("a", "b"));
        assert!(matches!(result, Err(PersistenceError::NotRegistered)));
    }

    #[test]
    fn longest_prefix_match_finds_parent() {
        let (mut mem, _tmp) = fresh();
        mem.register(Path::new("/proj/foo")).unwrap();
        let loaded = mem.load(Path::new("/proj/foo/src/agent")).unwrap();
        assert!(loaded);
        assert!(mem.current().unwrap().interactions.is_empty());
    }

    #[test]
    fn with_conversation_seeds_in_memory_state_only() {
        let tmp = TempDir::new().unwrap();
        let seed = Conversation {
            interactions: vec![entry("prev", "ls")],
        };
        let mem = NextCmdMemory::with_conversation(tmp.path(), Path::new("/x"), seed);

        let conv = mem.current().unwrap();
        assert_eq!(conv.interactions.len(), 1);
        assert_eq!(conv.interactions[0].predicted_cmd, "ls");
        assert!(!tmp.path().join(INDEX_FILENAME).exists());
    }

    #[test]
    fn unregister_clears_state_and_file() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().to_path_buf();

        let mut mem = NextCmdMemory::new(&root);
        mem.register(Path::new("/proj/foo")).unwrap();
        mem.append(entry("a", "b")).unwrap();
        mem.unregister(Path::new("/proj/foo")).unwrap();

        assert!(mem.current().is_none());

        let mut mem2 = NextCmdMemory::new(&root);
        let loaded = mem2.load(Path::new("/proj/foo")).unwrap();
        assert!(!loaded);
    }

    #[test]
    fn register_subfolder_of_existing_fails() {
        let (mut mem, _tmp) = fresh();
        mem.register(Path::new("/proj/foo")).unwrap();

        let result = mem.register(Path::new("/proj/foo/src"));
        match result {
            Err(PersistenceError::OverlapsExisting(p)) => assert_eq!(p, Path::new("/proj/foo")),
            other => panic!("expected OverlapsExisting, got {other:?}"),
        }
    }

    #[test]
    fn register_parent_replaces_existing_children() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().to_path_buf();

        let mut mem = NextCmdMemory::new(&root);
        mem.register(Path::new("/proj/foo/src")).unwrap();
        mem.append(entry("a", "ls")).unwrap();
        mem.register(Path::new("/proj/foo/tests")).unwrap();
        mem.append(entry("b", "cargo test")).unwrap();

        mem.register(Path::new("/proj/foo")).unwrap();
        assert!(mem.current().unwrap().interactions.is_empty());

        let mut mem2 = NextCmdMemory::new(&root);
        let loaded_src = mem2.load(Path::new("/proj/foo/src")).unwrap();
        assert!(loaded_src);
        assert!(mem2.current().unwrap().interactions.is_empty());
    }

    #[test]
    fn register_exact_match_refreshes_in_memory_state() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().to_path_buf();

        {
            let mut mem = NextCmdMemory::new(&root);
            mem.register(Path::new("/proj/foo")).unwrap();
            mem.append(entry("hello", "echo hello")).unwrap();
        }

        let mut mem = NextCmdMemory::new(&root);
        mem.register(Path::new("/proj/foo")).unwrap();

        let conv = mem.current().unwrap();
        assert_eq!(conv.interactions.len(), 1);
        assert_eq!(conv.interactions[0].predicted_cmd, "echo hello");
    }
    #[test]
    fn project_local_resolves_under_manifest_dir() {
        let mem = NextCmdMemory::project_local();
        let expected_root = crate::persistence::project_memory_root();
        assert_eq!(mem.root, expected_root);
    }

    #[test]
    fn shared_project_resolver_migrates_investigator_history_after_parent_registration() {
        use crate::core::{CoreAgentSession, InvestigationSession, InvestigationSessionStore};
        use crate::persistence::{FileInvestigationSessionStore, ProjectRootResolver};

        let (mut memory, temporary) = fresh();
        let child = PathBuf::from("/project/child");
        let parent = PathBuf::from("/project");
        memory.register(&child).unwrap();

        let store = FileInvestigationSessionStore::for_project_memory_root(temporary.path());
        store
            .save(
                &child,
                &InvestigationSession {
                    planner: Some(CoreAgentSession::new().with_user("child investigation")),
                    ..InvestigationSession::default()
                },
            )
            .unwrap();

        memory.register(&parent).unwrap();
        let resolver = ProjectRootResolver::new(temporary.path().join(INDEX_FILENAME));
        assert_eq!(
            resolver
                .resolve_root(Path::new("/project/child/src"))
                .unwrap(),
            parent
        );

        let migrated = store.load(&parent).unwrap().unwrap();
        assert!(migrated.planner.is_some());
        assert_eq!(migrated.absorbed_roots, vec![child.clone()]);
    }
}
