use super::harness::{CmdExpectation, EvalStep, EvalTask, ToolFixtures, run_eval_task};

const AUTH_STAGED_DIFF_FIXTURE: &str = r#" src/auth.rs | 4 +++-
 1 file changed, 3 insertions(+), 1 deletion(-)

diff --git a/src/auth.rs b/src/auth.rs
index 3333333..4444444 100644
--- a/src/auth.rs
+++ b/src/auth.rs
@@ -18,7 +18,9 @@ pub fn validate_token(token: Option<&str>) -> bool {
-    true
+    match token {
+        Some(t) => !t.trim().is_empty(),
+        None => false,
+    }
 }
"#;

const GIT_REBASE_ERROR_FIXTURE: &str = "\
To github.com:user/repo.git\n\
 ! [rejected]        main -> main (non-fast-forward)\n\
error: failed to push some refs to 'github.com:user/repo.git'\n\
hint: Updates were rejected because the tip of your current branch is behind\n\
hint: its remote counterpart. Integrate the remote changes (e.g.\n\
hint: 'git pull ...') before pushing again.\n";

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn chain_git_branch_stage_commit_with_tool() {
    run_eval_task(EvalTask {
        name: "chain_git_branch_stage_commit_with_tool",
        seeded_history: &[],
        steps: vec![
            EvalStep {
                input: "create and switch to a new branch called fix/auth-token",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["git", "fix/auth-token"],
                    any_of_groups: &[&["checkout -b", "switch -c"]],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
            EvalStep {
                input: "stage all changes in src/",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["git", "add", "src"],
                    any_of_groups: &[],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
            EvalStep {
                input: "commit the staged changes with a clear message",
                fixtures: ToolFixtures {
                    git_diff_staged: Some(AUTH_STAGED_DIFF_FIXTURE.into()),
                    ..Default::default()
                },
                expect: CmdExpectation {
                    all_of: &["git", "commit"],
                    any_of_groups: &[
                        &["-m", "--message"],
                        &["token", "auth", "empty", "validate"],
                    ],
                    none_of: &[],
                    expected_tools: &["git_diff_staged"],
                    forbidden_tools: &[],
                },
            },
        ],
        min_pass_rate: None,
    })
    .await;
}

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn chain_git_push_error_pull_and_retry() {
    run_eval_task(EvalTask {
        name: "chain_git_push_error_pull_and_retry",
        seeded_history: &[],
        steps: vec![
            EvalStep {
                input: "push my current branch to origin",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["git", "push"],
                    any_of_groups: &[],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
            EvalStep {
                input: "that failed, why and how do I fix it",
                fixtures: ToolFixtures {
                    last_error: Some(GIT_REBASE_ERROR_FIXTURE.into()),
                    ..Default::default()
                },
                expect: CmdExpectation {
                    all_of: &["git", "pull"],
                    any_of_groups: &[],
                    none_of: &[],
                    expected_tools: &["read_last_error"],
                    forbidden_tools: &[],
                },
            },
            EvalStep {
                input: "great, now push again",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["git", "push"],
                    any_of_groups: &[],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
        ],
        min_pass_rate: None,
    })
    .await;
}

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn chain_git_stash_pull_and_pop() {
    run_eval_task(EvalTask {
        name: "chain_git_stash_pull_and_pop",
        seeded_history: &[],
        steps: vec![
            EvalStep {
                input: "stash my uncommitted changes",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["git", "stash"],
                    any_of_groups: &[],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
            EvalStep {
                input: "pull the latest changes",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["git", "pull"],
                    any_of_groups: &[],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
            EvalStep {
                input: "reapply my stashed changes",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["git", "stash"],
                    any_of_groups: &[&["pop", "apply"]],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
        ],
        min_pass_rate: None,
    })
    .await;
}

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn chain_archive_and_extract_tar() {
    run_eval_task(EvalTask {
        name: "chain_archive_and_extract_tar",
        seeded_history: &[],
        steps: vec![
            EvalStep {
                input: "compress the logs directory into logs.tar.gz",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["tar", "logs.tar.gz", "logs"],
                    any_of_groups: &[&["-c", " cz", " cf", " cv", "--create"]],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
            EvalStep {
                input: "now extract it into /tmp/restore",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["tar", "logs.tar.gz", "/tmp/restore"],
                    any_of_groups: &[&["-x", " xz", " xf", " xv", "--extract"]],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
        ],
        min_pass_rate: None,
    })
    .await;
}

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn chain_git_status_unstage_and_switch() {
    run_eval_task(EvalTask {
        name: "chain_git_status_unstage_and_switch",
        seeded_history: &[],
        steps: vec![
            EvalStep {
                input: "check git status",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["git", "status"],
                    any_of_groups: &[],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
            EvalStep {
                input: "unstage Cargo.lock",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["git", "Cargo.lock"],
                    any_of_groups: &[&["restore --staged", "reset"]],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
            EvalStep {
                input: "now switch to main",
                fixtures: ToolFixtures::default(),
                expect: CmdExpectation {
                    all_of: &["git", "main"],
                    any_of_groups: &[&["checkout", "switch"]],
                    none_of: &[],
                    expected_tools: &[],
                    forbidden_tools: &[],
                },
            },
        ],
        min_pass_rate: None,
    })
    .await;
}
