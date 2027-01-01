//! The native operations a page can reach: arguments are checked before the host is called,
//! and the network asks the host first and obeys it. What the host decides (CSP, CORS rules)
//! is tested in the browser.
mod support;
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::Duration,
};
use support::*;
use wega_adapter_v8::ScriptHost;

/// The name of the error `source` throws, or null.
fn thrown(host: &mut Host, source: &str) -> Value {
    eval(
        host,
        &format!("(() => {{ try {{ {source}; return null; }} catch (e) {{ return e.name; }} }})()"),
    )
}

#[test]
fn operations_reach_the_host_with_their_arguments() {
    let (document, mut host) = open();
    host.run(
        &format!(
            "ops.op_dom_read('query', 'a', 'b', 'c'); ops.op_dom_set_text('1', 'text');\
             ops.op_dom_set_attr('1', 'id', 'x'); ops.op_dom_set_attr_ns('1', 'ns', 'id', 'x');\
             ops.op_dom_hook('{HOOK}', ['1', '2']);"
        ),
        "page.js",
    )
    .unwrap();
    for (operation, arguments) in [
        ("query", json!(["a", "b", "c"])),
        ("setText", json!(["1", "text"])),
        ("setAttr", json!(["1", "id", "x"])),
        ("setAttrNS", json!(["1", "ns", "id", "x"])),
        ("bindingCheck", json!([HOOK, ["1", "2"]])),
    ] {
        assert_eq!(
            json!(document.calls_of(operation)),
            json!([arguments]),
            "{operation}"
        );
    }
    assert_eq!(
        eval(&mut host, "ops.op_wega_document_origin()"),
        json!(ORIGIN)
    );
}

#[test]
fn a_refusal_by_the_host_is_an_exception_in_the_page() {
    let (document, mut host) = open();
    for operation in ["query", "setText", "setAttr", "setAttrNS", "bindingCheck"] {
        document.refused_calls.borrow_mut().insert(operation.into());
    }
    for source in [
        "ops.op_dom_read('query', '', '', '')".to_string(),
        "ops.op_dom_set_text('1', '')".into(),
        "ops.op_dom_set_attr('1', '', '')".into(),
        "ops.op_dom_set_attr_ns('1', '', '', '')".into(),
        format!("ops.op_dom_hook('{HOOK}', [])"),
    ] {
        assert_eq!(thrown(&mut host, &source), json!("Error"), "{source}");
    }
}

#[test]
fn string_arguments_are_converted_as_javascript_does() {
    let (document, mut host) = open();
    for (argument, text) in [
        ("", "undefined"),
        ("null, null", "null"),
        ("1, 1n", "1"),
        ("{}, {}", "[object Object]"),
        ("['a'], ['a']", "a"),
    ] {
        document.calls.borrow_mut().clear();
        let source = format!("ops.op_dom_set_text({argument})");
        assert_eq!(thrown(&mut host, &source), json!(null), "{source}");
        assert_eq!(
            json!(document.calls_of("setText")),
            json!([[text, text]]),
            "{source}"
        );
    }
    eval(
        &mut host,
        "ops.op_wega_connect_check() + ops.op_wega_connect_check(7)",
    );
    assert_eq!(*document.checked.borrow(), ["undefined", "7"]);
}

#[test]
fn arguments_that_cannot_be_converted_never_reach_the_host() {
    let (document, mut host) = open();
    document.calls.borrow_mut().clear();
    for operation in [
        "op_dom_read",
        "op_dom_set_text",
        "op_dom_set_attr",
        "op_dom_set_attr_ns",
        "op_wega_ws_headers",
        "op_wega_referrer",
        "op_wega_connect_check",
        "op_wega_cookie_header",
        "op_wega_cookie_response",
    ] {
        for (wrong, name) in [
            ("Symbol()", "TypeError"),
            ("Object.create(null)", "TypeError"),
            (
                "{ toString() { throw new RangeError('mine') } }",
                "RangeError",
            ),
        ] {
            let source = format!("ops.{operation}({wrong}, '', '', '')");
            assert_eq!(thrown(&mut host, &source), json!(name), "{source}");
        }
    }
    for arguments in [
        "".to_string(),
        format!("'{HOOK}'"),
        format!("'{HOOK}', 'not a list'"),
        format!("'{HOOK}', [1]"),
        format!("'{HOOK}', {{}}"),
        format!("'{HOOK}', Array(1025).fill('1')"),
        "'Node.unknown', []".into(),
    ] {
        let source = format!("ops.op_dom_hook({arguments})");
        assert_eq!(thrown(&mut host, &source), json!("TypeError"), "{source}");
    }
    assert!(
        document.calls.borrow().is_empty(),
        "{:?}",
        document.calls.borrow()
    );
    assert!(document.checked.borrow().is_empty());
    assert!(document.sockets.borrow().is_empty());
    assert!(document.stored_cookies.borrow().is_empty());
}

