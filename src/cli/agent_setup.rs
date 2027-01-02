use crate::agent::{InvestigatorToolFactory, NextCmdToolFactory};
use crate::core::Capability;
use crate::tools::{Bash, GitDiffStaged, ReadDir, ReadFile, ReadLastError , ShellAliases};

pub struct CliToolProvider;

impl InvestigatorToolFactory for CliToolProvider {
    fn planner_tools(&self) -> Vec<Box<dyn Capability>> {
        vec![Box::new(ReadDir)]
    }

    fn executor_tools(&self) -> Vec<Box<dyn Capability>> {
        vec![Box::new(ReadDir), Box::new(Bash), Box::new(ReadFile)]
    }
}

impl NextCmdToolFactory for CliToolProvider {
    fn cmd_predictor_tools(&self) -> Vec<Box<dyn Capability>> {
        vec![
            Box::new(GitDiffStaged),
            Box::new(ReadLastError),
            Box::new(ShellAliases)
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Agent, AgentBuilder, AgentConversationEvent, NextCommand, Plan, Report};
    use crate::core::{Model, ModelName};
    use crate::utils::FlatSchema;

    fn print_complete_prompt(name: &str, agent: Agent) {
        println!("\n========== {name} ==========");
        for event in agent.session.events() {
            if let AgentConversationEvent::System(message) = event {
                println!("{message}");
            }
        }
    }

    #[test]
    fn print_complete_active_role_prompts_for_inspection() {
        let provider = CliToolProvider;
        let planner = AgentBuilder::planner(
            Model::with_default_temp(ModelName::GptOss120B),
            provider.planner_tools(),
            Plan::schema(),
        )
        .with_user_prompt("Prompt preview")
        .build();
        let executor = AgentBuilder::executor(
            Model::with_default_temp(ModelName::GptOss120B),
            provider.executor_tools(),
            Report::schema(),
        )
        .with_user_prompt("Prompt preview")
        .build();
        let predictor = AgentBuilder::cmd_predictor(
            Model::with_default_temp(ModelName::GptOss120B),
            provider.cmd_predictor_tools(),
            NextCommand::schema(),
        )
        .with_user_prompt("Prompt preview")
        .build();

        for (agent, schema_name) in [
            (&planner, "Plan"),
            (&executor, "Report"),
            (&predictor, "NextCommand"),
        ] {
            assert!(agent.system_prompt().contains("[FINAL-ANSWER SCHEMA]"));
            assert!(
                agent
                    .system_prompt()
                    .contains(&format!("\"title\": \"{schema_name}\""))
            );
            assert!(agent.system_prompt().contains("[AVAILABLE TOOLS]"));

        }
        assert!(executor.system_prompt().contains("`update_scratchpad`"));
        assert!(
            executor
                .system_prompt()
                .contains("[AVAILABLE-TOOL GUIDANCE]")
        );
        assert!(!planner.system_prompt().contains("`update_scratchpad`"));
        assert!(!predictor.system_prompt().contains("`update_scratchpad`"));
        assert!(executor.system_prompt().contains("complete updated state"));
        for tool in ["git_diff_staged", "json", "read_last_error"] {
            assert!(
                predictor.system_prompt().contains(&format!("`{tool}`")),
                "predictor prompt is missing the registered {tool} tool"
            );
        }
        assert!(predictor.action_space.get("json").is_some());
        assert!(predictor.action_space.get("final_answer").is_none());
        assert!(predictor.system_prompt().contains("staged changes"));
        assert!(predictor.system_prompt().contains("captured stderr"));

        assert!(planner.action_space.get("wait_job").is_none());
        assert!(executor.action_space.get("wait_job").is_some());
        assert!(predictor.action_space.get("wait_job").is_none());

        print_complete_prompt("PLANNER", planner);
        print_complete_prompt("EXECUTOR", executor);
        print_complete_prompt("COMMAND PREDICTOR", predictor);
    }

    #[test]
    fn executor_prompt_requires_scratchpad_updates_before_final_answer() {
        let provider = CliToolProvider;
        let executor = AgentBuilder::executor(
            Model::with_default_temp(ModelName::GptOss120B),
            provider.executor_tools(),
            Report::schema(),
        )
        .build();

        assert!(executor.action_space.get("update_scratchpad").is_some());
        assert!(
            executor
                .system_prompt()
                .contains("Before returning your answer to the user, you MUST call `update_scratchpad`")
        );
        assert!(executor.system_prompt().contains("complete updated state"));
        assert!(
            !executor
                .system_prompt()
                .contains("runtime rejects a final answer")
        );
    }

    #[test]
    fn predictor_prompt_places_saved_user_preferences_ahead_of_final_schema() {
        let provider = CliToolProvider;
        let predictor = AgentBuilder::cmd_predictor(
            Model::with_default_temp(ModelName::GptOss120B),
            provider.cmd_predictor_tools(),
            NextCommand::schema(),
        )
        .with_user_preferences(Some(
            "Prefer colorized output flags such as `ip -c` and `jq -C`.".into(),
        ))
        .build();

        let prompt = predictor.system_prompt();
        let preferences = prompt.find("[SAVED USER PREFERENCES]").unwrap();
        let schema = prompt.find("[FINAL-ANSWER SCHEMA]").unwrap();
        assert!(preferences < schema);
        assert!(prompt.contains("Prefer colorized output flags"));
        assert!(prompt.contains("\"title\": \"NextCommand\""));
    }
}
