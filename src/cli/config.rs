use std::env;
use std::io;
use std::path::PathBuf;

const SUGGESTION_DIR_ENV: &str = "SMART_TERMINAL_SUGGESTION_DIR";

/// Process-level runtime configuration gathered once at CLI startup.
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub cwd: PathBuf,
    pub memory_root: PathBuf,
    pub suggestion_dir: Option<PathBuf>,
}

impl RuntimeConfig {
    pub fn gather_from_env() -> Result<Self, io::Error> {
        let cwd = env::current_dir()?;
        let memory_root = crate::persistence::project_memory_root();
        let suggestion_dir = env::var_os(SUGGESTION_DIR_ENV).map(PathBuf::from);
        Ok(Self {
            cwd,
            memory_root,
            suggestion_dir,
        })
    }
}
