// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tests that we can always move to a branch with more work: when the branches split at genesis,
//! when the fork headers file or the block index is full, and after reopening the store.

#![cfg(feature = "flat-chainstore")]

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use bitcoin::Amount;
use bitcoin::Block;
use bitcoin::BlockHash;
use bitcoin::CompactTarget;
use bitcoin::Network;
use bitcoin::OutPoint;
use bitcoin::Sequence;
use bitcoin::Transaction;
use bitcoin::TxIn;
use bitcoin::TxMerkleNode;
use bitcoin::TxOut;
use bitcoin::Witness;
use bitcoin::absolute::LockTime;
use bitcoin::block::Header;
use bitcoin::block::Version;
use bitcoin::constants::genesis_block;
use bitcoin::hashes::Hash;
use bitcoin::opcodes::OP_TRUE;
use bitcoin::script::Builder;
use bitcoin::transaction::Version as TxVersion;
use floresta_chain::AssumeValidArg;
use floresta_chain::BestChain;
use floresta_chain::BlockchainError;
use floresta_chain::BlockchainInterface;
use floresta_chain::ChainState;
use floresta_chain::ChainStore;
use floresta_chain::ChainstoreError;
use floresta_chain::DiskBlockHeader;
use floresta_chain::FlatChainStore;
use floresta_chain::FlatChainStoreConfig;
use floresta_chain::pruned_utreexo::UpdatableChainstate;
use rustreexo::proof::Proof;
use tempfile::TempDir;

const REGTEST_BITS: u32 = 0x207f_ffff;
const BASE_TIME: u32 = 1_716_400_000;

/// The number of slots we get from the default fork file size (10,000 headers)
const DEFAULT_FORK_SLOTS: usize = 16_384;

fn open_store(path: &Path, index: usize, headers: usize, forks: usize) -> FlatChainStore {
    FlatChainStore::new(FlatChainStoreConfig {
        block_index_size: Some(index),
        headers_file_size: Some(headers),
        fork_file_size: Some(forks),
        cache_size: Some(256),
        file_permission: Some(0o660),
        path: path.to_path_buf(),
    })
    .unwrap()
}

/// Opens a chain, making sure that the store is intact and doesn't need a reindex.
fn open_chain(path: &Path, index: usize, forks: usize) -> ChainState<FlatChainStore> {
    let store = open_store(path, index, 1_024, forks);
    ChainStore::check_integrity(&store).expect("the store should not be corrupted");
    ChainState::open(store, Network::Regtest, AssumeValidArg::Disabled).unwrap()
}

fn fork_file_len(path: &Path) -> u64 {
    fs::metadata(path.join("fork_headers.bin")).unwrap().len()
}

fn genesis_hash() -> BlockHash {
    genesis_block(Network::Regtest).block_hash()
}

fn mine(mut header: Header) -> Header {
    while header.validate_pow(header.target()).is_err() {
        header.nonce += 1;
    }
    header
}

/// Creates a header with valid proof of work. Different seeds give different headers.
fn mine_header(prev_blockhash: BlockHash, seed: u32) -> Header {
    let mut merkle_root = [0; 32];
    merkle_root[..4].copy_from_slice(&seed.to_le_bytes());

    mine(Header {
        version: Version::from_consensus(0x2000_0000),
        prev_blockhash,
        merkle_root: TxMerkleNode::from_byte_array(merkle_root),
        time: BASE_TIME + seed,
        bits: CompactTarget::from_consensus(REGTEST_BITS),
        nonce: 0,
    })
}

/// Creates `len` headers on top of `prev`, using the seeds that start at `first_seed`.
fn mine_headers(mut prev: BlockHash, len: u32, first_seed: u32) -> Vec<Header> {
    (first_seed..first_seed + len)
        .map(|seed| {
            let header = mine_header(prev, seed);
            prev = header.block_hash();
            header
        })
        .collect()
}

