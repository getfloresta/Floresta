// SPDX-License-Identifier: MIT OR Apache-2.0

//! Setup for unit tests that call the RPC server directly.
//!
//! [`RegtestChain`] is a real regtest chain, with the compact block filter of
//! every block stored. [`FakeNode`] stands in for the running node and answers
//! block requests. [`rpc_server`] puts them together with an empty wallet.

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use bitcoin::Amount;
use bitcoin::Block;
use bitcoin::BlockHash;
use bitcoin::Network;
use bitcoin::OutPoint;
use bitcoin::ScriptBuf;
use bitcoin::Sequence;
use bitcoin::Transaction;
use bitcoin::TxIn;
use bitcoin::TxMerkleNode;
use bitcoin::TxOut;
use bitcoin::Witness;
use bitcoin::absolute::LockTime;
use bitcoin::bip158;
use bitcoin::bip158::BlockFilter;
use bitcoin::block::Header;
use bitcoin::block::Version as BlockVersion;
use bitcoin::blockdata::constants::genesis_block;
use bitcoin::hashes::Hash;
use bitcoin::transaction::Version as TxVersion;
use floresta_chain::AssumeValidArg;
use floresta_chain::ChainState;
use floresta_chain::FlatChainStore;
use floresta_chain::FlatChainStoreConfig;
use floresta_chain::pruned_utreexo::IBDState;
use floresta_chain::pruned_utreexo::UpdatableChainstate;
use floresta_chain::pruned_utreexo::merkle::ConsensusMerkle;
use floresta_compact_filters::flat_filters_store::FlatFiltersStore;
use floresta_compact_filters::network_filters::NetworkFilters;
use floresta_watch_only::AddressCache;
use floresta_watch_only::kv_database::KvDatabase;
use floresta_wire::node::NodeNotification;
use floresta_wire::node_handle::NodeHandle;
use floresta_wire::node_handle::NodeResponse;
use floresta_wire::node_handle::UserRequest;
use tokio::sync::RwLock;
use tokio::sync::mpsc::unbounded_channel;

use super::server::RpcImpl;

pub(super) type TestChain = Arc<ChainState<FlatChainStore>>;
pub(super) type TestFilters = Arc<NetworkFilters<FlatFiltersStore>>;

