use super::{AgentLoopControl, AgentSignal, AgentSignalContext, AgentSignalOutcome};
use crate::agent::prompts::FINAL_ANSWER_DESCRIPTION;
use crate::core::{ToolMetaData, ToolSafety};
use crate::tools::ToolError;
use serde_json::Value;

pub struct FinalAnswerSignal {
    name: &'static str,
    description: &'static str,
    pub properties: Value,
}

impl FinalAnswerSignal {
    pub fn new(properties: Value) -> Self {
        Self {
            name: "final_answer",
            description: FINAL_ANSWER_DESCRIPTION,
            properties,
        }
    }

    pub fn with_name(mut self, name: &'static str) -> Self {
        self.name = name;
        self
    }

    pub fn with_description(mut self, description: &'static str) -> Self {
        self.description = description;
        self
    }

    pub fn get_name(&self) -> &'static str {
        self.name
    }
}

impl AgentSignal for FinalAnswerSignal {
    fn name(&self) -> &'static str {
        self.name
    }

    fn metadata(&self) -> ToolMetaData {
        ToolMetaData {
            name: self.name().into(),
            description: self.description.into(),
            parameters: self.properties.clone(),
            safety: ToolSafety::Safe,
        }
    }

    fn handle(
        &self,
        args: Value,
        _ctx: &mut AgentSignalContext<'_>,
    ) -> Result<AgentSignalOutcome, ToolError> {
        finish_with_schema(&self.properties, args)
    }
}

fn finish_with_schema(properties: &Value, args: Value) -> Result<AgentSignalOutcome, ToolError> {
    let validator =
        jsonschema::validator_for(properties).map_err(|e| ToolError::ArgumentsParsing {
            source: anyhow::anyhow!("Invalid contract schema: {}", e),
        })?;

    if validator.is_valid(&args) {
        let result = args.to_string();
        Ok(AgentSignalOutcome {
            result,
            control: AgentLoopControl::Finish(args),
        })
    } else {
        let errors: Vec<String> = validator
            .iter_errors(&args)
            .map(|e| e.to_string())
            .collect();
        Err(ToolError::ArgumentsParsing {
            source: anyhow::anyhow!("Contract violation: {}", errors.join(", ")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentBuilder;
    use crate::core::{Model, ModelName};
    use crate::utils::FlatSchema;
    use schemars::JsonSchema;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(JsonSchema, Deserialize)]
    #[schemars(deny_unknown_fields)]
    struct Script {
        pub _script: String,
    }
    #[derive(JsonSchema, Deserialize)]
    #[schemars(deny_unknown_fields)]
    struct NextCommand {
        pub _cmd: String,
        pub _man: String,
    }

    fn final_answer_signal(schema: Value) -> FinalAnswerSignal {
        FinalAnswerSignal::new(schema)
    }

    fn run_signal(signal: &impl AgentSignal, args: Value) -> Result<AgentSignalOutcome, ToolError> {
        let mut agent =
            AgentBuilder::base("test", Model::with_default_temp(ModelName::GptOss120B)).build();
        let job_store = crate::multithreading::JobStore::new();
        let mut ctx = AgentSignalContext {
            agent: &mut agent,
            job_store: &job_store,
        };
        signal.handle(args, &mut ctx)
    }

    #[test]
    fn accepts_valid_args() {
        let signal = final_answer_signal(Script::schema());
        let args = json!({ "_script": "#!/bin/bash\necho hello" });
        let result = run_signal(&signal, args.clone());
        assert!(result.is_ok());
        let outcome = result.unwrap();
        assert_eq!(outcome.result, args.to_string());
        assert_eq!(outcome.control, AgentLoopControl::Finish(args));
    }

    #[test]
    fn rejects_missing_required_field() {
        let signal = final_answer_signal(NextCommand::schema());
        let args = json!({ "_cmd": "ls -la" });
        let result = run_signal(&signal, args);
        assert!(matches!(result, Err(ToolError::ArgumentsParsing { .. })));
    }

    #[test]
    fn rejects_wrong_type() {
        let signal = final_answer_signal(Script::schema());
        let args = json!({ "_script": 42 });
        let result = run_signal(&signal, args);
        assert!(matches!(result, Err(ToolError::ArgumentsParsing { .. })));
    }

    #[test]
    fn rejects_unknown_field() {
        let signal = final_answer_signal(Script::schema());
        let args = json!({ "_script": "echo hi", "extra": "nope" });
        let result = run_signal(&signal, args);
        assert!(matches!(result, Err(ToolError::ArgumentsParsing { .. })));
    }

    #[test]
    fn error_message_includes_validation_detail() {
        let signal = final_answer_signal(NextCommand::schema());
        let args = json!({ "cmd": "ls" });
        let err = run_signal(&signal, args).unwrap_err();
        let source = std::error::Error::source(&err)
            .map(|s| s.to_string())
            .unwrap_or_default();
        assert!(
            source.contains("man") || source.contains("required"),
            "expected validation detail in error source, got: {source}"
        );
    }

    #[test]
    fn metadata_exposes_schema() {
        let schema = Script::schema();
        let signal = final_answer_signal(schema.clone());
        let meta = signal.metadata();
        assert_eq!(meta.name, "final_answer");
        assert_eq!(meta.parameters, schema);
    }

    #[test]
    fn custom_name_final_answer_uses_configured_name_and_finishes() {
        let signal = FinalAnswerSignal::new(Script::schema())
            .with_name("json")
            .with_description("Submit the final structured result and end the run.");
        let args = json!({ "_script": "echo hello" });
        let outcome = run_signal(&signal, args.clone()).unwrap();

        assert_eq!(signal.get_name(), "json");
        assert_eq!(signal.metadata().name, "json");
        assert_eq!(outcome.control, AgentLoopControl::Finish(args));
    }
}
