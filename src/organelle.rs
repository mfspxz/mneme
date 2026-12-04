//! mneme as organelles (Tier A native migration, wave 7a).
//!
//! Four organelles, one per real capability seam in the codebase:
//!
//!   mneme-memory (mm)  Write/ExternalEffect? No — Write. SurrealDB-backed
//!                       memory engine: Letta blocks, Voyager skills, Reflexion
//!                       episodes, MARS decay, Voyager curriculum.
//!   mneme-exec   (mx)  ExternalEffect. Skill code execution (bash / surrealql
//!                       subprocess). Candidate: runs arbitrary skill code.
//!   mneme-critic (mn)  ReadOnly. Pure deterministic scoring/prompt functions
//!                       from audit.rs: Voyager critic, Reflexion reflection
//!                       prompt, Letta block packing, Mem0 hybrid retrieval.
//!   mneme-agent  (ma)  ExternalEffect. The full metacognitive cycle
//!                       (Observe->Recall->Plan->Execute->Verify->Reflect->Learn).
//!                       Its LLM edge is the ref-model-call `chat` primitive.
//!
//! Deliberate exclusions (recorded in organelles/MAPPING.md):
//!   - ablation.rs: run_task is todo!() — dead harness, not a capability.
//!   - benchmark.rs + LiveTest + main.rs CLI: developer measurement harnesses,
//!     not consumer-invoked capabilities.

use organelle_host::{CallContext, HostRef, Organelle, OrganelleError};
use organelle_manifest::{
    Authority, Contract, MutationClass, OrganelleManifest, ReceiptPolicy, Transport, Valence,
    MANIFEST_SCHEMA_VERSION, RECEIPT_ALGORITHM,
};
use serde_json::Value;
use std::sync::Arc;

use crate::audit::{Critic, HybridRetrieval, MemoryPacker, Reflection};
use crate::executor::SkillExecutor;
use crate::memory::{MemoryEngine, Outcome};
use surrealdb::engine::any::connect;
use surrealdb::opt::auth::Root;

fn base_manifest(
    name: &str,
    codon: &str,
    description: &str,
    contracts: Vec<Contract>,
    mutation_class: MutationClass,
    valence: Valence,
    required_capability: Option<&str>,
) -> OrganelleManifest {
    OrganelleManifest {
        schema_version: MANIFEST_SCHEMA_VERSION.to_string(),
        name: name.to_string(),
        codon: codon.to_string(),
        version: "0.1.0".to_string(),
        description: description.to_string(),
        contracts,
        authority: Authority {
            mutation_class,
            declared_valence: valence,
            required_capability: required_capability.map(String::from),
            granted_capabilities: vec![],
        },
        transports: Transport::all().to_vec(),
        receipt_policy: ReceiptPolicy {
            content_addressed: true,
            algorithm: RECEIPT_ALGORITHM.to_string(),
            chain: true,
        },
    }
}

fn contract(op: &str, description: &str, input_schema: Value) -> Contract {
    Contract {
        op: op.to_string(),
        description: description.to_string(),
        input_schema,
        mutation_class: None, // organelle-level class applies
        required_capability: None,
    }
}

fn s(props: &[(&str, &str)], required: &[&str]) -> Value {
    let mut map = serde_json::Map::new();
    for (k, t) in props {
        map.insert((*k).to_string(), serde_json::json!({"type": t}));
    }
    serde_json::json!({
        "type": "object",
        "properties": map,
        "required": required,
    })
}

// ═══════════════════════════════════════════════════════════════════
// mneme-memory (mm) — SurrealDB memory engine
// ═══════════════════════════════════════════════════════════════════

