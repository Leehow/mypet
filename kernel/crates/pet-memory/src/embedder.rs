/// Deterministic zero-latency local dense text embedder (256-dim L2-normalized).
/// Combines Unicode character bigrams/trigrams (for CJK & code tokens) and word tokens
/// so hybrid retrieval works out-of-the-box without external embedding API latency.
pub const EMBEDDING_DIM: usize = 256;

pub fn embed_text(text: &str) -> Vec<f32> {
    let mut vec = vec![0.0_f32; EMBEDDING_DIM];
    let normalized = text.to_lowercase();

    // 1. Word-level tokens (weight 2.0)
    for token in normalized
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|t| !t.is_empty())
    {
        accumulate_hash(&mut vec, token.as_bytes(), 2.0);
    }

    // 2. Character bigrams & trigrams (handles Chinese/Japanese + fuzzy substrings)
    let chars: Vec<char> = normalized.chars().filter(|c| !c.is_whitespace()).collect();
    for window in chars.windows(2) {
        let s: String = window.iter().collect();
        accumulate_hash(&mut vec, s.as_bytes(), 1.2);
    }
    for window in chars.windows(3) {
        let s: String = window.iter().collect();
        accumulate_hash(&mut vec, s.as_bytes(), 1.0);
    }

    // L2 normalize
    let norm = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for v in &mut vec {
            *v /= norm;
        }
    }
    vec
}

fn accumulate_hash(vec: &mut [f32], bytes: &[u8], weight: f32) {
    // FNV-1a 64-bit double-hashing into signed projection buckets
    let mut h1: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x100000001b3);
    }
    let idx1 = (h1 as usize) % EMBEDDING_DIM;
    let sign1 = if ((h1 >> 32) & 1) == 0 { 1.0 } else { -1.0 };
    vec[idx1] += sign1 * weight;

    let h2 = h1.rotate_left(17).wrapping_mul(0x9e3779b97f4a7c15);
    let idx2 = (h2 as usize) % EMBEDDING_DIM;
    let sign2 = if ((h2 >> 33) & 1) == 0 { 1.0 } else { -1.0 };
    vec[idx2] += sign2 * (weight * 0.5);
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

pub fn encode_vector_blob(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for &f in v {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

pub fn decode_vector_blob(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}
