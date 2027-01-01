# Vendored sources

Split from `wega/engines/vendor`. Paths starting with `engines/` refer to that repository before the split.

## Deno core (`deno/`)

`deno_core` 0.413.0, `deno_ops` 0.289.0, `serde_v8` 0.322.0 and `deno_v8` 0.5.0 are
the published crates.io sources, with documented patches listed in `sources.json`. Deno's MIT license is added as
`LICENSE.md` because the published crates do not include it. Cloudflare's acquisition
of Deno (October 2026) ends upstream runtime development in about a year, so Wega keeps
its own copy. The reasons and the update procedure are in
[docs/v8-engine-plan.md](../../docs/v8-engine-plan.md).

They are used through `[patch.crates-io]`, in the `engines/` workspace and `engines/v8-spike`.
The V8 engine CI workflow (`.github/workflows/v8-engine.yml`) compares every file with crates.io after applying the checked-in patches. When a file has to change, add `Modified by Wega
contributors, 2026` near its top, keep the original header, document the change
here, and update the workflow's comparison.

`deno/V8-PREBUILT-SHA256SUMS` pins the prebuilt V8 static libraries and generated
bindings (`v8` 150.4.0, `simdutf_release`, 5 targets) that the `v8` crate downloads.
The workflow checks that they are still published by `denoland/rusty_v8` and keeps a
verified copy in this repository's `deno-v8-mirror-150.4.0` pre-release. To build from
that copy, download the assets into `<dir>/v150.4.0/` and set `RUSTY_V8_MIRROR=<dir>`
(a plain path, not `file://`).

### Embed extension sources (26 October 2026)

`deno/patches/embed-extension-sources.patch` makes `include_js_files!` and
`include_lazy_loaded_js_files!` embed file bytes in the binary. Upstream 0.413
records absolute build-machine paths because it assumes a startup snapshot. P0 had no startup snapshot; those paths caused packaged Linux workers to
show "No such file or directory" on every page. No extension implementation or
permission behavior changes. CI applies the documented patches to a fresh crates.io
copy before comparing; any other source change still fails integrity validation.
P4 snapshots the trusted Wega factories. Residual lazy Deno sources still need embedding.

### Bound the V8 pool (P4)

`deno/patches/two-platform-workers.patch` caps Deno's existing custom platform at
2 workers (including the unavailable-parallelism fallback). It preserves Deno's
foreground queue, Tokio integration and CppGC support.

### Coordinated dependency upgrades (2 November 2026)

The three `deno/patches/*-dependency-upgrades.patch` files update the vendored
manifests without changing their pinned upstream archives. Core and serde_v8 use
num-bigint 0.5; core pairs bit-vec 0.10 with bit-set 0.11 and uses windows-sys
0.61. Deno's op macros use Syn 3, strum/strum_macros 0.28 and prettyplease 0.3.
The macro adapters preserve function modifiers, explicitly construct lifetime
generic parameters and match Syn 3's pointer mutability enum. Both the engine
and the standalone spike use these same patches and updated lockfiles.

### Hickory security update (12 November 2026)

`deno_net` 0.252.0 and `deno_fetch` 0.284.0 are pinned copies of their
published crates. Their `*-hickory-upgrade.patch` files move both consumers to
Hickory 0.26.3 together: resolver runtime and error APIs, nameserver connections,
and DNS record fields/variants. Permission checks still cover every configured
nameserver IP and port; DNS result types and TTLs retain their existing shape.
The prior Hickory advisory exceptions are removed. The engine lockfile also
replaces yanked `crypto-bigint` 0.7.8 with 0.7.11.

## Standalone content services and image budgets (1 November 2026)

`deno_webstorage` 0.255.0 and `deno_websocket` 0.265.0 are pinned published
sources with MIT license copies. Their `*-broker.patch` files add Rust-injected
storage/stream backends; upstream JavaScript WebIDL/proxy/framing code is unchanged.
Bound content workers use the host resource broker; unbound library embeddings
retain the original backend behavior. Integrity verification now covers 11 crates.

`deno/patches/deno_webstorage-sqlite-upgrade.patch` updates rusqlite to 0.41.1,
matching the browser service and error collector. Its bundled libsqlite3-sys
0.39 release fixes RUSTSEC-2026-0459. The engine no longer exempts that advisory.

`blitz/patches/content-image-budgets.patch` applies after `blitz-dom.patch` and
adds bounded bitmap/SVG decode, retained-image accounting, no external SVG file
resolver, and explicit broker font data with system discovery disabled. SVG charges
estimate native allocation; process supervision remains a backstop. The same
archive-and-patch verifier checks these changes.

## Component boundaries and clone ownership (2 November 2026)

`blitz/patches/document-id-scope.patch` prevents document ID lookup from returning
single indexed candidates from detached fragment or shadow trees. Scope-local
selectors continue through the native selector engine; bindings do not duplicate
tree traversal in JavaScript.

`blitz/patches/detached-style-elements.patch` (Round 9, 14 November 2026) stops the
mutator from creating a stylesheet for a `<style>` element that is not in the
document. Before it, setting the text of a never-inserted `<style>` (or appending
one to a detached element or a shadow root) applied its rules to the document. The
element is still processed when it is inserted.

`blitz/patches/own-scroll-bounding-rect.patch` (Round 10, 14 November 2026) stops
`get_client_bounding_rect` from subtracting an element's own scroll offset from its own
box: a scrolled container's `getBoundingClientRect()` moved by its `scrollLeft/Top`,
although scrolling moves the content, not the container.

`deno/patches/transactional-arraybuffer-transfer.patch` validates the complete
ArrayBuffer transfer list before storing backing references. A successful serialize
detaches sources after V8 has read typed-array views. Failure removes reserved
backing stores and leaves the sources attached. Wega creates a separate transfer
store per document; it is not a shared origin or cross-frame message service.
The Rust extension adapter maps transfer serialization TypeErrors to DataCloneError
at the pinned Deno structuredClone boundary. Runtime ownership regressions cover
failure, duplicates and successful typed-array transfer.

Deno event and structured-clone JavaScript sources remain from the pinned crate.
`engines/wega/src/extension_adapter.rs` applies checked, narrow native DOM hooks at
runtime/snapshot creation. The hook installer and native DOM call bridge are removed
from page globals after trusted bootstrap.

## Web Crypto on curve25519-dalek 5.1 (4 December 2026)

`deno_crypto` 0.274.0 is a pinned published source with an MIT license copy.
`deno/patches/deno_crypto-curve25519-dalek-5.patch` moves it from
`curve25519-dalek` 4.1.3 and `x25519-dalek` 2.0 to 5.1.0 and 3.0.0, which fix
RUSTSEC-2026-0620 (AVX-512 scalar multiplication); its Rust and JavaScript sources
are unchanged. `wega-engine`'s `webcrypto_x25519_matches_rfc_7748` checks X25519
against the RFC 7748 §6.1 vector. Integrity verification now covers 15 crates.
