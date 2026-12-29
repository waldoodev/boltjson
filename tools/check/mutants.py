"""Do the tests notice mistakes? Plants one at a time in a copy of the code and runs the tests with it.

Usage: python -I tools/check/mutants.py [WORD ...] [--at-once N] [--list] [--python 3.15t]
WORD is a part of a file name or of what is wrong. This works on copies in bench/out/mutants, never
on the real files. If it says NOT NOTICED, a test is missing.

Python without the global lock has its own way to write, so it has its own list of mistakes. That is the
one for `--python 3.15t` or 3.14t, from tools/setup/get_pythons.py. There is also a short one for 3.10 and 3.11.
"""
import argparse
import os
import queue
import shutil
import subprocess
import sys
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
COPIES = ROOT / "bench/out/mutants"
READ, WRITE, REPAIR = "crates/core/src/read/", "crates/core/src/write/", "crates/core/src/repair/"
PEEK, PY, LOADS = "crates/peek/src/", "crates/py/src/write/", "crates/py/src/"
TYPES, LOOSE = "crates/py/src/typed/", "python/boltjson/_typed/loose.py"
HINTS = "python/boltjson/_typed/hints.py"

MISTAKES = [
    # Reading
    (READ + "numbers.rs", "whole numbers can start with a zero",
     " || (digits.len() > 1 && digits[0] == b'0') || digits.is_empty() {", " || digits.is_empty() {"),
    (READ + "numbers.rs", "a minus is fine for a type without one",
     "if !is_whole(digits) || (<$type>::MIN == 0 && digits.len() < text.len()) {", "if !is_whole(digits) {"),
    (READ + "check.rs", "very long numbers cannot be too large",
     "if has_power || (!is_whole && self.at - start > f64::MAX_10_EXP as usize) {", "if has_power {"),
    (READ + "fours.rs", "the last of four numbers can have too many digits",
     "if a > 16 || b > 16 || c > 16 || d > 16 {", "if a > 16 || b > 16 || c > 16 {"),
    (READ + "fours.rs", "there can be nothing after a point", "    if points >> 31 != 0 {\n        return None;\n    }\n", ""),
    (READ + "scan.rs", "the last control character is a usual one", "splat(simd, 0x9F);", "splat(simd, 0x9E);"),
    (READ + "scan.rs", "a backslash at the end of a block is forgotten", "*carry = (codes & backslash) >> 63;", "*carry = 0;"),
    (READ + "reader.rs", "one level too many", "if self.depth == DEEPEST {", "if self.depth == DEEPEST + 1 {"),
    (READ + "open/steep.rs", "one level too many for Python",
     "if STEEP + all.len() == DEEPEST {", "if STEEP + all.len() == DEEPEST + 1 {"),
    (READ + "open/scalars.rs", "`fals` is enough", "eight << 24 == FALSE << 24", "eight << 32 == FALSE << 32"),
    (READ + "open/steep.rs", "no comma is needed if it is deep", "        if !is_new {\n", "        if false && !is_new {\n"),
    (READ + "open/memory.rs", "a name is known if half of it is the same",
     "same.trailing_ones() as usize >= len\n", "same.trailing_ones() as usize >= len / 2\n"),
    (READ + "open/memory.rs", "long names are all the same", "_ => text.get(start..end) == self.text.get(..len),", "_ => true,"),
    (READ + "open/scalars.rs", "a short text is known if a longer one starts with it",
     "&& same.trailing_ones() as usize > len\n", "&& same.trailing_ones() as usize >= len\n"),
    # What is remembered about objects
    (READ + "open/walk.rs", "the first character of a step does not matter",
     "if bits(same) | step.spare != u32::MAX {", "if bits(same) | step.spare | 1 != u32::MAX {"),
    (READ + "open/walk.rs", "more spaces before a value do not matter",
     "            && (step.ends || self.reader.bytes(after, after + 1).is_some_and(|b| b[0] > b' '))\n", ""),
    (READ + "open/walk.rs", "an object without a model has all values",
     "Some(other) => other.model.is_some() && other.same[i] == known.same[i],", "Some(other) => other.same[i] == known.same[i],"),
    (READ + "open/mod.rs", "objects can be learned that have a name twice", " && self.maker.count(&object) == used", ""),
    (READ + "open/learn.rs", "names with escapes are learned as they are",
     "            if name.has_escapes() {\n                return None;\n            }\n", ""),
    (READ + "open/learn.rs", "a value that has changed is still the same",
     "if same.as_deref() != self.reader.bytes(pos, after) {", "if false && same.as_deref() != self.reader.bytes(pos, after) {"),
    (READ + "open/learn.rs", "a step can be as long as it wants",
     "if text.len() > u8::MAX as usize * CHUNK - 2 * LONG && i < count {", "if false && i < count {"),
    # What the reader does for types
    (READ + "open/mod.rs", "objects of all types have the same shapes",
     "        if self.memory.spots[spot as usize].want != want {\n            spot = self.memory.other_spot(spot, want);\n        }\n", ""),
    (READ + "open/walk.rs", "values that nobody uses are looked up", "} else if !is_there(i) && self.maker.uses(*want) {", "} else if !is_there(i) {"),
    (READ + "open/learn.rs", "values that nobody uses belong to the model",
     "            if !self.maker.uses(*want) {\n                continue;\n            }\n", ""),
    (READ + "open/walk.rs", "values that nobody uses are members",
     "            if self.maker.uses(step.want) {\n                self.add(step.slot as u32, value)?;\n            }\n", "            self.add(step.slot as u32, value)?;\n"),
    (READ + "open/scalars.rs", "strings that nobody uses can have any bytes",
     "        if foreign {\n            self.check_utf8(start, end)?;\n        }\n", "        let _ = (start, end, foreign);\n"),
    (READ + "open/mod.rs", "numbers that did not fit are there twice",
     "            self.values.truncate(count);\n            return Some(());\n", "            return Some(());\n"),
    (READ + "open/mod.rs", "many numbers come without all of their digits", "let at_once = are_alike && !self.maker.is_exact(item);", "let at_once = are_alike;"),
    (READ + "open/scalars.rs", "anything is a number if all of its digits count", "            fine!(self, float);\n", ""),
    (READ + "open/scalars.rs", "a number whose digits all count can be too large",
     "        if !matches!(float, Err(Error { kind: ErrorKind::OutOfRange, .. })) {\n            fine!(self, float);\n        }\n", "        fine!(self, float);\n"),
    (READ + "open/steep.rs", "somebody else never gets what is deep",
     "Ok(_) if M::CHOOSES && !all.is_empty() && self.maker.needs_text(want, is_object) => {", "Ok(_) if false && self.maker.needs_text(want, is_object) => {"),
    (READ + "open/choice.rs", "a wrong object is where looking at it has ended",
     "        self.reader.go_to(pos);\n        self.look_at(pos, |maker, ahead| maker.choose", "        self.look_at(pos, |maker, ahead| maker.choose"),
    (READ + "open/choice.rs", "a wrong list is where the value before it has ended",
     "            Err(error) => {\n                self.reader.go_to(pos);\n                self.fail(Failure::Maker(error))\n", "            Err(error) => {\n                self.fail(Failure::Maker(error))\n"),
    (READ + "open/ahead.rs", "a quote with a backslash ends a string that is looked at", r"at += 1 + (text[at] == b'\\') as usize;", "at += 1;"),
    (READ + "open/ahead.rs", "nobody writes down where lists and objects end", "if self.bytes / Looks::MOST > text.len() && self.ends.is_empty() {", "if false {"),
    (READ + "open/ahead.rs", "names with escapes are other names when looking at an object",
     "        if name.has_escapes() {\n            let resolved = resolve(self.reader.simd(), text, start + 1", "        if false {\n            let resolved = resolve(self.reader.simd(), text, start + 1"),
    (READ + "open/mod.rs", "names with escapes belong to no class",
     "            self.escaped_member(object, start)?\n", "            ok!(self, self.maker.member(object, self.reader.bytes(start, end).unwrap_or_default()))\n"),
    (READ + "open/mod.rs", "all items are like the first one",
     "            if !are_alike {\n                item = self.item(want, count)?;\n            }\n", ""),
    (READ + "open/steep.rs", "all items are like the first one if they are deep", "return self.item(*want, self.values.len() - *base).map(Some);", "return self.item(*want, 0).map(Some);"),
    # Reading what is still coming in
    ("crates/core/src/live.rs", "one level too many in a stream", "if self.open.len() == DEEPEST {", "if self.open.len() == DEEPEST + 1 {"),
    ("crates/core/src/live.rs", "a number can end anywhere", "        if !number.can_end() {\n", "        if false && !number.can_end() {\n"),
    ("crates/core/src/live.rs", "nothing is shown of `1e+`", "Number::Power | Number::Sign => digits", "Number::Power => digits"),
    # The repair
    (REPAIR + "brackets.rs", "`(5,)` is a number", "is_only_one && (open.is_call || !open.has_comma)", "is_only_one"),
    (REPAIR + "build.rs", "sets of Python are objects",
     "            if is_first {\n                return self.change_into_list();\n            }\n", ""),
    (REPAIR + "build.rs", "a member in a list does not end it",
     "if list.count > 0 && is_in_object && !is_item {", "if false && list.count > 0 && is_in_object && !is_item {"),
    (REPAIR + "build.rs", "the last object of a list never goes on",
     "if is_object && first != self.text.part(name.start, name.end) {", "if false && is_object && first != self.text.part(name.start, name.end) {"),
    (REPAIR + "slashes.rs", "paths of Windows are not doubtful", "if is_command(text, at) || is_path() {", "if is_command(text, at) {"),
    (REPAIR + "slashes.rs", "LaTeX is not doubtful", "if is_command(text, at) || is_path() {", "if is_path() {"),
    (REPAIR + "slashes.rs", "nobody sees that a string is not valid", "                _ => slashes.is_raw = true,\n", "                _ => {}\n"),
    (REPAIR + "slashes.rs", "a line in a path counts as a real one", "slashes.has_lines |= !is_word && !is_path", "slashes.has_lines |= !is_word"),
    (REPAIR + "slashes.rs", "a tab in a path counts as a real one", "(!is_word || is_next) && !is_path", "(!is_word || is_next)"),
    (REPAIR + "slashes.rs", "tabs after other escapes are not sure", "(!is_word || is_next) && !is_path", "!is_word && !is_path"),
    (REPAIR + "slashes.rs", "commands of LaTeX are nothing special", "        slashes.is_raw |= slashes.is_latex;\n", ""),
    (REPAIR + "slashes.rs", "ends of lines after a path belong to it", "&& !(has_others && at == self.path.line)", ""),
    (REPAIR + "slashes.rs", "nu is always a command", "return !is_word && (!has_others || is_in_formula(self.text, at));", "return !is_word;"),
    (REPAIR + "slashes.rs", "nu is no command if there are lines", "return !is_word && (!has_others || is_in_formula(self.text, at));", "return !is_word && !has_others;"),
    (REPAIR + "slashes.rs", "e.g. at the start of a line is a command", "return !is_word && (!has_others || is_in_formula(self.text, at));", "return !has_others || is_in_formula(self.text, at);"),
    (REPAIR + "slashes.rs", "files in a folder with other paths are not seen", "(self.has_drive || is_file) && is_name && !has_others", "self.has_drive && is_name && !has_others"),
    (REPAIR + "slashes.rs", "bytes are characters", "                && (self.has_bytes || self.open_quote(at).is_some_and(|open| open.is_sure))\n", "                && self.open_quote(at).is_some_and(|open| open.is_sure)\n"),
    (REPAIR + "slashes.rs", "ranges of characters are nothing special", "|= is_byte(&text[at..]) || is_range(text, at)", "|= is_byte(&text[at..])"),
    (REPAIR + "slashes.rs", "templates end with the line", "if quote == b'`' && *self.has_ticks.get_or_insert_with(|| has_ticks(self.text)) {", "if false {"),
    (REPAIR + "slashes.rs", "a block of code has backticks without a backslash", "if count < 3 && !text[..at]", "if !text[..at]"),
    (REPAIR + "slashes.rs", "all backticks have no backslash", "&& !text[..at].ends_with(b\"\\\\\") {", "{"),
    (REPAIR + "slashes.rs", "characters in quotes of code are not code", "                && (self.has_bytes || self.open_quote(at).is_some_and(|open| open.is_sure))\n", "                && self.has_bytes\n"),
    (REPAIR + "slashes.rs", "a folder that is shared has one backslash", "        if is_share && before", "        if false && before"),
    (REPAIR + "slashes.rs", "two backslashes are always two", "        if self.is_doubled || before.ends_with(b\"\\\\\") {\n", "        if before.ends_with(b\"\\\\\") {\n"),
    (REPAIR + "slashes.rs", "all underscores belong to Markdown", "&& (is_beside || is_between)", ""),
    (REPAIR + "slashes.rs", "no command goes on in the next line", "(is_space(next) || next == Some(&b'-'))", "false"),
    (REPAIR + "slashes.rs", "an apostrophe opens a string", "if byte == b'\"' || is_first() => {", "=> {"),
    (REPAIR + "slashes.rs", "strings go on in the next line", "                (_, b'\\n') => open = None,\n", ""),
    (REPAIR + "slashes.rs", "drives are nothing special", "let has_drive = has_drive.is_some();", "let has_drive = false;"),
    (REPAIR + "slashes.rs", "lists are paths", "!is_first && matches!(drive,", "matches!(drive,"),
    (REPAIR + "slashes.rs", "any drive can have a tab", "!is_first && matches!(drive, b'C'..=b'P' | b'R'..=b'Z' | b'c' | b'd')", "!is_first"),
    (REPAIR + "slashes.rs", "a path does not end after a file", "is_over(last) || !is_last", "!is_last"),
    (REPAIR + "slashes.rs", "folders with usual names are not known", "(is_same || is_folder(&name[1..]))", "is_same"),
    (REPAIR + "slashes.rs", "the first folder is not known in the next line", "(is_same || is_folder(&name[1..]))", "is_folder(&name[1..])"),
    (REPAIR + "slashes.rs", "short lines are a path", "if is_list || first_line != Some(end) {", "if false {"),
    (REPAIR + "slashes.rs", "the last one of several short lines is a folder", "if is_list || first_line != Some(end) {", "if first_line != Some(end) {"),
    (REPAIR + "slashes.rs", "short lines anywhere are a list", "last.is_list && len == near.len()", "last.is_list"),
    (REPAIR + "slashes.rs", "one letter is a folder", "is_path |= has_drive || name.len() > 1;", "is_path = true;"),
    (REPAIR + "slashes.rs", "program files have no space", "let more = more.into_iter().find(|name| rest.starts_with(name));", "let more = more.into_iter().find(|_| false);"),
    (REPAIR + "slashes.rs", "a path has no backslash at its end", "is_path |= has_drive && is_end && end > slash;", "let _ = is_end;"),
    (REPAIR + "slashes.rs", "a variable that is compared is a command", '!after[digits..].trim_ascii_start().starts_with(b"=")', "true"),
    (REPAIR + "strings.rs", "comments hide the end of a string", "quote.ends_with(other) && self.text.next_quote(at, quote) == Some(place)", "quote.ends_with(other) && place > 0"),
    (REPAIR + "find.rs", "JSON in the thoughts of a model counts", "    if has_more { last } else { 0 }\n", "    let _ = has_more;\n    0\n"),
    (REPAIR + "find.rs", "a list in an object without quotes is the document",
     "let second = if is_weak { text.second_name(next) } else { None };", "let second = if false && is_weak { text.second_name(next) } else { None };"),
    (REPAIR + "find.rs", "a description of the document is the document",
     "(_, Some(_)) => Some(Rank::Members),", "(_, Some(_)) => return Some(place(at, Start::Bracket)),"),
    (REPAIR + "find.rs", "a word in a block of code is no value",
     "if let Some(is_cut) = single_value(text.part(inside, end).trim(), before, out) {", "if let Some(is_cut) = single_value(\"\", before, out) {"),
    (REPAIR + "find.rs", "code of any language can be a value",
     "        let is_json = name.is_empty() || name.to_ascii_lowercase().starts_with(\"json\");\n        if is_json && text.column(fence)", "        let _ = name;\n        if text.column(fence)"),
    (REPAIR + "find.rs", "a block of code can start anywhere", "if is_json && text.column(fence).is_some() {", "if is_json {"),
    (REPAIR + "find.rs", "a text goes on after its last quote", "false if text.next_quote(len, quote).is_none() => content.len(),", "false => content.len(),"),
    (REPAIR + "find.rs", "the language of a block is a part of the value", "Some((name, rest)) if name.bytes().all(|c| c.is_ascii_alphanumeric()) => rest.trim(),", "Some((_, rest)) if false => rest.trim(),"),
    (REPAIR + "find.rs", "several values are one", "let before = if count > 0 { \", \" } else { \"\" };", "let before = \"\";"),
    (REPAIR + "build.rs", "names can go on in the next line", "next.filter(|&next| next < line)", "next.filter(|_| true)"),
    (REPAIR + "fit.rs", "each bracket takes more of the stack", "const TURNS: usize = 32;", "const TURNS: usize = usize::MAX;"),
    (REPAIR + "look.rs", "without any steps left, a look goes over all comments",
     "self.skip_up_to(self.reach(start), start, false)", "self.skip_up_to(self.all.len(), start, false)"),
    (REPAIR + "look.rs", "without any steps left, a look goes to the last quote",
     "        let end = self.reach(start);\n        let near", "        let end = self.all.len();\n        let near"),
    (REPAIR + "build.rs", "without any steps left, all open brackets are looked at",
     "            false if text.is_tired() => None,\n", ""),
    (REPAIR + "brackets.rs", "without any steps left, any bracket can be the partner",
     "if self.text.is_tired() { count.saturating_sub(LAST) } else { 0 }", "0"),
    # Writing
    (WRITE + "strings.rs", "a short text starts late",
     "*part(room, len % 8) = b.to_le_bytes();", "*part(room, len % 8 + 1) = b.to_le_bytes();"),
    (WRITE + "strings.rs", "the wrong one of three characters", "text[len / 2]", "text[len / 3]"),
    (WRITE + "strings.rs", "a block with escapes is one too far", "let done = first + 64 * i;", "let done = first + 64 * (i + 1);"),
    (WRITE + "digits.rs", "a number has a digit too many", "if n < 1_000_000_000 {", "if n < 1_000_000_001 {"),
    (WRITE + "digits.rs", "a large number is cut in the wrong place", "(front / EIGHT, front % EIGHT)", "(front / (EIGHT - 1), front % EIGHT)"),
    (WRITE + "mod.rs", "a long text has too little room", "if *at + len + LINE > Stage::SIZE {", "if *at + len > Stage::SIZE {"),
    (WRITE + "wholes.rs", "no bracket or comma before a list",
     "        if i == 0 {\n            room[0] = before;\n        }\n", ""),
    (WRITE + "wholes.rs", "the bracket comes before each four",
     "        if i == 0 {\n            room[0] = before;\n        }\n", "        room[0] = before;\n"),
    (WRITE + "wholes.rs", "a million counts as small", "if size < 1_000_000 {", "if size <= 1_000_000 {"),
    (WRITE + "wholes.rs", "the thousands have no minus",
     "NEXT[if is_negative { ZERO - front } else { ZERO + front }]", "NEXT[ZERO + front]"),
    (WRITE + "wholes.rs", "a digit less", "text << 16 | (len + 2) << 56;", "text << 16 | (len + 1) << 56;"),
    (WRITE + "wholes.rs", "`true` is as long as `false`", "end += 6 - flag as usize;", "end += 6;"),
    (WRITE + "wholes.rs", "two flags change places", "(c as usize) << 2 | (d as usize) << 3", "(c as usize) << 3 | (d as usize) << 2"),
    (WRITE + "types.rs", "small numbers are one too large",
     "(self as i64).wrapping_add(ZERO as i64) as u64", "(self as i64).wrapping_add(ZERO as i64 + 1) as u64"),
    (WRITE + "types.rs", "the largest numbers are small", "(self as u64).saturating_add(ZERO)", "(self as u64).wrapping_add(ZERO)"),
    # Values that are inside of many others
    (PY + "steep.rs", "one call can take a lot of the stack",
     "self.top.abs_diff(place_on_stack()) > MOST_STACK", "self.top.abs_diff(place_on_stack()) > 8 * MOST_STACK"),
    (PY + "steep.rs", "one level too many if it is very deep", "if self.depth == DEEPEST {", "if self.depth == DEEPEST + 1 {"),
    (PY + "steep.rs", "what is deep is written from the end", "        self.pile[start + 1..].reverse();\n", ""),
    (PY + "steep.rs", "there is a comma after a deep bracket", "        self.is_new = true;\n", ""),
    (PY + "steep.rs", "deep attributes are never hidden",
     "if exactly(&name).is_some_and(classes::is_hidden) => {}", "if false && exactly(&name).is_some_and(classes::is_hidden) => {}"),
    (PY + "steep.rs", "a deep value is the end of the whole one", "                            self.is_in_steep = false;\n", ""),
    # Python's objects
    (PEEK + "direct.rs", "one name is not compared",
     "        name == known[turn.member as usize].name_address()\n",
     "        name == known[turn.member as usize].name_address() || turn.position == 3\n"),
    (PEEK + "direct.rs", "dicts can have more members than the ones before",
     "        if dict.len() != turns.len() {\n            return false;\n        }\n", ""),
    (PEEK + "direct.rs", "deep lines are not filled with spaces",
     "    if last >= HALF {\n        *part(room, HALF) = [b' '; HALF];\n    }\n", ""),
    (PEEK + "direct.rs", "the smallest negative numbers have no minus",
     "Some(if is_negative { -size } else { size })", "Some(if is_negative && size > 1 { -size } else { size })"),
    (PEEK + "shapes.rs", "sorted names get the wrong values",
     "Turn { position: positions[turn.position as usize], ..*turn }", "Turn { position: turn.position, ..*turn }"),
    (PEEK + "objects.rs", "UUIDs can have more than 128 bits",
     "        if digits.get(4).is_some_and(|&digit| digit >= 1 << (128 - 4 * BITS)) {\n            return None;\n        }\n", ""),
    (PEEK + "objects.rs", "all texts are of the usual kind",
     "            if state & COMPACT == 0 {\n                return None;\n            }\n", ""),
    (PEEK + "places.rs", "a class never changes",
     "        NonZeroU32::new(version_of(object))\n", "        let _ = object;\n        NonZeroU32::new(1)\n"),
    (PEEK + "arrays.rs", "each array has its items in order",
     "if flags & IN_ORDER == 0 || dtype.is_null() {", "if dtype.is_null() {"),
    (PEEK + "arrays.rs", "bytes in the other order are fine",
     "if !USUAL_ORDER.contains(&order) || !(1..=Array::MOST).contains(&count) {", "if !(1..=Array::MOST).contains(&count) {"),
    (PEEK + "arrays.rs", "arrays can be too deep", "!(1..=Array::MOST).contains(&count)", "!(1..=64).contains(&count)"),
    (PEEK + "arrays.rs", "only 1 is true", "from.add(i).read() } != 0;", "from.add(i).read() } == 1;"),
    (PEEK + "arrays.rs", "items are one byte long", "data.add(start * size_of::<T>())", "data.add(start)"),
    # The Python package
    (PY + "sorted.rs", "a dict can grow while it is written",
     "        if spot.position != dict.len() {\n", "        if spot.position > dict.len() + 1 {\n"),
    (PY + "sorted.rs", "no other code can run", "let can_change = HAS_LOCK && !had_others;", "let can_change = false;"),
    (PY + "sorted.rs", "names that start the same are not compared",
     "a.cmp(&b).then_with(|| text(i).cmp(text(j))).then(i.cmp(&j))", "a.cmp(&b).then(i.cmp(&j))"),
    (PY + "known.rs", "shorter names are not filled up", "        member.text[len..start].fill(b' ');\n", ""),
    (PY + "known.rs", "names are sorted by length",
     "turns.sort_unstable_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));",
     "turns.sort_unstable_by(|(a, _), (b, _)| a.as_bytes().len().cmp(&b.as_bytes().len()));"),
    (PY + "others.rs", "nobody knows that other code has run",
     "        // Some of the others run Python code.\n        self.known.calls += 1;\n", ""),
    (PY + "others.rs", "zones have no code of their own",
     "        // Anybody can write a zone of their own.\n        self.known.calls += 1;\n", ""),
    (PY + "mod.rs", "no other code runs for a large number",
     "        // There was an error already, because it does not fit into 64 bits with a sign.\n        self.known.calls += 1;\n", ""),
    (PY + "sorted.rs", "the order of a dict can change while it is in use",
     """            if self.in_use.contains(&self.known.shapes.order_with_gaps(place)) {
                return None;
            }
""", ""),
    (PY + "sorted.rs", "nobody says which orders are in use", "            self.in_use.push(order);\n", ""),
    (PEEK + "shapes.rs", "there are more places than numbers for them", "self.places.len() < MOST_PLACES", "true"),
    (PEEK + "shapes.rs", "the last places are shared with objects", "self.new_place().unwrap_or(OTHERS)", "self.new_place().unwrap_or(CLASSES)"),
    (LOADS + "lib.rs", "each interpreter can use it", "    #[pymodule]\n    mod only_one_interpreter {}\n", ""),
    (PY + "others.rs", "enums that are texts are not written as texts",
     "        // What an object is comes before all that its class says.\n        if let Some(base) = base\n",
     "        if let (Some(base), None) = (base, kind)\n"),
    (PY + "others.rs", "names can go on forever", "for _ in 0..MOST_STEPS {\n            match found {", "loop {\n            match found {"),
    (PY + "others.rs", "large negative names are small", "let at = if number.unsigned_abs() <= SMALL as u64 {", "let at = if number <= SMALL {"),
    (PY + "classes.rs", "classes that have changed are still known",
     "Lasts::With(version) => self.class_version(value) == Some(version),", "Lasts::With(_) => true,"),
    (PY + "classes.rs", "the table of classes gets full", "const MOST: usize = PLACES / 2;", "const MOST: usize = 2 * PLACES;"),
    (PY + "classes.rs", "an enum with its own `value` is a usual one",
     "return Ok(class.is(usual) && is_same().unwrap_or(false));", "return Ok(class.is(usual) || is_same().unwrap_or(true));"),
    (PY + "classes.rs", "numbers made from those of numpy are numbers",
     "if !class.is_subclass(&whole)? || !is_from(class, \"numpy\") {", "if !class.is_subclass(&whole)? {"),
    (PY + "classes.rs", "each class with the name UUID is one", "is_from(class, \"uuid\") && class.qualname()", "class.qualname()"),
    (PY + "zones.rs", "all zones are the same",
     "Some((zone, offset)) if zone.as_ptr() as usize == address => Some(Some(*offset)),", "Some((_, offset)) => Some(Some(*offset)),"),
    (PY + "arrays.rs", "each part of an array is the first one",
     "at = writer.some(items, row, first == 0, at);", "at = writer.some(items, row, true, at);"),
    (PY + "arrays.rs", "a row is cut in two", "let most = MANY / row * row;", "let most = MANY;"),
    (PY + "arrays.rs", "the first part comes again and again", "arrays.copy(array, start + first, items)", "arrays.copy(array, start, items)"),
    (PY + "arrays.rs", "arrays can be as deep as they want",
     "        if self.depth == DEEPEST {\n            return self.error(\"Recursion limit reached\");\n        }\n", ""),
    (PY + "arrays.rs", "numbers can lie anywhere", "if !is_native || !is_aligned || is_empty {", "if !is_native || is_empty {"),
    (PY + "arrays.rs", "there can be nothing at an odd address",
     "if !is_native || !is_aligned || is_empty {", "if !is_native || !is_aligned || is_empty && false {"),
    (LOADS + "read.rs", "half a character is only wrong at the end of a text",
     "Some(first) if first < 0xDC00 && all.peek().is_none() =>", "Some(first) if first < 0xDC00 =>"),
    (LOADS + "read.rs", "a text that ends in the middle of a character has one more",
     "if !chunk.invalid().is_empty() && (chunks.peek().is_some() || !is_cut()) {", "if !chunk.invalid().is_empty() {"),
    (LOADS + "memory.rs", "the collector stays off", "            let _ = enable.bind(self.py).call0();\n", "            let _ = enable;\n"),
    (LOADS + "memory.rs", "the collector is on afterwards, even if it was off",
     "        if !is_enabled.bind(py).call0()?.is_truthy()? {\n            return Ok(None);\n        }\n", "        let _ = is_enabled;\n"),
    (LOADS + "memory.rs", "calls can be inside of each other forever",
     "if count == Self::MOST || first.abs_diff(here) > Self::STACK {", "if false && first.abs_diff(here) > Self::MOST {"),
    (LOADS + "memory.rs", "calls inside of each other can take all of the stack",
     "if count == Self::MOST || first.abs_diff(here) > Self::STACK {", "if count == Self::MOST || first == here && count > 0 {"),
    (LOADS + "stream.rs", "a part stays there after the whole value has come",
     "let has_part = self.tree.part.take().is_some();", "let has_part = self.tree.part.take().is_none() && false;"),
    (LOADS + "stream.rs", "half a character at the end is fine", "if self.cut.is_some() && !self.repair {", "if false && !self.repair {"),
    (LOADS + "stream.rs", "what somebody else has put there gets longer",
     "if !container.get_item(&place).is_ok_and(|value| value.is(last)) {", "if container.get_item(&place).is_err() {"),
    (LOADS + "stream.rs", "names at the same place are the same",
     "Some(known) if known.bind(py).to_str().is_ok_and(|known| known == name) => {", "Some(known) => {"),
    (LOADS + "stream.rs", "thoughts cannot end between two pieces",
     "self.text.floor_char_boundary(self.thoughts.saturating_sub(tag.len()));", "self.text.floor_char_boundary(self.thoughts);"),
    (LOADS + "stream.rs", "nobody looks at what comes after the document",
     "rest.chars().all(|c| c == '`' || c.is_whitespace())", "rest.chars().all(|_| true)"),
]

