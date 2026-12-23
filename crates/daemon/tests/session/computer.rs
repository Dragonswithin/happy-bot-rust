//! Running programs and the network on Windows, asked by a scripted model.
//!
//! The programs that are stopped here are started here. On Linux
//! `contract/shell_tools.rs` covers the same tools.
use super::harness::Desk;
use serde_json::json;
use std::{
    fs,
    net::TcpListener,
    process::{Command, Stdio},
};

#[test]
fn programs_are_listed_and_stopped_after_asking() {
    let d = Desk::new();
    let list = d.quiet("processes", json!({"sort":"memory","limit":5}));
    println!("{list}");
    assert!(list.starts_with("PID USER CPU% MEMORY PROGRAM"), "{list}");
    assert_eq!(list.lines().count(), 6, "{list}");
    // A copy with a name of its own, so that no other program can be meant.
    let system = std::env::var("SystemRoot").unwrap();
    let copy = d.at("happy-bot-test-waiter.exe");
    fs::copy(format!(r"{system}\System32\ping.exe"), &copy).unwrap();
    let mut waiter = Command::new(&copy)
        .args(["-n", "120", "127.0.0.1"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let args = json!({"process":"test-waiter"});
    let denied = d.daemon.tool(&d.model, "stop_process", &args, "deny");
    assert!(!denied.asked.is_empty() && !denied.ok, "{denied:?}");
    assert!(waiter.try_wait().unwrap().is_none());
    let said = d.allowed("stop_process", args.clone());
    assert!(
        said.contains("Stopped: happy-bot-test-waiter.exe"),
        "{said}"
    );
    assert!(!waiter.wait().unwrap().success());
    let gone = d.refused("stop_process", args);
    assert!(gone.contains("no process of yours"), "{gone}");
    // The daemon does not stop itself, nor the kernel.
    let own = d.refused(
        "stop_process",
        json!({"process":d.daemon.child.id().to_string()}),
    );
    assert!(own.contains("no process of yours"), "{own}");
    let kernel = d.refused("stop_process", json!({"process":"4"}));
    assert!(kernel.contains("no process of yours"), "{kernel}");
}

#[test]
fn the_network_is_checked() {
    let d = Desk::new();
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = door.local_addr().unwrap().port();
    let said = d.quiet("network_check", json!({"host":"127.0.0.1","port":port}));
    println!("{said}");
    assert!(said.contains("DNS: 127.0.0.1 is 127.0.0.1"), "{said}");
    assert!(said.contains("Ping: 3 of 3 messages answered"), "{said}");
    assert!(said.contains(&format!("Port {port}: open")), "{said}");
    drop(door);
    let said = d.quiet("network_check", json!({"host":"127.0.0.1","port":port}));
    assert!(said.contains(&format!("Port {port}: closed")), "{said}");
    d.refused("network_check", json!({"host":"-n & calc"}));
}

#[test]
fn a_program_is_never_opened_as_a_document() {
    let d = Desk::new();
    let system = std::env::var("SystemRoot").unwrap();
    fs::copy(format!(r"{system}\System32\ping.exe"), d.at("tool.exe")).unwrap();
    let said = d.refused("open_in_editor", json!({"path":d.at("tool.exe")}));
    assert!(said.contains("is a program"), "{said}");
    d.refused("open_in_editor", json!({"path":d.docs}));
}
