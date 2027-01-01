//! Scripts, errors, promises and timers in a host that has no browser around it.
mod support;
use serde_json::json;
use support::*;
use wega_adapter_v8::ScriptHost;

#[test]
fn scripts_run_and_keep_their_state() {
    let (_, mut host) = open();
    host.run("globalThis.total = 2 + 3", "first.js").unwrap();
    host.run("total *= 7", "second.js").unwrap();
    assert_eq!(
        eval(&mut host, "({ total, list: [1, 'é'] })"),
        json!({ "total": 35, "list": [1, "é"] })
    );
    assert_eq!(eval(&mut host, "undefined"), json!(null));
}

#[test]
fn an_exception_is_reported_and_does_not_end_the_page() {
    let (document, mut host) = open();
    let error = host
        .run(
            "globalThis.before = 1; throw new TypeError('broken page')",
            "page.js",
        )
        .unwrap_err();
    assert!(!error.fatal);
    assert!(error.message.contains("page.js"), "{error}");
    assert!(error.message.contains("broken page"), "{error}");
    let reported = host.take_errors();
    assert_eq!(reported.len(), 1, "{reported:?}");
    assert!(reported[0].contains("broken page"), "{reported:?}");
    assert!(
        !host
            .run("this is not script", "syntax.js")
            .unwrap_err()
            .fatal
    );
    assert_eq!(eval(&mut host, "before"), json!(1));
    assert!(document.rejections.borrow().is_empty());
}

#[test]
fn errors_in_timers_and_unhandled_rejections_are_reported() {
    let (document, mut host) = open();
    host.run(
        "setTimeout(() => { throw new Error('late failure') }, 0);\
         Promise.reject(new Error('nobody listens'));\
         Promise.reject(new Error('caught')).catch(() => {});\
         setTimeout(() => { globalThis.after = true }, 5);",
        "page.js",
    )
    .unwrap();
    wait_for(&mut host, "globalThis.after");
    let errors = host.take_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("late failure"), "{errors:?}");
    let rejections = document.rejections.borrow();
    assert_eq!(rejections.len(), 1, "{rejections:?}");
    assert!(rejections[0].contains("nobody listens"), "{rejections:?}");
}

#[test]
fn a_checkpoint_runs_microtasks_but_no_timers() {
    let (_, mut host) = open();
    host.run(
        "globalThis.order = [];\
         setTimeout(() => order.push('timer'), 0);\
         Promise.resolve().then(() => order.push('first')).then(() => order.push('second'));\
         order.push('script');",
        "page.js",
    )
    .unwrap();
    host.checkpoint().unwrap();
    assert_eq!(
        eval(&mut host, "order"),
        json!(["script", "first", "second"])
    );
    wait_for(&mut host, "order.includes('timer')");
}

#[test]
fn timers_finish_in_order_and_cancelled_ones_never_run() {
    let (_, mut host) = open();
    host.run(
        "globalThis.order = [];\
         setTimeout(() => order.push('late'), 40);\
         setTimeout(() => order.push('early'), 1);\
         clearTimeout(setTimeout(() => order.push('cancelled'), 2));",
        "page.js",
    )
    .unwrap();
    wait_for(&mut host, "order.includes('late')");
    assert_eq!(eval(&mut host, "order"), json!(["early", "late"]));
}

#[test]
fn a_frozen_page_runs_nothing_until_it_is_thawed() {
    let (_, mut host) = open();
    host.run("setTimeout(() => { globalThis.ran = true }, 0)", "page.js")
        .unwrap();
    host.freeze(true);
    std::thread::sleep(std::time::Duration::from_millis(20));
    for _ in 0..5 {
        host.tick().unwrap();
    }
    assert_eq!(host.next_timer(), None);
    assert_eq!(eval(&mut host, "globalThis.ran ?? false"), json!(false));
    host.freeze(false);
    wait_for(&mut host, "globalThis.ran");
}

#[test]
fn eval_can_be_disabled_for_a_page() {
    let (_, mut host) = open();
    assert_eq!(eval(&mut host, "eval('1 + 1')"), json!(2));
    host.allow_eval(false);
    for source in ["eval('1 + 1')", "new Function('return 2')()"] {
        let error = host.run(source, "page.js").unwrap_err();
        assert!(
            !error.fatal && error.message.contains("EvalError"),
            "{error}"
        );
    }
}

#[test]
fn hosts_live_side_by_side_and_outlive_each_other() {
    let (_, mut first) = open();
    first.run("globalThis.name = 'first'", "page.js").unwrap();
    let (_, mut second) = open();
    second.run("globalThis.name = 'second'", "page.js").unwrap();
    assert_eq!(eval(&mut first, "name"), json!("first"));
    // Dropped in creation order, the reverse of what V8 would want by itself.
    drop(first);
    assert_eq!(eval(&mut second, "name"), json!("second"));
    drop(second);
    let (_, mut third) = open();
    assert_eq!(eval(&mut third, "typeof name"), json!("undefined"));
}
