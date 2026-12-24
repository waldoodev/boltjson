//! The text that a repair writes.

/// The new text. If there is not enough memory for it, this is only noted.
#[derive(Default)]
pub(super) struct Out {
    bytes: Vec<u8>,
    pub is_full: bool,
    /// In a trial, nothing is written. This is how long the text would be.
    trial: Option<usize>,
}

impl Out {
    pub fn with_room(room: usize) -> Self {
        let mut out = Out::default();
        out.is_full = out.bytes.try_reserve(room).is_err();
        out
    }

    /// For finding out what would happen after a text of this length.
    pub fn trial(len: usize) -> Self {
        Out { trial: Some(len), ..Out::default() }
    }

    pub fn is_trial(&self) -> bool {
        self.trial.is_some()
    }

    pub fn len(&self) -> usize {
        self.trial.unwrap_or(self.bytes.len())
    }

    #[inline(always)]
    pub fn add(&mut self, text: &str) {
        if let Some(len) = &mut self.trial {
            *len += text.len();
            return;
        }
        if self.bytes.capacity() - self.bytes.len() < text.len() {
            self.is_full |= self.bytes.try_reserve(text.len()).is_err();
        }
        if !self.is_full {
            self.bytes.extend_from_slice(text.as_bytes());
        }
    }

    /// Puts something other than text there: a bracket, a comma or a space.
    pub fn set(&mut self, at: usize, sign: u8) {
        if let Some(byte) = self.bytes.get_mut(at) {
            *byte = sign;
        }
    }

    pub fn insert(&mut self, at: usize, sign: u8) {
        if let Some(len) = &mut self.trial {
            *len += 1;
            return;
        }
        self.is_full |= self.bytes.try_reserve(1).is_err();
        if !self.is_full && at <= self.bytes.len() {
            self.bytes.insert(at, sign);
        }
    }

    /// Takes away the bracket at the end.
    pub fn remove_last(&mut self) {
        match &mut self.trial {
            Some(len) => *len -= 1,
            None => _ = self.bytes.pop(),
        }
    }

    /// Takes the place of what comes after this place in the other text.
    pub fn replace_end(mut self, mut other: Out, start: usize) -> Out {
        other.bytes.truncate(start);
        other.is_full |= self.is_full || other.bytes.try_reserve(self.bytes.len()).is_err();
        if !other.is_full {
            other.bytes.append(&mut self.bytes);
        }
        other
    }

    /// Everything after the first byte, or with a bracket instead of it.
    pub fn finish(mut self, bracket: Option<u8>) -> Vec<u8> {
        match bracket {
            Some(sign) => self.set(0, sign),
            None if self.bytes.is_empty() => {}
            None => _ = self.bytes.remove(0),
        }
        self.bytes
    }
}