# For Python without the global lock.
FREE = [
    (PEEK + "at_once.rs", "a dict is read without its lock",
     "        let _lock = Lock::new(dict, &mut section);\n        // SAFETY: nobody else can change the dict",
     "        let _ = &mut section;\n        // SAFETY: nobody else can change the dict"),
    (PEEK + "at_once.rs", "a row of numbers is read without its lock",
     """    let lock;
    let items = if let Some(list) = value.as_list() {
        lock = Lock::now(value);
        if lock.is_none() {
            return false;
        }
""", "    let items = if let Some(list) = value.as_list() {\n"),
    (PEEK + "at_once.rs", "a dict inside another one is read without its lock",
     """            let _lock = Lock::now(value)?;
            let mut spot =
                Spot { place""", """            let mut spot =
                Spot { place"""),
    (PEEK + "at_once.rs", "a list inside another one is read without its lock",
     """            let _lock;
            let items = if let Some(list) = value.as_list() {
                _lock = Lock::now(value)?;
""", "            let items = if let Some(list) = value.as_list() {\n"),
    (PEEK + "at_once.rs", "a list is read without its lock",
     "        let _lock = Lock::of_row(row, &mut section);\n", "        let _ = &mut section;\n"),
    (PEEK + "at_once.rs", "many numbers are read without a lock",
     "        let _lock = Lock::of_row(items, &mut section);\n", "        let _ = &mut section;\n"),
    (PEEK + "at_once.rs", "a sorted dict is read without its lock",
     """        let _lock = Lock::new(dict, &mut section);
        // SAFETY: the same.
        let seen = unsafe { Dict::new(dict) };
        let (count, inside)""", """        let _ = &mut section;
        let seen = unsafe { Dict::new(dict) };
        let (count, inside)"""),
    (PEEK + "at_once.rs", "a sorted dict inside another one is read without its lock",
     "        let _lock = Lock::now(value)?;\n        let (count, mut line) =\n", "        let (count, mut line) =\n"),
    (PEEK + "at_once.rs", "a dict with strange names is read without its lock",
     """        let _lock = Lock::new(dict, &mut section);
        // SAFETY: the same.
        let seen = unsafe { Dict::new(dict) };
        let result = if let Some(members) = seen.members() {
            self.all_strangers""", """        let _ = &mut section;
        let seen = unsafe { Dict::new(dict) };
        let result = if let Some(members) = seen.members() {
            self.all_strangers"""),
    (PEEK + "lock.rs", "the lock of somebody else is given back",
     "if take(object) { Some(Lock { object, section: None }) } else { None }",
     "let lock = Lock { object, section: None };\n            if take(object) { Some(lock) } else { None }"),
    (PEEK + "lock.rs", "nobody tells those who wait",
     "            if result.is_err() {\n                wake(self.object);\n            }\n", "            let _ = result;\n"),
    (PEEK + "at_once.rs", "an empty dict has only one bracket",
     """                return match spot.before {
                    NONE => None,
                    _ => close::<PRETTY>(b'}', room, spot.at, depth),
                };
""", "                return close::<PRETTY>(b'}', room, spot.at, depth);\n"),
    (PEEK + "at_once.rs", "hidden names are written after a strange one",
     "    if is_class && is_hidden(name) {\n        return Ok(());\n    }\n", "    let _ = is_class;\n"),
    (PEEK + "at_once.rs", "hidden names have only usual letters",
     "Some(Characters::Two(text)) => text.first() == Some(&u16::from(b'_')),", "Some(Characters::Two(_)) => false,"),
    (PEEK + "at_once.rs", "rows can be longer than the first one",
     "    items.len() == numbers.len()\n", "    items.len() >= numbers.len()\n"),
    (PEEK + "at_once.rs", "large whole numbers lose their last digits",
     "(size <= LARGEST_WHOLE).then_some((number, true))", "Some((number, true))"),
    (PEEK + "at_once.rs", "sorted dicts with as many members have the same names",
     "if turns.len() == count && are_there(members.clone(), turns, &shapes.members) {", "if turns.len() == count {"),
    (PEEK + "at_once.rs", "sorted dicts can have more members than the last one",
     "if turns.len() == count && are_there(", "if are_there("),
    (PEEK + "at_once.rs", "a reference is dropped while there is a lock",
     "            (is_dict, is_full) = (true, matches!(stop, Halt::Full));\n",
     "            (is_dict, is_full) = (true, matches!(stop, Halt::Full));\n            drop(stop.owned());\n"),
    (PEEK + "at_once.rs", "a reference is dropped while a sorted dict is locked",
     "        if is_cut || !matches!(stop, Halt::Full) {\n            shapes.set_small(place, true, false);\n        }\n        None\n",
     "        shapes.set_small(place, true, false);\n        drop(stop.owned());\n        None\n"),
    (PY + "numbers.rs", "the length of a row is read twice",
     "        let row = list.len();\n        (row, has_floats(row, left, list.iter()))\n",
     "        (list.len(), has_floats(list.len(), left, list.iter()))\n"),
    (PEEK + "at_once.rs", "a value that is left for later does not count",
     "                    (spot.before, spot.here) = (spot.here, next);\n", "                    spot.here = next;\n"),
    (PY + "at_once.rs", "the text goes on at its old place",
     "Some(Once::Full) => self.make_room(at),", "Some(Once::Full) => self.make_room(&mut { *at }),"),
    (PY + "at_once.rs", "each strange name is the first one",
     "let is_first = before == NONE && shared.is_none();", "let is_first = before == NONE;"),
    (PY + "at_once.rs", "values are kept after an error", "        self.later.finish();\n", ""),
    (PEEK + "at_once.rs", "a short list is read in pieces if there is no room left",
     "            Halt::Full if !is_short || line.position == 0 => stop,\n", "            Halt::Full => stop,\n"),
    (PEEK + "at_once.rs", "many numbers can start anywhere in a short list",
     "let look = if is_short && !starts_with_numbers(items) { usize::MAX } else { look };", "let _ = starts_with_numbers(items);"),
    (PY + "at_once.rs", "the first number of a short list is from another moment",
     "if line.position == 0 && row.is_short() {", "if false && row.is_short() {"),
    (PY + "at_once.rs", "the numbers of a short list are from another moment than the rest",
     "let has_to_be_all = position == 0 && items.is_short();", "let has_to_be_all = false && items.is_short();"),
    (PY + "mod.rs", "deep lists are read piece by piece",
     "if self.is_steep() || self.direct.is_none() {", "if self.direct.is_none() {"),
    (PY + "sorted.rs", "nobody can change a dict in between",
     "if positions.len() != self.known", "if false && positions.len() != self.known"),
]

