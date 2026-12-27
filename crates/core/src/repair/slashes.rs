//! Finding out what the backslashes in a string mean.
//!
//! JSON wants two of them for each one in the text. Language models often forget that in code, in
//! LaTeX, and in the paths of Windows. Most of the time, JSON does not know what comes out then,
//! like `\d` or `\alpha`, so there is only one explanation. But some of them look like an escape:
//! there is a tab in `C:\temp`, and the end of a line in `\nu`. For these, it matters what is
//! around them, and what the others in the same string are.

use crate::read::eight;

/// Commands of LaTeX that start like an escape of JSON. After a real escape, they would not be
/// words any more: `\times` would be a tab and "imes".
const COMMANDS: [&str; 77] = [
    "backslash",
    "bar",
    "because",
    "begin",
    "beta",
    "bf",
    "big",
    "bigcap",
    "bigcup",
    "bigg",
    "biggl",
    "biggr",
    "bigl",
    "bigoplus",
    "bigotimes",
    "bigr",
    "binom",
    "bm",
    "bmod",
    "boldsymbol",
    "bot",
    "boxed",
    "bullet",
    "fbox",
    "flat",
    "footnote",
    "forall",
    "frac",
    "frown",
    "nabla",
    "natural",
    "nearrow",
    "neq",
    "newcommand",
    "newline",
    "newpage",
    "noindent",
    "nolimits",
    "nonumber",
    "notin",
    "rVert",
    "rangle",
    "rbrace",
    "rceil",
    "ref",
    "renewcommand",
    "rfloor",
    "rho",
    "right",
    "rightarrow",
    "rightleftharpoons",
    "rm",
    "rvert",
    "tag",
    "tau",
    "text",
    "textbf",
    "textcolor",
    "textit",
    "textrm",
    "textsc",
    "textsf",
    "textstyle",
    "textsuperscript",
    "texttt",
    "tfrac",
    "therefore",
    "theta",
    "thinspace",
    "tilde",
    "times",
    "title",
    "toprule",
    "triangle",
    "triangleleft",
    "triangleq",
    "triangleright",
];

/// These could also be the start of a line or of a cell in a table, so they only count if there are
/// others in the same string that JSON does not know.
const PERHAPS: [&str; 18] = [
    "ncong",
    "ne",
    "neg",
    "nexists",
    "ngeq",
    "ni",
    "nleq",
    "nless",
    "nmid",
    "not",
    "nparallel",
    "nsim",
    "nu",
    "tan",
    "tanh",
    "tiny",
    "to",
    "top",
];

/// Many paths start with one of these. So `\nsrc\main.rs` is a line that starts with a path, and
/// no path with a folder that is called `nsrc`.
const FOLDERS: [&str; 18] = [
    "app",
    "apps",
    "assets",
    "bin",
    "components",
    "config",
    "crates",
    "docs",
    "examples",
    "include",
    "lib",
    "packages",
    "public",
    "scripts",
    "src",
    "test",
    "tests",
    "tools",
];

/// Windows has no longer paths than this, unless somebody asks for them.
const LONGEST_PATH: usize = 260;

/// What the backslashes in a string mean. All questions have to come in the order of the text.
pub(super) struct Slashes<'t> {
    text: &'t [u8],
    /// The end of the text is missing.
    is_cut: bool,
    /// There are some that JSON does not know. So nobody has thought about JSON there, and it is
    /// only by chance that it knows some of the others.
    pub is_raw: bool,
    /// Some of them are ends of lines for sure.
    has_lines: bool,
    /// Some of them are tabs for sure.
    has_tabs: bool,
    /// Some of them are in a path like `C:\folder\file`.
    has_drive: bool,
    /// There is something like `\x1b` or `\xc3\xa9`. Nobody has these characters in a text, so this
    /// is code.
    has_bytes: bool,
    /// There is a command of LaTeX.
    is_latex: bool,
    /// Some of them have a second one before a letter, like they should.
    is_doubled: bool,
    path: Path,
    /// The quote that is open in some code, and up to where this is known.
    quotes: (Option<Open>, usize),
    /// There are backticks without a backslash. Nobody has asked yet if there is nothing here.
    has_ticks: Option<bool>,
}

/// A quote in some code.
#[derive(Clone, Copy)]
struct Open {
    quote: u8,
    /// Nobody writes a quote like this in a sentence.
    is_sure: bool,
}