/// Creates `len` blocks on top of genesis that only have a coinbase.
fn mine_blocks(len: u32, branch: i64) -> Vec<Block> {
    let mut prev_blockhash = genesis_hash();
    (1..=len)
        .map(|height| {
            let coinbase = Transaction {
                version: TxVersion::TWO,
                lock_time: LockTime::ZERO,
                input: vec![TxIn {
                    previous_output: OutPoint::null(),
                    script_sig: Builder::new()
                        .push_int(i64::from(height))
                        .push_int(branch)
                        .into_script(),
                    sequence: Sequence::MAX,
                    witness: Witness::new(),
                }],
                output: vec![TxOut {
                    value: Amount::from_sat(5_000_000_000),
                    script_pubkey: Builder::new().push_opcode(OP_TRUE).into_script(),
                }],
            };

            let mut block = Block {
                header: Header {
                    version: Version::from_consensus(0x2000_0000),
                    prev_blockhash,
                    merkle_root: TxMerkleNode::all_zeros(),
                    time: BASE_TIME + height,
                    bits: CompactTarget::from_consensus(REGTEST_BITS),
                    nonce: 0,
                },
                txdata: vec![coinbase],
            };
            block.header.merkle_root = block.compute_merkle_root().unwrap();
            block.header = mine(block.header);
            prev_blockhash = block.block_hash();
            block
        })
        .collect()
}

fn accept_all(chain: &ChainState<FlatChainStore>, headers: &[Header]) {
    for header in headers {
        chain.accept_header(*header).unwrap();
    }
}

fn connect(chain: &ChainState<FlatChainStore>, block: &Block) {
    chain
        .connect_block(block, Proof::default(), HashMap::new(), Vec::new())
        .unwrap();
}

/// Asserts that `headers`, which start at `first_height`, are the end of our best chain.
fn assert_best_chain(chain: &ChainState<FlatChainStore>, first_height: u32, headers: &[Header]) {
    let mut height = first_height;
    for header in headers {
        let hash = header.block_hash();
        assert_eq!(chain.get_block_hash(height).unwrap(), hash);
        assert_eq!(chain.get_block_height(&hash).unwrap(), Some(height));
        height += 1;
    }

    let tip = headers.last().unwrap().block_hash();
    assert_eq!(chain.get_best_block().unwrap(), (height - 1, tip));
    assert_eq!(chain.get_block_hash(0).unwrap(), genesis_hash());
    assert_eq!(chain.get_block_height(&genesis_hash()).unwrap(), Some(0));
}

#[test]
fn reorg_across_genesis_succeeds_and_persists_across_reopen() {
    let dir = TempDir::new().unwrap();
    let alt = mine_blocks(1, 100);
    let honest = mine_blocks(4, 200);
    let headers: Vec<Header> = honest.iter().map(|block| block.header).collect();

    // Validate the alternative block 1, so that the reorg also has to undo it
    let chain = open_chain(dir.path(), 4_096, 64);
    chain.accept_header(alt[0].header).unwrap();
    connect(&chain, &alt[0]);
    chain.flush().unwrap();
    drop(chain);

    // A node that is already on the alternative branch must recover after a restart
    let chain = open_chain(dir.path(), 4_096, 64);
    accept_all(&chain, &headers[..3]);
    assert_best_chain(&chain, 1, &headers[..3]);
    assert_eq!(
        chain.get_fork_point(alt[0].block_hash()).unwrap(),
        genesis_hash()
    );

    // Nothing in the new branch is validated yet
    assert_eq!(chain.get_validation_index().unwrap(), 0);
    assert_eq!(chain.acc().leaves, 0);

    for block in &honest[..3] {
        connect(&chain, block);
    }
    assert_eq!(chain.get_validation_index().unwrap(), 3);
    let acc = chain.acc();
    chain.flush().unwrap();
    drop(chain);

    let chain = open_chain(dir.path(), 4_096, 64);
    assert_best_chain(&chain, 1, &headers[..3]);
    assert_eq!(chain.get_validation_index().unwrap(), 3);
    assert_eq!(chain.acc(), acc);

    chain.accept_header(headers[3]).unwrap();
    connect(&chain, &honest[3]);
    assert_best_chain(&chain, 1, &headers);
    assert_eq!(chain.get_validation_index().unwrap(), 4);
}