pub fn memory_manifest() -> OrganelleManifest {
    base_manifest(
        "mneme-memory",
        "mm",
        "SurrealDB memory engine: Letta blocks, Voyager skills, Reflexion episodes, MARS decay, curriculum",
        vec![
            contract("block_write", "write a Letta memory block (kind,label,content,importance)",
                s(&[("kind","string"),("label","string"),("content","string"),("importance","number")], &["kind","label","content"])),
            contract("block_read", "read a Letta memory block (MARS-reinforces on access)",
                s(&[("kind","string"),("label","string")], &["kind","label"])),
            contract("persona_edit", "Letta self-edit: rewrite the persona block",
                s(&[("content","string")], &["content"])),
            contract("skill_register", "Voyager: register a skill (name,description,code,language,embedding)",
                s(&[("name","string"),("description","string"),("code","string"),("language","string"),("embedding","array")], &["name","description","code","language"])),
            contract("skill_retrieve", "Voyager: retrieve skills by embedding cosine similarity",
                s(&[("embedding","array"),("limit","number")], &["embedding"])),
            contract("skill_verify", "mark a skill verified (Voyager self-verification)",
                s(&[("skill_id","string")], &["skill_id"])),
            contract("skill_record_result", "record skill execution outcome (success/failure)",
                s(&[("skill_id","string"),("success","boolean")], &["skill_id","success"])),
            contract("episode_record", "Reflexion: record an episode (task,action,outcome,critique,lessons)",
                s(&[("task","string"),("action","string"),("outcome","string"),("critique","string"),("lessons","array")], &["task","action","outcome"])),
            contract("episode_recall", "Reflexion: recall episodes matching a task hint",
                s(&[("task_hint","string"),("limit","number")], &["task_hint"])),
            contract("episode_reinforce", "MARS: reinforce an episode (decay_factor *= 0.9)",
                s(&[("episode_id","string")], &["episode_id"])),
            contract("decayed_count", "MARS: count episodes below a decay threshold",
                s(&[("threshold","number")], &[])),
            contract("goal_add", "Voyager curriculum: add a goal (goal,difficulty,exploration)",
                s(&[("goal","string"),("difficulty","number"),("exploration","number")], &["goal"])),
            contract("goal_next", "Voyager curriculum: highest-exploration unattempted goal",
                s(&[], &[])),
            contract("goal_complete", "mark a curriculum goal complete with a score",
                s(&[("goal_id","string"),("score","number")], &["goal_id","score"])),
            contract("goal_stats", "curriculum (total, completed) counts",
                s(&[], &[])),
        ],
        MutationClass::Write,
        Valence::Candidate, // stateful, external SurrealDB; unverified against a live cluster here
        Some("mneme.memory"),
    )
}

fn surreal_url() -> String {
    std::env::var("MNEME_SURREAL_URL").unwrap_or_else(|_| "ws://localhost:8000".into())
}
fn surreal_ns() -> String {
    std::env::var("MNEME_SURREAL_NS").unwrap_or_else(|_| "mneme".into())
}
fn surreal_db() -> String {
    std::env::var("MNEME_SURREAL_DB").unwrap_or_else(|_| "mneme".into())
}
fn surreal_user() -> String {
    std::env::var("MNEME_SURREAL_USER").unwrap_or_else(|_| "root".into())
}
fn surreal_pass() -> String {
    std::env::var("MNEME_SURREAL_PASS").unwrap_or_else(|_| "root".into())
}

/// Run an async closure on a dedicated thread with a fresh current-thread
/// runtime. Keeps `Organelle::handle` sync while the engine is async, and is
/// safe to call from inside an existing tokio runtime.
fn run_on_thread<F, T>(f: F) -> T
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    std::thread::spawn(f).join().expect("organelle worker thread panicked")
}

fn block_async<Fut, T>(fut: Fut) -> T
where
    Fut: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    run_on_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(fut)
    })
}

async fn new_memory_engine() -> Result<MemoryEngine, String> {
    let db = connect(&surreal_url()).await.map_err(|e| e.to_string())?;
    db.use_ns(&surreal_ns())
        .use_db(&surreal_db())
        .await
        .map_err(|e| e.to_string())?;
    db.signin(Root {
        username: surreal_user(),
        password: surreal_pass(),
    })
    .await
    .map_err(|e| e.to_string())?;
    let engine = MemoryEngine::new(db);
    engine.init_schema().await.map_err(|e| e.to_string())?;
    Ok(engine)
}

