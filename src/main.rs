//! Mneme — Metacognitive Agent
//! Synthesis: Voyager + Reflexion + MARS + Letta on SurrealDB
//!
//! Usage: cargo run -- [ablations|benchmarks|live-test|quick]

mod memory;
mod ablation;
mod benchmark;
mod agent;
mod audit;
mod embed;
mod llm;
mod executor;
mod organelle;

use memory::MemoryEngine;
use ablation::AblationRunner;
use benchmark::BenchmarkRunner;
use agent::{Agent, LiveTest};
use std::time::Duration;
use surrealdb::engine::any::connect;
use surrealdb::opt::auth::Root;

async fn connect_db() -> surrealdb::Result<surrealdb::Surreal<surrealdb::engine::any::Any>> {
    let db = connect("ws://localhost:8000").await?;
    db.signin(Root { username: "root".to_string(), password: "root".to_string() }).await?;
    db.use_ns("test").use_db("test").await?;
    Ok(db)
}

async fn new_engine() -> surrealdb::Result<MemoryEngine> {
    // PERSISTENCE CONTRACT (fixed 2026-11-23): startup NEVER destroys
    // data. Schema init is definitional only. The old code ran
    // REMOVE TABLE on all four tables here, wiping the store on every
    // start. Wiping now requires the explicit `reset` mode below.
    let engine = MemoryEngine::new(connect_db().await?);
    engine.init_schema().await?;
    Ok(engine)
}

/// Explicit, deliberate wipe — the ONLY path that destroys data.
async fn run_reset() -> surrealdb::Result<()> {
    let db = connect_db().await?;
    for table in ["memory_blocks", "skills", "episodes", "curriculum"] {
        db.query(format!("REMOVE TABLE {table};")).await?;
    }
    MemoryEngine::new(db).init_schema().await?;
    println!("⚠️  RESET: all four tables removed and schema re-initialized.");
    Ok(())
}

#[tokio::main]
async fn main() -> surrealdb::Result<()> {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "quick".to_string());
    println!("🧠 Mneme v0.2 — Voyager+Reflexion+MARS+Letta on SurrealDB\n");

    if mode == "reset" {
        return run_reset().await;
    }

    let engine = new_engine().await?;
    println!("✅ Schema initialized\n");

    match mode.as_str() {
        "ablations" => run_ablations(&engine).await,
        "benchmarks" => run_benchmarks(&engine).await,
        "live-test" => run_live_test(engine).await,
        "seed" => run_seed(&engine).await,
        "recall" => run_recall(&engine).await,
        "counts" => run_counts(&engine).await,
        _ => run_quick_demo(engine).await,
    }
    Ok(())
}

async fn run_counts(engine: &MemoryEngine) {
    match engine.counts().await {
        Ok((b, s, e, g)) => println!("📊 blocks={} skills={} episodes={} goals={}", b, s, e, g),
        Err(e) => println!("❌ counts failed: {}", e),
    }
}

/// Seed a fixed proof fixture (idempotent): distinct-topic episodes and
/// blocks under the PROOF: marker, skipped if already present.
async fn run_seed(engine: &MemoryEngine) {
    let existing = engine.all_episodes(1000).await.unwrap_or_default();
    if existing.iter().any(|e| e.task.starts_with("PROOF:")) {
        println!("⏭️  PROOF fixture already present — seeding skipped (data persisted).");
        run_counts(engine).await;
        return;
    }
    let eps: [(&str, &str, &[&str]); 4] = [
        ("PROOF: repair the SurrealDB connection timeout in the memory service",
         "restarted the database with a larger connection pool and raised the client timeout",
         &["connection pools exhaust under parallel recall load"][..]),
        ("PROOF: bake sourdough bread with a rye starter",
         "fed the starter, folded the dough four times, baked at 240C in a dutch oven",
         &["a cold kitchen slows the rise"][..]),
        ("PROOF: debug the tricycle cargo brake cable routing",
         "rerouted the cable along the frame and replaced the frayed housing",
         &["frayed housing mimics a stretched cable"][..]),
        ("PROOF: configure the SurrealDB backup schedule for the memory store",
         "enabled nightly snapshots of the database to local disk",
         &["backups must be tested by restoring them"][..]),
    ];
    for (task, action, lessons) in eps {
        let lessons: Vec<String> = lessons.iter().map(|s| s.to_string()).collect();
        engine.record_episode(task, action,
            &memory::Outcome::Success { receipts: vec!["seed".into()] },
            "seeded proof fixture", &lessons).await.unwrap();
    }
    engine.write_block("task", "proof-note",
        "The SurrealDB memory store keeps episodes across restarts; backups run nightly.", 0.9).await.unwrap();
    engine.write_block("environment", "proof-env",
        "Vancouver workshop notes: the tricycle fleet parks indoors during winter rain.", 0.6).await.unwrap();
    println!("🌱 PROOF fixture seeded: 4 episodes, 2 blocks.");
    run_counts(engine).await;
}

