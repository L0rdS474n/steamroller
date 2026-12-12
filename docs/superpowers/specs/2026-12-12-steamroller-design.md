# steamroller — design

*The Rust Error Steamroller. It compiles. It runs. Don't ask how.*

> A loving Rust Nightly homage to [fuckit.py](https://github.com/ajalt/fuckitpy),
> "the Python Error Steamroller" by AJ Alt (itself a homage to FuckIt.js).
> Where the original flattened Python's errors, `steamroller` flattens Rust's —
> both the ones at runtime and the ones the compiler is so smug about.

Status: **DESIGN — operator-approved 2026-12-12** (operator: "godkänt, kör
vidare"). Build proceeds slice by slice via the agent pipeline; see §10.
Date: 2026-12-12. Toolchain measured: nightly `rustc 1.102.0` (x86_64), `cc 14.2`.

---

## 1. Intent & the why

The operator wants a Rust Nightly port of fuckit.py: a deliberately absurd,
genuinely-working comedy crate that makes your program run "whether it has any
right to or not." It must do two things the original did, translated honestly
into Rust:

1. **Rescue the run from every (recoverable) problem** — swallow the errors that
   would stop execution and keep going.
2. **Fix what the compiler complains about, on the fly, without touching your
   source** — the Rust analogue of fuckit.py's import mode, which stripped
   offending lines until a module imported.

The *why* is joy. This is a humour/art project. The craft bar is still real:
the joke only lands if the thing actually works on real broken code. "It
compiles and the tests pass" is necessary but not the punchline — the punchline
is a genuinely broken crate that `cargo steamroller` bullies into running.

## 2. Goals

- **G1 — Runtime steamroller (library).** A `#[steamroller]` attribute, a
  `steamroller! { … }` block macro, and a `#[steamroller::main]` entry attribute
  that keep execution going past recoverable failures.
- **G2 — Build steamroller (`cargo steamroller`).** A cargo subcommand that
  makes a non-compiling crate compile — and optionally run — *by working on a
  copy, never the operator's real source*.
- **G3 — Ships as a crate.** Publishable to crates.io (name `steamroller`,
  confirmed free on the index 2026-12-12). `cargo add steamroller` works.
- **G4 — Public repo.** `github.com/L0rdS474n/steamroller`, public.
- **G5 — Bulletproof CONTRIBUTING.** The joke: a project that ignores every rule
  has iron contribution rules. Real CI, real gates, written funny.
- **G6 — Humour throughout, ADRs included.** ADRs are formally correct and
  genuinely load-bearing, but written in the spirit of the bit.
- **G7 — Credit upstream.** README states plainly that steamroller is inspired
  by fuckit.py, with a link, so credit flows to AJ Alt (and onward to FuckIt.js).

## 3. Non-goals

- **NG1** — Not a general error-handling library. `anyhow`/`thiserror` exist and
  are not sad about it.
- **NG2** — No wrapper/`RUSTC_WRAPPER` "transparent `cargo build` just works"
  mode in v1. (This was approach C. The operator explicitly chose to keep v1
  simple; C can be a later experiment layered on top of G2.)
- **NG3** — Not a `cargo fix` clone. `cargo fix` applies *correct* machine-
  applicable suggestions. steamroller will happily *delete the line* when no
  correct fix exists. Different, worse, funnier.

## 4. Anti-goals (how we'd know we failed, even if it "works")

- **AG1 — Anyone shipping this to production and meaning it.** Every surface
  (README, crate docs, the tool's own output) must make the gag unmistakable so
  nobody mistakes it for a serious tool. Failure = a straight-faced reputation.
- **AG2 — A fake that doesn't actually steamroll.** If `cargo steamroller` can't
  take a genuinely broken crate and produce a running binary, the project is a
  dud dressed as a joke. It must work on real input (§8).
- **AG3 — Dishonest magic.** Claiming to catch "ALL" problems when Rust
  physically cannot (aborts, SIGSEGV, OOM, stack overflow) would break the
  operator's own honesty rules. We state the limits, loudly and amusingly, and
  never dress a limitation up as a feature (§6, C4).

## 5. Approaches considered

- **A — Library only.** `#[steamroller]` + block + main attribute. Simple, pure
  library. *Rejected:* cannot satisfy G2 at all — by the time any Rust code
  runs, compilation already succeeded, so a library can never make
  non-compiling code compile.
- **B — Library + `cargo steamroller` build tool. ← CHOSEN.** The library
  delivers G1; a separate cargo subcommand delivers G2 by operating on a copy of
  the crate. Honestly split along the one line Rust actually draws (compile time
  vs run time). Satisfies both headline requirements.
- **C — B plus a `RUSTC_WRAPPER` mode** so plain `cargo build` is steamrolled
  transparently. *Deferred (NG2):* cooler, but harder to keep the
  "never touch your source" promise clean, and the operator asked to keep it
  simple. Revisit post-v1.

**Decision: B.** Operator-approved 2026-12-12 ("annars B", "inte för
komplicerat").

## 6. The design (decided)

### Component 1 — `steamroller` library (G1)

The faithful Rust translation of fuckit.py's "wrap every statement in
try/except." fuckit.py rewrote the AST so each statement sat in its own silencer;
we do the same with a proc-macro over the function/block body.

- **`#[steamroller]` on a fn / `steamroller! { … }` block:** a proc-macro
  (`syn`/`quote`) that rewrites the body so **each top-level statement runs in
  its own `std::panic::catch_unwind`**, and a panicking statement is skipped so
  the next one still runs — the genuine "skip the line that errored, keep going"
  semantics. Fallible *values* (`Result`/`Option`) encountered in tail position
  fall back via `unwrap_or_default()` where the type allows it.
- **`#[steamroller::main]`:** installs a quiet (optionally smug) panic hook, runs
  the user's `main` body under the same per-statement treatment, and returns
  cleanly no matter what unwinds.
- **Honest limits (C4, stated in docs):** `catch_unwind` catches *unwinding*
  panics only. It does **not** catch `panic = "abort"`, `SIGSEGV`, OOM, stack
  overflow, or `std::process::exit`. Per-statement catch needs the body to be
  reasonably `UnwindSafe`; the macro inserts `AssertUnwindSafe` and documents the
  footgun rather than hiding it. We say "every problem the Rust runtime will let
  us catch," never a bare "ALL," because the operator's rules forbid dressing an
  impossibility as a feature.

Why Nightly: the library leans on nightly `proc_macro` diagnostics for its
(comedic, well-formatted) warnings, and the project pins nightly so we may reach
for `#![feature(...)]` if a gag needs it. The toolchain is pinned via
`rust-toolchain.toml`. (Honest note: Component 2 does not strictly *need*
nightly; the operator asked for Nightly and the library benefits, so the whole
workspace is Nightly for consistency.)

### Component 2 — `cargo steamroller` build tool (G2)

The faithful translation of fuckit.py's import mode ("compile with more and more
lines removed until it succeeds"). Grounded in **measured** rustc behaviour
(2026-12-12 probe):

- rustc `--error-format=json` / cargo `--message-format=json` emit diagnostics
  with `level`, `code.code` (e.g. `E0308`), `message`, and `spans[]` carrying
  `is_primary`, `line_start`/`line_end`, `column_*`, and *sometimes*
  `suggested_replacement` + `suggestion_applicability`.
- **Measured reality:** in the probe, `E0308` (mismatched types) and `E0425`
  (unresolved name) produced **no** machine-applicable replacement. So we cannot
  rely on suggestions existing. Therefore:

**Algorithm (`cargo steamroller [run|build]`):**

1. Copy the crate (respecting the VCS/`target` ignore set) into a scratch dir
   under the system temp / `CARGO_TARGET_DIR`. **The operator's source is never
   written to.** Loudly print the scratch path.
2. Loop:
   a. Compile the copy with `--message-format=json`.
   b. If it builds → stop (success).
   c. Collect `level == "error"` diagnostics. For each, prefer a
      `MachineApplicable` `suggested_replacement` when present; otherwise mark
      the **primary** span's `line_start..=line_end` for deletion (replace with a
      blank line, so line numbers in later diagnostics stay stable — matching
      fuckit.py's blank-the-line trick).
   d. If this pass changed nothing (no suggestion applied, no line deletable —
      a **fixpoint**) → stop and report honestly: "steamroller gave up. Even it
      has standards. Last errors: …". No infinite loop, no fake success.
   e. Apply edits to the copy; go to (a).
3. On success, if `run` was asked, execute the produced binary from the copy.

A per-run **budget** (max iterations / max % of lines deleted, configurable)
keeps it from silently reducing a crate to `fn main(){}` and calling it a win —
if it hits the budget it says so (no silent caps, per the operator's rules).

### Delivery decisions

- **Name:** `steamroller` (crate, repo, binary `cargo-steamroller`).
- **License:** WTFPL, matching fuckit.py's own license, to keep the homage total.
  (crates.io accepts `WTFPL` as an SPDX expression. If the operator prefers a
  belt-and-suspenders `WTFPL OR MIT` for downstream comfort, that's a one-line
  change — flagged, not assumed.)
- **Repo:** public `github.com/L0rdS474n/steamroller`, created when code exists.
- **Build process:** every line of code is written through
  `/agent-pipeline:pipeline`, gate by gate (the dispatcher writes no code). Repo
  gets the pipeline documented via `init-agents`.
- **README:** leads with the gag, credits fuckit.py (and FuckIt.js) explicitly,
  shows all three library forms + the `cargo steamroller` demo, and carries the
  AG1 "this is a joke" banner.
- **CONTRIBUTING (G5):** deliberately, comically strict — signed commits, green
  CI, test-first, "steamroller ignores your errors; the maintainers will not
  ignore your failing CI." Real gates, funny prose.
- **ADRs (G6):** real decisions (B over A/C, WTFPL, Nightly pin, delete-the-line
  over fail), each written in-character but technically binding.

### Publishing gate (hard-to-reverse — operator confirms separately)

Creating the public GitHub repo: done as soon as code stands (reversible enough).
**Publishing to crates.io is effectively irreversible** (you can only *yank*, not
delete). The pipeline prepares a fully publishable crate and **stops to ask the
operator before `cargo publish`**. This is the one outward-facing, hard-to-
reverse action in the plan.

## 7. Constraints

- Rust **Nightly**, pinned via `rust-toolchain.toml`.
- No Claude footers in commits; commit + push at each delivered unit (operator's
  global rules). Repo privacy scan still runs via the pipeline's Step 7.
- All code via the agent pipeline; dispatcher never writes code.
- Honesty rules: measured claims only; limitations stated as limitations.

## 8. Real-world validation (definition of done for the gag)

Per the operator's "test against at least one real example" rule, steamroller is
not "done" on synthetic tests alone. Acceptance includes:

- **Library:** a sample program with a panicking statement and a failing
  `Result` runs to completion under `#[steamroller::main]`, producing the
  post-failure output — verified by captured stdout, not assertion alone.
- **Build tool:** a genuinely non-compiling fixture crate (chosen per §10 D4 so
  line-blanking can actually resolve it) is turned into a **running binary** by
  `cargo steamroller run`, with the real source file byte-identical before and
  after (sha256 shown). A separate give-up fixture asserts an honest, fast stop.

## 9. Left to the builder

- Exact proc-macro statement-rewrite strategy and how aggressively tail
  expressions get `unwrap_or_default()` vs. are left alone (the planner/
  test-engineer pin this via acceptance criteria).
- Scratch-copy mechanics (honour `.gitignore`? just skip `target/` + VCS dirs?)
  and where the scratch dir lives.
- Budget defaults (max iterations, max deletion ratio).
- Whether `cargo steamroller` shells out to `cargo` or drives `rustc` per crate
  (lib leans cargo for dependency resolution).
- The precise wording of the jokes (a serious responsibility).

## 10. Resolved after builder-check (2026-12-12)

An independent Rust engineer stress-tested this design before approval: 15 broken
programs run through the Component-2 loop, plus macro name-collision probes on the
pinned nightly (`rustc 1.102.0`). Four resolutions follow; all keep v1 simple.

**D1 — Three-crate workspace, one product.** The requirement (a library *and* a
`cargo steamroller` tool) needs at least two user-facing packages, and the
proc-macro form makes three the clean layout:

- `steamroller` — the facade lib users `cargo add`; re-exports the macros and
  holds the runtime helpers.
- `steamroller-macros` — the `proc-macro = true` crate. A proc-macro crate cannot
  expose ordinary `pub` items, so shared helpers live in the facade, not here.
- `cargo-steamroller` — the build tool (`cargo install cargo-steamroller`).

From the user's side it is still "add `steamroller`." The two extra names are
**permanent** on crates.io (a yank does not free a name), so they are claimed only
at the publish gate (§6), which the operator confirms regardless.

**D2 — Distinct macro names.** `#[steamroller]` (attribute on a fn),
`steamroll! { … }` (block/expression macro), `#[steamroller::main]`. An attribute
macro and a bang macro cannot share one name exported from one crate
(E0428 / E0252 / E0255 all reproduced on the pinned nightly). The single-name
alternative forces `#![feature(proc_macro_hygiene, stmt_expr_attributes)]` into
every consumer crate — unacceptable UX for a crate you sprinkle in for laughs.

**D3 — Build tool v1 = line-blanking with honest give-ups.** Component 2 blanks
the primary span's lines (preferring a `MachineApplicable` suggestion when rustc
offers one), per the binding "delete the line" ADR. Measured: of 15 broken
programs, 11 reached a compiling program; 4 stalled — a typo'd type in a fn
signature, unbalanced delimiters (an unclosed paren / missing brace), and a
non-exhaustive `match` (E0004). These four are **documented give-ups** (AG3: a
limitation stated as one), detected so the loop reports "steamroller gave up —
even it has standards" and stops, instead of peeling a crate down to `fn main(){}`
or hanging at a fixpoint. A syntax-aware tier (delete the enclosing item, repair
delimiters) is a *possible later slice*, explicitly out of v1 ("inte för
komplicerat").

**D4 — Fixtures: one success, one give-up per class.** §8's success fixture must
be one line-blanking can resolve to a running binary — a bad `Result`/`Option`
line, an unresolved-name line, or a type-mismatch line, each deletable without
orphaning a delimiter. The suite also carries give-up fixtures (one per D3 class)
asserting steamroller stops honestly and fast. The earlier 3-error `broken.rs`
probe is a diagnostic sample, not the acceptance fixture (its missing-semicolon
parse error is exactly a stall class).

**Build sequence (PR slices).** Each slice is its own pipeline run (own Gate 0,
own PR), kept small so the session stays pausable and `-c`-resumable:

1. Workspace skeleton — three crates building green-but-empty, nightly pinned,
   WTFPL `LICENSE`, README stub crediting fuckit.py, CI + CONTRIBUTING stubs.
2. Component 1 — the runtime library and its three macros, with stdout-captured
   real-run tests.
3. Component 2 — `cargo-steamroller`: copy-to-scratch, JSON-diagnostic loop,
   line-blanking, budget, give-ups; real broken-fixture-to-running-binary test.
4. Polish — full README (all three forms + a `cargo steamroller` demo), the
   humorous-but-binding ADRs, the bulletproof CONTRIBUTING, CI hardening.
5. Publish gate — operator confirms, then `cargo publish` of the three names.