# Reading into classes. Some of these are only noticed if pydantic is there.
TYPED = [
    (TYPES + "maker/values.rs", "numbers that are too large are infinite",
     "            Way::Keep if value.cast::<PyFloat>().is_ok_and(|it| it.value().is_infinite()) => None,\n", ""),
    (TYPES + "maker/making.rs", "an error in JSON in a string is forgotten",
     "\n                            && !error.is_instance_of::<ValidationError>(self.py) =>\n", " =>\n"),
    (TYPES + "maker/mod.rs", "a doubt is forgotten if the object is read again", "Some((_, is_worse)) => *is_worse,", "Some(_) => false,"),
    (TYPES + "maker/mod.rs", "nothing is ever settled", "&& choosing.inside.is_busy(ahead)", "&& false"),
    (TYPES + "maker/trial.rs", "an object that knows nothing is easy even if it refuses other names",
     "needs_nothing && !plan.node(choice.want).object.refuses() && is_left(choice.want)", "needs_nothing && is_left(choice.want)"),
    (TYPES + "maker/trial.rs", "JSON in a string is no wrapper", "                || !has_dict && look.kinds & OBJECT == 0\n", ""),
    (TYPES + "maker/trial.rs", "a tie is opened again",
     "let is_new = has_time && news[contest.known..].iter().any(|&at| at > start);", "let is_new = has_time;"),
    (TYPES + "maker/mod.rs", "nobody knows what a text in an object became",
     "choosing.becomes(part.start, Became::Lost(lost));", ""),
    (TYPES + "maker/values.rs", "the lowest number never fits", "(if *is_low_open { number > *low } else { number >= *low })", "(*is_low_open || number > *low)"),
    (TYPES + "maker/values.rs", "the lowest number always fits", "(if *is_low_open { number > *low } else { number >= *low })", "(*is_low_open || number >= *low)"),
    (TYPES + "maker/values.rs", "the highest number never fits", "&& if *is_high_open { number < *high } else { number <= *high }", "&& (*is_high_open || number < *high)"),
    (TYPES + "maker/making.rs", "an object without anything for its class is fine",
     "if self.is_in_doubt() && members.all().iter().all(|value| value.is_none()) {", "if false {"),
    (TYPES + "maker/making.rs", "a frozen class is filled even if only its own code can do that", "if class.fills && is_unusual {", "if false && is_unusual {"),
    (TYPES + "maker/making.rs", "models know nothing of the members that were there",
     "                    dict.set_item(name, value)?;\n                    given.add(name)?;\n", "                    dict.set_item(name, value)?;\n"),
    (TYPES + "maker/making.rs", "models know nothing of the members that they keep",
     "        for name in members.others.iter().flat_map(|others| others.keys()) {\n            given.add(name)?;\n        }\n", ""),
    (TYPES + "maker/making.rs", "a model without anything for it is fine",
     "if given.is_empty() && self.is_in_doubt() {", "if false {"),
    (TYPES + "maker/making.rs", "all models after the first one are fine without anything",
     "        if self.plan.mode == Mode::Careful && given.is_empty() {\n            return None;\n        }\n", ""),
    (TYPES + "maker/making.rs", "a default that is made anew is missing after the first model", "(None, Missing::Made(_)) => made.push(i as u16),", "(None, Missing::Made(_)) => {}"),
    (TYPES + "maker/making.rs", "members that are always the same are not given", "            if changes || value.is_some() {\n", "            if changes {\n"),
    (TYPES + "maker/making.rs", "nobody misses anything in a TypedDict",
     "Object::TypedDict { members, .. }\n                if dict.len() == members.count() && !dict.is_empty() =>\n            {", "Object::TypedDict { .. } => {"),
    (TYPES + "maker/making.rs", "any error of a class is about a missing member", "Some(name) if error.is_instance_of::<PyTypeError>(py) => {", "Some(name) => {"),
    (TYPES + "maker/making.rs", "a dict without anything for it is fine",
     "if has_names && dict.is_empty() && self.is_in_doubt() {", "if false {"),
    (TYPES + "maker/mod.rs", "names in another style are not seen if nobody uses the object",
     "                // The next plan knows what to do with it.\n                self.doubt(object)?;",
     "                if !member.has(Want::UNUSED) {\n                    self.doubt(object)?;\n                }"),
    (TYPES + "maker/trial.rs", "an object with one value stands for it, even if there are others",
     "look.count == 1 && seen.iter()", "look.count > 0 && seen.iter()"),
    (TYPES + "maker/trial.rs", "it does not matter if a class is possible",
     "let rank: Rank = (is_possible, count, Reverse(lost), is_exact, usual.rank());", "let rank: Rank = (true, count, Reverse(lost), is_exact, usual.rank());"),
    (TYPES + "maker/trial.rs", "it does not matter how many members a class knows",
     "let rank: Rank = (is_possible, count, Reverse(lost), is_exact, usual.rank());", "let rank: Rank = (is_possible, 0, Reverse(lost), is_exact, usual.rank());"),
    (TYPES + "maker/trial.rs", "it does not matter if a class fits exactly",
     "let rank: Rank = (is_possible, count, Reverse(lost), is_exact, usual.rank());", "let rank: Rank = (is_possible, count, Reverse(lost), true, usual.rank());"),
    (TYPES + "inside.rs", "a class that would lose everything is as good as any other", "let lost = (names == 0 && !keeps_all) as u32;", "let lost = 0 * (names == 0 && !keeps_all) as u32;"),
    (TYPES + "maker/trial.rs", "an object that nobody knows anything of is taken out as well", "                || !has_dict && !several.choices.iter().any(is_easy)\n", "                || !has_dict\n"),
    (TYPES + "maker/trial.rs", "an object is never taken out for a class that needs nothing", "                || !takes_all\n                    && inside", "                || false\n                    && inside"),
    (TYPES + "inside.rs", "it does not matter how many other members a class has", "Reverse(self.missing)", "Reverse(0)"),
    (TYPES + "maker/choosing.rs", "one of two classes is the closest one",
     "std::cmp::Ordering::Equal => (count, None),", "std::cmp::Ordering::Equal => best,"),
    (TYPES + "maker/choosing.rs", "a dict that fits becomes a class",
     "let is_worth_it = |&best: &usize| known(best).names > 0 || look.count == 0 || !takes_all;", "let is_worth_it = |_: &usize| true;"),
    (TYPES + "maker/making.rs", "a row can be too short", "        if items.len() < needed {\n", "        if false {\n"),
    (TYPES + "maker/making.rs", "any name can be a number",
     "            _ if !times::is_number(text) => (&Way::Never, name.clone()),\n", ""),
    (TYPES + "maker/choosing.rs", "1e5 is a whole number", "matches!(byte, b'.' | b'e' | b'E')) => 1 << 3,", "matches!(byte, b'.')) => 1 << 3,"),
    (TYPES + "maker/choosing.rs", "a list in a string is no list", "        [b'\"', text @ .., b'\"'] if mistake(text).is_none() => text.trim_ascii_start(),\n", ""),
    (TYPES + "maker/choosing.rs", "escapes make another value", "    if value.first() == Some(&b'\"')\n        && value.contains", "    if false\n        && value.contains"),
    (TYPES + "maker/mod.rs", "null is never left out",
     "        if want.has(Want::LEFT_OUT) {\n            self.changed();\n            return Ok(None);\n        }\n", ""),
    (TYPES + "maker/mod.rs", "a list with more items stands for the first one",
     "(Some(Some(value)), None) => {", "(Some(Some(value)), _) => {"),
    (TYPES + "maker/mod.rs", "the last of several names always counts", "if member.has(Want::SHARED) && place.is_some() {", "if false && place.is_some() {"),
    (TYPES + "maker/choosing.rs", "a name in another style is as good as the exact one",
     "        loose.retain(|&(i, slot, _)| seen[i * words + slot / 64] & 1 << (slot % 64) == 0);\n", ""),
    (TYPES + "maker/mod.rs", "a name in another style counts even if the right one is there",
     "Some(known) if known.slots[slot / 64] & 1 << (slot % 64) != 0 => {", "Some(_) if false => {"),
    (TYPES + "maker/trial.rs", "a dict that fits becomes a class if something is put right",
     "if best.is_empty() || takes_all && knows_nothing {", "if best.is_empty() {"),
    (TYPES + "maker/mod.rs", "a frozen class is filled without its own code later", "default.filter(|_| !(class.fills && class.only_init[i]))", "default.filter(|_| true)"),
    (TYPES + "maker/mod.rs", "a class is learned without anything for it", "let is_known = self.plan.mode != Mode::Careful\n", "let is_known = true || self.plan.mode != Mode::Careful\n"),
    (TYPES + "maker/mod.rs", "null is None and not the default after many objects",
     "if self.plan.mode != Mode::Loose || !values.iter().any(is_left_out) =>", "if true || !values.iter().any(is_left_out) =>"),
    (TYPES + "maker/mod.rs", "the same text is for the same class anywhere",
     "            known.want == want\n                // The value has to end there as well: 1 is not 10.\n                && text.strip_prefix", "            text.strip_prefix"),
    (TYPES + "maker/mod.rs", "somebody else gets objects without anything for them", "            if is_new && count > 0 {\n", "            if false && is_new && count > 0 {\n"),
    (TYPES + "maker/mod.rs", "somebody else gets the whole document",
     "Some(source) if text.len() == self.text.trim_ascii().len() => call(read, source)?,", "Some(source) => call(read, source)?,"),
    (TYPES + "maker/mod.rs", "items with types of their own are alike", "List::Raw { items, .. } => items.len() < 2,", "List::Raw { .. } => true,"),
    (TYPES + "maker/mod.rs", "names in another style are not seen",
     "                // The next plan knows what to do with it.\n                self.doubt(object)?;", ""),
    (TYPES + "maker/mod.rs", "a doubt ends everything at once", "        if !self.plan.has_unions {\n", "        if true {\n"),
    (TYPES + "maker/mod.rs", "a doubt stays if the object becomes something else",
     "all doubts about that are gone.\n            self.doubted.set(self.doubted.get().filter(|&at| at < start));\n", "all doubts about that are gone.\n"),
    (TYPES + "maker/mod.rs", "all doubts are gone if one object becomes something else",
     "all doubts about that are gone.\n            self.doubted.set(self.doubted.get().filter(|&at| at < start));\n",
     "all doubts about that are gone.\n            self.doubted.set(None);\n"),
    (TYPES + "maker/choosing.rs", "another class that knows more of the members is not seen", "        if is_careful && is_doubtful(best) {\n", "        if false && is_doubtful(best) {\n"),
    (TYPES + "maker/choosing.rs", "nothing can be lost in a dict of classes", "None => dict.is_some_and(|(dict, _)| plan.has_names(dict)),", "None => false,"),
    (TYPES + "maker/trial.rs", "nobody asks if an object is fine as it is", "            && (several.is_asked() || !is_told && self.can_be_fine(several, &look))\n", "            && false\n"),
    (TYPES + "maker/mod.rs", "nobody asks if an object is fine as the only item of a list", "is_some_and(|several| !several.wants_list()) {\n            let start", "is_some() {\n            let start"),
    (TYPES + "maker/choosing.rs", "an object that is fine as the only item of a list was not changed",
     "        if several.wants_list() {\n            // See `decide_on`.\n            self.changed();\n        }\n", ""),
    (TYPES + "maker/mod.rs", "doubts about what pydantic has not taken stay", "                    if is_new && !lost.is_unclear {\n", "                    if false {\n"),
    (TYPES + "maker/mod.rs", "doubts are gone although nobody knows what pydantic has made", "                    if is_new && !lost.is_unclear {\n", "                    if is_new {\n"),
    (TYPES + "maker/mod.rs", "all doubts are gone if pydantic has made something fine", "                    if is_new && !lost.is_unclear {\n", "                    if !lost.is_unclear {\n"),
    (TYPES + "maker/mod.rs", "nobody knows what was lost in what pydantic has made", "                    choosing.becomes(part.start, Became::Lost(lost));\n", ""),
    (TYPES + "losses.rs", "names that a class leaves out are still there", "_ => object.keeps_all() && (is_known || found.is_none()),", "_ => is_known || found.is_none(),"),
    (TYPES + "losses.rs", "another name of a member that is there is kept", "_ => object.keeps_all() && (is_known || found.is_none()),", "_ => object.keeps_all(),"),
    (TYPES + "losses.rs", "a value that is there twice is still there", "                self.lost.parts.push(member.value);\n", ""),
    (TYPES + "losses.rs", "the last name of a member in its class counts", "right.sort_unstable_by_key(|it| (it.want.slot(), Reverse(it.name), it.value));", "right.sort_unstable_by_key(|it| (it.want.slot(), it.name, it.value));"),
    (TYPES + "losses.rs", "nobody minds if a name in another style is lost in the end", "if is_new || !loose.iter().all(is_there) {", "if is_new {"),
    (TYPES + "losses.rs", "nobody minds if nothing in an object was known", "if is_new || !loose.iter().all(is_there) {", "if !loose.iter().all(is_there) {"),
    (TYPES + "losses.rs", "a model that keeps everything has to know something", "right.is_empty() && !is_empty && !object.keeps_all();", "right.is_empty() && !is_empty;"),
    (TYPES + "losses.rs", "nothing can be lost in a class without members", "right.is_empty() && !is_empty && !object.keeps_all();", "right.is_empty() && !members.is_empty() && !object.keeps_all();"),
    (TYPES + "losses.rs", "what is exactly as the text says has lost something", "            if !self.is_changed {\n", "            if false {\n"),
    (TYPES + "losses.rs", "a dict is better than a class that knows less", "known.names > left && plan.node(*class).object.values().is_none()", "known.names > left"),
    (TYPES + "losses.rs", "what the only class knows is the same for a dict", "let is_dict = classes.iter().all(|class| class.node() != now.node());", "let is_dict = false;"),
    (TYPES + "losses.rs", "it is fine if nobody knows which class it is", "self.class_at(part.start, want, value)? else { return Ok(false) };", "self.class_at(part.start, want, value)? else { return Ok(true) };"),
    (TYPES + "losses.rs", "a set of objects is fine without looking at it", "let Ok(items) = items else { return Ok(false) };", "let Ok(items) = items else { return Ok(true) };"),
    (TYPES + "losses.rs", "the first kind of dict is the right one", "if self.could_make(start, *class, &one.needed, dict)? {", "if true || self.could_make(start, *class, &one.needed, dict)? {"),
    (TYPES + "maker/trial.rs", "a wrapper never counts next to a dict", "                || !takes_all\n                    && inside", "                || !has_dict\n                    && inside"),
    (TYPES + "maker/trial.rs", "any object can be a wrapper next to a dict", "|| !has_dict && !several.choices.iter().any(is_easy)", "|| !several.choices.iter().any(is_easy)"),
    (TYPES + "inside.rs", "the dict never takes what is in a wrapper", "(around.of_dict & kind == 0 || !has_dict(around.at))", "(true || !has_dict(around.at))"),
    ("crates/core/src/read/arrays.rs", "rows can have any length", "*known.get_or_insert(count) == count;", "*known.get_or_insert(count) == count || true;"),
    ("crates/core/src/read/arrays.rs", "numbers that are too large become infinite", "is_fine.then_some((Numbers::Single(all), shape))", "(is_fine || true).then_some((Numbers::Single(all), shape))"),
    ("crates/core/src/read/arrays.rs", "a whole zero has a sign", "has | ((*first == b'-')", "has | (false & (*first == b'-')"),
    ("crates/core/src/read/arrays.rs", "whole numbers lose their first bits", "is_fine &= i32::try_from(number).is_ok();", "is_fine &= i32::try_from(number).is_ok() || true;"),
    ("crates/core/src/read/arrays.rs", "arrays can have any number of levels", "const MOST: usize = 32;", "const MOST: usize = 90;"),
    (TYPES + "losses.rs", "nobody looks if another model knows more", "if is_clear && classes.len() > 1 && self.lost.parts.len() > first {", "if false && self.lost.parts.len() > first {"),
    (TYPES + "inside.rs", "what is the same for all classes is left out if there is only one", "below.look_at(&mut walk, place, classes, DEEPEST, is_different);", "below.look_at(&mut walk, place, classes, DEEPEST, true);"),
    (LOOSE, "an object that is fine for pydantic is written anew", "                value = Fragment(text)  # Pydantic gets JSON in the end, so this has to be exactly the same.\n", "                pass\n"),
    (LOOSE, "a whole number is a float before pydantic gets it", "        if ways[-1] == FLOAT:\n", "        if False:\n"),
    ("python/boltjson/_typed/plan.py", "a union in a union does not know whole numbers with limits", "\"json\", \"between\", \"keep\"", "\"json\", \"keep\""),
    (TYPES + "maker/trial.rs", "pydantic is not asked about the dict if no class is told", "&& self.is_taken_for(place, several, dict)?\n", "&& false\n"),
    (TYPES + "mod.rs", "doubts are forgotten", "    if maker.has_doubts() {\n", "    if false {\n"),
    (TYPES + "mod.rs", "a doubt hides all other errors", "    let value = value??;\n    if maker.has_doubts() {\n",
     "    let is_doubted = maker.has_doubts();\n    let value = if is_doubted { None } else { value?? };\n    if is_doubted {\n"),
    (TYPES + "maker/trial.rs", "the class that is told can be wrong", "            let dict = dict.filter(|_| !is_exact || several.is_asked());\n", ""),
    (TYPES + "mod.rs", "it is asked again if the whole document is fine", "    if !is_first {\n        maker.is_not_fine();\n", "    if false {\n        maker.is_not_fine();\n"),
    (TYPES + "plan.rs", "models that a member tells apart are not seen", "                all.extend(told.map(|(_, class)| *class));\n", "                drop(told);\n"),
    (TYPES + "maker/mod.rs", "closed models are open",
     "            Object::Pydantic(of) if of.is_closed => return unfit(object),\n", ""),
    (TYPES + "maker/mod.rs", "one object is used twice",
     "!want.has(Want::ALONE) && self.plan.mode != Mode::Loose", "self.plan.mode != Mode::Loose"),
    (TYPES + "plan.rs", "one of two names that are alike is meant",
     "*known = known.filter(|k| *k == loose))", "*known = known.filter(|_| true))"),
    (TYPES + "plan.rs", "names of the same member are not alike",
     "*known = known.filter(|k| *k == loose))", "*known = known.filter(|_| false))"),
    (TYPES + "plan.rs", "a name that nobody wants is also meant in other styles", "all.iter().filter(|(_, want)| !want.is_nobody())", "all.iter()"),
    (TYPES + "plan.rs", "nobody looks at what a model has kept", "node.is_choice() || has_unions && node.keeps_others()", "node.is_choice()"),
    (TYPES + "plan.rs", "a name without any letters is known", "            names.remove(\"\");\n", ""),
    (TYPES + "plan.rs", "the order in a union never matters", "one.len() == other.len() && one.iter_borrowed().zip(other.iter_borrowed()).all(is_same)", "{\n        let _ = is_same;\n        one.len() == other.len()\n    }"),
    (TYPES + "plan.rs", "models never change", "is_ok_and(|now| now.is(known)) {\n                return false;", "is_ok_and(|now| now.is(known)) {\n                return true;"),
    (TYPES + "plan.rs", "names of the same member are not known as such", "                    if is_shared {\n", "                    if false && is_shared {\n"),
    (TYPES + "plan.rs", "defaults are not used if they are None", "start.set_item(name, value.as_ref().filter(|_| !is_made))?;", "start.set_item(name, py.None())?;"),
    (TYPES + "mod.rs", "pydantic never has the last word", "if !plan.get().makes_models || is_over {", "if true || is_over {"),
    (TYPES + "mod.rs", "it is tried again after any error",
     "match mode == Mode::Careful && is(py, &failure, Problem::is_in_text) {", "match mode == Mode::Careful {"),
    (TYPES + "mod.rs", "numbers that are too large are not repaired", "if !failure.as_ref().is_some_and(|(problem, _)| is_json(problem)) {", "if true || !failure.as_ref().is_some_and(|(problem, _)| is_json(problem)) {"),
    (TYPES + "mod.rs", "any text is a value for any type",
     "                && plan()?.get().is_for_one_value() =>\n", "                && plan().is_ok() =>\n"),
    (TYPES + "mod.rs", "nothing is a value", "                && !whole.trim().is_empty()\n", ""),
    (TYPES + "errors.rs", "nobody says that this is no JSON", "    if let Some(error) = mistake(text) {\n        return at_place(text, error);\n    }\n", ""),
    (TYPES + "errors.rs", "other errors of the user become something else", "        Problem::User(error) if !is_about_value(py, &error) => return error,\n", ""),
    (TYPES + "errors.rs", "nobody knows the cause of an error", "    new.set_cause(py, cause);\n", "    let _ = cause;\n"),
    (TYPES + "errors.rs", "the place of an error is the one of its object", "                    part = follow(text, &way).unwrap_or(part);\n", ""),
    (TYPES + "times.rs", "an hour can have 60 minutes", "(minutes < 60).then", "(minutes < 61).then"),
    (TYPES + "times.rs", "something can be after a date", "        self.0.is_empty().then_some(value)\n", "        Some(value)\n"),
    (TYPES + "times.rs", "hyphens can be anywhere in a UUID", "            if byte != b'-' {\n                return None;\n            }\n", ""),
    (TYPES + "times.rs", "a number can have a space after it", "        && !text.ends_with(|c: char| !c.is_ascii_digit())\n", ""),
]

