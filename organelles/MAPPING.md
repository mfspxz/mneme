# mneme — organelle mapping decisions

Wave 7a. Decomposed 2026-10-10 under the corrected doctrine (decompose ACTUAL
capabilities; map-or-design per unit, justified). mneme is a Rust metacognitive
agent: Voyager skill library + Reflexion episodic critique + MARS decay +
Letta self-editable blocks, all on SurrealDB, with a local-LLM (Bonsai/FSM230)
agent loop. Tier A (native): four organelles implement the `Organelle` trait in
`src/organelle.rs`.

## Capability units (from actual code seams)

| Unit | Source | Organelle / codon | Decision |
|---|---|---|---|
| SurrealDB memory engine | `src/memory.rs` (441 lines, `MemoryEngine`): Letta `write_block`/`read_block`/`edit_persona`/`list_blocks`, Voyager `register_skill`/`retrieve_skills_similar`/`verify_skill`/`record_skill_result`, Reflexion `record_episode`/`recall_episodes`, MARS `reinforce_episode`/`decayed_count`, Voyager `add_goal`/`next_goal`/`complete_goal`/`goal_stats` | `mneme-memory` (`mm`) | **Bespoke.** One indivisible core: all 15 ops share one SurrealDB connection, like ledger-graph's parse+view share one index build. Embedding-similarity skill retrieval + decay-curve reinforcement is not a kv-store (`ref-kv-store` is key lookup, not cosine retrieval). No ref organelle fits. Write, Candidate (stateful, external DB). |
| Skill code execution | `src/executor.rs` (104 lines, `SkillExecutor::execute`): bash/sh via subprocess, surrealql via surreal CLI, rust explicitly unimplemented | `mneme-exec` (`mx`) | **Bespoke.** No ref organelle spawns subprocesses. ExternalEffect, Candidate (runs arbitrary skill code; caller vouches; fail-closed capability `mneme.exec`). |
| Critique/scoring primitives | `src/audit.rs` (277 lines): Voyager `Critic::evaluate`, Reflexion `Reflection::generate`, Letta `MemoryPacker::pack`/`estimate_importance`, Mem0 `HybridRetrieval::score` | `mneme-critic` (`mn`) | **Bespoke.** `ref-text-transform` transforms text; these *score and generate prompts* (critic verdicts, hybrid retrieval scores, token-budget packing). Different computation. ReadOnly, Proven (pure functions — 5 host tests green). |
| Metacognitive cycle | `src/agent.rs` (271 lines, `Agent::cycle`): Observe→Recall→Plan→Execute→Verify→Reflect→Learn; calls Bonsai for execution, FSM230 for reflection, executes matched skills | `mneme-agent` (`ma`) | **Bespoke orchestrator + ADOPTED model-call.** The cycle orchestration is mneme-specific, but its LLM edge (OpenAI-compatible chat to local Bonsai/FSM230 endpoints) genuinely IS `ref-model-call` (`mc.chat`) — adopted, not reinvented. ExternalEffect, Candidate (needs live SurrealDB + local LLM endpoints). |

## Reference-organelle check (all 12 considered, 1 adopted)

- `ref-model-call` (`mc.chat`): ADOPTED for the agent's LLM edge (Bonsai execution call + FSM230 reflection call). The prompt templates (ternary verdict, reflect-critique) stay mneme-local value-add.
- `ref-kv-store`: simple key-value. Memory blocks are TTL'd, decay-reinforced, embedding-indexed records — not key-value. Bespoke.
- `ref-ledger-append`: mneme records episodes, but they're Reflexion critiques with decay factors, not an append-only ledger. Bespoke.
- `ref-file-cas`, `ref-hash-seal`, `ref-http-fetch`, `ref-text-transform`, `ref-json-validate`, `ref-geo-point`, `ref-time-oracle`, `ref-notify`, `ref-scrape-extract`: no overlap.
- Codons `mm mx mn ma`: unique against the full registry (checked 2026-10-10; `mc` belongs to ref-model-call — not reused).

## Why four organelles, not more or fewer

The seams follow the code: one shared SurrealDB connection (`memory`), one
subprocess executor (`exec`), pure functions (`critic`), and the orchestrating
loop (`agent`). Splitting memory's 15 ops into four organelles (voyager/
reflexion/letta/mars) would duplicate the connection or force an artificial
shared-state organelle — the decomposition follows the actual seam (one
engine), with the four research systems documented as op groups.

## Deliberate exclusions

- `src/ablation.rs`: `run_task` is `todo!()` — dead harness, not a capability.
  Recorded, not migrated.
- `src/benchmark.rs`, `LiveTest`, `main.rs` CLI modes: developer measurement
  harnesses, not consumer-invoked capabilities (same precedent as
  ledger-graph's excluded `bench`).

## Execution facts

- Sync/async bridge: `Organelle::handle` is sync; the engine is async. Ops run
  on a dedicated thread with a fresh current-thread tokio runtime
  (`run_on_thread`/`block_async`) — safe to call from inside an existing tokio
  runtime. No `block_on`-from-runtime panics.
- SurrealDB endpoint/namespace/credentials are env-configurable
  (`MNEME_SURREAL_URL/NS/DB/USER/PASS`); secrets never in manifests.
- Kill semantics per organelle in `execution.json`; host never SIGKILLs without
  suspend (fabric doctrine).

## Tests

- `src/organelle.rs` tests (run with `cargo test --offline`):
  `static_manifests_validate` (4/4 validate), `rust_manifest_matches_static_json`
  (Rust manifest() == organelles/*.json), `codons_unique_against_ref_set`,
  `critic_registers_and_scores_through_host` (5 ops via host, receipts),
  `exec_registers_and_runs_shell_through_host` (real bash), `fail_closed_capability_gates`
  (denial without capability), `memory_manifest_registers_on_host` + agent registration.
- Pre-existing tests stay green: executor (3), llm endpoint (1), ablation table (1).
- NOT runnable here: any op touching SurrealDB (`mm.*`, `ma.cycle`) — no
  SurrealDB cluster on this VM; `ma.cycle` additionally needs local
  Bonsai (:8084) / FSM230 (:8083) endpoints. Recorded as unverified, valence
  Candidate — never faked green.
