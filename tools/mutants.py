"""Do the tests notice mistakes? Plants one at a time in a copy of the code and runs the tests with it.

Usage: python -I tools/mutants.py [WORD ...] [--at-once N] [--list] [--python 3.15t]
WORD is a part of a file name or of what is wrong. This works on copies in bench/out/mutants, never
on the real files. If it says NOT NOTICED, a test is missing.

Python without the global lock has its own way to write, so it has its own list of mistakes. That is the
one for `--python 3.15t` or 3.14t, from tools/get_pythons.py. There is also a short one for 3.10 and 3.11.
"""
import argparse
import os
import queue
import shutil
import subprocess
import sys
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
COPIES = ROOT / "bench/out/mutants"
READ, WRITE, REPAIR = "crates/core/src/read/", "crates/core/src/write/", "crates/core/src/repair/"
PEEK, PY, LOADS = "crates/peek/src/", "crates/py/src/write/", "crates/py/src/"
TYPES = "crates/py/src/typed/"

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
    (READ + "open.rs", "one level too many for Python", "if STEEP + outer.len() + 1 == DEEPEST {", "if STEEP + outer.len() == DEEPEST {"),
    (READ + "open.rs", "`fals` is enough", "eight << 24 == FALSE << 24", "eight << 32 == FALSE << 32"),
    (READ + "open.rs", "no comma is needed if it is deep", "        if !is_new {\n", "        if false && !is_new {\n"),
    (READ + "open.rs", "a name is known if half of it is the same",
     "same.trailing_ones() as usize >= len\n", "same.trailing_ones() as usize >= len / 2\n"),
    (READ + "open.rs", "long names are all the same", "_ => text.get(start..end) == self.text.get(..len),", "_ => true,"),
    (READ + "open.rs", "a short text is known if a longer one starts with it",
     "&& same.trailing_ones() as usize > len\n", "&& same.trailing_ones() as usize >= len\n"),
    # What is remembered about objects
    (READ + "open.rs", "the first character of a step does not matter",
     "if bits(same) | step.spare != u32::MAX {", "if bits(same) | step.spare | 1 != u32::MAX {"),
    (READ + "open.rs", "more spaces before a value do not matter",
     "            && (step.ends || self.reader.bytes(after, after + 1).is_some_and(|b| b[0] > b' '))\n", ""),
    (READ + "open.rs", "an object without a model has all values",
     "Some(other) => other.model.is_some() && other.same[i] == known.same[i],", "Some(other) => other.same[i] == known.same[i],"),
    (READ + "open.rs", "objects can be learned that have a name twice", " && self.maker.count(&object) == used", ""),
    (READ + "open.rs", "names with escapes are learned as they are",
     "            if name.has_escapes() {\n                return None;\n            }\n", ""),
    (READ + "open.rs", "a value that has changed is still the same",
     "if same.as_deref() != self.reader.bytes(pos, after) {", "if false && same.as_deref() != self.reader.bytes(pos, after) {"),
    (READ + "open.rs", "a step can be as long as it wants",
     "if text.len() > u8::MAX as usize * CHUNK - 2 * LONG && i < count {", "if false && i < count {"),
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
     "if !container.get_item(&place).is_ok_and(|value| value.is(&part.value)) {", "if container.get_item(&place).is_err() {"),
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
    (TYPES + "maker.rs", "numbers that are too large are infinite",
     "            Way::Keep if value.cast::<PyFloat>().is_ok_and(|it| it.value().is_infinite()) => None,\n", ""),
    (TYPES + "maker.rs", "an error in JSON in a string is forgotten",
     "                                    && !error.is_instance_of::<ValidationError>(py) =>\n", "                                =>\n"),
    (TYPES + "maker.rs", "the lowest number never fits", "(if *is_low_open { number > *low } else { number >= *low })", "(*is_low_open || number > *low)"),
    (TYPES + "maker.rs", "the lowest number always fits", "(if *is_low_open { number > *low } else { number >= *low })", "(*is_low_open || number >= *low)"),
    (TYPES + "maker.rs", "the highest number never fits", "&& if *is_high_open { number < *high } else { number <= *high }", "&& (*is_high_open || number < *high)"),
    (TYPES + "maker.rs", "an object without anything for its class is fine",
     "if self.plan.mode == Mode::Careful && members.all().iter().all(|value| value.is_none()) {", "if false {"),
    (TYPES + "maker.rs", "a frozen class is filled even if only its own code can do that", "if class.fills && is_unusual {", "if false && is_unusual {"),
    (TYPES + "maker.rs", "models know nothing of the members that were there",
     "                    dict.set_item(name, value)?;\n                    given.add(name)?;\n", "                    dict.set_item(name, value)?;\n"),
    (TYPES + "maker.rs", "models know nothing of the members that they keep",
     "        for name in members.others.iter().flat_map(|others| others.keys()) {\n            given.add(name)?;\n        }\n", ""),
    (TYPES + "maker.rs", "a model without anything for it is fine",
     "        if self.plan.mode == Mode::Careful && given.is_empty() {\n            // It could", "        if false {\n            // It could"),
    (TYPES + "maker.rs", "all models after the first one are fine without anything",
     "        if self.plan.mode == Mode::Careful && given.is_empty() {\n            return None;\n        }\n", ""),
    (TYPES + "maker.rs", "a default that is made anew is missing after the first model", "(None, Missing::Made(_)) => made.push(i as u16),", "(None, Missing::Made(_)) => {}"),
    (TYPES + "maker.rs", "members that are always the same are not given", "            if changes || value.is_some() {\n", "            if changes {\n"),
    (TYPES + "maker.rs", "nobody misses anything in a TypedDict", "Object::TypedDict { members, .. } if dict.len() == members.count() => {", "Object::TypedDict { .. } => {"),
    (TYPES + "maker.rs", "any error of a class is about a missing member", "Some(name) if error.is_instance_of::<PyTypeError>(py) => {", "Some(name) => {"),
    (TYPES + "maker.rs", "a dict without anything for it is fine", "if self.plan.mode == Mode::Careful && dict.is_empty() =>", "if false && dict.is_empty() =>"),
    (TYPES + "maker.rs", "names in another style are not seen if nobody uses the object",
     "            Some(member) if member.has(Want::LOOSE) && self.plan.mode == Mode::Careful => {\n", "            Some(member) if false && member.has(Want::LOOSE) => {\n"),
    (TYPES + "maker.rs", "an object with one value stands for it, even if there are others", "            count == 1 && seen.iter()", "            count > 0 && seen.iter()"),
    (TYPES + "maker.rs", "it does not matter if a class is possible", "let rank = (is_possible, count, is_exact, Reverse(choice.kinds.len()));", "let rank = (true, count, is_exact, Reverse(choice.kinds.len()));"),
    (TYPES + "maker.rs", "it does not matter how many members a class knows", "let rank = (is_possible, count, is_exact, Reverse(choice.kinds.len()));", "let rank = (is_possible, 0, is_exact, Reverse(choice.kinds.len()));"),
    (TYPES + "maker.rs", "it does not matter if a class fits exactly", "let rank = (is_possible, count, is_exact, Reverse(choice.kinds.len()));", "let rank = (is_possible, count, true, Reverse(choice.kinds.len()));"),
    (TYPES + "maker.rs", "the class with the most members is the best one", "let rank = (is_possible, count, is_exact, Reverse(choice.kinds.len()));", "let rank = (is_possible, count, is_exact, choice.kinds.len());"),
    (TYPES + "maker.rs", "another class that knows more of the members is not seen", "            && count < closest.0\n", "            && count > closest.0\n"),
    (TYPES + "maker.rs", "one of two classes is the closest one", "            } else if count == closest.0 {\n                closest.1 = None;\n            }\n", "            }\n"),
    (TYPES + "maker.rs", "a dict that fits becomes a class", "            Some(((_, _, false, _), _)) if is_dict => dict,\n", ""),
    (TYPES + "maker.rs", "a row can be too short", "        if items.len() < needed {\n", "        if false {\n"),
    (TYPES + "maker.rs", "any name can be a number", "            _ if !times::is_number(text) => return Err(unfit()),\n", ""),
    (TYPES + "maker.rs", "1e5 is a whole number", "matches!(byte, b'.' | b'e' | b'E')) => 1 << 3,", "matches!(byte, b'.')) => 1 << 3,"),
    (TYPES + "maker.rs", "a list in a string is no list", "        [b'\"', text @ .., b'\"'] if mistake(text).is_none() => text.trim_ascii_start(),\n", ""),
    (TYPES + "maker.rs", "escapes make another value", "    if value.first() == Some(&b'\"')\n        && value.contains", "    if false\n        && value.contains"),
    (TYPES + "maker.rs", "null is never left out", "        if want.has(Want::LEFT_OUT) {\n            return Ok(None);\n        }\n", ""),
    (TYPES + "maker.rs", "a list with more items stands for the first one", "(Some(Some(value)), None) => Ok(Some(value)),", "(Some(Some(value)), _) => Ok(Some(value)),"),
    (TYPES + "maker.rs", "the last of several names always counts", "if member.has(Want::SHARED) && place.is_some() {", "if false && place.is_some() {"),
    (TYPES + "maker.rs", "a name in another style is as good as the exact one", "if is_loose && is_there && *word & bit == 0 {", "if false {"),
    (TYPES + "maker.rs", "the first name in another style counts", "if is_loose && is_there && *word & bit == 0 {", "if is_loose && is_there {"),
    (TYPES + "maker.rs", "an exact name between two others does not count", "*word = if is_loose { *word | bit } else { *word & !bit };", "*word |= bit;"),
    (TYPES + "maker.rs", "a frozen class is filled without its own code later", "default.filter(|_| !(class.fills && class.only_init[i]))", "default.filter(|_| true)"),
    (TYPES + "maker.rs", "a class is learned without anything for it", "let is_known = self.plan.mode != Mode::Careful\n", "let is_known = true || self.plan.mode != Mode::Careful\n"),
    (TYPES + "maker.rs", "null is None and not the default after many objects", "if self.plan.mode == Mode::Loose && values.iter().any(is_left_out) {", "if false && values.iter().any(is_left_out) {"),
    (TYPES + "maker.rs", "the same text is for the same class anywhere", "known.want == want && text.starts_with", "text.starts_with"),
    (TYPES + "maker.rs", "somebody else gets objects without anything for them", "            if is_new && count > 0 {\n", "            if false && is_new && count > 0 {\n"),
    (TYPES + "maker.rs", "somebody else gets the whole document", "Some(source) if text.len() == self.text.trim_ascii().len() => call(read, source),", "Some(source) => call(read, source),"),
    (TYPES + "maker.rs", "items with types of their own are alike", "List::Raw { items, .. } => items.len() < 2,", "List::Raw { .. } => true,"),
    (TYPES + "maker.rs", "names in another style are not seen",
     "            if member.has(Want::LOOSE) && self.plan.mode == Mode::Careful {\n                return unfit(object);", "            if false {\n                return unfit(object);"),
    (TYPES + "maker.rs", "closed models are open", "            return if of.is_closed {\n", "            return if false {\n"),
    (TYPES + "maker.rs", "one object is used twice", "        !want.has(Want::ALONE)\n", "        true\n"),
    (TYPES + "plan.rs", "one of two names that are alike is meant", "*known = known.filter(is_same))", "*known = known.filter(|_| true))"),
    (TYPES + "plan.rs", "names of the same member are not alike", "*known = known.filter(is_same))", "*known = known.filter(|_| false))"),
    (TYPES + "plan.rs", "a name without any letters is known", "            names.remove(\"\");\n", ""),
    (TYPES + "plan.rs", "the order in a union never matters", "one.len() == other.len() && one.iter().zip(&other).all(|(a, b)| same_order(a, b))", "one.len() == other.len()"),
    (TYPES + "plan.rs", "models never change", "is_ok_and(|now| now.is(known)) {\n                return false;", "is_ok_and(|now| now.is(known)) {\n                return true;"),
    (TYPES + "plan.rs", "names of the same member are not known as such", "                    if is_shared {\n", "                    if false && is_shared {\n"),
    (TYPES + "plan.rs", "defaults are not used if they are None", "start.set_item(name, value.as_ref().filter(|_| !is_made))?;", "start.set_item(name, py.None())?;"),
    (TYPES + "mod.rs", "pydantic never has the last word", "if plan.get().makes_models && !is(&failure, Problem::is_final) {", "if false && !is(&failure, Problem::is_final) {"),
    (TYPES + "mod.rs", "it is tried again after any error", "match mode == Mode::Careful && is(&failure, Problem::is_in_text) {", "match mode == Mode::Careful {"),
    (TYPES + "mod.rs", "numbers that are too large are not repaired", "if !failure.as_ref().is_some_and(|(problem, _)| is_json(problem)) {", "if true || !failure.as_ref().is_some_and(|(problem, _)| is_json(problem)) {"),
    (TYPES + "mod.rs", "any text is a value for any type", "                && plan.get().is_for_one_value()\n", ""),
    (TYPES + "mod.rs", "nothing is a value", "                && !whole.trim().is_empty() =>\n", "                =>\n"),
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
        tests = sorted(str(path.relative_to(ROOT)) for word in words for path in (ROOT / "tests").glob(f"test_*{word}*.py"))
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


def work(number, left, unnoticed, version):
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
        if how is None or how == "DOES NOT BUILD":
            unnoticed.append(wrong)
        say(f"{'NOT NOTICED' if how is None else 'noticed':11}  {file.split('/')[1]}/{path.name + ':':12} {wrong:55} {how or ''}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("words", nargs="*")
    parser.add_argument("--at-once", type=int, default=3)
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--python", default="")
    args = parser.parse_args()
    left, unnoticed, changed = queue.Queue(), [], 0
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
    workers = [threading.Thread(target=work, args=(n, left, unnoticed, args.python)) for n in range(args.at_once)]
    for worker in workers:
        worker.start()
    for worker in workers:
        worker.join()
    print(f"{count - len(unnoticed)} of {count} noticed")
    sys.exit(bool(unnoticed))


main()