/// The last part of a text that could be a path.
#[derive(Clone, Copy, Default)]
struct Path {
    is_path: bool,
    has_drive: bool,
    /// All backslashes before this are a part of it.
    end: usize,
    /// The last name starts with an `n`, but it is not followed by anything that would only be
    /// there in a path. So the backslash that is here could also be the end of a line.
    line: usize,
    /// The next path cannot start before this.
    after: usize,
    /// This was no path, but one of several short lines.
    is_list: bool,
}

impl<'t> Slashes<'t> {
    #[cold]
    pub fn of(text: &'t str, is_cut: bool) -> Self {
        let text = text.as_bytes();
        let mut slashes = Slashes {
            text,
            is_cut,
            is_raw: false,
            has_lines: false,
            has_tabs: false,
            has_drive: false,
            has_bytes: false,
            is_latex: false,
            is_doubled: false,
            path: Path::default(),
            quotes: (None, 0),
            has_ticks: None,
        };
        let mut at = 0;
        while let Some(len) = text[at..].iter().position(|&byte| byte == b'\\') {
            let is_next = len == 0 && at > 0;
            at += len;
            let Some(&letter) = text.get(at + 1) else { break };
            let is_word = text.get(at + 2).is_some_and(u8::is_ascii_lowercase);
            let is_path = slashes.is_in_path(at);
            match letter {
                b'n' => slashes.has_lines |= !is_word && !is_path,
                b't' => slashes.has_tabs |= (!is_word || is_next) && !is_path,
                b'x' => slashes.has_bytes |= is_byte(&text[at..]) || is_range(text, at),
                b'\\' => {
                    let next = text.get(at + 2);
                    slashes.is_doubled |= next.is_some_and(u8::is_ascii_alphabetic);
                }
                b'"' | b'/' | b'b' | b'f' | b'r' | b'u' | b'\'' | b'`' | b'_' | b'\n' | b'\r' => {}
                _ => slashes.is_raw = true,
            }
            slashes.has_drive |= is_path && slashes.path.has_drive;
            slashes.is_latex |= !is_path && is_command(text, at);
            // Both can be a part of a longer character, but then there is no backslash.
            at += 2;
        }
        slashes.is_raw |= slashes.is_latex;
        // The questions start from the beginning.
        slashes.path = Path::default();
        slashes
    }

    /// One of `\b`, `\f`, `\n`, `\r` and `\t` is here. Is it only a backslash with a word after it?
    pub fn is_literal(&mut self, at: usize) -> bool {
        let [letter, rest @ ..] = &self.text[at + 1..] else { return false };
        // Is there one for sure that is a real escape?
        let has_others = match letter {
            b'n' => self.has_lines,
            b't' => self.has_tabs,
            _ => false,
        };
        if self.is_in_path(at) && !(has_others && at == self.path.line) {
            return true;
        }
        if is_command(self.text, at) {
            return true;
        }
        let is_word = rest.first().is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_');
        if !self.is_raw || !is_word && *letter != b'b' {
            return false;
        }
        if matches!(letter, b'b' | b'f' | b'r') {
            return true;
        }
        let command = letters(&self.text[at + 1..]);
        if PERHAPS.contains(&str::from_utf8(command).unwrap_or_default()) {
            // `\ne.g.`, and `\ne-mail`
            let after = &self.text[at + 1 + command.len()..];
            let is_word = matches!(after, [b'.' | b'-' | b'\'', c, ..] if c.is_ascii_lowercase());
            return !is_word && (!has_others || is_in_formula(self.text, at));
        }
        // `C:\Users\bob and docs\new`, or `src\types.rs`
        let len = rest.iter().position(|&byte| !is_in_name(byte)).unwrap_or(rest.len());
        let name = rest[..len].strip_suffix(b".").unwrap_or(&rest[..len]);
        let is_name = at > 0 && is_in_name(self.text[at - 1]) && !rest[0].is_ascii_uppercase();
        let is_file = *letter == b't' && has_ending(name);
        (self.has_drive || is_file) && is_name && !has_others
    }

    /// Is this backslash a part of a path?
    pub fn is_in_path(&mut self, at: usize) -> bool {
        if at >= self.path.after {
            self.path = Path::find(self.text, &self.path, at, self.is_cut);
        }
        self.path.is_path && at < self.path.end
    }

    /// Something like `\x41` is here. Is it only that in some code, and not the character?
    pub fn is_code(&mut self, at: usize, is_python: bool) -> bool {
        self.is_raw
            || !is_python
                && (self.has_bytes || self.open_quote(at).is_some_and(|open| open.is_sure))
    }

