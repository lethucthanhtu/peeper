//! Confirmation of AI agent tool calls (ADR-0062): [`queue`] holds the policy, the waiting
//! prompts and the session allowances; [`gate`] runs one frame's calls through the switches, the
//! queue and the panic latch; [`describe`] words a call for the prompt.

pub mod describe;
pub mod gate;
pub mod queue;
#[cfg(test)]
mod tests;

pub use gate::{Env, McpGate, Policy};
pub use queue::{
    Admission, Class, Confirmation, PROMPT_TIMEOUT, PromptQueue, confirmation_required,
};