fn get_str(input: &Value, key: &str) -> Result<String, OrganelleError> {
    input
        .get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| OrganelleError::failed(format!("missing required input: {key}")))
}
fn get_f32(input: &Value, key: &str, default: f32) -> f32 {
    input.get(key).and_then(|v| v.as_f64()).unwrap_or(default as f64) as f32
}
fn get_f64_vec(input: &Value, key: &str) -> Result<Vec<f32>, OrganelleError> {
    input
        .get(key)
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect())
        .ok_or_else(|| OrganelleError::failed(format!("missing required input: {key}")))
}
fn get_str_vec(input: &Value, key: &str) -> Vec<String> {
    input
        .get(key)
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

pub struct MnemeMemory {
    manifest: OrganelleManifest,
}
pub fn memory_organelle() -> Arc<dyn Organelle> {
    Arc::new(MnemeMemory { manifest: memory_manifest() })
}

impl Organelle for MnemeMemory {
    fn manifest(&self) -> OrganelleManifest {
        self.manifest.clone()
    }

    fn handle(
        &self,
        _ctx: &CallContext,
        _host: &dyn HostRef,
        op: &str,
        input: Value,
    ) -> Result<Value, OrganelleError> {
        let op = op.to_string();
        let res: Result<Value, String> = block_async(async move {
            let engine = new_memory_engine().await?;
            let out: Result<Value, String> = match op.as_str() {
                "block_write" => {
                    let id = engine
                        .write_block(
                            &get_str(&input, "kind").map_err(|e| e.to_string())?,
                            &get_str(&input, "label").map_err(|e| e.to_string())?,
                            &get_str(&input, "content").map_err(|e| e.to_string())?,
                            get_f32(&input, "importance", 0.5),
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"block_id": id}))
                }
                "block_read" => {
                    let content = engine
                        .read_block(
                            &get_str(&input, "kind").map_err(|e| e.to_string())?,
                            &get_str(&input, "label").map_err(|e| e.to_string())?,
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"content": content}))
                }
                "persona_edit" => {
                    engine
                        .edit_persona(&get_str(&input, "content").map_err(|e| e.to_string())?)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"ok": true}))
                }
                "skill_register" => {
                    let emb = get_f64_vec(&input, "embedding").map_err(|e| e.to_string())?;
                    let id = engine
                        .register_skill(
                            &get_str(&input, "name").map_err(|e| e.to_string())?,
                            &get_str(&input, "description").unwrap_or_default(),
                            &get_str(&input, "code").unwrap_or_default(),
                            &get_str(&input, "language").unwrap_or_else(|_| "bash".into()),
                            emb,
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"skill_id": id}))
                }
                "skill_retrieve" => {
                    let emb = get_f64_vec(&input, "embedding").map_err(|e| e.to_string())?;
                    let limit = input
                        .get("limit")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(5) as usize;
                    let skills = engine
                        .retrieve_skills_similar(&emb, limit)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({
                        "skills": skills.iter().map(|(s, sim)| serde_json::json!({
                            "name": s.name, "description": s.description,
                            "language": s.language, "verified": s.verified,
                            "similarity": sim,
                        })).collect::<Vec<_>>()
                    }))
                }
                "skill_verify" => {
                    engine
                        .verify_skill(&get_str(&input, "skill_id").map_err(|e| e.to_string())?)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"ok": true}))
                }
                "skill_record_result" => {
                    let success = input
                        .get("success")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    engine
                        .record_skill_result(
                            &get_str(&input, "skill_id").map_err(|e| e.to_string())?,
                            success,
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"ok": true}))
                }
                "episode_record" => {
                    let outcome = match input
                        .get("outcome")
                        .and_then(|v| v.as_str())
                        .unwrap_or("success")
                    {
                        "failure" => Outcome::Failure {
                            error: get_str(&input, "critique").unwrap_or_default(),
                            root_cause: None,
                        },
                        "partial" => Outcome::Partial {
                            completed: vec![],
                            blocked: vec![],
                        },
                        _ => Outcome::Success { receipts: vec![] },
                    };
                    let id = engine
                        .record_episode(
                            &get_str(&input, "task").map_err(|e| e.to_string())?,
                            &get_str(&input, "action").unwrap_or_default(),
                            &outcome,
                            &get_str(&input, "critique").unwrap_or_default(),
                            &get_str_vec(&input, "lessons"),
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"episode_id": id}))
                }
                "episode_recall" => {
                    let limit = input
                        .get("limit")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(10) as usize;
                    let eps = engine
                        .recall_episodes(
                            &get_str(&input, "task_hint").map_err(|e| e.to_string())?,
                            limit,
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({
                        "episodes": eps.iter().map(|e| serde_json::json!({
                            "id": e.id, "task": e.task, "action": e.action,
                            "self_critique": e.self_critique, "lessons": e.lessons,
                        })).collect::<Vec<_>>()
                    }))
                }
                "episode_reinforce" => {
                    engine
                        .reinforce_episode(&get_str(&input, "episode_id").map_err(|e| e.to_string())?)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"ok": true}))
                }
                "decayed_count" => {
                    let n = engine
                        .decayed_count(get_f32(&input, "threshold", 0.5))
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"decayed": n}))
                }
                "goal_add" => {
                    let id = engine
                        .add_goal(
                            &get_str(&input, "goal").map_err(|e| e.to_string())?,
                            get_f32(&input, "difficulty", 0.5),
                            get_f32(&input, "exploration", 0.5),
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"goal_id": id}))
                }
                "goal_next" => {
                    let g = engine.next_goal().await.map_err(|e| e.to_string())?;
                    Ok(match g {
                        Some(g) => serde_json::json!({
                            "id": g.id, "goal": g.goal, "difficulty": g.difficulty,
                            "exploration_value": g.exploration_value,
                        }),
                        None => serde_json::json!({"goal": null}),
                    })
                }
                "goal_complete" => {
                    engine
                        .complete_goal(
                            &get_str(&input, "goal_id").map_err(|e| e.to_string())?,
                            get_f32(&input, "score", 1.0),
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"ok": true}))
                }
                "goal_stats" => {
                    let (total, completed) =
                        engine.goal_stats().await.map_err(|e| e.to_string())?;
                    Ok(serde_json::json!({"total": total, "completed": completed}))
                }
                _ => Err(format!("unknown op {op}")),
            };
            out
        });
        res.map_err(OrganelleError::failed)
    }
}