# For 3.10 and 3.11. There, the garbage collector can start with any new object, even if that is only an error that nobody
# gets to see. And then it runs the code of others.
OLD = [
    (PY + "known.rs", "nothing can happen while something is learned",
     "        self.calls += 1;\n        self.learned += 1;\n", "        self.learned += 1;\n"),
    (PY + "sorted.rs", "all names are still there after they have been learned",
     """        if self.known.calls != calls && !direct.has_names(dict, &self.known.shapes, order) {
            return None;
        }
""", "        let _ = calls;\n"),
    (HINTS, "a name in quotes inside of a type is nothing but a text", ", sys.version_info < (3, 11)\n", ", False\n"),
    (HINTS, "only the first one of two names is looked up", "            new.append(look(meant_by(arg), {*seen, arg}) if is_name else look(arg, seen))\n", "            new.append(look(meant_by(arg), {*seen, arg}) if is_name and not new else look(arg, seen))\n"),
    (HINTS, "a type that is inside of itself is looked up again and again", " and isinstance(arg, str) and arg not in seen\n", " and isinstance(arg, str)\n"),
    (HINTS, "a text in a Literal is a name", "        if origin is typing.Literal:\n            return hint  # A text in there is no name.\n", ""),
    (HINTS, "names are looked up where the last class is", "owner = next((base for base in kind.__mro__ if name in vars(base).get(\"__annotations__\", ())), kind)", "owner = kind"),
]
lock = threading.Lock()


