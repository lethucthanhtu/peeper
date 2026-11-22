//! Owner: T13. Bridge host: spawn, talk to and supervise bridge processes.

pub mod errors;
#[allow(unsafe_code)]
pub mod job;
pub mod manifest;
pub mod provider;
pub mod rpc;
pub mod spawner;
pub mod stderr;
pub mod supervisor;
