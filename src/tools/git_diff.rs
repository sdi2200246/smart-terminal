use super::error::ToolError;
use schemars::JsonSchema;
use serde::Deserialize;
use std::path::Path;
use std::process::Command;

#[cfg(test)]
use crate::core::Capability;

/// Number of recent commits to include for style/convention reference.
const RECENT_COMMIT_COUNT: usize = 5;

/// Deterministic noisy lockfiles excluded from the full patch unless explicitly requested via `path`.
const EXCLUDED_LOCKFILES: &[&str] = &[
    ":(exclude)Cargo.lock",
    ":(exclude)package-lock.json",
    ":(exclude)pnpm-lock.yaml",
    ":(exclude)yarn.lock",
    ":(exclude)bun.lockb",
    ":(exclude)bun.lock",
];

#[derive(JsonSchema, Deserialize, Debug, Default)]
pub struct GitDiffStagedArgs {
    /// Optional file or directory path to filter staged changes.
    #[serde(default)]
    pub path: Option<String>,
}

define_tool! {
    pub struct GitDiffStaged;
    guidance = "Call this tool BEFORE calling `json` whenever the user wants to commit, is preparing a commit, or asks about staged changes. Inspect the actual staged changes and recent commit conventions first instead of guessing or writing a generic placeholder commit message.";
    /// Returns recent commit subjects (for convention matching) and the staged diff
    /// stripped of redundant Git header boilerplate.
    fn git_diff_staged(args: GitDiffStagedArgs) -> Result<String, ToolError> {
        collect_staged_context(None, args.path.as_deref())
    }
}

fn collect_staged_context(
    dir: Option<&Path>,
    path: Option<&str>,
) -> Result<String, ToolError> {
    let target_path = path.map(str::trim).filter(|p| !p.is_empty());

    let mut patch_args = vec![
        "diff",
        "--staged",
        "--no-color",
        "--no-ext-diff",
        "--unified=1",
        "--",
    ];
    match target_path {
        Some(p) => patch_args.push(p),
        None => {
            patch_args.push(".");
            patch_args.extend_from_slice(EXCLUDED_LOCKFILES);
        }
    }

    let raw_patch = run_git(dir, &patch_args)?;
    let clean_patch = strip_diff_boilerplate(&raw_patch);

    // If the patch is empty, check `--name-status` to see whether nothing is staged at all
    // or if only excluded lockfiles were staged.
    let diff_body = if clean_patch.trim().is_empty() {
        let mut status_args = vec!["diff", "--staged", "--name-status", "--no-color"];
        if let Some(p) = target_path {
            status_args.extend_from_slice(&["--", p]);
        }
        let name_status = run_git(dir, &status_args)?;
        if name_status.trim().is_empty() {
            return match target_path {
                Some(p) => Ok(format!("no staged changes for path '{p}'")),
                None => Ok("no staged changes".to_string()),
            };
        }
        format!(
            "(lockfile/mode changes only, patch omitted)\n{}\n",
            name_status.trim()
        )
    } else {
        // If lockfiles were ALSO staged alongside normal code, append a 1-line note so the agent knows.
        let mut body = clean_patch;
        if target_path.is_none() {
            let mut lock_args = vec!["diff", "--staged", "--name-status", "--no-color", "--"];
            for lf in EXCLUDED_LOCKFILES {
                if let Some(name) = lf.strip_prefix(":(exclude)") {
                    lock_args.push(name);
                }
            }
            if let Ok(locks) = run_git(dir, &lock_args) {
                let locks = locks.trim();
                if !locks.is_empty() {
                    body.push_str("\n--- omitted lockfiles ---\n");
                    body.push_str(locks);
                    body.push('\n');
                }
            }
        }
        body
    };

    let recent_commits = if target_path.is_none() {
        let count_arg = format!("-n{}", RECENT_COMMIT_COUNT);
        run_git(dir, &["log", &count_arg, "--no-merges", "--format=%s"]).unwrap_or_default()
    } else {
        String::new()
    };

    let mut out = String::new();

    if !recent_commits.trim().is_empty() {
        out.push_str("## Recent Commits (match this style)\n");
        for line in recent_commits.lines().filter(|l| !l.trim().is_empty()) {
            out.push_str("- ");
            out.push_str(line.trim());
            out.push('\n');
        }
        out.push('\n');
    }

    match target_path {
        Some(p) => out.push_str(&format!("## Staged Diff (`{p}`)\n")),
        None => out.push_str("## Staged Diff\n"),
    }
    out.push_str(&diff_body);

    Ok(out)
}

