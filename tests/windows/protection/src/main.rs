//! Small stand-in programs that the protection checks run inside the container.
//!
//! `tests/protection/place.rs` copies this executable into its project folder and
//! starts it in one role per run: `echo` answers each input line until input
//! ends, like a stdio tool server; `beat FILE` appends to a file every 100 ms
//! until something ends it; `connect HOST:PORT` tries one TCP connection and
//! exits 0 only when it opened; `window TITLE`, `spy TITLE` and
//! `aside PROGRAM ARGUMENTS...` are in `desktop.rs`. It has no other effect.
mod desktop;

use std::{
    env, fs,
    io::{self, BufRead, Write},
    net::{TcpStream, ToSocketAddrs},
    process::ExitCode,
    thread,
    time::Duration,
};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["echo"] => echo(),
        ["beat", file] => beat(file),
        ["connect", target] => connect(target),
        ["window", title] => desktop::window(title),
        ["spy", title] => desktop::spy(title),
        ["aside", ref command @ ..] if !command.is_empty() => match desktop::aside(command) {
            Ok(code) => return ExitCode::from(code.min(255) as u8),
            Err(e) => Err(e),
        },
        _ => Err(io::Error::other(
            "use: echo | beat FILE | connect HOST:PORT | window TITLE | spy TITLE | aside PROGRAM...",
        )),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            println!("{e}");
            ExitCode::FAILURE
        }
    }
}
fn echo() -> io::Result<()> {
    let mut out = io::stdout();
    for line in io::stdin().lock().lines() {
        writeln!(out, "heard {}", line?)?;
        out.flush()?;
    }
    Ok(())
}
fn beat(file: &str) -> io::Result<()> {
    let mut out = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?;
    loop {
        out.write_all(b".")?;
        thread::sleep(Duration::from_millis(100));
    }
}
fn connect(target: &str) -> io::Result<()> {
    let mut last = io::Error::other("no address");
    for address in target.to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, Duration::from_secs(4)) {
            Ok(_) => {
                println!("connected");
                return Ok(());
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}
