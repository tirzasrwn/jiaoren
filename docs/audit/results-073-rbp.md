# Audit 0.7.3 — Rust best-practices (64 findings, all fixed)

Second audit pass on master `7e03751`, judged against the `rust-best-practices`
skill (chapters 1–9, Apollo handbook). Three parallel workers per module,
read-only audit, then one fix round in the same sessions, one independent
review, one follow-up round.

| Report | Scope |
|---|---|
| `results-073-rbp-parse.md` | `doc.rs`, `justify.rs`, `search.rs` — 20 findings |
| `results-073-rbp-infra.md` | `store`, `prefs`, `download`, `fonts`, `theme`, `main`, `tests/cli.rs`, `Cargo.toml`, `AGENTS.md` — 16 findings |
| `results-073-rbp-app.md` | `src/app/**`, `mermaid.rs` — 28 findings |
| `results-073-rbp-review.md` | independent review of the merged set: 1 Critical (gate), 1 Important (test-env race), 10 Minor |

## Outcome

| Metric | Before | After |
|---|---:|---:|
| Tests (bin + cli) | 600 + 5 | **660 + 11** |
| Ignored (environment) | 6 | **4** (two font tests are now hermetic) |
| Gate | `clippy --all-targets -- -D warnings` | `clippy --all-targets --locked -- -D warnings` |
| Lints denied | `all`, `perf` | `+ redundant_clone`, `needless_collect` |
| Test-env locks | 5 per-module (racing) | **1 process-wide** (`crate::testenv::ENV_LOCK`) |

Every finding is closed: 64/64 in the fix round, plus the review's Critical,
Important and all ten Minor items. Nothing on the workers' "deliberate, leave
alone" list was changed.

## What changed, by chapter

- **ch1/ch3 (ownership, allocations)** — `prepare()` 452 → ~70 lines with named
  `take_*` takers; placeholder and id helpers deduplicated; paint path borrows
  fragment text (`PlanFragment<'a>`, `Cow`), caches char counts, measures by
  byte slice; no per-frame `to_ascii_lowercase()`; per-frame `String` keys in
  diagram/image/table/TOC replaced by borrowed or nested lookups.
- **ch3/ch9 (UI thread work)** — `Renderer::cached` validates the cache root
  once (`OnceLock`); pending SVGs are stat'ed not re-read; image mtime key gets
  a 500 ms TTL; eviction is event-driven; both worker pools use
  `thread::Builder` and cannot wedge on a spawn refusal; timed-out Chromium
  pipes drain with one deadline and keep partial output.
- **ch4 (errors)** — `StoreError` keeps the `io` cause and reports the first
  failure once; download deletions only claim success when the unlink worked.
- **ch5 (tests)** — real 32 MiB boundary test, one behaviour per test, honest
  mkfifo/setsid skips, six new CLI cases (`--clean-cache`, `--all`, no args,
  directory, `--keys` sync, `-`), three font tests de-ignored with synthetic
  faces, public `store` API covered through `XDG_DATA_HOME`, cap and
  stale-result tests for both pools, download-gate wiring tested.
- **ch2 (lints)** — `--locked` in the documented gate; `redundant_clone` and
  `needless_collect` denied crate-wide (six real clones found); curated
  pedantic lints fixed; `#[expect]` with a reason everywhere.
- **ch7 (type state)** — diagram first-run gate is now
  `enum Gate { Preparing, Failed(String), Ready }`; "ready with a failure" is
  unrepresentable.
- **ch8 (docs)** — misplaced `///` blocks reattached, stale comments corrected
  (download lock, code wrap, cache drain), field docs added, audit-suite wording
  fixed.

## User-visible fix

- A `<` in prose no longer hides a later autolink
  (`values < 10 … https://x.test > here` now linkifies the URL).

## Gate after merge (`9e78b24`)

```
cargo fmt --check                            rc 0
cargo clippy --all-targets --locked -- -D warnings   no issues
cargo test                                   660 passed, 0 failed, 4 ignored
tests/cli.rs                                  11 passed
```

The suite was run three times in a row after the shared env lock landed: green
every time. The 4 ignored tests need `/usr/share/fonts` fallback faces or a real
headless Chromium.

## Deliberately unchanged

`String`/`bool` errors outside `store`, one SQLite connection per call,
`Arc<Renderer>` + detached threads, `MERMAID_DOWNLOAD_LOCK`, type state for
popups, `parse_inline_at`'s length, per-word galley layout, `search.rs`'s `Vec`
return, `rustfmt.toml` without nightly-only options — each justified in the
per-module reports.
