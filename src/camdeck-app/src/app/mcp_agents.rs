//! How [`CamDeckApp`] serves AI agent tool calls: it lends the confirmation gate
//! ([`crate::mcp_confirm`]) the app for one step and shows the prompts the gate holds (ADR-0062).

use std::time::Instant;

use super::CamDeckApp;
use crate::mcp_confirm::{Env, McpGate, Policy};

impl CamDeckApp {
    /// Runs the tool calls AI agents sent since the last frame.
    pub(super) fn serve_agents(&mut self) {
        for session in self.mcp.take_closed_sessions() {
            self.mcp_gate.close_session(session);
        }
        let jobs = self.mcp.take_jobs();
        self.run_agent_jobs(jobs, crate::mcp::handle);
        self.state.mcp_agents = self.mcp.shared.agents();
    }

    /// Runs `jobs` through the switches, the confirmation prompt and the panic latch (ADR-0062).
    pub(super) fn run_agent_jobs(
        &mut self,
        jobs: Vec<crate::mcp::Job>,
        mut run: impl FnMut(&mut CamDeckApp, crate::mcp::Job),
    ) {
        self.drive_gate(|gate, app, env| gate.process(app, jobs, env, &mut run));
    }

    /// Applies the user's answer to the prompt on screen, if there is one.
    pub(super) fn resolve_mcp_prompt(&mut self) {
        let answer = self.ui.mcp_confirmation.choice.take();
        self.drive_gate(|gate, app, env| match answer {
            Some(answer) => gate.resolve(app, answer, env, &mut crate::mcp::handle),
            None => gate.process(app, Vec::new(), env, &mut crate::mcp::handle),
        });
    }

    /// Lends the gate the app for one step, then shows its prompts. After a panic the app may be
    /// half changed, so the HTTP server is stopped (without waiting) until restart.
    fn drive_gate(
        &mut self,
        step: impl FnOnce(&mut McpGate, &mut CamDeckApp, &Env<'_, CamDeckApp>) -> bool,
    ) {
        let mut gate = std::mem::take(&mut self.mcp_gate);
        let handle = self.rt.handle.clone();
        let repaint = self.rt.repaint.clone();
        let env = Env {
            policy: self.mcp_policy(),
            handle: &handle,
            describe: &|app: &CamDeckApp, call| {
                crate::mcp_confirm::describe::action(call, &app.state)
            },
            repaint: &*repaint,
            now: Instant::now(),
        };
        let tripped = step(&mut gate, self, &env);
        self.mcp_gate = gate;
        if tripped {
            self.sync_mcp_gates();
        }
        self.ui.mcp_confirmation.prompts = self.mcp_gate.prompts();
    }

    pub(super) fn mcp_policy(&self) -> Policy {
        let settings = &self.state.settings;
        Policy {
            allow: settings.mcp_allow,
            control: settings.mcp_control,
            mode: settings.mcp_confirmation,
        }
    }
}
