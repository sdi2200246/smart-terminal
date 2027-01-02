pub const TOOL_CALL_ORDER: &str = r####"
If a tool call depends on information from another tool, wait for that result before making the dependent call. Independent tool calls should be requested together in the same response; the runtime executes them concurrently as background jobs so slow commands never block your investigation.
- Fast calls return their result in the same turn; slow calls return a pending status with a Job ID and keep running in the background.
- Start potentially slow commands early alongside other independent calls.
- When a call returns a pending Job ID, DO NOT call `wait_job` immediately if you still have other independent steps or tool calls you can run first. Keep advancing the investigation with other tools while the background job runs.
- When background jobs finish (complete or fail), you will automatically receive a `<tasks_notifications>` message. It already contains the full output or error — no further `wait_job` call is needed for those jobs. The results have been consumed; calling `wait_job` for a notified Job ID returns NotFound.
- Only call `wait_job` for a **still-running** job (one whose ID has NOT appeared in any `<tasks_notifications>`) when you have no other independent work left or when your next step strictly requires its output. `wait_job` must be called on its own with no other calls in that turn.
"####;

pub const FINAL_ANSWER_TOOL: &str = r####"
When you have completed the task, call the completion tool once with the complete result in the required output shape. Do not answer in plain text without calling it..
"####;

pub const STRUCTURING_SYSTEM_PROMPT: &str =
    "Your one and ONLY job is to return the following text into the scheema provided to you";

pub const ENVIRONMENT_CONTEXT: &str = r####"
The `Context:` system message may include:
- `shell`: the active shell; match its syntax when relevant.
- `os`: the operating system; account for platform-specific tools and flags.
- `cwd` and `cwd_contents`: the working directory and its top-level entries.
- `history`: recent shell commands, most recent last.
- `shell_tools`: installed command-line tools and their versions.

Treat provided context values as ground truth. Use only the fields present in the context.
"####;

pub const FINAL_ANSWER_DESCRIPTION: &str = "Submits the final answer to the user. Use this tool when you have gathered all required information and are ready to finish.";

pub fn format_user_preferences(preferences: &str) -> String {
    format!(
        r"## Saved User Preferences (Highest Priority Command Preferences)
The user has saved preferences for how shell commands should be chosen and structured:
<saved_user_preferences>
{preferences}
</saved_user_preferences>

Strict Guardrails for Saved User Preferences:
- Apply these preferences ONLY to the suggested shell command itself (tool selection, CLI flags, pipelines, or output-coloring flags)."
    )
}

pub const SCRATCHPAD_GUIDANCE: &str = "Before returning your answer to the user, you MUST call `update_scratchpad` with the complete updated state. Update it after every meaningful investigation milestone. Maintain a concise, durable summary of the main goal, completed milestones, current focus, and vital findings so the investigation can resume from it. Always submit the full updated scratchpad, not a partial patch. The scratchpad is working state, not the final response.";

pub const WAIT_JOB_GUIDANCE: &str = "Do NOT call `wait_job` immediately after receiving a pending `Job ID` if you still have other independent investigation steps to perform. Continue calling other tools while the background job runs so slow commands do not stall your progress. When a background job finishes, `<tasks_notifications>` will automatically deliver the full output or error — do NOT call `wait_job` for Job IDs already seen in a `<tasks_notifications>` (the results are consumed; it will return NotFound). Only call `wait_job` for a **still-running** job whose ID has NOT yet appeared in any `<tasks_notifications>`. ALWAYS call `wait_job` alone in its turn with no other tool or signal calls.";

pub fn pending_job_message(threshold_secs: u64, job_id: &str, wait_job_name: &str) -> String {
    format!(
        "Still running in the background after {}s. Job ID: {}. Continue with other independent tool calls first; you will receive a `<tasks_notifications>` message with its result when it finishes or fails, or you can call `{}` with this ID on its own in a later turn if you are blocked on its output.",
        threshold_secs, job_id, wait_job_name
    )
}

pub fn must_run_alone_message(sig_name: &str) -> String {
    format!(
        "`{}` must be called on its own, with no other calls in the same turn.",
        sig_name
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_call_batch_policy_matches_runtime_execution() {
        assert!(TOOL_CALL_ORDER.contains("executes them concurrently as background jobs"));
        assert!(TOOL_CALL_ORDER.contains("pending status with a Job ID"));
        assert!(TOOL_CALL_ORDER.contains("<tasks_notifications>"));
        assert!(TOOL_CALL_ORDER.contains("wait_job"));
        assert!(WAIT_JOB_GUIDANCE.contains("<tasks_notifications>"));
    }

    #[test]
    fn shared_completion_policy_does_not_hardcode_completion_tool_name() {
        assert!(!FINAL_ANSWER_TOOL.contains("`final_answer`"));
        assert!(!FINAL_ANSWER_TOOL.contains("`json`"));
        assert!(FINAL_ANSWER_TOOL.contains("call the completion tool once"));
        assert!(FINAL_ANSWER_TOOL.contains("required output shape"));
    }

    #[test]
    fn saved_user_preferences_are_framed_with_command_only_guardrails() {
        let formatted = format_user_preferences("Prefer jq -C.");
        assert!(formatted.contains("<saved_user_preferences>\nPrefer jq -C.\n"));
        assert!(formatted.contains("ONLY to the suggested shell command itself"));
    }
}