// ═══════════════════════════════════════════════════════════════════
// mneme-exec (mx) — skill code execution
// ═══════════════════════════════════════════════════════════════════

pub fn exec_manifest() -> OrganelleManifest {
    base_manifest(
        "mneme-exec",
        "mx",
        "execute a skill's code in a subprocess (bash, sh, surrealql); rust skills not yet implemented",
        vec![contract(
            "execute",
            "run skill code; returns stdout, stderr, exit_code",
            s(&[("language","string"),("code","string"),("args","array")], &["language","code"]),
        )],
        MutationClass::ExternalEffect,
        Valence::Candidate, // executes arbitrary skill code — caller vouches for it
        Some("mneme.exec"),
    )
}

pub struct MnemeExec {
    manifest: OrganelleManifest,
}
pub fn exec_organelle() -> Arc<dyn Organelle> {
    Arc::new(MnemeExec { manifest: exec_manifest() })
}

impl Organelle for MnemeExec {
    fn manifest(&self) -> OrganelleManifest {
        self.manifest.clone()
    }

    fn handle(
        &self,
        _ctx: &CallContext,
        _host: &dyn HostRef,
        op: &str,
        input: Value,
    ) -> Result<Value, OrganelleError> {
        match op {
            "execute" => {
                let language = get_str(&input, "language")?;
                let code = get_str(&input, "code")?;
                let args: Vec<String> = get_str_vec(&input, "args");
                let (stdout, stderr, code) = SkillExecutor::execute(&language, &code, &args);
                Ok(serde_json::json!({
                    "stdout": stdout, "stderr": stderr, "exit_code": code,
                }))
            }
            _ => Err(OrganelleError::not_found(format!("unknown op {op}"))),
        }
    }
}

// ═══════════════════════════════════════════════════════════════════
// mneme-critic (mn) — pure deterministic audit functions
// ═══════════════════════════════════════════════════════════════════

