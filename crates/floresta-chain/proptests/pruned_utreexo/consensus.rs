// SPDX-License-Identifier: MIT OR Apache-2.0

use proptest::prelude::*;

use super::*;

fn timestamp() -> impl Strategy<Value = HeaderTimestamp> {
    any::<u32>().prop_map(HeaderTimestamp::new)
}

proptest! {
    #[test]
    fn timestamp_equal_to_mtp_is_too_old(time in timestamp()) {
        prop_assert!(time.is_too_old(time.value()));
    }
}