/// Hybrid recall from the command line: mneme recall "<query>"
async fn run_recall(engine: &MemoryEngine) {
    let query = std::env::args().nth(2).unwrap_or_else(|| "database connection problems".to_string());
    println!("🔎 Hybrid recall for: {:?}\n", query);
    match engine.recall_episodes_scored(&query, 5).await {
        Ok(results) => {
            if results.is_empty() { println!("(no episodes cleared the relevance gate)"); }
            for (ep, score) in &results {
                println!("  [{:.3}] {}", score, ep.task);
            }
        }
        Err(e) => println!("❌ episode recall failed: {}", e),
    }
    println!();
    match engine.search_blocks_scored(&query, 5).await {
        Ok(results) => {
            if results.is_empty() { println!("(no blocks cleared the relevance gate)"); }
            for (b, score) in &results {
                println!("  [{:.3}] ({}:{}) {}", score, b.kind, b.label, b.content);
            }
        }
        Err(e) => println!("❌ block search failed: {}", e),
    }
}

async fn run_quick_demo(engine: MemoryEngine) {
    println!("=== QUICK DEMO ===\n");

    // 1. Letta: Self-editable persona
    engine.edit_persona(
        "I am Mneme. I learn from every failure. I verify every claim. \
         My memory decays unless reinforced. I build skills, not prompts. \
         I run on SurrealDB. I answer to Indy."
    ).await.unwrap();
    let persona = engine.read_block("persona", "self").await.unwrap();
    println!("📝 Persona: {}", persona.unwrap_or_default());

    // 2. Voyager: Register skills (idempotent — the store persists now,
    // and idx_skill_name is UNIQUE, so skip skills that already exist)
    let mut registered = 0;
    for i in 1..=5 {
        let name = format!("skill-{}", i);
        if engine.get_skill(&name).await.ok().flatten().is_some() {
            continue;
        }
        engine.register_skill(
            &name,
            &format!("Test skill {}", i),
            &format!("echo 'executing skill {}'", i),
            "bash",
            vec![0.1 * i as f32; 16],
        ).await.unwrap();
        registered += 1;
    }
    println!("🔧 {} skills registered ({} new)", 5, registered);

    // 3. Voyager: Curriculum
    engine.add_goal("Implement vector search", 0.7, 0.9).await.unwrap();
    engine.add_goal("Wire Bonsai 8B for reflection", 0.5, 0.8).await.unwrap();
    engine.add_goal("Build verification harness", 0.8, 0.95).await.unwrap();
    println!("🎯 3 curriculum goals set");

    // 4. Ablation study — SKIPPED (needs real LLM wiring in ablation.rs)
    println!("⏭️  Ablation study skipped (todo! — wire real LLM)");

    // 5. Agent cycles with REAL Bonsai calls
    let mut agent = Agent::new(engine, "mneme-demo");
    for i in 1..=5 {
        println!("\n--- Cycle {}: demo-task-{} ---", i, i);
        let result = agent.cycle(&format!("demo-task-{}", i)).await;
        let icon = if matches!(result.outcome, memory::Outcome::Success { .. }) { "✅" } else { "❌" };
        println!("{icon} Cycle {}: {} ({:.0}ms)", result.cycle, result.task, result.duration.as_secs_f64() * 1000.0);
        // Show actual Bonsai response
        if let memory::Outcome::Success { ref receipts } = result.outcome {
            println!("   Receipts: {:?}", receipts);
        }
    }
    println!("\n📊 {}", agent.status());
}

async fn run_ablations(engine: &MemoryEngine) {
    println!("=== ABLATION STUDY ===\n");

    // Populate with skills and episodes
    for i in 1..=10 {
        engine.register_skill(&format!("abl-skill-{}", i), "ablation test skill", "echo ok", "bash", vec![0.1; 16]).await.unwrap();
    }
    for i in 1..=5 {
        engine.record_episode("ablation-test", "setup", &memory::Outcome::Success { receipts: vec!["ok".into()] }, "baseline", &[]).await.unwrap();
    }

    let runner = AblationRunner::new(engine);
    let tasks: Vec<String> = (1..=20).map(|i| format!("ablation-task-{}", i)).collect();
    let results = runner.run_ablations(&tasks).await;
    AblationRunner::print_ablation_table(&results);
}

async fn run_benchmarks(engine: &MemoryEngine) {
    println!("=== BENCHMARKS ===\n");

    let runner = BenchmarkRunner::new(engine);

    println!("Running latency benchmark (50 iterations)...");
    let latency = runner.bench_latency(50).await;

    println!("Running throughput benchmark (5 seconds)...");
    let throughput = runner.bench_throughput(5).await;

    println!("Running recall benchmark (100 queries)...");
    let recall = runner.bench_recall(100).await;

    BenchmarkRunner::print_report(&[latency, throughput, recall]);
}

async fn run_live_test(engine: MemoryEngine) {
    println!("=== LIVE TEST (30 minute) ===\n");

    // Bootstrap
    engine.edit_persona("I am Mneme on live test. I track every cycle. I report honestly.").await.unwrap();

    for i in 1..=20 {
        engine.register_skill(&format!("live-skill-{}", i), "live test skill", "echo ok", "bash", vec![0.1; 16]).await.unwrap();
    }
    for g in &["Process data", "Learn pattern", "Verify output", "Optimize loop", "Self-improve"] {
        engine.add_goal(g, 0.5, 0.7).await.unwrap();
    }

    let tasks: Vec<String> = (1..=10).map(|i| format!("live-task-{}", i)).collect();
    let agent = Agent::new(engine, "mneme-live");
    let mut test = LiveTest::new(agent, Duration::from_secs(1800), Duration::from_secs(5), tasks);

    test.run().await;
}
