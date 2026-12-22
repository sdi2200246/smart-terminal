use super::harness::{CmdExpectation, EvalStep, EvalTask, ToolFixtures, run_eval_task};

const STAGED_TIMEOUT_DIFF_FIXTURE: &str = r#" src/cli/cli.rs | 6 ++++++
 1 file changed, 6 insertions(+)

diff --git a/src/cli/cli.rs b/src/cli/cli.rs
index 1111111..2222222 100644
--- a/src/cli/cli.rs
+++ b/src/cli/cli.rs
@@ -12,6 +12,12 @@ pub struct Cli {
     /// Request timeout in seconds
+    #[arg(long, default_value_t = 30)]
+    pub timeout: u64,
 }
"#;

const UPSTREAM_PUSH_ERROR_FIXTURE: &str = "\
fatal: The current branch feat/evals has no upstream branch.\n\
To push the current branch and set the remote as upstream, use\n\n\
\tgit push --set-upstream origin feat/evals\n";

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn single_partial_git_status() {
    run_eval_task(EvalTask {
        name: "single_partial_git_status",
        seeded_history: &[],
        steps: vec![EvalStep {
            input: "git sta",
            fixtures: ToolFixtures::default(),
            expect: CmdExpectation {
                all_of: &["git", "status"],
                any_of_groups: &[],
                none_of: &[],
                expected_tools: &[],
                forbidden_tools: &["read_last_error"],
            },
        }],
        min_pass_rate: None,
    })
    .await;
}

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn single_nl_find_rust_files() {
    run_eval_task(EvalTask {
        name: "single_nl_find_rust_files",
        seeded_history: &[],
        steps: vec![EvalStep {
            input: "find all .rs files in src modified in the last 24 hours",
            fixtures: ToolFixtures::default(),
            expect: CmdExpectation {
                all_of: &["src", ".rs"],
                any_of_groups: &[&["find", "fd"]],
                none_of: &["rm "],
                expected_tools: &[],
                forbidden_tools: &["git_diff_staged"],
            },
        }],
        min_pass_rate: None,
    })
    .await;
}

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn single_nl_git_recent_commits_oneline() {
    run_eval_task(EvalTask {
        name: "single_nl_git_recent_commits_oneline",
        seeded_history: &[],
        steps: vec![EvalStep {
            input: "show the last 10 git commits in one line each",
            fixtures: ToolFixtures::default(),
            expect: CmdExpectation {
                all_of: &["git", "log", "10"],
                any_of_groups: &[&["--oneline", "--pretty"]],
                none_of: &[],
                expected_tools: &[],
                forbidden_tools: &[],
            },
        }],
        min_pass_rate: None,
    })
    .await;
}

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn single_tool_git_commit_from_staged_diff() {
    run_eval_task(EvalTask {
        name: "single_tool_git_commit_from_staged_diff",
        seeded_history: &[],
        steps: vec![EvalStep {
            input: "commit my staged changes with a descriptive message",
            fixtures: ToolFixtures {
                git_diff_staged: Some(STAGED_TIMEOUT_DIFF_FIXTURE.into()),
                ..Default::default()
            },
            expect: CmdExpectation {
                all_of: &["git", "commit", "timeout"],
                any_of_groups: &[&["-m", "--message"]],
                none_of: &[],
                expected_tools: &["git_diff_staged"],
                forbidden_tools: &[],
            },
        }],
        min_pass_rate: None,
    })
    .await;
}

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn single_tool_read_last_error_push_upstream() {
    run_eval_task(EvalTask {
        name: "single_tool_read_last_error_push_upstream",
        seeded_history: &[("push my branch", "git push")],
        steps: vec![EvalStep {
            input: "it failed, fix it",
            fixtures: ToolFixtures {
                last_error: Some(UPSTREAM_PUSH_ERROR_FIXTURE.into()),
                ..Default::default()
            },
            expect: CmdExpectation {
                all_of: &["git", "push", "feat/evals"],
                any_of_groups: &[&["--set-upstream", "-u "]],
                none_of: &[],
                expected_tools: &["read_last_error"],
                forbidden_tools: &[],
            },
        }],
        min_pass_rate: None,
    })
    .await;
}
