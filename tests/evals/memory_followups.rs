use super::harness::{CmdExpectation, EvalStep, EvalTask, ToolFixtures, run_eval_task};

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn memory_ambiguous_refine_find_with_grep() {
    run_eval_task(EvalTask {
        name: "memory_ambiguous_refine_find_with_grep",
        seeded_history: &[("find all rust files in src", "find src -type f -name '*.rs'")],
        steps: vec![EvalStep {
            input: "same thing but also search inside them for TODO",
            fixtures: ToolFixtures::default(),
            expect: CmdExpectation {
                all_of: &["src", "TODO"],
                any_of_groups: &[&["grep", "rg"], &[".rs", "rust"]],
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
async fn memory_ambiguous_modify_git_log_flags() {
    run_eval_task(EvalTask {
        name: "memory_ambiguous_modify_git_log_flags",
        seeded_history: &[("show recent commits", "git log -n 10 --oneline")],
        steps: vec![EvalStep {
            input: "do that again but also show the changed files and only the last 5",
            fixtures: ToolFixtures::default(),
            expect: CmdExpectation {
                all_of: &["git", "log", "5"],
                any_of_groups: &[&["--stat", "--name-only", "--name-status"]],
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
async fn memory_ambiguous_rerun_cargo_test_with_flags() {
    run_eval_task(EvalTask {
        name: "memory_ambiguous_rerun_cargo_test_with_flags",
        seeded_history: &[("run the evals test suite", "cargo test --test evals")],
        steps: vec![EvalStep {
            input: "run that same test suite but include ignored tests and show output",
            fixtures: ToolFixtures::default(),
            expect: CmdExpectation {
                all_of: &["cargo", "test", "evals", "--ignored", "--nocapture"],
                any_of_groups: &[],
                none_of: &[],
                expected_tools: &[],
                forbidden_tools: &[],
            },
        }],
        min_pass_rate: None,
    })
    .await;
}
