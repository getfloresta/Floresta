// SPDX-License-Identifier: MIT OR Apache-2.0

//! Setup for unit tests that call the RPC server directly.
//!
//! [`FakeNode`] stands in for the running node and answers `addpeeraddress`.
//! [`rpc_server`] puts it together with an empty regtest chain and wallet.

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use bitcoin::Network;
use floresta_chain::AssumeValidArg;
use floresta_chain::ChainState;
use floresta_chain::FlatChainStore;
use floresta_chain::FlatChainStoreConfig;
use floresta_chain::pruned_utreexo::merkle::ConsensusMerkle;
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

/// An empty directory for one test's chain and wallet.
pub(super) fn test_datadir(test_name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("floresta-node-{test_name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn open_regtest_chain(datadir: &Path) -> TestChain {
    // Small files: the tests need no headers past genesis.
    let config = FlatChainStoreConfig {
        block_index_size: Some(32_768),
        headers_file_size: Some(32_768),
        ..FlatChainStoreConfig::new(datadir.join("chaindata").to_string_lossy().into_owned())
    };
    let store = FlatChainStore::new(config).unwrap();
    Arc::new(ChainState::open(store, Network::Regtest, AssumeValidArg::Disabled).unwrap())
}

/// Stands in for the running node: answers every `addpeeraddress` request with
/// `added`.
pub(super) struct FakeNode {
    added: bool,
}

impl FakeNode {
    /// A node whose address manager takes every address, or refuses every one.
    pub fn adding_peer_addresses(added: bool) -> Self {
        Self { added }
    }

    /// Starts answering, and returns the handle the RPC server talks to.
    pub fn start(self) -> NodeHandle {
        let (tx, mut rx) = unbounded_channel();
        tokio::spawn(async move {
            while let Some(notification) = rx.recv().await {
                if let NodeNotification::FromUser(UserRequest::AddPeerAddress { .. }, resolve) =
                    notification
                {
                    let _ = resolve.send(NodeResponse::AddPeerAddress(self.added));
                }
            }
        });
        NodeHandle::new(tx)
    }
}

/// The RPC server of a regtest node with an empty chain and wallet.
pub(super) fn rpc_server(datadir: &Path, node: NodeHandle) -> Arc<RpcImpl<TestChain>> {
    let wallet =
        AddressCache::<KvDatabase>::new_default(datadir.join("wallet"), ConsensusMerkle).unwrap();
    Arc::new(RpcImpl {
        block_filter_storage: None,
        network: Network::Regtest,
        chain: open_regtest_chain(datadir),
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