/// An empty directory for one test's chain, filters and wallet.
pub(super) fn test_datadir(test_name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("floresta-node-{test_name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A regtest chain out of IBD, whose blocks hold a single coinbase each.
pub(super) struct RegtestChain {
    pub chain: TestChain,
    pub filters: TestFilters,
    /// The blocks on top of genesis: `blocks[0]` is at height 1.
    pub blocks: Vec<Block>,
}

impl RegtestChain {
    /// Mines `count` blocks on top of genesis, all paying to `script`.
    ///
    /// The chain keeps only their headers, like a pruned node. Their filters
    /// are stored, so filter lookups can match them.
    pub fn mine(datadir: &Path, count: u32, script: &ScriptBuf) -> Self {
        let chain = open_regtest_chain(datadir);
        let filters = Arc::new(NetworkFilters::new(FlatFiltersStore::new(
            datadir.join("cfilters"),
        )));

        let mut tip = genesis_block(Network::Regtest).header;
        let mut blocks = Vec::new();
        for height in 1..=count {
            let block = coinbase_only_block(&tip, height, script);
            chain.accept_header(block.header).unwrap();
            filters.push_filter(filter_of(&block), height).unwrap();
            tip = block.header;
            blocks.push(block);
        }
        chain.update_ibd(IBDState::Done);

        Self {
            chain,
            filters,
            blocks,
        }
    }

    pub fn block_at(&self, height: u32) -> &Block {
        &self.blocks[height as usize - 1]
    }

    pub fn tip(&self) -> &Block {
        self.blocks.last().unwrap()
    }
}

fn open_regtest_chain(datadir: &Path) -> TestChain {
    // Small files: the tests only need a few headers.
    let config = FlatChainStoreConfig {
        block_index_size: Some(32_768),
        headers_file_size: Some(32_768),
        ..FlatChainStoreConfig::new(datadir.join("chaindata").to_string_lossy().into_owned())
    };
    let store = FlatChainStore::new(config).unwrap();
    Arc::new(ChainState::open(store, Network::Regtest, AssumeValidArg::Disabled).unwrap())
}

/// A block on top of `prev` whose only transaction is a coinbase paying 50 BTC
/// to `script`, with enough work for regtest.
pub(super) fn coinbase_only_block(prev: &Header, height: u32, script: &ScriptBuf) -> Block {
    let mut block = Block {
        header: Header {
            version: BlockVersion::ONE,
            prev_blockhash: prev.block_hash(),
            merkle_root: TxMerkleNode::all_zeros(),
            time: prev.time + 1,
            bits: prev.bits,
            nonce: 0,
        },
        txdata: vec![coinbase(height, script)],
    };
    block.header.merkle_root = block.compute_merkle_root().unwrap();
    while block.header.validate_pow(block.header.target()).is_err() {
        block.header.nonce += 1;
    }
    block
}

/// The height in the input makes every coinbase, and so every block, unique. An
/// extra push keeps the script sig at least 2 bytes long, as consensus requires,
/// at heights 1 to 16 too.
fn coinbase(height: u32, script: &ScriptBuf) -> Transaction {
    Transaction {
        version: TxVersion::ONE,
        lock_time: LockTime::ZERO,
        input: vec![TxIn {
            previous_output: OutPoint::null(),
            script_sig: ScriptBuf::builder()
                .push_int(i64::from(height))
                .push_opcode(bitcoin::opcodes::OP_0)
                .into_script(),
            sequence: Sequence::MAX,
            witness: Witness::new(),
        }],
        output: vec![TxOut {
            value: Amount::from_int_btc(50),
            script_pubkey: script.clone(),
        }],
    }
}

/// The BIP 158 filter of a block that spends nothing, so no prevout is looked up.
fn filter_of(block: &Block) -> BlockFilter {
    let no_spends = |o: &OutPoint| Err::<ScriptBuf, _>(bip158::Error::UtxoMissing(*o));
    BlockFilter::new_script_filter(block, no_spends).unwrap()
}

/// Stands in for the running node: answers block requests from the blocks it
/// was given, and with `None` for any other hash.
pub(super) struct FakeNode {
    blocks: HashMap<BlockHash, Block>,
}

impl FakeNode {
    /// A node that has `blocks`, each under its own hash.
    pub fn with_blocks(blocks: &[Block]) -> Self {
        let blocks = blocks.iter().map(|b| (b.block_hash(), b.clone())).collect();
        Self { blocks }
    }

    /// A node that has no block at all.
    pub fn without_blocks() -> Self {
        Self::with_blocks(&[])
    }

    /// A node that answers a request for `requested` with `served`.
    pub fn serving_instead(requested: BlockHash, served: Block) -> Self {
        Self {
            blocks: HashMap::from([(requested, served)]),
        }
    }

    /// Starts answering, and returns the handle the RPC server talks to.
    pub fn start(self) -> NodeHandle {
        let (tx, mut rx) = unbounded_channel();
        tokio::spawn(async move {
            while let Some(notification) = rx.recv().await {
                if let NodeNotification::FromUser(UserRequest::Block(hash), resolve) = notification
                {
                    let block = self.blocks.get(&hash).cloned();
                    let _ = resolve.send(NodeResponse::Block(block));
                }
            }
        });
        NodeHandle::new(tx)
    }

    /// The handle of a node that is gone: every request is dropped unanswered.
    pub fn gone() -> NodeHandle {
        let (tx, _) = unbounded_channel();
        NodeHandle::new(tx)
    }
}

/// The RPC server of a regtest node with an empty wallet.
pub(super) fn rpc_server(
    datadir: &Path,
    regtest: &RegtestChain,
    node: NodeHandle,
) -> Arc<RpcImpl<TestChain>> {
    let wallet =
        AddressCache::<KvDatabase>::new_default(datadir.join("wallet"), ConsensusMerkle).unwrap();
    Arc::new(RpcImpl {
        block_filter_storage: Some(regtest.filters.clone()),
        network: Network::Regtest,
        chain: regtest.chain.clone(),
        wallet: Arc::new(wallet),
        node,
        kill_signal: Arc::new(RwLock::new(false)),
        inflight: Arc::new(RwLock::new(HashMap::new())),
        log_path: datadir.join("debug.log"),
        start_time: Instant::now(),
        user_agent: String::new(),
        proxy: None,
        default_connection_is_v2: false,
    })
}
