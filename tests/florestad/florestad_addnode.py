# SPDX-License-Identifier: MIT OR Apache-2.0

"""
Test the --addnode cli option of florestad

Verifies that `florestad --addnode=<addr>`:
1. Connects to a V2-capable peer and reconnects after the peer disconnects.
2. Falls back to V1 when the added peer disables V2 transport (`-v2transport=0`).
"""

import pytest

from test_framework.node import NodeType


@pytest.mark.florestad
def test_addnode_reconnects(add_node_with_extra_args, node_manager):
    """
    Test that `--addnode` connects to a peer and reconnects after disconnection.
    """
    bitcoind = add_node_with_extra_args(NodeType.BITCOIND, ["-v2transport=1"])
    florestad = add_node_with_extra_args(
        variant=NodeType.FLORESTAD,
        extra_args=[f"--addnode={bitcoind.p2p_url}"],
    )

    node_manager.wait_for_peers_connections(florestad, bitcoind)
    peers = florestad.rpc.get_peerinfo()
    assert len(peers) == 1
    assert peers[0]["transport_protocol_type"] == "v2"

    bitcoind_peers = bitcoind.rpc.get_peerinfo()
    assert len(bitcoind_peers) == 1
    bitcoind.rpc.disconnectnode(node_id=bitcoind_peers[0]["id"])
    node_manager.wait_for_peers_connections(florestad, bitcoind, is_connected=False)

    node_manager.wait_for_peers_connections(florestad, bitcoind, is_connected=True)


@pytest.mark.florestad
def test_addnode_v1_fallback(add_node_with_extra_args, node_manager):
    """
    Test that `--addnode` falls back to V1 against a V1-only peer (`-v2transport=0`).
    """
    bitcoind = add_node_with_extra_args(NodeType.BITCOIND, ["-v2transport=0"])
    florestad = add_node_with_extra_args(
        variant=NodeType.FLORESTAD,
        extra_args=[f"--addnode={bitcoind.p2p_url}"],
    )

    node_manager.wait_for_peers_connections(florestad, bitcoind)
    peers = florestad.rpc.get_peerinfo()
    assert len(peers) == 1
    assert peers[0]["transport_protocol_type"] == "v1"
