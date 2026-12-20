// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Client-side token counting (fallback when the server returns no usage).
//! Uses the o200k_base BPE; counts for other tokenizers are an approximation.

use std::sync::OnceLock;

use tiktoken_rs::CoreBPE;

fn bpe() -> &'static CoreBPE {
    static BPE: OnceLock<CoreBPE> = OnceLock::new();
    BPE.get_or_init(|| tiktoken_rs::o200k_base().expect("o200k_base tokenizer"))
}

pub fn count(text: &str) -> u64 {
    if text.is_empty() {
        return 0;
    }
    bpe().encode_ordinary(text).len() as u64
}

pub fn encode(text: &str) -> Vec<u32> {
    bpe().encode_ordinary(text)
}

pub fn decode(tokens: &[u32]) -> String {
    bpe().decode(tokens.to_vec()).unwrap_or_default()
}
