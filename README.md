# wega-js

V8 for the Wega browser, through pinned copies of the Deno runtime crates. One of the module repositories joined by [wega](https://github.com/wulfnb/wega).

| Crate | Path | Purpose |
|---|---|---|
| `wega-adapter-v8` | `adapters/v8` | Wega's V8/Deno script runtime adapter: script host, ops, extensions, module loader, snapshot generation |

Depends on: [wega-foundation](https://github.com/wulfnb/wega-foundation).

## Develop

    cargo test --workspace --all-features -- --test-threads=1
    cargo clippy --workspace --all-targets --all-features -- -D warnings

To build the browser against a local checkout of this repository, use
`scripts/local-modules.py` in `wega`.

## Release

1. Merge to `main` and wait for CI. Tag only a commit whose "Wega with this change" job passed:
   it builds the browser with this repository's commit and runs the engine suite on Linux.
2. Tag the commit: `git tag vX.Y.Z && git push origin vX.Y.Z`. Never move a published tag.
3. Update the repositories that depend on it, in order, then `wega` with `scripts/bump-module.py`.

Every repository in one build must use the same tag of this one; two tags give two
incompatible copies of each type.