#[test]
fn reorg_succeeds_when_fork_file_is_full_and_persists_across_reopen() {
    const INDEX_SIZE: usize = 131_072;
    const FORK_FILE_SIZE: usize = 10_000; // Rounded up to `DEFAULT_FORK_SLOTS`
    const BRANCH_LEN: u32 = 32;

    let dir = TempDir::new().unwrap();
    let main = mine_headers(genesis_hash(), 40, 0);
    // Splits after height 37, so the reorg moves three headers to the fork file
    let honest = mine_headers(main[36].block_hash(), 5, 1_000);

    let chain = open_chain(dir.path(), INDEX_SIZE, FORK_FILE_SIZE);
    accept_all(&chain, &main);

    // Use every slot, with side branches that never get more work than the main chain
    for branch in 0..DEFAULT_FORK_SLOTS as u32 / BRANCH_LEN {
        let first_seed = 10_000 + branch * BRANCH_LEN;
        let headers = mine_headers(main[0].block_hash(), BRANCH_LEN, first_seed);
        accept_all(&chain, &headers);
    }
    assert_best_chain(&chain, 1, &main);
    let full_len = fork_file_len(dir.path());

    // A node that already has a full file must recover after a restart
    chain.flush().unwrap();
    drop(chain);
    let chain = open_chain(dir.path(), INDEX_SIZE, FORK_FILE_SIZE);

    accept_all(&chain, &honest[..4]);
    assert_best_chain(&chain, 38, &honest[..4]);
    assert_eq!(fork_file_len(dir.path()), 2 * full_len);
    assert!(chain.get_warnings().is_empty());

    chain.flush().unwrap();
    drop(chain);
    let chain = open_chain(dir.path(), INDEX_SIZE, FORK_FILE_SIZE);

    // The slots we added are still there
    assert_eq!(fork_file_len(dir.path()), 2 * full_len);
    assert_best_chain(&chain, 38, &honest[..4]);
    let old_tip = main[39].block_hash();
    assert!(chain.get_chain_tips().unwrap().contains(&old_tip));
    assert_eq!(
        chain.get_fork_point(old_tip).unwrap(),
        main[36].block_hash()
    );

    chain.accept_header(honest[4]).unwrap();
    assert_best_chain(&chain, 38, &honest);
}

#[test]
fn reorg_from_genesis_with_branches_longer_than_fork_file() {
    const FORK_SLOTS: usize = 64;

    let dir = TempDir::new().unwrap();
    let alt = mine_headers(genesis_hash(), 102, 0);
    let honest = mine_headers(genesis_hash(), 101, 1_000);

    let chain = open_chain(dir.path(), 4_096, FORK_SLOTS);
    let initial_len = fork_file_len(dir.path());

    // Both branches are longer than the whole fork file
    accept_all(&chain, &alt[..100]);
    accept_all(&chain, &honest);
    assert_best_chain(&chain, 1, &honest);
    assert!(fork_file_len(dir.path()) > initial_len);

    chain.flush().unwrap();
    drop(chain);

    // The abandoned branch is complete, so we can go back to it if it gets more work
    let chain = open_chain(dir.path(), 4_096, FORK_SLOTS);
    assert_best_chain(&chain, 1, &honest);
    accept_all(&chain, &alt[100..]);
    assert_best_chain(&chain, 1, &alt);

    chain.flush().unwrap();
    drop(chain);
    let chain = open_chain(dir.path(), 4_096, FORK_SLOTS);
    assert_best_chain(&chain, 1, &alt);
}

