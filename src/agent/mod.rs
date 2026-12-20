pub mod agents;
pub mod contracts;
pub mod error;
pub mod patterns;
pub(crate) mod prompts;
pub mod session;
pub mod signals;
pub mod workflows;

pub use agents::{
    Agent, AgentBuilder, AgentEvent, AgentState, DefaultAgentHook, ToolsRegulator,
};
pub use contracts::{NextCommand, Plan, PlanStep, Report, Reversibility};
pub use error::AgentError;
pub use patterns::{
    AgentLoopHook, HookAction, OneShot, PermissionDecision, ReactLoop, SignalDispatcher,
    ToolDispatcher, ToolExecutionEngine, ToolExecutionPolicy, ToolPermissionMode,
    DEFAULT_JOB_CAPACITY, TOOL_WAIT_THRESHOLD,
};
pub use session::{AgentConversationEvent, AgentSession, SessionBuilder, DEFAULT_STEPS};
pub use signals::{
    ActionSpaceError, AgentAction, AgentActionSpace, AgentLoopControl, AgentSignal,
    AgentSignalContext, AgentSignalInvocation, AgentSignalOutcome, FinalAnswerSignal,
    ModelCall, ToolInvocation, UpdateScratchpadSignal, WAIT_JOB_NAME,
    WaitJobSignal,
};
pub use workflows::{Investigator, InvestigatorToolFactory, NextCmd, NextCmdToolFactory};