pub fn critic_manifest() -> OrganelleManifest {
    base_manifest(
        "mneme-critic",
        "mn",
        "deterministic critique/scoring primitives (Voyager critic, Reflexion reflection prompt, Letta pack, Mem0 hybrid)",
        vec![
            contract("evaluate", "Voyager critic: evaluate task completion from receipts+observations",
                s(&[("task","string"),("receipts","array"),("observations","object")], &["task"])),
            contract("reflect_prompt", "Reflexion: build a structured self-reflection prompt",
                s(&[("task","string"),("previous_attempt","string"),("feedback","string"),("past_reflections","array")], &["task","previous_attempt","feedback"])),
            contract("pack", "Letta: pack memory blocks into a char budget, importance-descending",
                s(&[("blocks","array"),("max_chars","number")], &["blocks","max_chars"])),
            contract("hybrid_score", "Mem0: hybrid semantic+keyword+recency score for one block",
                s(&[("query","string"),("block_content","string"),("query_embedding","array"),("block_embedding","array"),("days_since_access","number")], &["query","block_content"])),
            contract("importance", "Letta: estimate block importance from access/reinforcement/recency",
                s(&[("access_count","number"),("reinforcement_count","number"),("days_since_created","number")], &[])),
        ],
        MutationClass::ReadOnly,
        Valence::Proven, // pure functions, no IO
        None,
    )
}

pub struct MnemeCritic {
    manifest: OrganelleManifest,
}
pub fn critic_organelle() -> Arc<dyn Organelle> {
    Arc::new(MnemeCritic { manifest: critic_manifest() })
}

impl Organelle for MnemeCritic {
    fn manifest(&self) -> OrganelleManifest {
        self.manifest.clone()
    }