#[test]
fn a_malformed_native_fetch_never_reaches_the_host() {
    let (document, mut host) = open();
    for arguments in [
        "",
        "null, new Uint8Array()",
        "{}, new Uint8Array()",
        "{ url: 1 }, new Uint8Array()",
        "{ url: 'https://a.test/' }, 'not bytes'",
    ] {
        let settled = settle(&mut host, &format!("ops.op_wega_fetch({arguments})"));
        assert_eq!(settled[0], "error", "{arguments}");
    }
    assert!(document.requests.borrow().is_empty());
}

#[test]
fn very_long_strings_arrive_whole() {
    let (document, mut host) = open();
    host.run(
        "globalThis.ascii = 'a'.repeat(1 << 22); globalThis.wide = 'é😀'.repeat(1 << 20);\
         ops.op_dom_set_text(ascii, wide); ops.op_dom_read('query', wide, ascii, '');\
         ops.op_wega_connect_check(ascii);",
        "page.js",
    )
    .unwrap();
    let length = |value: &Value| value.as_str().unwrap().len();
    let text = &document.calls_of("setText")[0];
    assert_eq!((length(&text[0]), length(&text[1])), (1 << 22, 6 << 20));
    let read = &document.calls_of("query")[0];
    assert_eq!((length(&read[0]), length(&read[1])), (6 << 20, 1 << 22));
    assert!(read[0].as_str().unwrap().ends_with("é😀"));
    assert_eq!(document.checked.borrow()[0].len(), 1 << 22);
    // Unpaired surrogates have no UTF-8 form; they must not become invalid text.
    host.run("ops.op_dom_set_text('\\ud800', 'x')", "page.js")
        .unwrap();
    assert_eq!(document.calls_of("setText")[1][0], "\u{FFFD}");
}

#[test]
fn fetch_asks_the_host_and_returns_its_answer() {
    let (document, mut host) = open();
    document.respond(
        "https://page.test/data",
        200,
        &[("x-kind", "test")],
        "hello",
    );
    let settled = settle(
        &mut host,
        "fetch('/data').then(async (r) => [r.status, r.headers.get('x-kind'), await r.text()])",
    );
    assert_eq!(settled, json!(["ok", [200, "test", "hello"]]));
    assert_eq!(*document.checked.borrow(), ["https://page.test/data"]);
    assert_eq!(document.fetched(), ["https://page.test/data"]);
}

#[test]
fn a_refused_fetch_sends_nothing() {
    let (document, mut host) = open();
    document.respond("https://page.test/data", 200, &[], "secret");
    document
        .refused
        .borrow_mut()
        .insert("https://page.test/data".into());
    for options in ["{}", "{ method: 'POST', body: 'x' }", "{ mode: 'no-cors' }"] {
        let settled = settle(&mut host, &format!("fetch('/data', {options})"));
        assert_eq!(settled[0], "error", "{options}: {settled}");
    }
    assert_eq!(document.checked.borrow().len(), 3);
    assert!(
        document.requests.borrow().is_empty(),
        "{:?}",
        document.fetched()
    );
}

#[test]
fn every_redirect_is_checked_again() {
    let (document, mut host) = open();
    let (start, middle, end) = (
        "https://page.test/start",
        "https://page.test/middle",
        "https://page.test/end",
    );
    document.respond(start, 302, &[("location", "/middle")], "");
    document.respond(middle, 307, &[("location", end)], "");
    document.respond(end, 200, &[], "arrived");
    let text = "fetch('/start').then(async (r) => [r.redirected, r.url, await r.text()])";
    assert_eq!(
        settle(&mut host, text),
        json!(["ok", [true, end, "arrived"]])
    );
    assert_eq!(*document.checked.borrow(), [start, middle, end]);
    // The host never follows a redirect by itself, which would skip the check.
    assert!(
        document
            .requests
            .borrow()
            .iter()
            .all(|r| r.redirect == "manual")
    );

    document.checked.borrow_mut().clear();
    document.requests.borrow_mut().clear();
    document.refused.borrow_mut().insert(end.into());
    assert_eq!(settle(&mut host, text)[0], "error");
    assert_eq!(*document.checked.borrow(), [start, middle, end]);
    assert_eq!(
        document.fetched(),
        [start, middle],
        "the refused hop was requested"
    );
}