#[test]
fn save_header_does_not_poison_cache_on_error() {
    let genesis = genesis_block(Network::Regtest).header;
    let headers = mine_headers(genesis_hash(), 33, 0);

    // A main chain header that doesn't fit in the headers file
    let dir = TempDir::new().unwrap();
    let mut store = open_store(dir.path(), 64, 1, 32);
    store
        .save_header(&DiskBlockHeader::FullyValid(genesis, 0))
        .unwrap();
    store.update_block_index(0, genesis_hash()).unwrap();
    assert!(matches!(
        store.save_header(&DiskBlockHeader::HeadersOnly(headers[0], 1)),
        Err(ChainstoreError::FullIndex)
    ));
    assert_eq!(store.get_header(&headers[0].block_hash()).unwrap(), None);

    // A fork header, once fork headers use half of the block index
    for header in &headers[..32] {
        store
            .save_header(&DiskBlockHeader::InFork(*header, 1))
            .unwrap();
    }
    assert!(matches!(
        store.save_header(&DiskBlockHeader::InFork(headers[32], 1)),
        Err(ChainstoreError::FullIndex)
    ));
    assert_eq!(store.get_header(&headers[32].block_hash()).unwrap(), None);

    // A header that was written, but doesn't fit in the block index
    let dir = TempDir::new().unwrap();
    let mut store = open_store(dir.path(), 2, 32, 32);
    store
        .save_header(&DiskBlockHeader::FullyValid(genesis, 0))
        .unwrap();
    for (height, header) in [(1, headers[0]), (2, headers[1])] {
        store
            .save_header(&DiskBlockHeader::HeadersOnly(header, height))
            .unwrap();
        let result = store.update_block_index(height, header.block_hash());
        assert_eq!(result.is_ok(), height == 1);
    }
    assert!(
        store
            .get_header(&headers[0].block_hash())
            .unwrap()
            .is_some()
    );
    assert_eq!(store.get_header(&headers[1].block_hash()).unwrap(), None);
}

#[test]
fn a_header_we_cannot_store_does_not_become_our_tip() {
    // Only genesis and the first three blocks fit in the headers file
    let dir = TempDir::new().unwrap();
    let store = open_store(dir.path(), 64, 4, 32);
    let chain = ChainState::open(store, Network::Regtest, AssumeValidArg::Disabled).unwrap();
    let main = mine_headers(genesis_hash(), 4, 0);
    let alt = mine_headers(main[0].block_hash(), 3, 100);

    accept_all(&chain, &main[..3]);
    assert!(matches!(
        chain.accept_header(main[3]),
        Err(BlockchainError::Database(_))
    ));
    assert_best_chain(&chain, 1, &main[..3]);

    // The same, but for a header that would cause a reorg
    accept_all(&chain, &alt[..2]);
    assert!(matches!(
        chain.accept_header(alt[2]),
        Err(BlockchainError::Database(_))
    ));
    assert_best_chain(&chain, 1, &main[..3]);
    // Our branch is still the active one
    assert_eq!(
        chain.get_fork_point(main[2].block_hash()).unwrap(),
        main[1].block_hash()
    );
}

#[test]
fn reorg_succeeds_when_block_index_is_full() {
    // One bucket is always empty, and genesis doesn't take any, so 15 headers fit
    const INDEX_SIZE: usize = 16;

    let dir = TempDir::new().unwrap();
    let main = mine_headers(genesis_hash(), 10, 0);
    // Splits after height 7
    let honest = mine_headers(main[6].block_hash(), 5, 1_000);
    let main_tip = main[9].block_hash();
    let honest_tip = honest[3].block_hash();

    // Use 14 buckets, so that only the header that causes the reorg fits
    let chain = open_chain(dir.path(), INDEX_SIZE, 64);
    accept_all(&chain, &main);
    accept_all(&chain, &mine_headers(main[0].block_hash(), 1, 2_000));
    accept_all(&chain, &honest[..3]);
    assert_best_chain(&chain, 1, &main);

    // The new tip takes the last bucket, and then we update the rest of its branch
    chain.accept_header(honest[3]).unwrap();
    assert_best_chain(&chain, 8, &honest[..4]);

    // The index is now full, but every header in this reorg is already there
    chain.switch_chain(main_tip).unwrap();
    assert_best_chain(&chain, 1, &main);

    // This one would need a new bucket, so it must fail before we change anything
    assert!(matches!(
        chain.accept_header(honest[4]),
        Err(BlockchainError::Database(_))
    ));
    assert_best_chain(&chain, 1, &main);
    assert_eq!(
        chain.get_fork_point(main_tip).unwrap(),
        main[8].block_hash()
    );
    assert_eq!(
        chain.get_fork_point(honest_tip).unwrap(),
        main[6].block_hash()
    );

    chain.switch_chain(honest_tip).unwrap();
    chain.flush().unwrap();
    drop(chain);

    let chain = open_chain(dir.path(), INDEX_SIZE, 64);
    assert_best_chain(&chain, 8, &honest[..4]);
}

