# Jazyk

[jazyk.org](https://jazyk.org)

Natural language as a programming language.

## Preamble

Natural language or ordinary language is any language that humans use to communicate
amongst each other. This project introduces a new higher-level programming language that
allows developers to define software in natural language.

Compared to common programming languages, natural language is flexible and allows for a
wide range of interpretations, making it difficult to define and construct software
out of it, if not properly constrained.

The syntax of natural languages such as English is already defined. Rather than constraining
it, we introduce a compiler that surfaces ambiguity, open-endedness, and contradictions in
its usage.

### Read-eval-print loop

In the current world, LLMs are invoked with short and well-defined prompts to produce more
reliable outcomes.

An open-ended prompt becomes exponentially less reliable
(e.g. "pelican on bicycle as SVG", "build me Facebook").

What if open-endedness is not the target we are aiming for?

Programming languages are constrained by their syntax and semantics. The English language
can describe ambiguity. The prompts are unreliable because we are using natural language
with ambiguity.

In a way, a coding agent (e.g. Claude Code) is a form of REPL, a way to interact with an
LLM one statement at a time to produce an incremental result.

If a coding agent is a REPL, and a prompt is a single programming statement, then what does
an entire program look like?

Disregard the flexibility of natural language to produce ambiguous statements. There is no
CPU instruction to "build me a Facebook" or "draw me a pelican", so let's restrict our
language to be well-defined.

Imagine a requirements doc and UML diagrams as a programming language.

## How it works

The compiler maintains a persistent [semantic graph](./compiler/model.md) reconciled
against the documentation. Four authored kinds live in the
[graph store](./compiler/graph.md): entities, requirements (free-form
[statements](./compiler/concepts/statements.md), with verbatim quotes for obligations
extracted from prose), [criteria](./compiler/model/criterion.md) (the observable evidence one
requirement is met), and [views](./compiler/model/view.md) (what one diagram includes).
Relationships and state machines are computed from them on every commit.
Diagrams are explicitly authored after requirement and structural review. The
graph is edited in place across builds, never regenerated. Every fact carries
[provenance](./compiler/model.md#provenance): a verbatim quote, a derivation from
upstream facts, or a human decree. A derived or decreed fact carries a proposal for the
sentence the documents should gain, so the graph converges toward fully quoted.

The graph is the build artifact, and compilation is a goal board. The deterministic
[reconciler](./compiler/reconciler.md) derives goals from the documents, the graph, and
the change records earlier commits left behind. A [session](./compiler/sessions.md), one
LLM session per goal batch over a bounded [loaded set](./compiler/context.md) of the
graph, resolves them with tools and justifies each resolution. Goals come in two
classes. Compile goals bring the graph in line with the documents. Garbage collection
(GC) goals restructure it (splitting dense entities and views, declaring edges, merging
lookalikes) once the neighborhood they target has settled. A build interleaves the two
classes in bursts until it [converges](./compiler/compilation.md#convergence). A
rebuild with no changes derives zero goals and makes zero LLM calls.

Diagrams are projections. Each commit computes PlantUML from graph facts and authored views. Changed or missing
outputs are written and rendered as needed ([diagrams](./compiler/diagrams.md)). The
graph stores facts and views without separate diagram elements. Downstream consumers work
the same way: they query the graph one entity, one requirement, or one view at a time,
staying in the small-prompt regime where LLMs are reliable.

Entities nest in one containment tree, levels may have authored diagrams,
and digging into an entity shows the level below it ([levels](./compiler/concepts/levels.md)).

### Beside feature work

An agent that implements a feature does not wait for the compiler. It edits documents
and code in the order the work needs, and links the two in one call.

- The [trace](./compiler/trace.md) links sections and sentences to the files and tests
  that implement them. It needs no compile and no model.
- [Follow-ups](./compiler/follow-ups.md) say what an edit broke or left open. An edit
  applies first and reports its consequences. Follow-ups guide, they never block.
- Compilation runs separately, when someone asks for it. It reads what the documents say
  by then.

## Architecture

```mermaid
graph TD;
  Docs[/"Documentation<br/>(natural language)"/];
  Parser["Parser"];
  Board["Reconciler<br/>(goal board)"];
  Scheduler["Scheduler"];
  Sessions["Sessions"];
  Agent(["ACP agent<br/>(external or embedded)"]);
  Store[("Graph store<br/>(semantic graph)")];
  Renderer["Renderer<br/>(diagrams)"];

  subgraph Frontends
    CLI[CLI];
    MCP[MCP Server];
    LSP[Language Server];
    Viewer[Viewer];
    GUI[GUI];
  end

  subgraph Consumers
    Gen[Generation];
    PM[Project Management];
    Docsgen[Documentation generation];
  end

  Docs --> Parser;
  Parser --> Board;
  Board --> Scheduler;
  Scheduler --> Sessions;
  Sessions <--> Agent;
  Sessions -- "tools" --> Store;
  Store -- "re-derive" --> Board;
  Store --> Renderer;
  Store --> CLI;
  Store --> MCP;
  Store --> LSP;
  Store --> Viewer;
  Store --> GUI;
  Renderer --> LSP;
  Renderer --> Docsgen;
  Store --> Gen;
  Store --> PM;
  Store --> Docsgen;
```

Consumers: Downstream workflows that use the Jazyk graph for generation, decompilation, project management, and generated documentation.

Frontends: Compiler integration surfaces that expose the Jazyk graph to tools and users.

## Compiler

The compiler reconciles the documentation into the semantic graph, surfaces ambiguity,
open-endedness, and contradictions as diagnostics along the way, and draws every view
as a diagram.

[See more](./compiler/compiler.md)

- [Trace](./compiler/trace.md)
- [Follow-ups](./compiler/follow-ups.md)

## Benchmark

The benchmark grades whether a given [agent](./frontends/acp.md#agents) and model are
capable of powering compilation.

[See more](./benchmark/benchmark.md)

## Frontends

Frontends embed the compiler and expose the graph to different consumers.

- [CLI](./frontends/cli.md)
- [ACP Bridge](./frontends/acp.md)
- [MCP Server](./frontends/mcp.md)
- [Agent Context](./frontends/agent-context.md)
- [Language Server](./frontends/lsp.md)
- [Viewer](./frontends/viewer.md)
- [GUI](./frontends/gui.md)
- [Browser Backend](./frontends/wasm.md)
- [Sub-agents](./frontends/subagents.md)

## Consumers

Consumers work from the graph to do useful work downstream.

- [Generation](./consumers/gen.md)
- [Binding](./consumers/bind.md)
- [Decompilation](./consumers/decompile.md)
- [Project Management](./consumers/pm.md)
- [Documentation generation](./consumers/docsgen.md)

## Repository validation

Engine validation runs locally before a change is pushed. Run `cargo test --locked` in
`bootstrap/` for engine changes and `go test ./...` in `runtime-worker/` for helper
changes. Changes to portable engine code also require
`cargo check --locked --target wasm32-unknown-unknown --lib` in `bootstrap/`. Engine
code is formatted with rustfmt's defaults: `cargo fmt --check` in `bootstrap/` passes.
After any binary change, finish with `cargo build --locked --release` to refresh the
owner's local binary.

Tests never change the source checkout. They work on temporary or in-memory projects,
so a full `cargo test` leaves `git status` as it found it. A test build refuses, and
fails the test, on any write through the engine's file layer into the checkout outside
the crate's `target*` build directories, managed files such as `AGENTS.md` included.

The CI workflow runs for relevant pull requests and on manual dispatch. A push to
`master` does not start engine CI. Its default checks use the formatting check, the
Rust test profile, the standalone WASM check, and the Go helper tests. A manual dispatch with
`release_validation=true` replaces Rust test-profile validation with a release build
and release-profile tests. The default run does not verify release-profile behavior.
Both modes retain the formatting, WASM, and Go checks. Superseded runs of the same event and
ref are cancelled. Rust jobs have a 30-minute limit and Go jobs a 10-minute limit.

An absent CI run after pushing to `master` is expected. Do not dispatch a replacement
after each task. Hosted validation requires an explicit request or authorized release
validation. Record the run URL, conclusion, inputs, and exact commit SHA when using
hosted evidence. Local validation is not evidence that a hosted run passed.
The [static site](./site.md#hosting) publishes independently when its own files change.
