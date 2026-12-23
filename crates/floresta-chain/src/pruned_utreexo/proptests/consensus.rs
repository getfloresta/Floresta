// SPDX-License-Identifier: MIT OR Apache-2.0

//! Properties of the block header time rules: a header is acceptable when
//! `MTP(parent) < time <= now + 2h`.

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
    /// The lower end is exclusive: the MTP itself is too old, one second later is not.
    #[test]
    fn mtp_is_the_last_time_too_old(mtp in 0..u32::MAX) {
        prop_assert!(HeaderTimestamp::new(mtp).is_too_old(mtp));
        prop_assert!(!HeaderTimestamp::new(mtp + 1).is_too_old(mtp));
    }

    /// The upper end is inclusive: exactly two hours ahead is allowed, one second more is not.
    #[test]
    fn two_hours_ahead_is_the_last_time_allowed(now in 0..=u32::MAX - 7_201) {
        prop_assert!(!HeaderTimestamp::new(now + 7_200).is_too_new(now));
        prop_assert!(HeaderTimestamp::new(now + 7_201).is_too_new(now));
    }

    /// A header that is not too new stays that way as the clock advances.
    #[test]
    fn advancing_the_clock_never_makes_a_header_too_new(
        time in seconds(),
        a in seconds(),
        b in seconds(),
    ) {
        let time = HeaderTimestamp::new(time);
        prop_assert!(time.is_too_new(a.min(b)) || !time.is_too_new(a.max(b)));
    }

    /// If a time is too old, so is every earlier one. If it is too new, so is every later one.
    #[test]
    fn acceptable_times_form_one_interval(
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

    /// Accepting only headers that are not too old means the MTP never decreases.
    #[test]
    fn mtp_never_decreases(first in 0u32..100, candidates in vec(0u32..100, 1..60)) {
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
}
