use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const SUGGESTION_DIR_ENV: &str = "SMART_TERMINAL_SUGGESTION_DIR";
pub(crate) const USER_PREFERENCES_FILE_NAME: &str = "next_cmd_preferences.md";

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum UserPreferencesSource {
    None,
    Session,
    Global,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct UserPreferencesResolution {
    pub source: UserPreferencesSource,
    pub preferences: Option<String>,
}

impl UserPreferencesResolution {
    fn new(source: UserPreferencesSource, preferences: Option<String>) -> Self {
        Self {
            source,
            preferences,
        }
    }
}

/// Process-level runtime configuration gathered once at CLI startup.
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub cwd: PathBuf,
    pub memory_root: PathBuf,
    pub suggestion_dir: Option<PathBuf>,
    pub(crate) user_preferences: UserPreferencesResolution,
}

impl RuntimeConfig {
    pub fn gather_from_env() -> Result<Self, io::Error> {
        let cwd = env::current_dir()?;
        let memory_root = crate::persistence::project_memory_root();
        let suggestion_dir = env::var_os(SUGGESTION_DIR_ENV).map(PathBuf::from);
        let global_path = match global_preferences_path() {
            Ok(path) => Some(path),
            Err(error) => {
                eprintln!("smart-terminal: unable to locate global user preferences file: {error}");
                None
            }
        };
        let user_preferences =
            resolve_user_preferences(suggestion_dir.as_deref(), global_path.as_deref());
        Ok(Self {
            cwd,
            memory_root,
            suggestion_dir,
            user_preferences,
        })
    }
}

pub(crate) fn global_preferences_path() -> io::Result<PathBuf> {
    if let Some(config_home) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(config_home)
            .join("smart-terminal")
            .join(USER_PREFERENCES_FILE_NAME));
    }

    dirs::home_dir()
        .map(|home| {
            home.join(".config")
                .join("smart-terminal")
                .join(USER_PREFERENCES_FILE_NAME)
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "could not determine the home directory for saved user preferences",
            )
        })
}

pub(crate) fn resolve_user_preferences(
    suggestion_dir: Option<&Path>,
    global_path: Option<&Path>,
) -> UserPreferencesResolution {
    if let Some(dir) = suggestion_dir {
        let session_path = dir.join(USER_PREFERENCES_FILE_NAME);
        match read_non_empty(&session_path) {
            Ok(Some(preferences)) => {
                return UserPreferencesResolution::new(
                    UserPreferencesSource::Session,
                    Some(preferences),
                );
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!(
                    "smart-terminal: unable to read session preferences {}: {error}",
                    session_path.display()
                );
                return UserPreferencesResolution::new(UserPreferencesSource::None, None);
            }
        }
    }

    let Some(global_path) = global_path else {
        return UserPreferencesResolution::new(UserPreferencesSource::None, None);
    };
    match read_non_empty(global_path) {
        Ok(Some(preferences)) => {
            UserPreferencesResolution::new(UserPreferencesSource::Global, Some(preferences))
        }
        Ok(None) => UserPreferencesResolution::new(UserPreferencesSource::None, None),
        Err(error) => {
            eprintln!(
                "smart-terminal: unable to read global preferences {}: {error}",
                global_path.display()
            );
            UserPreferencesResolution::new(UserPreferencesSource::None, None)
        }
    }
}

fn read_non_empty(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(content) => {
            let content = content.trim();
            Ok((!content.is_empty()).then(|| content.to_string()))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn resolves_global_and_session_preferences_with_strict_precedence() {
        let tmp = TempDir::new().unwrap();
        let session = tmp.path().join("session");
        fs::create_dir(&session).unwrap();
        let global = tmp.path().join(USER_PREFERENCES_FILE_NAME);
        fs::write(&global, "global instructions").unwrap();

        assert_eq!(
            resolve_user_preferences(Some(&session), Some(&global)),
            UserPreferencesResolution::new(
                UserPreferencesSource::Global,
                Some("global instructions".into())
            )
        );

        fs::write(
            session.join(USER_PREFERENCES_FILE_NAME),
            "session instructions",
        )
        .unwrap();
        assert_eq!(
            resolve_user_preferences(Some(&session), Some(&global)),
            UserPreferencesResolution::new(
                UserPreferencesSource::Session,
                Some("session instructions".into())
            )
        );
    }

    #[test]
    fn empty_session_preferences_fall_back_to_global() {
        let tmp = TempDir::new().unwrap();
        let session = tmp.path().join("session");
        fs::create_dir(&session).unwrap();
        fs::write(session.join(USER_PREFERENCES_FILE_NAME), "  \n").unwrap();
        let global = tmp.path().join(USER_PREFERENCES_FILE_NAME);
        fs::write(&global, "global instructions").unwrap();

        assert_eq!(
            resolve_user_preferences(Some(&session), Some(&global)),
            UserPreferencesResolution::new(
                UserPreferencesSource::Global,
                Some("global instructions".into())
            )
        );
    }

    #[test]
    fn resolves_no_preferences_when_all_scopes_are_absent() {
        let tmp = TempDir::new().unwrap();
        let session = tmp.path().join("session");
        fs::create_dir(&session).unwrap();
        let global = tmp.path().join(USER_PREFERENCES_FILE_NAME);

        assert_eq!(
            resolve_user_preferences(Some(&session), Some(&global)),
            UserPreferencesResolution::new(UserPreferencesSource::None, None)
        );
    }
}
