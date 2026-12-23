// SPDX-License-Identifier: MIT OR Apache-2.0

use proptest::prelude::*;

use super::*;

fn timestamp() -> impl Strategy<Value = HeaderTimestamp> {
    any::<u32>().prop_map(HeaderTimestamp::new)
}

proptest! {
    #[test]
    fn future_time_matches_the_specification(
        time in timestamp(),
        now in prop_oneof![Just(0u32), Just(u32::MAX), any::<u32>()],
    ) {
        let expected = time.value().saturating_sub(now) > 7_200;
        prop_assert_eq!(time.is_too_new(now), expected);
    }

    #[test]
    fn future_limit_is_inclusive(now in 0u32..=u32::MAX - 7_201) {
        let limit = now + 7_200;
        prop_assert!(!HeaderTimestamp::new(limit).is_too_new(now));
        prop_assert!(HeaderTimestamp::new(limit + 1).is_too_new(now));
    }

    #[test]
    fn old_time_matches_the_specification(time in timestamp(), median_time_past in any::<u32>()) {
        prop_assert_eq!(time.is_too_old(median_time_past), time.value() <= median_time_past);
    }

    #[test]
    fn timestamp_equal_to_mtp_is_too_old(time in timestamp()) {
        prop_assert!(time.is_too_old(time.value()));
    }
}
