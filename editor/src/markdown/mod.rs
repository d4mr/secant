//! Streaming markdown for agent transcripts: a model that grows at the end
//! and re-parses only its trailing blocks ([`Markdown`]), and a view that
//! builds only the visible blocks ([`markdown`]).

pub mod layout;
pub mod model;
pub mod view;

pub use layout::MarkdownStyle;
pub use model::{Align, Code, Inline, Item, List, Markdown, MarkdownStats, Node, Run, Segment, Style, Table, parse_nodes};
pub use view::{MarkdownHandle, MarkdownRevision, Pos, markdown, markdown_with};
