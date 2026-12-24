//! Room for strings that could not be borrowed from the document.

use bumpalo::Bump;
use bumpalo::collections::String as BumpString;

use crate::read::escapes::unescape_into;

/// Holds the text of strings that had escapes in them.
///
/// Strings without escapes can be borrowed from the document. For the others,
/// this saves asking the system for memory each time: keep one arena and
/// [`reset`](Arena::reset) it between documents.
#[derive(Default)]
pub struct Arena {
    bump: Bump,
}

impl Arena {
    pub fn new() -> Self {
        Arena::default()
    }

    /// Drops all strings, but keeps the memory for the next document.
    pub fn reset(&mut self) {
        self.bump.reset();
    }

    #[inline(always)]
    pub(crate) fn unescape(&self, raw: &str, next_slash: impl Fn(usize) -> usize) -> Option<&str> {
        let mut out = BumpString::with_capacity_in(raw.len(), &self.bump);
        unescape_into(raw, &mut out, next_slash)?;
        Some(out.into_bump_str())
    }
}
