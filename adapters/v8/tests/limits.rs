//! Runaway scripts end the page's VM, never the process.
mod support;
use serde_json::json;
use std::time::{Duration, Instant};
use support::*;
use wega_adapter_v8::{RuntimeLimits, ScriptError, ScriptHost};

fn short() -> RuntimeLimits {
    RuntimeLimits {
        script_time: Duration::from_millis(300),
        ..limits()
    }
}
/// The failure is fatal and came from the deadline, and the process still runs pages.
fn stopped(started: Instant, error: ScriptError) {
    assert!(error.fatal, "{error}");
    assert!(
        error.message.contains("deadline") || error.message.contains("limit"),
        "{error}"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(250),
        "stopped too early"
    );
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "stopped too late"
    );
    let (_, mut next) = open();
    assert_eq!(eval(&mut next, "1 + 1"), json!(2));
}

#[test]
fn an_endless_script_stops_at_the_deadline() {
    let mut host = host_with(&FakeDocument::new(PAGE), short());
    let started = Instant::now();
    let error = host.run("for (;;);", "endless.js").unwrap_err();
    stopped(started, error);
}

#[test]
fn an_endless_promise_reaction_stops_at_the_deadline() {
    let mut host = host_with(&FakeDocument::new(PAGE), short());
    let started = Instant::now();
    let error = host
        .run("Promise.resolve().then(() => { for (;;); })", "endless.js")
        .and_then(|_| host.checkpoint())
        .unwrap_err();
    stopped(started, error);
}

#[test]
fn an_endless_timer_stops_at_the_deadline() {
    let mut host = host_with(&FakeDocument::new(PAGE), short());
    host.run("setTimeout(() => { for (;;); }, 0)", "endless.js")
        .unwrap();
    let started = Instant::now();
    let error = loop {
        if let Err(error) = host.tick() {
            break error;
        }
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "the timer never ran"
        );
    };
    stopped(started, error);
}

#[test]
fn an_endless_to_json_stops_at_the_deadline() {
    let mut host = host_with(&FakeDocument::new(PAGE), short());
    let started = Instant::now();
    let error = host
        .evaluate_json("({ toJSON() { for (;;); } })")
        .unwrap_err();
    stopped(started, error);
}

#[test]
fn a_slow_script_is_noted_and_keeps_running() {
    let document = FakeDocument::new(PAGE);
    let limits = RuntimeLimits {
        slow_script: Duration::from_millis(20),
        ..limits()
    };
    let mut host = host_with(&document, limits);
    host.run(
        "const end = Date.now() + 60; while (Date.now() < end); globalThis.done = true",
        "slow.js",
    )
    .unwrap();
    assert_eq!(eval(&mut host, "done"), json!(true));
    let notes = document.slow.borrow();
    assert!(
        notes.iter().any(|note| note.contains("slow.js")),
        "{notes:?}"
    );
}

#[test]
fn running_out_of_heap_ends_the_page_not_the_process() {
    let limits = RuntimeLimits {
        js_heap_bytes: 8 * 1024 * 1024,
        ..limits()
    };
    let mut host = host_with(&FakeDocument::new(PAGE), limits);
    let error = host
        .run(
            "const kept = []; for (;;) kept.push(new Array(1000).fill(1.5));",
            "greedy.js",
        )
        .unwrap_err();
    assert!(error.fatal, "{error}");
    assert!(error.message.contains("heap limit"), "{error}");
    drop(host);
    let (_, mut next) = open();
    assert_eq!(eval(&mut next, "1 + 1"), json!(2));
}

#[test]
fn endless_recursion_ends_the_page_not_the_process() {
    let (_, mut host) = open();
    let error = host
        .run("const deeper = () => deeper() + 1; deeper();", "deep.js")
        .unwrap_err();
    assert!(error.fatal, "{error}");
    let (_, mut next) = open();
    assert_eq!(eval(&mut next, "1 + 1"), json!(2));
}

#[test]
fn a_module_over_the_size_limit_is_refused() {
    let (document, mut host) = open();
    let module = |bytes: usize| format!("{:bytes$}", "globalThis.loaded = true;");
    document.module("https://page.test/dir/large.js", &module(1025));
    let error = run_module(&mut host, "import './large.js';").unwrap_err();
    assert!(!error.fatal, "{error}");
    assert!(error.message.contains("size limit"), "{error}");
    assert_eq!(eval(&mut host, "globalThis.loaded ?? false"), json!(false));
    // The configured bound is the one the network is told to enforce.
    assert_eq!(document.network.requested.lock().unwrap()[0].1, 1024);
    document.module("https://page.test/dir/fits.js", &module(1024));
    run_module(&mut host, "import './fits.js';").unwrap();
    assert_eq!(eval(&mut host, "loaded"), json!(true));
}