def say(*words):
    with lock:
        print(*words, flush=True)


def build(copy, target, python):
    """Builds the Python package of this copy. Returns where it is, or None."""
    env, command = dict(os.environ), ["cargo", "build", "--release", "-p", "boltjson-python", "--color", "never"]
    built, name = target / "release/libboltjson.so", "boltjson.so"
    if sys.platform == "win32":
        # The same as in py_build.sh.
        kind = "x86_64-pc-windows-gnullvm"
        linker = next((ROOT / "bench/tools/llvm").glob("*/bin/x86_64-w64-mingw32-clang.exe"))
        env |= {"PYO3_USE_RAW_DYLIB": "1", "CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER": linker.as_posix()}
        command += ["--target", kind]
        built, name = target / kind / "release/boltjson.dll", "boltjson.pyd"
    elif sys.platform == "darwin":
        env["RUSTFLAGS"] = "-C link-arg=-undefined -C link-arg=dynamic_lookup"
        built = target / "release/libboltjson.dylib"
    # The last one is so that it does not get a copy of Python itself.
    env |= {"PYO3_PYTHON": str(python), "CARGO_TARGET_DIR": str(target), "PYO3_BUILD_EXTENSION_MODULE": "1"}
    if subprocess.run(command, cwd=copy, env=env, capture_output=True).returncode:
        return None
    place = copy / "place"
    shutil.rmtree(place, ignore_errors=True)
    shutil.copytree(copy / "python/boltjson", place / "boltjson")
    shutil.copyfile(built, place / "boltjson" / name)
    return place