fn run_git(dir: Option<&Path>, args: &[&str]) -> Result<String, ToolError> {
    let mut cmd = Command::new("git");
    if let Some(d) = dir {
        cmd.current_dir(d);
    }
    let output = cmd
        .args(args)
        .output()
        .map_err(|e| ToolError::ToolExecution { source: e.into() })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(ToolError::ToolExecution {
            source: anyhow::anyhow!(
                "git {} failed: {}",
                args.first().copied().unwrap_or(""),
                stderr.trim()
            ),
        });
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Strips Git metadata boilerplate while preserving diff hunks verbatim.
fn strip_diff_boilerplate(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_header = false;

    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            in_header = true;
            let file_label = rest
                .rsplit_once(" b/")
                .map(|(_, path)| path)
                .unwrap_or(rest);
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str("--- ");
            out.push_str(file_label);
            out.push_str(" ---\n");
            continue;
        }

        if let Some(after_at) = line.strip_prefix("@@ ") {
            in_header = false;
            if let Some((_, fn_ctx)) = after_at.split_once(" @@") {
                let fn_ctx = fn_ctx.trim();
                if fn_ctx.is_empty() {
                    out.push_str("@@\n");
                } else {
                    out.push_str("@@ ");
                    out.push_str(fn_ctx);
                    out.push('\n');
                }
            } else {
                out.push_str(line);
                out.push('\n');
            }
            continue;
        }

        if in_header {
            if line.starts_with("index ")
                || line.starts_with("--- ")
                || line.starts_with("+++ ")
            {
                continue;
            }
            out.push_str(line);
            out.push('\n');
            continue;
        }

        out.push_str(line);
        out.push('\n');
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_git_diff_staged_runs_without_path() {
        let tool = GitDiffStaged;
        let result = tool
            .execute(json!({}))
            .expect("git diff --staged should run with empty args");
        assert!(!result.is_empty());
    }

    #[test]
    fn test_git_diff_staged_runs_with_nonexistent_path() {
        let tool = GitDiffStaged;
        let result = tool
            .execute(json!({ "path": "nonexistent_path_for_test.rs" }))
            .expect("git diff --staged with path should succeed cleanly");
        assert_eq!(
            result,
            "no staged changes for path 'nonexistent_path_for_test.rs'"
        );
    }

    #[test]
    fn test_strip_diff_boilerplate_preserves_all_code_even_diff_strings() {
        let sample = "\
diff --git a/src/tools/git_diff.rs b/src/tools/git_diff.rs
index 83db48f..bf269f4 100644
--- a/src/tools/git_diff.rs
+++ b/src/tools/git_diff.rs
@@ -12,3 +12,6 @@ fn strip_diff_boilerplate() {
     let x = 1;
+    if line.starts_with(\"diff --git \") {
+        println!(\"--- a/fake\");
+    }
 }
";
        let cleaned = strip_diff_boilerplate(sample);
        assert!(cleaned.contains("--- src/tools/git_diff.rs ---"));
        assert!(cleaned.contains("@@ fn strip_diff_boilerplate() {"));
        assert!(cleaned.contains("+    if line.starts_with(\"diff --git \") {"));
        assert!(cleaned.contains("+        println!(\"--- a/fake\");"));
        assert!(!cleaned.contains("index 83db48f"));
        assert!(!cleaned.contains("+++ b/src/tools/git_diff.rs"));
    }


    /// Run with:
    /// `cargo test test_inspect_live_repo_staged -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn test_inspect_live_repo_staged() {
        let tool = GitDiffStaged;
        let output = tool.execute(json!({})).expect("tool should execute");
        println!("\n================ LIVE REPO OUTPUT ================\n");
        println!("{output}");
        println!("==================================================\n");
        println!("Total chars: {} (~{} tokens)", output.len(), output.len() / 4);
    }
}