    /// `\'` or a backtick is here. In some code, it needs the backslash: `'it\'s'`.
    pub fn is_quote_of_code(&mut self, at: usize) -> bool {
        let quote = self.text[at + 1];
        if self.open_quote(at).is_some_and(|open| open.quote == quote) {
            return true;
        }
        if quote == b'`' && *self.has_ticks.get_or_insert_with(|| has_ticks(self.text)) {
            return true;
        }
        let is_letter = |c: Option<&u8>| c.is_some_and(|c| c.is_ascii_alphabetic() || *c >= 0x80);
        let is_between = at > 0 && is_letter(self.text.get(at - 1));
        self.is_raw && !(is_between && is_letter(self.text.get(at + 2)))
    }

    /// `\\` is here. Are these really two, because nobody has thought about JSON?
    pub fn is_twice(&mut self, at: usize) -> bool {
        if !self.is_raw {
            return false;
        }
        let (before, rest) = (&self.text[..at], &self.text[at + 2..]);
        // `\\server\folder`, `\\?\C:\folder`, and `\\.\pipe\name`
        let len = rest.iter().position(|&byte| !is_in_name(byte)).unwrap_or(rest.len());
        let has_folder = matches!(rest[len..], [b'\\', c, ..] if len > 1 && is_in_name(c));
        // `\\times\alpha` has one too much, or one that is missing.
        let has_folder = has_folder && !b"bfnrtu".contains(&rest[0]);
        let is_share = has_folder || rest.starts_with(b"?\\") || rest.starts_with(b".\\pipe\\");
        if is_share && before.last().is_none_or(|&c| c != b'\\' && !is_in_name(c)) {
            return true;
        }
        if self.is_doubled || before.ends_with(b"\\") {
            return false;
        }
        match rest {
            // `\\\"` is a quote with a backslash.
            [] | [b'"', ..] | [b'\\', b'"', ..] => false,
            // `'\\'`
            [b'\'', after @ ..] if !after.first().is_some_and(u8::is_ascii_alphabetic) => {
                self.open_quote(at).is_some_and(|open| open.quote == b'\'')
            }
            // `[^\\]`
            [b']', ..]
                if matches!(before, [.., b'['] | [.., b'[', b'^' | b'/'] | [.., b'^', b'/']) =>
            {
                true
            }
            // This is the end of a row in LaTeX.
            [c, ..] => self.is_latex && !c.is_ascii_alphabetic(),
        }
    }

    /// `\_` is here. Markdown has a backslash before an underscore, but only in or beside a word.
    pub fn is_markdown(&mut self, at: usize) -> bool {
        let is_word = |c: Option<&u8>| c.is_some_and(|&c| c.is_ascii_alphanumeric() || c >= 0x80);
        let (before, after) = (&self.text[..at], &self.text[at + 2..]);
        let is_beside = is_word(before.last()) || is_word(after.first());
        let is_between = before.ends_with(b"\\_") || after.starts_with(b"\\_");
        !self.is_raw && !self.is_in_path(at) && (is_beside || is_between)
    }

    /// A backslash is at the end of this line. Does the command of a shell go on in the next one?
    pub fn is_long_command(&self, at: usize) -> bool {
        let is_space = |c: Option<&u8>| matches!(c, Some(b' ' | b'\t'));
        let len = if self.text[at + 1..].starts_with(b"\r\n") { 2 } else { 1 };
        let next = self.text.get(at + 1 + len);
        at > 0 && is_space(self.text.get(at - 1)) && (is_space(next) || next == Some(&b'-'))
    }

    /// The quote that is open here, if this is code. No string of it is longer than a line.
    fn open_quote(&mut self, end: usize) -> Option<Open> {
        let (mut open, mut at) = self.quotes;
        while at < end {
            let byte = self.text[at];
            let (byte, len) = match (byte, self.text.get(at + 1)) {
                (b'\\', Some(b'n')) => (b'\n', 2),
                (b'\\', Some(b'"')) => (b'"', 2),
                (b'\\', _) => (b'\\', 2),
                _ => (byte, 1),
            };
            let before = &self.text[..at];
            // `b'text'`, but an apostrophe has a letter before it.
            let is_bytes = || match before {
                [rest @ .., b'b' | b'r'] => rest.last().is_none_or(|c| !c.is_ascii_alphanumeric()),
                _ => false,
            };
            let is_first = || {
                let last = before.last();
                last.is_none_or(|c| !c.is_ascii_alphanumeric() && *c < 0x80) || is_bytes()
            };
            match (open, byte) {
                (_, b'\n') => open = None,
                (Some(Open { quote, .. }), _) if byte == quote => open = None,
                (None, b'"' | b'\'' | b'`') if byte == b'"' || is_first() => {
                    let last = before.trim_ascii_end().last();
                    let is_sure = last.is_some_and(|c| b"=([{+".contains(c)) || is_bytes();
                    open = Some(Open { quote: byte, is_sure: is_sure || byte != b'"' });
                }
                _ => {}
            }
            at += len;
        }
        self.quotes = (open, at);
        open
    }
}

