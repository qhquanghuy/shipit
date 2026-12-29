#![expect(
    clippy::disallowed_methods,
    reason = "this module reads the environment: the Claude Code session a command runs in"
)]

use crate::edge::check_env::under_recheck;
use crate::pure::session::{ClaudeSession, session_to_check};

pub(crate) fn current_session(command: &str) -> Option<ClaudeSession> {
    let claudecode = std::env::var("CLAUDECODE").ok();
    let id = std::env::var("CLAUDE_CODE_SESSION_ID").ok();
    session_to_check(
        command,
        under_recheck(),
        claudecode.as_deref(),
        id.as_deref(),
    )
}
