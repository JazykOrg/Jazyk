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
- Committed the build lifecycle and selected-build semantics at generation 13. Checkpointed compile and garbage-collection scheduling at generation 14.
- Checkpointed edit paths at generation 15. Compared convergence with `bootstrap/src/board/readiness.rs`, `bootstrap/src/reconcile/build_loop.rs`, and `bootstrap/src/cli/build.rs`. The build checks before computing the verdict, and its verdict follows mandatory work. `jazyk check` separately fails on open unsuppressed error diagnostics. Corrected the convergence specification and committed it to the graph at generation 17. Deterministic checks were reconciled at generation 18.
- Completed all sections in `docs/compiler/compilation.md` at generation 21. Corrected the same convergence wording in the compiler overview, which is the next reconciliation batch. The graph holds 29 entities and 325 requirements. The board includes 787 remaining section reconciliations and 594 pair judgments.
- Reconciled the compiler overview at generation 22. Corrected the renderer summary to describe changed-output rendering and the native PlantUML override. Corrected commit coordination to describe preservation of disjoint fields and overwrite reporting. Reconciled those sections at generation 25.
- Corrected lifecycle store admission to distinguish the immediately preceding version, newer read-only stores, and archived older stores. Checked the policy in `bootstrap/src/store/files.rs`.
- Completed the compiler overview document at generation 27. The graph holds 29 entities and 404 requirements. There are 775 remaining section reconciliations and 767 pair judgments, with zero failed or parked goals.
- Completed the containment levels and grouping document at generation 29. The graph holds 31 entities and 446 requirements.
- Completed the statements specification at generation 34. Corrected its stale source-section natural key wording to match normalized statement plus entity scope in `bootstrap/src/tools/requirements.rs`. Used source attachment for repeated obligations and confirmed persisted multi-source coverage. The graph holds 34 entities and 510 requirements. The board has 759 section reconciliations and 1,003 pair judgments remaining, with no failed or parked goals.
- Completed the context specification at generation 37. Verified that its repeated document-set requirements attached to existing IDs with the matching source excerpts. The graph holds 36 entities and 568 requirements. The next batch starts the diagram specification.
- Reconciled diagram prose at generation 39 and the three PlantUML reference sections at generation 41. Their concepts are grouped as reference output under the renderer. Corrected the state-view descriptions to require an authored view, consistent with the render tests. Updated the Graphviz dependency description against the lockfile and the resolved crate build script.
- Corrected test-case extraction to store concrete inputs and expected outcomes in criteria. The existing criterion coverage test confirmed that a quoted criterion can cover its own section. Re-anchored and updated the four existing graph requirements. The correction committed at generation 45.
- Completed the diagram specification at generation 48, including authored intent and the updated Graphviz dependency details. The state-machine document’s authored-view correction remains in its pending reconciliation scope. The graph holds 45 entities and 663 requirements. The board has 736 reconciliation and 1,394 pair judgment goals, with no failed or parked goals.
- Corrected the store overview to describe one graph per document set. Reconciled the store overview, storage layout and node files at generation 50. The graph holds 46 entities and 693 requirements. The board has 733 section reconciliation and 1,462 pair judgment goals.
- Updated the graph mutation catalog for requirement source operations, grouping, input classification, and diagram suppressions. Reconciled atomic writes, version policy, and mutation tools at generation 53. The graph holds 46 entities and 739 requirements, with 727 section reconciliations and 1,606 pair judgments remaining. No goals failed or parked.
- Reconciled changesets and conflicts at generation 54, derived data at 55, and validation gates at 57. Corrected the coverage and cardinality rules against the implementation. Corrected the distinction between derived findings and open change records persisted in `local/run.yaml`, then reconciled change records at generation 59.
- Completed the graph-store specification at generation 65. Corrected the sweep documentation to preserve requirements with remaining source locations, and reconciled the correction at generation 62. The registry thresholds were checked against `bootstrap/src/limits.rs`.
- Completed the model overview at generation 70. Corrected graph ownership, authored view provenance, ID hash inputs, and the role of optional confidence metadata against the implementation. Reused existing requirement IDs for repeated provenance rules.
- Reconciled the criterion specification through generation 74. Updated the prose to describe the persisted stale flag and its lifecycle, as implemented by the store and consumed by the criterion derivation goal.
- Reconciled authored diagram fields, renderer kinds, membership and identity at generations 75 and 76. Reused existing requirements for view authorship, computed facts, provenance, and per-view limits.
- Corrected the state-machine spec to describe one derived file per machine and the persistence of authored views after their machine disappears. Graph reconciliation of those sections is pending.
- Compile sessions use the direct MCP goal loop. Binding and verification are pending.

