//! Deterministic local text embedder — feature hashing (hashing trick).
//!
//! Why this exists: MNEME's hybrid retrieval (audit.rs HybridRetrieval)
//! needs embeddings for episodes and memory blocks, but nothing in the
//! crate could generate one — skills take caller-supplied embeddings and
//! the agent used a hardcoded `[0.1; 16]` constant as its query vector.
//! This module is the smallest real embedder that closes that gap with
//! zero external services: token + character-trigram features hashed
//! into a fixed 256-dim space with signed accumulation, L2-normalized.
//!
//! Honest scope: this is a *lexical* embedder. Cosine over hashed token
//! features captures word-level overlap and partial (trigram) matches —
//! it ranks "fix the SurrealDB connection timeout" near "SurrealDB
//! connection refused" without any substring containment — but it has no
//! neural semantics (no synonym knowledge). It is deterministic across
//! processes and restarts (FNV-1a, fixed seed constants), which stored
//! embeddings require: a vector written before a restart must mean the
//! same thing after it. std's DefaultHasher is explicitly NOT used —
//! its RandomState makes hashes differ per process.

pub const EMBED_DIM: usize = 256;

/// FNV-1a 64-bit — deterministic, seedable via the offset basis.
fn fnv1a(bytes: &[u8], seed: u64) -> u64 {
    let mut hash = seed;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn push_feature(vec: &mut [f32], feature: &str, seed: u64, weight: f32) {
    let h = fnv1a(feature.as_bytes(), seed);
    let idx = (h % EMBED_DIM as u64) as usize;
    // Sign from a high bit of an independent hash — decorrelates
    // collisions so unrelated features cancel instead of stacking.
    let sign = if fnv1a(feature.as_bytes(), seed ^ 0x9e3779b97f4a7c15) & 1 == 0 {
        1.0
    } else {
        -1.0
    };
    vec[idx] += sign * weight;
}

/// Embed text into a 256-dim L2-normalized vector.
///
/// Features: whole tokens (weight 1.0) + character trigrams of tokens
/// with length >= 3 (weight 0.5, gives partial-word matching).
/// Empty text yields the zero vector (cosine against it is 0.0).
pub fn embed(text: &str) -> Vec<f32> {
    let mut vec = vec![0.0f32; EMBED_DIM];
    let lower = text.to_lowercase();
    for token in lower.split(|c: char| !c.is_alphanumeric()) {
        if token.is_empty() {
            continue;
        }
        push_feature(&mut vec, token, 0xcbf29ce484222325, 1.0);
        let chars: Vec<char> = token.chars().collect();
        if chars.len() >= 3 {
            for w in chars.windows(3) {
                let tri: String = w.iter().collect();
                push_feature(&mut vec, &tri, 0x84222325cbf29ce4, 0.5);
            }
        }
    }
    let norm: f32 = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in vec.iter_mut() {
            *x /= norm;
        }
    }
    vec
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::MemoryEngine;

    #[test]
    fn deterministic_across_calls() {
        let a = embed("SurrealDB connection timeout on startup");
        let b = embed("SurrealDB connection timeout on startup");
        assert_eq!(a, b);
        assert_eq!(a.len(), EMBED_DIM);
    }

    #[test]
    fn unit_norm_for_nonempty_text() {
        let v = embed("voyager skill library");
        let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-5, "norm was {}", norm);
    }

    #[test]
    fn empty_text_is_zero_vector() {
        let v = embed("   ");
        assert!(v.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn related_text_scores_higher_than_unrelated() {
        let q = embed("fix the SurrealDB connection timeout");
        let near = embed("SurrealDB connection refused while starting the database");
        let far = embed("recipe for banana bread with walnuts and honey");
        let s_near = MemoryEngine::cosine_sim(&q, &near);
        let s_far = MemoryEngine::cosine_sim(&q, &far);
        assert!(
            s_near > s_far,
            "near {} should exceed far {}",
            s_near, s_far
        );
        assert!(s_near > 0.1, "near similarity too low: {}", s_near);
    }

    #[test]
    fn no_substring_needed_for_similarity() {
        // Neither text contains the other; they share no long substring,
        // yet the ranking signal must be positive (word + trigram overlap).
        let a = embed("database writes are failing");
        let b = embed("failing writes in the database layer");
        assert!(MemoryEngine::cosine_sim(&a, &b) > 0.1);
    }
}
