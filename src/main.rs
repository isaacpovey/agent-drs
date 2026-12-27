mod app;
mod start;
mod ui;

use std::{env, path::Path};

use crate::start::{AppError, Start};

fn main() -> Result<(), AppError> {
    let start = Start::new()?;
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments.as_slice() {
        [] => {
            start.app();
            Ok(())
        }
        ["show", file] => {
            start.show(Path::new(file));
            Ok(())
        }
        ["replay", from, to, file] => start.replay((from, to), file),
        _ => Err(AppError::Arguments),
    }
}
