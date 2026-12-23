// SPDX-License-Identifier: MIT OR Apache-2.0

//! Rules for the header time bounds modeled by [`HeaderTimestamp`].
//!
//! For a header time `t`, a parent median time past `m` and a clock `n`, the lower bound is `m`
//! (exclusive) and the upper bound is `n + 7200` (inclusive):
//!
//! ```text
//! too_old(t, m)  <=>  t <= m           (violates the lower bound)
//! too_new(t, n)  <=>  t > n + 7200     (violates the upper bound)
//! ```
//!
//! # Rules
//!
//! 1. The lower bound is exclusive: `too_old(m, m)` and `!too_old(m + 1, m)`.
//! 2. The upper bound is inclusive: `!too_new(n + 7200, n)` and `too_new(n + 7201, n)`.
//! 3. The bounds enclose one interval: for `a <= b`, `too_old(b, m)` implies `too_old(a, m)`, and
//!    `too_new(a, n)` implies `too_new(b, n)`.
//! 4. The upper bound never decreases as the clock advances: for `n <= n'`, `!too_new(t, n)`
//!    implies `!too_new(t, n')`.
//! 5. The lower bound never decreases as the chain grows, if no header violates it.
//!
//! # Why these properties characterize the timestamp predicates
//!
//! Rules 1 and 3 leave a single choice for `too_old`: every time up to the lower bound is too old,
//! and every later time is not. Rules 2 and 3 do the same for `too_new` and the upper bound. Where
//! `m + 1` or `n + 7201` does not fit in a `u32`, the unit tests in `consensus.rs` fix the values,
//! and rules 3 and 4 extend them to the remaining inputs.
//!
//! Rule 5 is a consequence of `too_old`. In a full window of 11 times with median `m`, at least 6
//! are `>= m`. A new header removes at most one of them and adds a time `> m`, so at least 6 are
//! still `>= m` and so is the new median. Near genesis the window is shorter and loses no header,
//! so the same argument holds.
//!
//! # Limits
//!
//! These tests sample the rules, they do not prove them. They also do not show that the rules
//! match Bitcoin Core, or that `ChainState` applies them.

use bitcoin::constants::genesis_block;
use proptest::collection::vec;
use proptest::prelude::*;

use super::*;
use crate::extensions::HeaderExt;

/// Any `u32`, with the extremes drawn often.
fn seconds() -> impl Strategy<Value = u32> {
    prop_oneof![Just(0u32), Just(u32::MAX), any::<u32>()]
}

/// The median time past at the tip of a chain with these header times, oldest first.
fn median_time_past(times: &[u32]) -> u32 {
    // The walk stops at a header without a parent. It never checks that the hashes link up.
    let first = genesis_block(bitcoin::Network::Regtest).header;
    let child = BlockHeader {
        prev_blockhash: first.block_hash(),
        ..first
    };
    let header_at = |height: usize| BlockHeader {
        time: times[height],
        ..if height == 0 { first } else { child }
    };

    let mut ancestors = (0..times.len() - 1).rev().map(header_at);
    header_at(times.len() - 1)
        .median_time_past_with(|_| ancestors.next().ok_or(()))
        .expect("the walk stops at the first header")
}

proptest! {
    /// Rule 1. The lower bound is exclusive: the MTP itself is too old, one second later is not.
    #[test]
    fn lower_bound_is_exclusive(mtp in 0..u32::MAX) {
        prop_assert!(HeaderTimestamp::new(mtp).is_too_old(mtp));
        prop_assert!(!HeaderTimestamp::new(mtp + 1).is_too_old(mtp));
    }

    /// Rule 2. The upper bound is inclusive: two hours ahead is allowed, one second more is not.
    #[test]
    fn upper_bound_is_inclusive(now in 0..=u32::MAX - 7_201) {
        prop_assert!(!HeaderTimestamp::new(now + 7_200).is_too_new(now));
        prop_assert!(HeaderTimestamp::new(now + 7_201).is_too_new(now));
    }

    /// Rule 3. The bounds enclose one interval: every time before a too old one is too old, and
    /// every time after a too new one is too new.
    #[test]
    fn bounds_enclose_one_interval(
        a in seconds(),
        b in seconds(),
        mtp in seconds(),
        now in seconds(),
    ) {
        let earlier = HeaderTimestamp::new(a.min(b));
        let later = HeaderTimestamp::new(a.max(b));

        prop_assert!(!later.is_too_old(mtp) || earlier.is_too_old(mtp));
        prop_assert!(!earlier.is_too_new(now) || later.is_too_new(now));
    }

    /// Rule 4. The upper bound never decreases as the clock advances.
    #[test]
    fn upper_bound_never_decreases(
        time in seconds(),
        a in seconds(),
        b in seconds(),
    ) {
        let time = HeaderTimestamp::new(time);
        prop_assert!(time.is_too_new(a.min(b)) || !time.is_too_new(a.max(b)));
    }

    /// Rule 5. The lower bound, the MTP, never decreases if no header violates it.
    #[test]
    fn lower_bound_never_decreases(first in 0u32..100, candidates in vec(0u32..100, 1..60)) {
        let mut times = vec![first];
        let mut mtp = median_time_past(&times);

        for candidate in candidates {
            // Mostly small steps around the MTP, so that both outcomes are common
            let time = mtp.saturating_sub(5) + candidate % 20;
            if HeaderTimestamp::new(time).is_too_old(mtp) {
                continue;
            }
            times.push(time);

            let next = median_time_past(&times);
            prop_assert!(next >= mtp, "MTP went from {} to {}", mtp, next);
            mtp = next;
        }
    }

    #[test]
    fn median_has_the_correct_rank(
        times in vec(seconds(), 1..60),
    ) {
        let window = &times[times.len().saturating_sub(11)..];

        let m = median_time_past(&times);
        let k = window.len() / 2;

        let below = window.iter()
            .filter(|&&t| t < m)
            .count();

        let at_or_below = window.iter()
            .filter(|&&t| t <= m)
            .count();

        prop_assert!(below <= k);
        prop_assert!(at_or_below > k);
    }
}
