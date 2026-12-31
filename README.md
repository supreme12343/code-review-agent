# 14-code-review-agent

Original, std-only, offline heuristic code reviewer. No crates, no network.

Checks: hardcoded-secret patterns (**always redacted** in output), TODO/FIXME, `unwrap`/`expect`, panic/unimplemented, `unsafe`, debug prints, long lines, clone-heavy lines, long functions (>50 lines), missing tests, large files. Findings are severity-ranked with a verdict.

## Run

```sh
cargo run                    # built-in sample diff
cargo run -- path/to/file.rs # review a real source/diff file
cargo test
```

Example output:

```
[CRITICAL] line 2  hardcoded-secret   possible hardcoded secret: let api_key = "sk-l***[redacted]
[MEDIUM  ] line 4  unwrap             unwrap/expect can panic; ...
Verdict: REQUEST CHANGES
```

Heuristic only — not a substitute for human review or a real linter.

## License

AGPL-3.0-only. See [../LICENSE](../LICENSE).

## UI

Agent Console (Raylight design, same for all 20 tools): `cargo run --bin ui -- 7878`, then open http://127.0.0.1:7878 — see [UI.md](UI.md).