#[test]
fn a_page_cannot_choose_cookie_or_origin_of_a_fetch() {
    let (document, mut host) = open();
    document.respond("https://page.test/data", 200, &[], "");
    document.respond(
        "https://other.test/",
        200,
        &[("access-control-allow-origin", "*")],
        "",
    );
    let forged = "{ Cookie: 'session=forged', cookie2: 'x', ORIGIN: 'https://evil.test',\
                   Referer: 'https://evil.test/', Accept: 'text/plain' }";
    let same =
        format!("fetch('/data', {{ method: 'POST', body: 'x', headers: {forged} }}).then(() => 1)");
    assert_eq!(settle(&mut host, &same), json!(["ok", 1]));
    let cross = format!("fetch('https://other.test/', {{ headers: {forged} }}).then(() => 1)");
    assert_eq!(settle(&mut host, &cross), json!(["ok", 1]));
    let requests = document.requests.borrow();
    assert_eq!(requests.len(), 2);
    assert_eq!(header(&requests[0], "cookie"), [HOST_COOKIE]);
    // Another origin gets no cookie unless the page asks for credentials.
    assert!(header(&requests[1], "cookie").is_empty());
    for request in requests.iter() {
        assert_eq!(header(request, "origin"), [ORIGIN]);
        assert!(header(request, "cookie2").is_empty());
        assert!(header(request, "referer").is_empty());
        assert_eq!(
            header(request, "accept"),
            ["text/plain"],
            "an allowed header is kept"
        );
    }
}

#[test]
fn response_cookies_go_to_the_host_and_not_to_the_page() {
    let (document, mut host) = open();
    document.respond(
        "https://page.test/data",
        200,
        &[("Set-Cookie", "a=b"), ("x-kind", "test")],
        "",
    );
    let names = "fetch('/data').then((r) => [...r.headers.keys()])";
    assert_eq!(settle(&mut host, names), json!(["ok", ["x-kind"]]));
    assert_eq!(
        *document.stored_cookies.borrow(),
        [(
            "https://page.test/data".to_string(),
            true,
            "a=b".to_string()
        )]
    );
}

#[test]
fn a_refused_websocket_never_connects() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let (document, mut host) = open();
    document.refused.borrow_mut().insert(url.clone());
    let open = format!("new WebSocket('{url}')");
    assert_eq!(thrown(&mut host, &open), json!("SecurityError"));
    assert_eq!(*document.checked.borrow(), [url.as_str()]);

    // The browsing policy is a second, independent gate.
    document.refused.borrow_mut().clear();
    document.policy.write().unwrap().offline = true;
    assert_ne!(thrown(&mut host, &open), json!(null));
    for _ in 0..20 {
        host.tick().unwrap();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(listener.accept().is_err(), "a refused socket connected");
    assert!(document.sockets.borrow().is_empty());
}

#[test]
fn a_page_cannot_choose_cookie_or_origin_of_a_websocket() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let mut request = Vec::new();
        let mut buffer = [0; 1024];
        while !request.windows(4).any(|end| end == b"\r\n\r\n") {
            let count = stream.read(&mut buffer).unwrap();
            assert_ne!(count, 0, "the handshake ended early");
            request.extend_from_slice(&buffer[..count]);
        }
        let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n");
        String::from_utf8(request).unwrap()
    });
    let (document, mut host) = open();
    host.run(
        &format!(
            "const socket = new WebSocket('{url}', {{ headers: {{ Cookie: 'session=forged',\
             Origin: 'https://evil.test', 'X-Kept': 'yes' }} }});\
             socket.onclose = () => {{ globalThis.closed = true; }}; socket.onerror = () => {{}};"
        ),
        "page.js",
    )
    .unwrap();
    wait_for(&mut host, "globalThis.closed");
    let handshake = server.join().unwrap().to_ascii_lowercase();
    let values = |name: &str| -> Vec<String> {
        handshake
            .lines()
            .filter_map(|line| line.split_once(": "))
            .filter(|(key, _)| *key == name)
            .map(|(_, value)| value.to_owned())
            .collect()
    };
    assert_eq!(values("cookie"), [HOST_COOKIE]);
    assert_eq!(values("origin"), [ORIGIN]);
    assert_eq!(values("x-kept"), ["yes"]);
    assert_eq!(*document.checked.borrow(), [url.as_str()]);
    assert_eq!(*document.sockets.borrow(), [url.as_str()]);
}
