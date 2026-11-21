# Jazyk compilation log

## Scope and decisions

- Created the `compile-jazyk` worktree from `master` at `74a91f4d`. The main checkout is reserved for the prompt-revamp work.
- Kept `ds_main` and its root `docs/main.md`. Excluded the scratch TODO, benchmark cases and replays, and compiler prompt and skill payloads from normative input. The compiler consumes the payloads as implementation inputs.
- Mapped the repository's engine and tests, runtime worker, editor adapters, package and release code, public site, and workflows. The configuration preview matched 76 documents and 898 tracked source files. Jazyk Cloud lives in a separate repository.
- The document-set update regenerated the source-map entry in `AGENTS.md` and refreshed `.jazyk/.gitignore` for the current store layout.

## Graph progress

- Released `ds_main` for compilation through MCP. The initial released board showed 820 reconciliation goals and four source diagram goals.
- Committed batch `b1-1` at graph generation 2. It reconciled the introduction and preamble of `docs/main.md`, recorded the Jazyk entity and three requirements, and classified the REPL analogy as design rationale.
- Checkpointed `b2-1` at graph generation 3. The overview section added seven entities and 24 requirements. The two other goals stayed open. The board reported 873 open, 35 blocked, zero parked, and zero failed.

- Checkpointed `b3-1` at generation 4. Reconciled the compiler and benchmark summaries.
- Committed `b4-1` at generation 5. Recorded the architecture diagram's component links and the role of frontends and consumers. The parser treats Mermaid as a fenced code block within its parent section, so the parent carries the quoted relationships.

- Committed repository validation at generation 6. Compared the documented CI inputs, triggers, test modes, checks, and time limits with `.github/workflows/ci.yml`. The graph now holds 26 entities and 73 requirements. The board has 810 reconciliation goals remaining, with no failed or parked goals.
- Committed the first three benchmark sections at generation 7. The graph holds 26 entities and 94 requirements. Jazyk reported 915 open goals, 410 ready, 120 blocked, zero parked, and zero failed.
- Committed benchmark replay, case filtering, and project snippets at generation 8.
- Corrected benchmark result persistence against `bootstrap/src/benchmark/run.rs`, `bootstrap/src/benchmark/results.rs`, and `bootstrap/src/mcp/benchmark.rs`. Measured embedded runs write model-keyed results, filtered runs can update the local result, unmeasured runs preserve it, and the MCP report appends machine-wide history. Committed the result, scoring, and MCP benchmark sections to the graph at generation 10.
- Corrected the machine-wide history section to name measured unfiltered embedded runs and MCP agent reports as writers. Committed history, graded skills, and deterministic grading at generation 12.
- Compile sessions use the direct MCP goal loop. Binding and verification are pending.

## Compiler feedback

- Direct Codex lacked the registered Jazyk tools. The Feedback agent confirmed that `.mcp.json` does not register those tools in direct Codex. A local stdio connection works.
- The first root batch inlines instructions for opaque files before its prose extraction contract, even though all three sections are Markdown prose. The package identifies those sections and their bodies.
- Before release, four source diagram goals surfaced as ready while semantic extraction was gated. After release, the scheduler chose the root prose batch first. The Feedback agent reproduced the readiness bug and reported a patch in an isolated worktree. The compiling process still uses the previous binary.
- The clean worktree resolved `jazyk` to Homebrew, whose binary rejected `--all-tools`. The explicit launcher `~/bin/jazyk` exposed the expected MCP version.
- Sent the Feedback agent an example of the per-mutation overhead in a three-section benchmark batch and asked about a compact batch API.
- The changed-line gate required a single quote to span a line containing parts of two sentences. An expanded quote passed. Sent the case to the Feedback agent.
