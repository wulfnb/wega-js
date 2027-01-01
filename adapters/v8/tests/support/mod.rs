//! A script host without the browser: a fake document environment that records what the
//! adapter asks for, serves modules and responses from memory, and refuses on request.
#![allow(dead_code)]
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::PathBuf,
    pin::Pin,
    rc::Rc,
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use url::Url;
use wega_adapter_v8::{
    BoxFuture, HostConfig, NativeHost, RuntimeLimits, ScriptEnvironment, ScriptError, ScriptHost,
    ScriptNetwork, SnapshotScript, V8Host, build_startup_snapshot,
};
use wega_network::{Policy, Request, Response};

pub const PAGE: &str = "https://page.test/dir/index.html";
pub const ORIGIN: &str = "https://page.test";
pub const HOST_COOKIE: &str = "session=from-host";
/// The one DOM hook name the fake environment knows.
pub const HOOK: &str = "Node.test";

/// Modules by URL, and every module request the adapter made.
#[derive(Default)]
pub struct FakeNetwork {
    pub modules: Mutex<HashMap<String, Vec<u8>>>,
    pub requested: Mutex<Vec<(String, usize)>>,
}
impl FakeNetwork {
    pub fn requested_urls(&self) -> Vec<String> {
        let requested = self.requested.lock().unwrap();
        requested.iter().map(|(url, _)| url.clone()).collect()
    }
}
impl ScriptNetwork for FakeNetwork {
    fn remote(&self) -> Option<wega_network::Remote> {
        None
    }
    fn storage_dir(&self) -> Option<PathBuf> {
        None
    }
    fn queue(&self, _task: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        Err("No network in these tests".into())
    }
    fn fetch_module(
        &self,
        _document: &Url,
        url: Url,
        limit: usize,
        _local: Option<PathBuf>,
    ) -> BoxFuture<Result<(Url, Vec<u8>), String>> {
        self.requested
            .lock()
            .unwrap()
            .push((url.to_string(), limit));
        let body = self.modules.lock().unwrap().get(url.as_str()).cloned();
        Box::pin(async move {
            let body = body.ok_or_else(|| format!("404 {url}"))?;
            if body.len() > limit {
                return Err("Resource exceeds the size limit".into());
            }
            Ok((url, body))
        })
    }
}

pub struct FakeDocument {
    pub url: Url,
    pub network: Arc<FakeNetwork>,
    pub policy: Arc<RwLock<Policy>>,
    pub wakes: Arc<AtomicUsize>,
    /// Every `NativeHost::call`, as received.
    pub calls: RefCell<Vec<Vec<Value>>>,
    /// Operation names that `call` refuses.
    pub refused_calls: RefCell<HashSet<String>>,
    pub errors: RefCell<Vec<String>>,
    pub rejections: RefCell<Vec<String>>,
    pub slow: RefCell<Vec<String>>,
    /// Addresses `connect_check` was asked about, and the ones it refuses.
    pub checked: RefCell<Vec<String>>,
    pub refused: RefCell<HashSet<String>>,
    /// Answers for `fetch` by URL, and the requests that reached the host.
    pub responses: RefCell<HashMap<String, Response>>,
    pub requests: RefCell<Vec<Request>>,
    pub stored_cookies: RefCell<Vec<(String, bool, String)>>,
    /// Addresses `ws_headers` was asked about.
    pub sockets: RefCell<Vec<String>>,
}
impl FakeDocument {
    pub fn new(url: &str) -> Rc<Self> {
        Rc::new(Self {
            url: Url::parse(url).unwrap(),
            network: Default::default(),
            policy: Default::default(),
            wakes: Default::default(),
            calls: Default::default(),
            refused_calls: Default::default(),
            errors: Default::default(),
            rejections: Default::default(),
            slow: Default::default(),
            checked: Default::default(),
            refused: Default::default(),
            responses: Default::default(),
            requests: Default::default(),
            stored_cookies: Default::default(),
            sockets: Default::default(),
        })
    }
    pub fn module(&self, url: &str, source: &str) {
        let mut modules = self.network.modules.lock().unwrap();
        modules.insert(url.into(), source.as_bytes().to_vec());
    }
    pub fn respond(&self, url: &str, status: u16, headers: &[(&str, &str)], body: &str) {
        self.responses.borrow_mut().insert(
            url.into(),
            Response {
                url: url.into(),
                status,
                headers: headers
                    .iter()
                    .map(|(name, value)| (name.to_string(), value.to_string()))
                    .collect(),
                redirected: false,
                body: body.as_bytes().to_vec(),
            },
        );
    }
    /// The calls of one operation, without its name.
    pub fn calls_of(&self, operation: &str) -> Vec<Vec<Value>> {
        self.calls
            .borrow()
            .iter()
            .filter(|args| args[0] == operation)
            .map(|args| args[1..].to_vec())
            .collect()
    }
    /// The URLs that reached the host's `fetch`.
    pub fn fetched(&self) -> Vec<String> {
        self.requests
            .borrow()
            .iter()
            .map(|r| r.url.clone())
            .collect()
    }
}
/// All values of one header in a request.
pub fn header(request: &Request, name: &str) -> Vec<String> {
    request
        .headers
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.clone())
        .collect()
}