    fn handle(
        &self,
        _ctx: &CallContext,
        _host: &dyn HostRef,
        op: &str,
        input: Value,
    ) -> Result<Value, OrganelleError> {
        match op {
            "evaluate" => {
                let task = get_str(&input, "task")?;
                let receipts: Vec<String> = get_str_vec(&input, "receipts");
                let observations: std::collections::HashMap<String, String> = input
                    .get("observations")
                    .and_then(|v| v.as_object())
                    .map(|o| {
                        o.iter()
                            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                            .collect()
                    })
                    .unwrap_or_default();
                let ev = Critic::evaluate(&task, &receipts, &observations);
                Ok(serde_json::json!({
                    "task_completed": ev.task_completed,
                    "confidence": ev.confidence,
                    "critique": ev.critique,
                    "missing_requirements": ev.missing_requirements,
                }))
            }
            "reflect_prompt" => {
                let prompt = Reflection::generate(
                    &get_str(&input, "task")?,
                    &get_str(&input, "previous_attempt")?,
                    &get_str(&input, "feedback")?,
                    &get_str_vec(&input, "past_reflections"),
                );
                Ok(serde_json::json!({"prompt": prompt}))
            }
            "pack" => {
                let blocks: Vec<(String, String, f32)> = input
                    .get("blocks")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .map(|b| {
                                (
                                    b.get("kind").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                    b.get("content").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                    b.get("importance").and_then(|x| x.as_f64()).unwrap_or(0.5) as f32,
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let max_chars = input
                    .get("max_chars")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(4000) as usize;
                Ok(serde_json::json!({"packed": MemoryPacker::pack(&blocks, max_chars)}))
            }
            "hybrid_score" => {
                let score = HybridRetrieval::score(
                    &get_str(&input, "query")?,
                    &get_str(&input, "block_content")?,
                    &get_f64_vec(&input, "query_embedding").unwrap_or_default(),
                    &get_f64_vec(&input, "block_embedding").unwrap_or_default(),
                    get_f32(&input, "days_since_access", 0.0),
                );
                Ok(serde_json::json!({"score": score}))
            }
            "importance" => {
                let imp = MemoryPacker::estimate_importance(
                    input.get("access_count").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                    input.get("reinforcement_count").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                    get_f32(&input, "days_since_created", 0.0),
                );
                Ok(serde_json::json!({"importance": imp}))
            }
            _ => Err(OrganelleError::not_found(format!("unknown op {op}"))),
        }
    }
}

// ═══════════════════════════════════════════════════════════════════
// mneme-agent (ma) — the metacognitive cycle
// ═══════════════════════════════════════════════════════════════════

pub fn agent_manifest() -> OrganelleManifest {
    base_manifest(
        "mneme-agent",
        "ma",
        "full metacognitive cycle (Observe->Recall->Plan->Execute->Verify->Reflect->Learn); LLM edge delegates to ref-model-call",
        vec![
            contract("cycle", "run one metacognitive cycle on a task; returns outcome + receipts",
                s(&[("task","string"),("name","string")], &["task"])),
            contract("status", "agent cycle counters (cycles, successes, failures)",
                s(&[], &[])),
        ],
        MutationClass::ExternalEffect,
        Valence::Candidate, // calls local LLM endpoints + SurrealDB; unverified here
        Some("mneme.agent"),
    )
}

pub struct MnemeAgent {
    manifest: OrganelleManifest,
}
pub fn agent_organelle() -> Arc<dyn Organelle> {
    Arc::new(MnemeAgent { manifest: agent_manifest() })
}

impl Organelle for MnemeAgent {
    fn manifest(&self) -> OrganelleManifest {
        self.manifest.clone()
    }

    fn handle(
        &self,
        _ctx: &CallContext,
        _host: &dyn HostRef,
        op: &str,
        input: Value,
    ) -> Result<Value, OrganelleError> {
        match op {
            "cycle" => {
                let task = get_str(&input, "task")?;
                let name = input
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("mneme-organelle")
                    .to_string();
                let res: Result<Value, String> = block_async(async move {
                    let engine = new_memory_engine().await?;
                    let mut agent = crate::agent::Agent::new(engine, &name);
                    let r = agent.cycle(&task).await;
                    let outcome_json = match &r.outcome {
                        Outcome::Success { receipts } => {
                            serde_json::json!({"verdict": "success", "receipts": receipts})
                        }
                        Outcome::Failure { error, root_cause } => {
                            serde_json::json!({"verdict": "failure", "error": error, "root_cause": root_cause})
                        }
                        Outcome::Partial { completed, blocked } => {
                            serde_json::json!({"verdict": "partial", "completed": completed, "blocked": blocked})
                        }
                    };
                    Ok(serde_json::json!({
                        "cycle": r.cycle, "task": r.task, "outcome": outcome_json,
                        "lessons": r.lessons, "duration_ms": r.duration.as_millis() as u64,
                    }))
                });
                res.map_err(OrganelleError::failed)
            }
            "status" => {
                // Deterministic: a fresh agent's counters. (Live counters belong
                // to a running cycle session, not a stateless handle call.)
                Ok(serde_json::json!({"note": "counters are per-cycle-session; run cycle to accumulate"}))
            }
            _ => Err(OrganelleError::not_found(format!("unknown op {op}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use organelle_host::Host;
    use organelle_manifest::validate_manifest_json;

    fn file_json(name: &str) -> Value {
        let txt = match name {
            "mneme-memory" => include_str!("../organelles/mneme-memory.manifest.json"),
            "mneme-exec" => include_str!("../organelles/mneme-exec.manifest.json"),
            "mneme-critic" => include_str!("../organelles/mneme-critic.manifest.json"),
            "mneme-agent" => include_str!("../organelles/mneme-agent.manifest.json"),
            _ => panic!("unknown manifest {name}"),
        };
        serde_json::from_str(txt).expect("manifest JSON parses")
    }

    #[test]
    fn dump_manifests() {
        // Helper: run with -- --nocapture to regenerate organelles/*.manifest.json.
        for (m, name) in [
            (memory_manifest(), "mneme-memory"),
            (exec_manifest(), "mneme-exec"),
            (critic_manifest(), "mneme-critic"),
            (agent_manifest(), "mneme-agent"),
        ] {
            println!("=== {name} ===");
            println!("{}", serde_json::to_string(&m).unwrap());
        }
    }

    #[test]
    fn static_manifests_validate() {
        for (name, codon) in [
            ("mneme-memory", "mm"),
            ("mneme-exec", "mx"),
            ("mneme-critic", "mn"),
            ("mneme-agent", "ma"),
        ] {
            let m = validate_manifest_json(&file_json(name)).expect("must validate");
            assert_eq!(m.name, name);
            assert_eq!(m.codon, codon);
        }
    }

    #[test]
    fn rust_manifests_match_static_json() {
        let pairs = [
            (memory_manifest(), "mneme-memory"),
            (exec_manifest(), "mneme-exec"),
            (critic_manifest(), "mneme-critic"),
            (agent_manifest(), "mneme-agent"),
        ];
        for (rust, name) in pairs {
            let from_rust = serde_json::to_value(rust).unwrap();
            let from_file = file_json(name);
            assert_eq!(from_rust, from_file, "{name}: Rust manifest() and organelles/*.json must agree");
        }
    }

    #[test]
    fn codons_unique_against_ref_set() {
        // ref organelles: fc gp hf hs jv kv la mc nt se to tt; ledger-graph lg.
        // mneme claims mm mx mn ma — none may collide.
        let taken = ["fc","gp","hf","hs","jv","kv","la","mc","nt","se","to","tt","lg"];
        for c in ["mm","mx","mn","ma"] {
            assert!(!taken.contains(&c), "codon {c} collides");
        }
    }

    #[test]
    fn critic_registers_and_scores_through_host() {
        let host = Host::new();
        host.register(critic_organelle()).expect("registration");
        let ctx = CallContext::new("mneme-test", vec![]);

        let ev = host
            .call(&ctx, "mn", "evaluate", serde_json::json!({
                "task": "t", "receipts": ["ok"], "observations": {}
            }))
            .expect("evaluate");
        assert_eq!(ev.output.get("task_completed").and_then(|v| v.as_bool()), Some(true));

        let rp = host
            .call(&ctx, "mn", "reflect_prompt", serde_json::json!({
                "task": "t", "previous_attempt": "a", "feedback": "f"
            }))
            .expect("reflect_prompt");
        assert!(rp.output.get("prompt").and_then(|v| v.as_str()).unwrap().contains("Root cause"));

        let pk = host
            .call(&ctx, "mn", "pack", serde_json::json!({
                "blocks": [{"kind":"persona","content":"abc","importance":0.9}],
                "max_chars": 100
            }))
            .expect("pack");
        assert!(pk.output.get("packed").and_then(|v| v.as_str()).unwrap().contains("abc"));

        let sc = host
            .call(&ctx, "mn", "hybrid_score", serde_json::json!({
                "query": "hello world", "block_content": "hello world",
                "query_embedding": [1.0, 0.0], "block_embedding": [1.0, 0.0],
                "days_since_access": 0.0
            }))
            .expect("hybrid_score");
        let s = sc.output.get("score").and_then(|v| v.as_f64()).unwrap();
        assert!(s > 0.9 && s <= 1.0, "identical content must score high, got {s}");

        let im = host
            .call(&ctx, "mn", "importance", serde_json::json!({
                "access_count": 10, "reinforcement_count": 5, "days_since_created": 1.0
            }))
            .expect("importance");
        assert!(im.output.get("importance").and_then(|v| v.as_f64()).unwrap() > 0.5);

        assert!(host.call(&ctx, "mn", "nope", serde_json::json!({})).is_err());
    }

    #[test]
    fn exec_registers_and_runs_shell_through_host() {
        let host = Host::new();
        host.register(exec_organelle()).expect("registration");
        let ctx = CallContext::new("mneme-test", vec!["mneme.exec".to_string()]);
        let out = host
            .call(&ctx, "mx", "execute", serde_json::json!({
                "language": "bash", "code": "echo organelle"
            }))
            .expect("execute");
        assert_eq!(out.output.get("stdout").and_then(|v| v.as_str()).unwrap().trim(), "organelle");
        assert_eq!(out.output.get("exit_code").and_then(|v| v.as_i64()), Some(0));
    }

    #[test]
    fn fail_closed_capability_gates() {
        // Fail-closed: Write/ExternalEffect ops without the capability are denied.
        let host = Host::new();
        host.register(exec_organelle()).expect("registration");
        host.register(memory_organelle()).expect("registration");
        let no_cap = CallContext::new("mneme-test", vec![]);
        assert!(host
            .call(&no_cap, "mx", "execute", serde_json::json!({"language":"bash","code":"echo x"}))
            .is_err(), "mx.execute without mneme.exec must be denied");
        assert!(host
            .call(&no_cap, "mm", "block_read", serde_json::json!({"kind":"persona","label":"self"}))
            .is_err(), "mm.block_read without mneme.memory must be denied");
    }

    #[test]
    fn memory_manifest_registers_on_host() {
        // Live memory ops need SurrealDB; here we assert registration only.
        let host = Host::new();
        host.register(memory_organelle()).expect("registration");
        host.register(agent_organelle()).expect("registration");
    }
}