#[test]
fn low_work_headers_cannot_use_the_space_of_an_ordinary_fork() {
    let genesis = genesis_block(Network::Regtest).header;
    // The store doesn't check the proof of work, so there's no need to mine these
    let with_bits = |bits: u32, nonce: u32| Header {
        prev_blockhash: genesis_hash(),
        bits: CompactTarget::from_consensus(bits),
        nonce,
        ..genesis
    };

    let best = with_bits(0x1d00_ffff, 0);
    let dir = TempDir::new().unwrap();
    let mut store = open_store(dir.path(), 256, 32, 16);
    store
        .save_header(&DiskBlockHeader::FullyValid(genesis, 0))
        .unwrap();
    store
        .save_header(&DiskBlockHeader::HeadersOnly(best, 1))
        .unwrap();
    store.update_block_index(1, best.block_hash()).unwrap();
    store
        .save_height(&BestChain {
            best_block: best.block_hash(),
            depth: 1,
            validation_index: genesis_hash(),
            alternative_tips: Vec::new(),
        })
        .unwrap();

    // Low-work headers can take 1/16 of the block index, and nothing more
    for nonce in 0..16 {
        let header = with_bits(REGTEST_BITS, nonce);
        store
            .save_header(&DiskBlockHeader::InFork(header, 1))
            .unwrap();
    }
    assert!(matches!(
        store.save_header(&DiskBlockHeader::InFork(with_bits(REGTEST_BITS, 16), 1)),
        Err(ChainstoreError::FullIndex)
    ));

    // The same work as our best block, and the lowest work that one retarget allows
    for bits in [0x1d00_ffff, 0x1d03_fffc] {
        let header = with_bits(bits, 1);
        store
            .save_header(&DiskBlockHeader::InFork(header, 1))
            .unwrap();
        assert!(store.get_header(&header.block_hash()).unwrap().is_some());
    }

    // We can always change the state of a header we have
    store
        .save_header(&DiskBlockHeader::InvalidChain(with_bits(REGTEST_BITS, 0)))
        .unwrap();
}

#[test]
fn ordinary_forks_keep_working() {
    let dir = TempDir::new().unwrap();
    let common = mine_header(genesis_hash(), 0);
    let alt = mine_headers(common.block_hash(), 2, 100);
    let honest = mine_headers(common.block_hash(), 3, 200);

    let chain = open_chain(dir.path(), 4_096, 64);
    chain.accept_header(common).unwrap();
    accept_all(&chain, &alt);

    // Less work, and then the same work: we stay where we are
    accept_all(&chain, &honest[..2]);
    assert_best_chain(&chain, 2, &alt);

    // A header with an unknown parent, and one with the wrong difficulty
    let orphan = mine_header(BlockHash::from_byte_array([1; 32]), 300);
    let wrong_bits = mine(Header {
        bits: CompactTarget::from_consensus(0x207f_fffe),
        ..mine_header(common.block_hash(), 301)
    });
    for header in [orphan, wrong_bits] {
        assert!(chain.accept_header(header).is_err());
        assert!(matches!(
            chain.get_block_header(&header.block_hash()),
            Err(BlockchainError::BlockNotPresent)
        ));
    }

    chain.accept_header(honest[2]).unwrap();
    assert_best_chain(&chain, 2, &honest);
    assert_eq!(
        chain.get_fork_point(alt[1].block_hash()).unwrap(),
        common.block_hash()
    );
}
