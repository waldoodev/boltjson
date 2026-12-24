//! The program behind the page: it reads a text, and writes the JSON that it finds in it.
#![forbid(unsafe_code)]

use std::io::{Read, Write, stderr, stdin, stdout};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut text = String::new();
    let result = match stdin().read_to_string(&mut text) {
        Ok(_) => boltjson::repair(&text).map_err(|error| error.to_string()),
        Err(error) => Err(error.to_string()),
    };
    match result {
        Ok(json) if stdout().write_all(json.as_bytes()).is_ok() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(error) => {
            // If this does not work either, there is nobody left to tell.
            let _ = stderr().write_all(error.as_bytes());
            ExitCode::FAILURE
        }
    }
}
