//! Terminal panes that work like an editor: each command a block, the
//! prompt a real editor, panes split and tabbed. Built on the raw
//! [`terminal`](crate::terminal) view, which still draws full-screen
//! programs and shells without integration.

pub mod complete;
pub mod history;
pub mod input;
pub mod integration;
pub mod session;

pub use complete::{Completion, CompletionContext, CompletionKind, CompletionProvider, HistoryCompletion, PathCompletion};
pub use history::History;
pub use input::{Menu, Outcome, PromptInput, Search};
pub use integration::{CLEAR_LINE, Shell, ShellIntegration, shell_command, user_shell};
pub use session::{Block, BlockId, BlockRows, Display, Phase, Session, Submit};
