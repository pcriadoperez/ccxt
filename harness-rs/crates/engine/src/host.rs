use crate::types::*;
use futures::future::BoxFuture;

/// A part of the state that changed, so the interface knows what to fetch again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part { Settings, Desks, Accounts, Orders, Strategies, Watches, News, Mcp, Panels, Playbooks, Approvals, Notices, Equity }

/// What the parts of the engine may ask of the whole. Tests put a fake here.
pub trait Host: Send + Sync {
    fn halted(&self) -> Option<Halted>;
    /// Shows an approval card and waits for the user, or for the card to run out.
    fn approve(&self, request: Approval) -> BoxFuture<'static, bool>;
    fn notice(&self, level: Level, title: &str, text: &str, desk: Option<&str>);
    fn changed(&self, part: Part);
    fn wake(&self, desk: &str, text: &str, external: bool);
    fn metric(&self, strategy: &str);
    /// Blanks out any stored key that an error message repeats.
    fn clean(&self, text: &str) -> String {
        text.into()
    }
}
