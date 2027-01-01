//! Module graphs loaded from a fake network.
mod support;
use serde_json::json;
use support::*;
use wega_adapter_v8::ScriptHost;

#[test]
fn named_default_and_namespace_imports_work() {
    let (document, mut host) = open();
    document.module(
        "https://page.test/dir/lib.js",
        "export const a = 1; export { a as b }; export default () => 'default';",
    );
    document.module(
        "https://page.test/shared/deep.js",
        "export const deep = 'deep';",
    );
    run_module(
        &mut host,
        "import call, { a, b } from './lib.js'; import * as all from '../shared/deep.js';\
         globalThis.seen = [call(), a, b, all.deep, import.meta.url];",
    )
    .unwrap();
    assert_eq!(
        eval(&mut host, "seen"),
        json!(["default", 1, 1, "deep", "https://page.test/dir/main.js"])
    );
}

#[test]
fn circular_imports_see_each_others_live_bindings() {
    let (document, mut host) = open();
    document.module(
        "https://page.test/dir/even.js",
        "import { odd } from './odd.js'; export const even = (n) => n === 0 || odd(n - 1);",
    );
    document.module(
        "https://page.test/dir/odd.js",
        "import { even } from './even.js'; export const odd = (n) => n !== 0 && even(n - 1);",
    );
    run_module(
        &mut host,
        "import { even } from './even.js'; globalThis.seen = [even(10), even(7)];",
    )
    .unwrap();
    assert_eq!(eval(&mut host, "seen"), json!([true, false]));
}

#[test]
fn dynamic_imports_resolve_against_the_importing_module() {
    let (document, mut host) = open();
    document.module(
        "https://page.test/lazy/a.js",
        "export const b = await import('./b.js');",
    );
    document.module("https://page.test/lazy/b.js", "export default 'from b';");
    run_module(
        &mut host,
        "import('../lazy/a.js').then((module) => { globalThis.seen = module.b.default; });",
    )
    .unwrap();
    assert_eq!(wait_for(&mut host, "globalThis.seen"), json!("from b"));
}

#[test]
fn a_module_is_fetched_and_run_once() {
    let (document, mut host) = open();
    document.module(
        "https://page.test/dir/once.js",
        "globalThis.runs = (globalThis.runs ?? 0) + 1;",
    );
    document.module("https://page.test/dir/other.js", "import './once.js';");
    run_module(
        &mut host,
        "import './once.js'; import './other.js'; await import('./once.js');",
    )
    .unwrap();
    assert_eq!(eval(&mut host, "runs"), json!(1));
    let mut requested = document.network.requested_urls();
    requested.sort();
    assert_eq!(
        requested,
        [
            "https://page.test/dir/once.js",
            "https://page.test/dir/other.js"
        ]
    );
}

#[test]
fn a_missing_module_is_an_error_and_the_page_goes_on() {
    let (document, mut host) = open();
    let error = run_module(&mut host, "import './missing.js'; globalThis.ran = true;").unwrap_err();
    assert!(!error.fatal, "{error}");
    assert!(error.message.contains("404"), "{error}");
    assert_eq!(eval(&mut host, "globalThis.ran ?? false"), json!(false));
    assert_eq!(
        document.network.requested_urls(),
        ["https://page.test/dir/missing.js"]
    );
    let settled = settle(&mut host, "import('https://page.test/gone.js')");
    assert_eq!(settled[0], "error");
    assert!(settled[1].as_str().unwrap().contains("404"), "{settled}");
}

#[test]
fn invalid_and_forbidden_module_urls_never_reach_the_network() {
    let (document, mut host) = open();
    for specifier in [
        "bare-name",
        "https://",
        "file:///etc/passwd",
        "data:text/javascript,1",
        "blob:https://page.test/1",
        "ext:core/mod.js",
        "node:fs",
    ] {
        let error = run_module(&mut host, &format!("import '{specifier}';")).unwrap_err();
        assert!(!error.fatal, "{specifier}: {error}");
        let settled = settle(&mut host, &format!("import('{specifier}')"));
        assert_eq!(settled[0], "error", "{specifier}");
    }
    assert!(document.network.requested_urls().is_empty());
    assert!(!host.run_module("1", "not a url").unwrap_err().fatal);
}

#[test]
fn errors_inside_a_module_are_reported() {
    let (document, mut host) = open();
    document.module("https://page.test/dir/broken.js", "export const = 1;");
    document.network.modules.lock().unwrap().insert(
        "https://page.test/dir/latin1.js".into(),
        vec![b'/', b'/', 0xE9],
    );
    for (source, text) in [
        ("import './broken.js';", "SyntaxError"),
        ("import './latin1.js';", "utf-8"),
    ] {
        let error = run_module(&mut host, source).unwrap_err();
        assert!(!error.fatal, "{error}");
        assert!(error.message.contains(text), "{error}");
    }
    // What the module's own code throws rejects its evaluation, and is reported as such.
    run_module(&mut host, "throw new Error('module body')").unwrap();
    assert!(document.rejections.borrow()[0].contains("module body"));
    assert_eq!(eval(&mut host, "1 + 1"), json!(2));
}

#[test]
fn scripts_wait_for_a_module_graph_that_is_still_loading() {
    let (document, mut host) = open();
    document.module(
        "https://page.test/dir/first.js",
        "globalThis.order = ['module'];",
    );
    host.run_module("import './first.js';", "https://page.test/dir/main.js")
        .unwrap();
    assert_eq!(
        host.run("order.push('script')", "page.js").unwrap(),
        "queued"
    );
    assert!(!host.evaluate_json("1").unwrap_err().fatal);
    wait_for(&mut host, "globalThis.order?.length === 2");
    assert_eq!(eval(&mut host, "order"), json!(["module", "script"]));
}
