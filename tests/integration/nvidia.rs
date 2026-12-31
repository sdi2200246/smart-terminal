#[cfg(test)]
mod integration {
    use schemars::JsonSchema;
    use serde::Deserialize;
    use smart_terminal::core::{
        AgentRequest, CoreAgentSession, LLMProvider, Model, ModelName, ToolMetaData, ToolSafety,
    };
    use smart_terminal::providers::NvidiaClient;

    fn init_test_env() {
        dotenv::dotenv().ok();
    }

    fn simple_session(user_msg: &str) -> CoreAgentSession {
        CoreAgentSession::new()
            .with_system("You are a helpful assistant.")
            .with_user(user_msg)
    }

    /// Test 1: Basic completion / chat response.
    /// Runs a simple prompt and expects the model to return a conclusion.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    #[ignore = "requires NVIDIA_API_KEY"]
    async fn complete_returns_conclusion() {
        init_test_env();

        let client = NvidiaClient::default();
        let session = simple_session("What is 2 + 2? Reply with just the number.");
        let model = Model::new(ModelName::Nemotron3_5SuperVlFree, 0.1);
        let tools_metadata: Vec<ToolMetaData> = vec![];

        let request = AgentRequest {
            model: &model,
            session: &session,
            tools_metadata: &tools_metadata,
        };

        let result = client.complete(request).await;
        assert!(result.is_ok(), "complete() failed: {:?}", result.err());

        let response = result.unwrap();
        assert!(!response.is_empty(), "expected non-empty response");
        let first_call = &response.calls()[0];
        println!("Response from NVIDIA: {:?}", first_call);
        assert_eq!(first_call.name(), "stop");
    }

    /// Test 2: Tool calling.
    /// Passes a function declaration and asks the model a question that triggers the tool.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    #[ignore = "requires NVIDIA_API_KEY"]
    async fn complete_returns_real_tool_call() {
        init_test_env();

        let client = NvidiaClient::default();

        let session = CoreAgentSession::new()
            .with_system(
                "You are a helpful assistant. Use the get_weather tool when asked about weather.",
            )
            .with_user("What is the weather in Athens?");

        let model = Model::new(ModelName::Nemotron3_5SuperVlFree, 0.1);

        let tools_metadata = vec![ToolMetaData {
            name: "get_weather".into(),
            description: "Get current weather for a city".into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": { "city": { "type": "string" } },
                "required": ["city"]
            }),
            safety: ToolSafety::Safe,
        }];

        let request = AgentRequest {
            model: &model,
            session: &session,
            tools_metadata: &tools_metadata,
        };

        let result = client.complete(request).await;
        assert!(result.is_ok(), "complete() failed: {:?}", result.err());

        let response = result.unwrap();
        assert!(!response.is_empty(), "expected at least one tool call");
        let call = &response.calls()[0];
        println!("Tool call from NVIDIA: {:?}", call);
        assert_eq!(call.name(), "get_weather");
        assert!(
            call.arguments().get("city").is_some(),
            "expected 'city' argument in tool call"
        );
    }

    /// Test 3: Structured JSON output.
    /// Requests a strongly-typed schema and deserializes the JSON response.
    #[derive(JsonSchema, Deserialize, Debug)]
    #[schemars(deny_unknown_fields)]
    struct CityInfo {
        city: String,
        country: String,
        population_millions: f64,
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    #[ignore = "requires NVIDIA_API_KEY"]
    async fn complete_structured_returns_valid_json() {
        init_test_env();

        let client = NvidiaClient::default();
        let session = simple_session("Return JSON info about Tokyo, Japan.");

        let schema = serde_json::to_value(schemars::schema_for!(CityInfo)).unwrap();
        let result = client.complete_structured(&session, schema).await;
        assert!(
            result.is_ok(),
            "complete_structured() failed: {:?}",
            result.err()
        );

        let value = result.unwrap();
        println!("Structured output from NVIDIA: {:?}", value);
        let info: CityInfo =
            serde_json::from_value(value).expect("response should deserialize into CityInfo");
        assert_eq!(info.city.to_lowercase(), "tokyo");
        assert_eq!(info.country.to_lowercase(), "japan");
        assert!(info.population_millions > 0.0);
    }
}