impl NativeHost for FakeDocument {
    fn is_generated_hook(&self, name: &str) -> bool {
        name == HOOK
    }
    fn fetch(&self, request: Request) -> Pin<Box<dyn Future<Output = Result<Response, String>>>> {
        let answer = self.responses.borrow().get(&request.url).cloned();
        self.requests.borrow_mut().push(request);
        Box::pin(async move { answer.ok_or_else(|| "No such host".to_string()) })
    }
    fn call(&self, args: &[Value]) -> Result<Value, String> {
        let text = || args[1].as_str().unwrap_or_default().to_owned();
        let operation = args[0].as_str().unwrap_or_default();
        self.calls.borrow_mut().push(args.to_vec());
        if self.refused_calls.borrow().contains(operation) {
            return Err(format!("{operation} refused"));
        }
        match operation {
            "url" => return Ok(json!(self.url.as_str())),
            "limits" => return Ok(json!({ "resourceBytes": 1024 })),
            "error" => self.errors.borrow_mut().push(text()),
            "rejection" => self.rejections.borrow_mut().push(text()),
            _ => {}
        }
        Ok(Value::Null)
    }
    fn cookie_header(&self, _address: &str, _include: bool) -> String {
        HOST_COOKIE.into()
    }
    fn cookie_response(&self, address: &str, include: bool, value: &str) {
        self.stored_cookies
            .borrow_mut()
            .push((address.into(), include, value.into()));
    }
    fn document_origin(&self) -> String {
        self.url.origin().ascii_serialization()
    }
    fn ws_headers(&self, address: &str) -> Vec<(String, String)> {
        self.sockets.borrow_mut().push(address.into());
        vec![
            ("Origin".into(), self.document_origin()),
            ("Cookie".into(), HOST_COOKIE.into()),
        ]
    }
    fn referrer(&self, _address: &str) -> String {
        String::new()
    }
    fn connect_check(&self, address: &str) -> String {
        self.checked.borrow_mut().push(address.into());
        if self.refused.borrow().contains(address) {
            "Refused by the host".into()
        } else {
            String::new()
        }
    }
}
impl ScriptEnvironment for FakeDocument {
    type Requests = ();
    fn begin_task(&self) {}
    fn document_url(&self) -> Url {
        self.url.clone()
    }
    fn network(&self) -> Arc<dyn ScriptNetwork> {
        self.network.clone()
    }
    fn network_policy(&self) -> Arc<RwLock<Policy>> {
        self.policy.clone()
    }
    fn wake(&self) -> Arc<dyn Fn() + Send + Sync> {
        let wakes = self.wakes.clone();
        Arc::new(move || {
            wakes.fetch_add(1, Ordering::Relaxed);
        })
    }
    fn budget(&self) -> (usize, usize) {
        (0, 0)
    }
    fn sync_nodes(&self, _count: usize) {}
    fn history(&self) -> (usize, usize) {
        (0, 1)
    }
    fn take_errors(&self) -> Vec<String> {
        std::mem::take(&mut *self.errors.borrow_mut())
    }
    fn note_slow_script(&self, message: String) {
        self.slow.borrow_mut().push(message);
    }
    fn take_requests(&self) {}
}

pub type Host = V8Host<FakeDocument>;
pub const BOOTSTRAP: &str = "__wega_bootstrap_test(); delete globalThis.__wega_bootstrap_test;";

fn build_snapshot() -> &'static [u8] {
    Box::leak(
        build_startup_snapshot(&[SnapshotScript {
            key: "test",
            file: "test.js",
            source: include_str!("bootstrap.js"),
        }])
        .into_boxed_slice(),
    )
}
/// One snapshot for all tests of a process: V8 cannot build one beside living isolates.
pub fn snapshot() -> &'static [u8] {
    static SNAPSHOT: OnceLock<&'static [u8]> = OnceLock::new();
    SNAPSHOT.get_or_init(build_snapshot)
}
pub fn limits() -> RuntimeLimits {
    RuntimeLimits {
        js_heap_bytes: 64 * 1024 * 1024,
        script_time: Duration::from_secs(20),
        slow_script: Duration::from_secs(20),
        resource_bytes: 1024,
    }
}
pub fn host_with(document: &Rc<FakeDocument>, limits: RuntimeLimits) -> Host {
    V8Host::new(
        document.clone(),
        &HostConfig {
            limits,
            snapshot: snapshot(),
            bootstrap: BOOTSTRAP,
        },
    )
    .unwrap()
}
pub fn open() -> (Rc<FakeDocument>, Host) {
    let document = FakeDocument::new(PAGE);
    let host = host_with(&document, limits());
    (document, host)
}
/// The JSON value of an expression.
pub fn eval(host: &mut Host, source: &str) -> Value {
    serde_json::from_str(&host.evaluate_json(source).unwrap()).unwrap()
}
/// Drive the event loop until `source` is truthy, returning its value.
pub fn wait_for(host: &mut Host, source: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        host.tick().unwrap();
        if !host.modules_pending() {
            let value = eval(host, source);
            if !matches!(value, Value::Null | Value::Bool(false)) {
                return value;
            }
        }
        assert!(Instant::now() < deadline, "{source} never became true");
        std::thread::sleep(Duration::from_millis(1));
    }
}
/// Await a promise expression: `["ok", value]` or `["error", text]`.
pub fn settle(host: &mut Host, promise: &str) -> Value {
    host.run(
        &format!(
            "globalThis.settled = null; (async () => ({promise}))().then(\
             (value) => {{ settled = ['ok', value ?? null]; }},\
             (error) => {{ settled = ['error', String(error)]; }});"
        ),
        "test:settle",
    )
    .unwrap();
    wait_for(host, "settled")
}
/// Run a module and drive it until it finished or failed.
pub fn run_module(host: &mut Host, source: &str) -> Result<(), ScriptError> {
    host.run_module(source, "https://page.test/dir/main.js")?;
    let deadline = Instant::now() + Duration::from_secs(20);
    while host.modules_pending() {
        host.tick()?;
        assert!(Instant::now() < deadline, "the module never finished");
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}