def test(copy, target, python, file):
    """Says what the tests make of this copy: None if they notice nothing."""
    if file.startswith(TYPES):
        words = ["types", "pydantic", "attrs", "collector", "leaks", "nested", "package"]
        return test_with(copy, target, python, False, words)
    if file.startswith("crates/core"):
        # Some parts of the engine are only there for Python, and are mostly tested from there.
        return test_with(copy, target, python, True) or test_with(copy, target, python, False)
    return test_with(copy, target, python, False)


def test_with(copy, target, python, in_rust, words=("",)):
    if in_rust:
        env = {**os.environ, "CARGO_TARGET_DIR": str(target)}
        if subprocess.run(["cargo", "test", "-p", "boltjson", "--no-run"], cwd=copy, env=env, capture_output=True).returncode:
            return "DOES NOT BUILD"
        where, command = copy, ["cargo", "test", "-p", "boltjson", "--tests", "--no-fail-fast", "--color", "never"]
    else:
        place = build(copy, target, python)
        if place is None:
            return "DOES NOT BUILD"
        # Whoever has pydantic somewhere else can say where.
        places = [str(place), *filter(None, [os.environ.get("PYTHONPATH")])]
        env = {**os.environ, "PYTHONPATH": os.pathsep.join(places), "PYTHONUTF8": "1"}
        tests = sorted(str(path.relative_to(ROOT)) for path in (ROOT / "tests").glob("test_*.py") if any(word in path.stem for word in words))
        where, command = ROOT, [python, "-m", "pytest", *tests, "-q", "-x", "-p", "no:cacheprovider", "-W", "ignore"]

    def run(command):
        return subprocess.run(command, cwd=where, env=env, capture_output=True, text=True, errors="replace", timeout=400)

    has_ended = False
    while True:
        try:
            done = run(command)
        except subprocess.TimeoutExpired:
            return "it never ends"
        if done.returncode == 0:
            return None
        failed = [line for line in done.stdout.splitlines() if "FAILED" in line and "test result" not in line]
        if not failed:
            if has_ended:
                return "the process ends"
            has_ended = True
            continue
        what = failed[0].removeprefix("FAILED ").removeprefix("test ")
        name = what.split(" - ")[0]
        if in_rust or command.count("--deselect") > 5 or run([*command[:3], name, *command[3 + len(tests):]]).returncode:
            return what[:70]
        # If there is no memory left, or if the computer is very busy, some tests fail for no other reason.
        command += ["--deselect", name]


