//! The startup snapshot carries the bootstrap and nothing a page did.
mod support;
use serde_json::json;
use support::*;
use wega_adapter_v8::{HostConfig, ScriptHost, V8Host};

#[test]
fn a_snapshot_builds_and_restores() {
    let snapshot = snapshot();
    assert!(!snapshot.is_empty());
    let config = HostConfig {
        limits: limits(),
        snapshot,
        bootstrap: BOOTSTRAP,
    };
    let mut host = V8Host::new(FakeDocument::new(PAGE), &config).unwrap();
    assert_eq!(
        eval(
            &mut host,
            "[new URL('b', 'https://a.test/c/').href, typeof fetch, typeof Deno]"
        ),
        json!(["https://a.test/c/b", "function", "undefined"])
    );
    assert_eq!(
        eval(&mut host, "typeof __wega_bootstrap_test"),
        json!("undefined")
    );
}

#[test]
fn hosts_from_one_snapshot_share_no_state() {
    let (_, mut first) = open();
    let (_, mut second) = open();
    first
        .run(
            "globalThis.secret = 1; Array.prototype.leak = 'leak';\
             Headers.prototype.get = () => 'replaced'; delete globalThis.URL;",
            "page.js",
        )
        .unwrap();
    let probe = "[typeof secret, typeof [].leak, new Headers({ a: 'b' }).get('a'), typeof URL]";
    let clean = json!(["undefined", "undefined", "b", "function"]);
    assert_eq!(eval(&mut second, probe), clean);
    drop(first);
    let (_, mut third) = open();
    assert_eq!(eval(&mut third, probe), clean);
}

#[test]
fn each_document_gets_its_own_url_and_secure_context() {
    for (url, secure) in [
        ("https://page.test/", true),
        ("http://page.test/", false),
        ("http://localhost/", true),
    ] {
        let mut host = host_with(&FakeDocument::new(url), limits());
        assert_eq!(eval(&mut host, "isSecureContext"), json!(secure), "{url}");
        assert_eq!(
            eval(&mut host, "new Request('x').url"),
            json!(format!("{url}x"))
        );
    }
}

#[test]
fn a_snapshot_restores_on_another_thread() {
    let snapshot = snapshot();
    std::thread::spawn(move || {
        let config = HostConfig {
            limits: limits(),
            snapshot,
            bootstrap: BOOTSTRAP,
        };
        let mut host = V8Host::new(FakeDocument::new(PAGE), &config).unwrap();
        assert_eq!(eval(&mut host, "6 * 7"), json!(42));
    })
    .join()
    .unwrap();
}