## Compiler feedback

- Direct Codex lacked the registered Jazyk tools. The Feedback agent confirmed that `.mcp.json` does not register those tools in direct Codex. A local stdio connection works.
- The first root batch inlines instructions for opaque files before its prose extraction contract, even though all three sections are Markdown prose. The package identifies those sections and their bodies.
- Before release, four source diagram goals surfaced as ready while semantic extraction was gated. After release, the scheduler chose the root prose batch first. The Feedback agent reproduced the readiness bug and reported a patch in an isolated worktree. The compiling process still uses the previous binary.
- The clean worktree resolved `jazyk` to Homebrew, whose binary rejected `--all-tools`. The explicit launcher `~/bin/jazyk` exposed the expected MCP version.
- Sent the Feedback agent an example of the per-mutation overhead in a three-section benchmark batch and asked about a compact batch API.
- The changed-line gate caught an uncovered adjacent claim after a prose edit changed its line wrapping. Adding the missing claim with a quote spanning that line passed. The investigation did not establish a gate bug.
- Ordered JSON-RPC arrays returned a result for every mutation. In the build lifecycle batch, arrays of 7, 22, and 12 writes took 5.2, 24.57, and 19.1 seconds. Sent the timings to the Feedback agent to investigate server-side cost.
- Restarted the stdio serving on validated local build `0.2.2+202.g74a91f4`. The compiler overview's prose-only prompt omitted blob guidance. On fresh copies of the project docs and configuration, source diagrams went from four ready before extraction on the previous binary to zero ready on the new one.
- Sent pair-candidate scale data to the Feedback agent at generation 21. The board held 594 pair judgment goals and 143 edge declaration goals after extracting 325 requirements.
- Sampled judgment candidates at generation 24. Of 675 pairs, 93 linked different documents, and 65 of those scored 3. Shared stems produced both genuine overlap and unrelated candidates. Sent examples to the Feedback agent.
- Sampled the running release binary during the levels batch. In roughly 1,832 main-thread samples, 1,062 were in overlap-warning handling beneath a full store load. Finding derivation and pair scoring dominated this path. Shared the profile with the Feedback agent for a targeted performance fix.
- Identified conflicting guidance in the reconcile prompt about reused facts. Sent the sibling-creation versus source-attachment contradiction to the Feedback agent, along with the implementation and the requirement-discovery limitation.
- Prepared two identical disposable copies of the generation 47 graph for a before/after warning-path comparison. The baseline binary completed three identical staged requirement writes in 16.98 seconds. No graph commit was made in the copies.
- Verified the replacement build, SHA-256 `568ca8daa7bb17e5733ed738b2f8d06ba18a7ec18df90e78521038f0d242c307`. It performed the same three staged writes on the matching generation 47 copy in 8.48 seconds, a 2× speedup. The live batch prompt now says to attach equivalent quotes to the existing requirement ID.
- Follow-up CPU sampling on the faster artifact attributed the remaining live write cost to full store loads in conflict notice handling. Shared the trace with the Feedback agent for a follow-up fix.
- The owner reported about 20 seconds to open setup and roughly two minutes for Jazyk Web to connect while the graph was compiling. Sent the setup store-busy error, measured local listener response and slow commit profile to the Feedback agent. The Web boot path is still under investigation.
- Sampled the local GUI process after the page connected. The trace recorded 899 samples in pair-neighbor computation under store finding derivation. Shared it with the Feedback agent to trace the caller and establish how much of the connection delay it explains.
- The GUI trace showed full store loads in worker polling and a scoped HTTP request. The Feedback agent is investigating both paths. A generation 74 checkpoint profile also showed pair tokenization during a full store load after the checkpoint had written.
