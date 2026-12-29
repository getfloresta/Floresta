// SPDX-License-Identifier: MIT OR Apache-2.0

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bitcoin::BlockHash;
    use bitcoin::Network;
    use bitcoin::constants::genesis_block;
    use floresta_chain::ChainState;
    use floresta_chain::FlatChainStore;
    use floresta_chain::pruned_utreexo::BlockchainInterface;
    use floresta_common::acchashes;
    use floresta_common::prelude::HashMap;
    use rustreexo::node_hash::BitcoinNodeHash;
    use rustreexo::stump::Stump;
    use tokio::sync::mpsc::unbounded_channel;

    use crate::node::InflightRequests;
    use crate::node::PeerStatus;
    use crate::node::UtreexoNode;
    use crate::node::chain_selector_ctx::ChainSelector;
    use crate::p2p_wire::tests::utils::PeerData;
    use crate::p2p_wire::tests::utils::SetupNodeArgs;
    use crate::p2p_wire::tests::utils::create_false_acc;
    use crate::p2p_wire::tests::utils::regtest_header;
    use crate::p2p_wire::tests::utils::setup_node;
    use crate::p2p_wire::tests::utils::setup_sync_node;
    use crate::p2p_wire::tests::utils::signet_blocks;
    use crate::p2p_wire::tests::utils::signet_headers;
    use crate::p2p_wire::tests::utils::signet_roots;
    const STARTING_LIE_BLOCK_HEIGHT: usize = 30;

    pub const NUM_BLOCKS: usize = 120;

    type TestChain = Arc<ChainState<FlatChainStore>>;
    type TestNode = UtreexoNode<TestChain, ChainSelector>;

    /// A regtest chain-selector node with a single simulated peer (id 0) and no headers, so
    /// we can call `handle_headers` directly and inspect how the peer is treated afterwards
    fn setup_chain_selector_node(datadir: String) -> (TestNode, TestChain) {
        let peer = PeerData::new(Vec::new(), HashMap::new(), HashMap::new());
        let args = SetupNodeArgs::new(vec![peer], false, Network::Regtest, datadir, 0);
        let node = setup_node::<ChainSelector>(args);
        let chain = node.chain.clone();

        (node, chain)
    }

    #[tokio::test]
    async fn time_too_new_header_does_not_ban_peer() {
        let datadir = format!("./tmp-db/{}.chain_selector", rand::random::<u32>());
        let (mut node, chain) = setup_chain_selector_node(datadir);

        let genesis = genesis_block(Network::Regtest).header;

        // Two valid headers, then one too far in the future. The chain checks the header
        // times against the system clock, so any timestamp far beyond any realistic clock
        // (here, mid 2094) triggers the rule
        let header1 = regtest_header(genesis.block_hash(), genesis.time + 600);
        let header2 = regtest_header(header1.block_hash(), genesis.time + 1200);
        let too_new = regtest_header(header2.block_hash(), 3_930_000_000);

        // Read the node's requests to the peer
        let (requests_tx, mut requests) = unbounded_channel();
        node.peers.get_mut(&0).unwrap().channel = requests_tx;

        node.handle_headers(0, vec![header1, header2, too_new])
            .await
            .unwrap();

        // The valid prefix of the batch is accepted, and the peer is not punished: the
        // too-new header may become valid later, or our own clock may be at fault
        assert_eq!(
            chain.get_best_block().unwrap(),
            (2, header2.block_hash()),
            "should accept the valid headers before the too-new one"
        );
        assert_eq!(
            node.peers.get(&0).unwrap().state,
            PeerStatus::Ready,
            "a too-new header must not ban the peer"
        );

        // Like Core, no more headers are asked right away: they would bring the same header
        // back. The periodic check asks again from our tip after `REQUEST_TIMEOUT`.
        assert!(
            requests.try_recv().is_err(),
            "should not ask for more headers after a too-new one"
        );
        assert!(!node.inflight.contains_key(&InflightRequests::Headers));
    }

    #[tokio::test]
    async fn time_too_old_header_bans_peer() {
        let datadir = format!("./tmp-db/{}.chain_selector", rand::random::<u32>());
        let (mut node, chain) = setup_chain_selector_node(datadir);

        // A timestamp equal to the previous MTP (the genesis time here) is a permanent
        // consensus failure, so the peer serving it gets banned
        let genesis = genesis_block(Network::Regtest).header;
        let too_old = regtest_header(genesis.block_hash(), genesis.time);

        // Not asserting the result: after the ban the handler still asks for more headers and
        // fails with no peers left, which is the existing handling, not part of this change
        let _ = node.handle_headers(0, vec![too_old]).await;

        assert_eq!(chain.get_best_block().unwrap().0, 0, "tip must not move");
        assert_eq!(
            node.peers.get(&0).unwrap().state,
            PeerStatus::Banned,
            "a too-old header must ban the peer"
        );
    }

    #[tokio::test]
    async fn two_peers_one_lying() {
        let datadir = format!("./tmp-db/{}.chain_selector", rand::random::<u32>());
        let headers = signet_headers();
        let blocks = signet_blocks();
        let true_accs = signet_roots();

        let mut false_accs = true_accs.clone();

        // We will invalidate headers in the range `STARTING_LIE_BLOCK_HEIGHT..NUM_BLOCKS`
        let invalid_accs_iter = headers
            .iter()
            .enumerate()
            .take(NUM_BLOCKS)
            .skip(STARTING_LIE_BLOCK_HEIGHT);

        for (i, header) in invalid_accs_iter {
            false_accs.insert(header.block_hash(), create_false_acc(i));
        }

        let peers = vec![
            PeerData::new(headers.clone(), blocks.clone(), true_accs),
            PeerData::new(headers.clone(), blocks, false_accs),
        ];
        let args = SetupNodeArgs::new(peers, true, Network::Signet, datadir, NUM_BLOCKS);

        let chain = setup_sync_node(args).await;
        let best_block = chain.get_best_block().unwrap();
        assert_eq!(best_block.1, headers[NUM_BLOCKS].block_hash());

        // The data for this accumulator is taken from the signet
        // files. Leaves are the utxos in the set, but here it only has
        // coinbase transactions, thus the leaves and the `num_blocks`
        // are equal.
        let expected_acc = Stump {
            leaves: 120,
            roots: acchashes![
                "fbbff1a533f80135a0cb222859297792d5c9d1cec801a2793ac15184905e672c",
                "42554b3aab845bf18397188fc21f1f39cfc742f36bdb1aae70dd60a39c1fd9b9",
                "2782a7bd0f93d57efb8611c90d41a94d520bceded1fc6c0050b4133db24a15d0",
                "d86dbb6f4c3c258e6a83ae0f349cbee695b10b2b677a02f12e5aefac04d368c9"
            ]
            .to_vec(),
        };
        assert_eq!(chain.acc(), expected_acc);
    }

    #[tokio::test]
    async fn ten_peers_one_honest() {
        let datadir = format!("./tmp-db/{}.chain_selector", rand::random::<u32>());
        let headers = signet_headers();
        let blocks = signet_blocks();
        let true_accs = signet_roots();
        let mut false_accs_array: Vec<HashMap<BlockHash, Vec<u8>>> = Vec::new();

        for i in 0..9 {
            let mut false_accs = true_accs.clone();
            for (j, header) in headers.iter().enumerate().take(NUM_BLOCKS).skip(i * 2) {
                false_accs.insert(header.block_hash(), create_false_acc(j));
            }
            false_accs_array.push(false_accs);
        }

        let mut peers = Vec::new();
        for _ in 0..9 {
            let peer = PeerData::new(
                headers.clone(),
                blocks.clone(),
                false_accs_array.pop().unwrap(),
            );
            peers.push(peer);
        }

        peers.push(PeerData::new(headers.clone(), blocks, true_accs));
        let args = SetupNodeArgs::new(peers, true, Network::Signet, datadir, NUM_BLOCKS);

        let chain = setup_sync_node(args).await;
        let best_block = chain.get_best_block().unwrap();
        assert_eq!(best_block.1, headers[NUM_BLOCKS].block_hash());

        // The data for this accumulator is taken from the signet
        // files. Leaves are the utxos in the set, but here it only has
        // coinbase transactions, thus the leaves and the `num_blocks`
        // are equal.
        let expected_acc = Stump {
            leaves: 120,
            roots: acchashes![
                "fbbff1a533f80135a0cb222859297792d5c9d1cec801a2793ac15184905e672c",
                "42554b3aab845bf18397188fc21f1f39cfc742f36bdb1aae70dd60a39c1fd9b9",
                "2782a7bd0f93d57efb8611c90d41a94d520bceded1fc6c0050b4133db24a15d0",
                "d86dbb6f4c3c258e6a83ae0f349cbee695b10b2b677a02f12e5aefac04d368c9"
            ]
            .to_vec(),
        };
        assert_eq!(chain.acc(), expected_acc);
    }
}
