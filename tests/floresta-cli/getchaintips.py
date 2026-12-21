# SPDX-License-Identifier: MIT OR Apache-2.0

"""
floresta_cli_getchaintips.py

Functional tests for `getchaintips`. Verifies the RPC returns correct chain tip
information for both a single-tip chain and after a chain reorganization that
produces multiple tips.

The genesis and single-tip tests share a single set of class-scoped nodes.
The reorg test uses its own function-scoped two-node network so that reorg
synchronisation is reliable (matching the proven pattern in reorg_chain.py).
"""

import pytest
from test_framework.constants import GENESIS_BLOCK_HASH
from test_framework.util import wait_until

# pylint: disable=redefined-outer-name

MINE_BLOCKS = 10


def wait_for_validation(florestad):
    """
    Wait until florestad validated every header it has. The active tip is the
    last validated block, as in Bitcoin Core, and the sync waits compare
    header heights only.
    """

    def validated_all():
        info = florestad.rpc.get_blockchain_info()
        return info["blocks"] == info["headers"]

    wait_until(validated_all)


def assert_active_tip(tip, expected_height, expected_hash):
    """Assert a tip entry has active status with the expected height and hash."""
    assert tip["status"] == "active"
    assert tip["branchlen"] == 0
    assert tip["height"] == expected_height
    assert tip["hash"] == expected_hash


@pytest.fixture(scope="class")
def setup_nodes(
    shared_setup_logging,
    shared_florestad_bitcoind_utreexod_with_chain,
):
    """Set up logging and the three-node network synced to MINE_BLOCKS blocks."""
    return shared_setup_logging, shared_florestad_bitcoind_utreexod_with_chain(
        MINE_BLOCKS
    )


@pytest.mark.rpc
class TestGetChainTips:
    """Tests for the getchaintips RPC command."""

    def test_at_genesis(self, shared_florestad_node):
        """
        At genesis (no blocks mined), getchaintips should return a single
        active tip at height 0 with the genesis block hash.
        """
        tips = shared_florestad_node.rpc.get_chain_tips()

        assert isinstance(tips, list)
        assert len(tips) == 1
        assert_active_tip(tips[0], 0, GENESIS_BLOCK_HASH)

    def test_single_tip(self, setup_nodes):
        """
        After mining blocks on a single chain (no forks), getchaintips should
        return exactly one tip with status "active" and branchlen 0.
        """
        _log, (florestad, _bitcoind, _utreexod) = setup_nodes
        wait_for_validation(florestad)

        tips = florestad.rpc.get_chain_tips()

        assert isinstance(tips, list)
        assert len(tips) == 1
        assert_active_tip(
            tips[0],
            florestad.rpc.get_block_count(),
            florestad.rpc.get_bestblockhash(),
        )


@pytest.mark.rpc
def test_getchaintips_after_reorg(setup_logging, florestad_utreexod, node_manager):
    """
    Trigger a chain reorganization and verify that getchaintips reports
    exactly two tips: the new active tip and the old best tip, now a fork
    tip with status "headers-only" and the length of the abandoned branch.
    """
    log = setup_logging
    florestad, utreexod = florestad_utreexod

    # Mine initial blocks and wait for sync
    utreexod.rpc.generate(MINE_BLOCKS)
    node_manager.wait_for_sync_nodes(is_ibd_finished=False)

    old_best = florestad.rpc.get_bestblockhash()
    old_height = florestad.rpc.get_block_count()

    # Invalidate a block to create a fork point
    count_invalid = 5
    height_invalid = utreexod.rpc.get_block_count() - count_invalid
    log.info(f"Invalidating block at height {height_invalid}")
    utreexod.rpc.invalidate_block(utreexod.rpc.get_blockhash(height_invalid))

    # Mine a longer alternative chain to trigger reorg
    new_blocks = count_invalid + 5
    log.info(f"Mining {new_blocks} blocks on the alternative chain")
    utreexod.rpc.generate(new_blocks)
    node_manager.wait_for_sync_nodes(is_ibd_finished=False)

    # The best block should have changed
    assert florestad.rpc.get_bestblockhash() != old_best
    wait_for_validation(florestad)

    tips = florestad.rpc.get_chain_tips()
    assert isinstance(tips, list)
    assert len(tips) == 2

    assert_active_tip(
        tips[0],
        florestad.rpc.get_block_count(),
        utreexod.rpc.get_bestblockhash(),
    )

    # The old best tip is the only fork tip. The branch it heads starts at
    # the invalidated block, so it holds every block from there to the old tip.
    assert tips[1] == {
        "height": old_height,
        "hash": old_best,
        "branchlen": old_height - height_invalid + 1,
        "status": "headers-only",
    }
