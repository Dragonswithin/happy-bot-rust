//! Small stand-in programs that the protection checks run inside the isolation.
//!
//! The executable is the starter of the checks as well, like the daemon in Happy
//! Bot: `main` calls `protection::serve` first. The workflow asks it with `offered`
//! whether this Windows has the isolation. `tests/protection/place.rs` also copies
//! it into its project folder and starts it in one role per run: `echo` answers
//! each input line until input ends, like a stdio tool server; `beat FILE` appends
//! to a file every 100 ms until something ends it; `connect HOST:PORT` tries one
//! TCP connection and exits 0 only when it opened; `arguments ...` prints each of
//! its arguments; `window TITLE` and `spy TITLE` are in `desktop.rs`. It has no
//! other effect.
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
    if let Some(code) = happy_bot_platform::protection::serve() {
        std::process::exit(code);
    }
    let args: Vec<String> = env::args().skip(1).collect();
    if args == ["offered"] {
        // Three answers: 0 is yes, 3 is no, and anything else is a failure.
        let offered = happy_bot_platform::protection::offered();
        return ExitCode::from(if offered { 0 } else { 3 });
    }
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["echo"] => echo(),
        ["beat", file] => beat(file),
        ["connect", target] => connect(target),
        ["window", title] => desktop::window(title),
        ["spy", title] => desktop::spy(title),
        ["arguments", ref rest @ ..] => {
            rest.iter().for_each(|argument| println!("<{argument}>"));
            Ok(())
        }
        _ => Err(io::Error::other(
            "use: echo | beat FILE | connect HOST:PORT | arguments ... | window TITLE | spy TITLE",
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