def work(number, left, noticed, version):
    copy, target = COPIES / f"{version}_{number}", ROOT / f"target/mutants{version}{number}"
    python = ROOT / "bench/tools/python" / version / "tools/python.exe" if version else sys.executable
    while True:
        try:
            file, wrong, old, new = left.get_nowait()
        except queue.Empty:
            return
        for folder in ("crates", "python"):
            shutil.rmtree(copy / folder, ignore_errors=True)
            # Cargo looks at the times of the files, so they have to be new ones.
            shutil.copytree(ROOT / folder, copy / folder, copy_function=shutil.copyfile, ignore=shutil.ignore_patterns("__pycache__"))
        for other in ("Cargo.toml", "Cargo.lock", "README.md"):
            shutil.copyfile(ROOT / other, copy / other)
        path = copy / file
        path.write_text(path.read_text(encoding="utf-8").replace(old, new), encoding="utf-8", newline="\n")
        how = test(copy, target, python, file)
        if how is not None and how != "DOES NOT BUILD":
            noticed.append(wrong)
        say(f"{'NOT NOTICED' if how is None else 'noticed':11}  {file.split('/')[1]}/{path.name + ':':12} {wrong:55} {how or ''}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("words", nargs="*")
    parser.add_argument("--at-once", type=int, default=3)
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--python", default="")
    args = parser.parse_args()
    left, noticed, changed = queue.Queue(), [], 0
    for file, wrong, old, new in FREE if args.python.endswith("t") else OLD if args.python in ("3.10", "3.11") else MISTAKES + TYPED:
        count = (ROOT / file).read_text(encoding="utf-8").count(old)
        if count != 1:
            print(f"{file} has changed, so this one has to change as well: {wrong} ({count})")
            changed += 1
        elif not args.words or any(word in f"{file}: {wrong}" for word in args.words):
            left.put((file, wrong, old, new))
            if args.list:
                print(f"{file}: {wrong}")
    if args.list or changed:
        sys.exit(changed > 0)
    count = left.qsize()
    workers = [threading.Thread(target=work, args=(n, left, noticed, args.python)) for n in range(args.at_once)]
    for worker in workers:
        worker.start()
    for worker in workers:
        worker.join()
    # A worker can also have ended with an error, so only what was seen counts.
    print(f"{len(noticed)} of {count} noticed")
    sys.exit(len(noticed) < count)


main()