impl Path {
    /// Finds out if there is a path like `C:\folder\file` or `folder\file` that has its first
    /// backslash here.
    ///
    /// Most of the time, `\t` is a tab and `\n` is the end of a line, also after a letter and a
    /// colon. So this is only a path if there is something in it that nobody would write otherwise.
    fn find(text: &[u8], last: &Path, slash: usize, is_cut: bool) -> Path {
        let has_drive = drive(&text[..slash]);
        let near = &text[last.after.max(slash.saturating_sub(LONGEST_PATH)).min(slash)..slash];
        let len = near.iter().rev().take_while(|byte| is_in_name(**byte)).count();
        let first = &near[near.len() - len..];
        let is_list = last.is_list && len == near.len();
        let is_name = |byte: u8| match has_drive {
            Some(_) => byte >= b' ' && !b" \\\"'/,;:*?<>|".contains(&byte),
            None => is_in_name(byte),
        };
        let no = |after| Path { after, ..Path::default() };
        let name_at = |at: usize| {
            let rest = &text[at..text.len().min(slash + LONGEST_PATH).max(at)];
            let len = rest.iter().position(|&byte| !is_name(byte)).unwrap_or(rest.len());
            let more = [&b"Program Files (x86)\\"[..], b"Program Files\\"];
            let more = more.into_iter().find(|name| rest.starts_with(name));
            match more.filter(|_| has_drive.is_some()) {
                Some(name) => &rest[..name.len() - 1],
                None => &rest[..len],
            }
        };
        if has_drive.is_none() && first.is_empty() {
            // The letter of an escape is not the start of a path, and neither is a command.
            let is_escape = text.get(slash + 1).is_none_or(|c| b"\"\\/bfnrtu".contains(c));
            let len = if is_escape { 1 } else { name_at(slash + 1).len() };
            return no(slash + 1 + len);
        }
        // There are lists like `a:\tfirst`, and lines like `C:\tthird`.
        let is_usual = has_drive.is_some_and(|(drive, is_first)| {
            !is_first && matches!(drive, b'C'..=b'P' | b'R'..=b'Z' | b'c' | b'd')
        });
        let has_drive = has_drive.is_some();
        let (mut end, mut line, mut is_path) = (slash, usize::MAX, false);
        // Where the first name is that starts with an `n`, if there is no sign of a path before it.
        let mut first_line = None;
        // Markdown has a backslash before each underscore, but there is no return before a word.
        let (mut has_low, mut has_return) = (false, false);
        let mut last = first;
        while text.get(end) == Some(&b'\\') && end - slash < LONGEST_PATH {
            let name = name_at(end + 1);
            let next = text.get(end + 1 + name.len());
            let is_last = next != Some(&b'\\');
            // Is there the end of a line or a tab instead of the first letter?
            let is_start = || {
                let is_same = !first.is_empty() && *first == name[1..];
                is_over(last) || !is_last && (is_same || is_folder(&name[1..]))
            };
            // Is it clear that this is a name?
            let is_name = !is_last || has_ending(name);
            match name {
                [] => {
                    // Only a path can end like this, or a text that is not there completely.
                    let is_end = text.len() == end + 1 && !is_cut;
                    is_path |= has_drive && is_end && end > slash;
                    break;
                }
                [b'b' | b'f' | b'n' | b'r' | b't'] => break,
                [b'n' | b'r' | b't', ..] if is_start() => break,
                // `C:\temp\nDone` ends before the end of the line.
                [b'n' | b't', second, ..] if !second.is_ascii_lowercase() => {
                    if *second != b'_' || !is_name {
                        break;
                    }
                }
                [b'u', digits @ ..] if hex(digits, 4).is_some() => break,
                [b't', ..] => is_path |= is_usual,
                [b'n', ..] => {
                    // `one\ntwo\nthree\main.rs` has some short lines and then a path.
                    if !is_path && !has_drive && !is_folder(first) {
                        first_line = first_line.or(Some(end));
                        if is_list || first_line != Some(end) {
                            return Path { is_list: true, ..no(first_line.unwrap_or(end) + 2) };
                        }
                    }
                    if !is_name {
                        line = end;
                    }
                }
                // Nobody has a return without a new line.
                [b'r', ..] => {
                    has_return = true;
                    is_path |= has_drive || has_low;
                }
                [b'_', rest @ ..] => {
                    has_low = true;
                    is_path |= rest.contains(&b'_') || has_return;
                }
                [b'x', digits @ ..] if hex(digits, 2).is_some() => is_path |= has_ending(name),
                // `\d` is not a folder, but a part of a regular expression.
                [c, ..] if c.is_ascii_alphanumeric() || *c >= 0x80 => {
                    is_path |= has_drive || name.len() > 1;
                }
                [b'$' | b'%' | b'~', ..] => is_path |= has_drive,
                _ => {}
            }
            end += 1 + name.len();
            last = name;
        }
        // If there is an escape at the end, then its letter is not a part of the next path.
        let has_more = text.get(end) == Some(&b'\\');
        let after = end.max(slash + 1) + if has_more { 2 } else { 0 };
        Path { is_path, has_drive, end, line, after, is_list: false }
    }
}

