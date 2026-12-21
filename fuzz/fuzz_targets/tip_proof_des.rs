// SPDX-License-Identifier: MIT OR Apache-2.0

#![no_main]

use bitcoin::consensus::deserialize;
use bitcoin::consensus::serialize;
use floresta_node::TipProof;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(proof) = deserialize::<TipProof>(data) else {
        return;
    };

    // Decoding consumed all of `data`, so encoding gives the same bytes back.
    assert_eq!(serialize(&proof), data);
});