/// The letter of a drive at the end of this text, if there is a colon after it. It can be the first
/// one of a line.
fn drive(text: &[u8]) -> Option<(u8, bool)> {
    let [before @ .., drive, b':'] = text else { return None };
    let is_first = is_after_escape(before);
    let is_drive = match before {
        _ if is_first => true,
        // The letter can also be an escape: `\n:`.
        [.., b'\\'] => !b"bfnrt".contains(drive),
        [.., last] => !last.is_ascii_alphanumeric() && *last < 0x80,
        [] => true,
    };
    (is_drive && drive.is_ascii_alphabetic()).then_some((*drive, is_first))
}

/// Is this the name of a folder that many paths start with?
fn is_folder(name: &[u8]) -> bool {
    FOLDERS.iter().any(|folder| folder.as_bytes() == name)
}

/// Can this be in the name of a file or folder? Others are possible, but nobody uses them.
fn is_in_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"_-.~$%@+#".contains(&byte) || byte >= 0x80
}

/// Does this end like the name of a file?
fn has_ending(name: &[u8]) -> bool {
    let Some(dot) = name.iter().rposition(|&byte| byte == b'.') else { return false };
    let [first, rest @ ..] = &name[dot + 1..] else { return false };
    let is_ending = first.is_ascii_alphabetic() && rest.iter().all(u8::is_ascii_alphanumeric);
    dot > 0 && rest.len() < 5 && is_ending
}

/// Is a path over after this name? It is the one of a file, or there is the end of a sentence.
fn is_over(name: &[u8]) -> bool {
    has_ending(name) || name.ends_with(b".") && name.iter().any(|&byte| byte != b'.')
}

/// The word that a text starts with.
fn letters(text: &[u8]) -> &[u8] {
    let len = text.iter().position(|byte| !byte.is_ascii_alphabetic());
    &text[..len.unwrap_or(text.len())]
}

/// Is this directly after an escape for the end of a line or for a tab?
fn is_after_escape(before: &[u8]) -> bool {
    matches!(before, [.., b'\\', b'n' | b'r' | b't'])
}

/// Does this backslash start a command of LaTeX?
fn is_command(text: &[u8], slash: usize) -> bool {
    let command = letters(&text[slash + 1..]);
    if COMMANDS.binary_search_by(|other| other.as_bytes().cmp(command)).is_err() {
        return false;
    }
    let (before, after) = (&text[..slash], &text[slash + 1 + command.len()..]);
    let next = after.first().copied().unwrap_or_default();
    match command {
        // In code, there can be something with the name `ext`, `ag`, `au` or `eq` at the start of a
        // line, and there are tables with tabs.
        b"bm" | b"fbox" | b"ref" | b"tag" | b"text" | b"tfrac" | b"title" => {
            after.trim_ascii_start().starts_with(b"{")
        }
        b"tau" => !is_after_escape(before) && !after.starts_with(b"\\t"),
        b"neq" => {
            let digits = after.iter().take_while(|byte| byte.is_ascii_digit()).count();
            !is_after_escape(before)
                && !matches!(before, [.., b'.' | b';' | b':' | b','])
                && !b"(.:[,_".contains(&next)
                && !after[digits..].trim_ascii_start().starts_with(b"=")
                && !after[digits..].starts_with(b":")
        }
        _ => true,
    }
}

/// `\nu` or something else that could be the start of a line is here, and there are ends of lines
/// in this text. Is it a part of a formula nevertheless?
fn is_in_formula(text: &[u8], slash: usize) -> bool {
    let command = letters(&text[slash + 1..]);
    let (before, after) = (&text[..slash], &text[slash + 1 + command.len()..]);
    if is_after_escape(before) || matches!(after, [b'\\', b'n' | b'r' | b't', ..]) {
        return false;
    }
    // `\ni = 0`
    let is_assigned = matches!(after.trim_ascii_start(), [b'=', ..] | [b'+' | b'-', b'=', ..]);
    match before {
        [] | [.., b'$'] => true,
        [.., b' ' | b'(' | b'{' | b'[' | b'^' | b'_' | b'|' | b'='] => {
            !is_assigned || matches!(command, b"nu" | b"not")
        }
        // `\nexists` and `\nless` are longer words.
        [.., b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'~' | b'}'] => {
            !is_assigned && command.len() < 5
        }
        // `h\nu`, but only after one letter or digit.
        [rest @ .., last] if last.is_ascii_alphanumeric() => {
            let is_alone = rest.last().is_none_or(|c| !c.is_ascii_alphanumeric() && *c < 0x80);
            is_alone && !is_assigned && !after.starts_with(b",")
        }
        _ => false,
    }
}

/// `\x..` is at the start of this text. Is it something that is only in code? That is a character
/// that nobody can see, or the first byte of a longer one.
fn is_byte(text: &[u8]) -> bool {
    let byte = |text: &[u8]| hex(text.strip_prefix(b"\\x")?, 2);
    let is_more = || matches!(text.get(4..).and_then(byte), Some(0x80..0xC0));
    match byte(text) {
        Some(0..0x20 | 0x7F..0xA0) => true,
        Some(0xC2..0xF5) => is_more(),
        _ => false,
    }
}

/// Is the character at this place in brackets, or the first one of a range? Then this is a regular
/// expression: `[\x20-\x7e]`.
fn is_range(text: &[u8], at: usize) -> bool {
    let (before, rest) = text.split_at(at);
    let is_first = before.ends_with(b"[") || before.ends_with(b"[^");
    is_first || rest.get(4..).is_some_and(|rest| rest.starts_with(b"-\\x"))
}

/// Some models write a backslash before each backtick. But if there are others without one, then it
/// is there for a reason: this is a template of JavaScript, which can go over many lines. Three of
/// them say nothing, because they are around the code.
fn has_ticks(text: &[u8]) -> bool {
    let mut at = 0;
    while let Some(len) = text[at..].iter().position(|&byte| byte == b'`') {
        at += len;
        let count = text[at..].iter().take_while(|&&byte| byte == b'`').count();
        if count < 3 && !text[..at].ends_with(b"\\") {
            return true;
        }
        at += count;
    }
    false
}

/// The value of so many digits at the start of this text.
pub(super) fn hex(text: &[u8], count: usize) -> Option<u32> {
    let digits = text.get(..count)?;
    let is_hex = digits.iter().all(u8::is_ascii_hexdigit);
    u32::from_str_radix(str::from_utf8(digits).ok()?, 16).ok().filter(|_| is_hex)
}

/// Is there something in this valid document that looks like LaTeX or a path of Windows? Nobody
/// has checked the backslashes then, and it is only by chance that JSON knows all of them.
pub fn is_doubtful(document: &str) -> bool {
    let text = document.as_bytes();
    let mut at = 0;
    loop {
        at = eight::find(text, at, |bytes| eight::equal(bytes, b'\\'));
        let Some(next) = text.get(at + 1) else { return false };
        if matches!(next, b'b' | b'f' | b'n' | b'r' | b't') {
            let is_path = || {
                let start = Path { after: at, ..Path::default() };
                drive(&text[..at]).is_some() && Path::find(text, &start, at, true).is_path
            };
            if is_command(text, at) || is_path() {
                return true;
            }
        }
        at += 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Otherwise, some of them are not found.
    #[test]
    fn commands_are_sorted() {
        assert!(COMMANDS.is_sorted());
    }
}
