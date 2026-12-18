# SPDX-License-Identifier: MIT OR Apache-2.0

"""
p2p_header_time_rules.py

Send the same crafted headers to florestad and to Bitcoin Core, and check that both
treat them alike:

- time-too-old (time equal to the previous median time past) and bad-diffbits are
  rejected;
- time-too-new (more than two hours ahead of the clock) is rejected, while the valid
  headers before it in the same message are kept, and no `getheaders` follows;
- manual peers keep their connection, since neither node punishes them.

This runs twice: with florestad's running node (after IBD) and with its chain
selector (before IBD). florestad only makes outbound connections, so its test peers
are manual and its bans can't be observed here; the unit tests in floresta-wire cover
them. Core's ban is shown with an inbound peer, which it does punish.
"""

import time
from io import BytesIO

import pytest
from test_framework.messages import CBlock, CBlockHeader, msg_headers
from test_framework.p2p import P2PInterface
from test_framework.util import wait_until

# Regtest nBits (difficulty 1), and harder bits that regtest never requires
REGTEST_NBITS = 0x207FFFFF
WRONG_NBITS = 0x2000FFFF

# Core's MAX_FUTURE_BLOCK_TIME, plus one hour of margin
TOO_FAR_AHEAD = 3 * 60 * 60

# How long to wait for a `getheaders` that should not come
QUIET_SECONDS = 5


def header_from_raw_hex(hex_str):
    """Deserialize a raw 80-byte block header hex string into a CBlockHeader."""
    header = CBlockHeader()
    header.deserialize(BytesIO(bytes.fromhex(hex_str)))
    return header


def make_header(parent_hash_int, time_, nbits=REGTEST_NBITS, merkle_root=0):
    """A header on `parent_hash_int` with valid PoW for its own bits."""
    block = CBlock()
    block.hashPrevBlock = parent_hash_int
    block.nTime = time_
    block.nBits = nbits
    block.hashMerkleRoot = merkle_root
    block.nNonce = 0
    block.solve()
    return CBlockHeader(block)


def has_header(node, header):
    """Whether `node` stored `header`."""
    try:
        return node.rpc.get_blockheader(header.hash_hex, False) is not None
    except Exception:  # pylint: disable=broad-exception-caught
        return False


def connect_manual_peer(node_manager, node, p2p_idx):
    """A test peer that `node` connects to with `addnode onetry`."""
    return node_manager.add_p2p_connection_default(
        node=node, p2p_idx=p2p_idx, supports_v2_p2p=False
    )


def connect_inbound_peer(node):
    """A test peer that connects to `node`'s P2P port."""
    host, port = node.p2p_url.rsplit(":", 1)
    peer = P2PInterface()
    peer.peer_connect(
        dstaddr=host,
        dstport=int(port),
        net="regtest",
        timeout_factor=1.0,
        supports_v2_p2p=False,
        send_version=True,
    )()
    peer.wait_for_connect()
    peer.wait_for_verack()
    peer.sync_with_ping()
    return peer


def send_headers(peer, headers):
    """Send one `headers` message and wait until the node handled it."""
    peer.send_without_ping(msg_headers(headers))
    peer.sync_with_ping()


def assert_same_outcome(nodes, accepted, rejected):
    """Every node stored `accepted` and none stored `rejected`."""
    for node in nodes:
        for header in accepted:
            wait_until(
                predicate=lambda node=node, header=header: has_header(node, header),
                error_msg=f"{node.variant} should store {header.hash_hex}",
            )
        for header in rejected:
            assert not has_header(
                node, header
            ), f"{node.variant} should reject {header.hash_hex}"


def getheaders_counts(peers):
    """How many `getheaders` each peer got so far."""
    return [peer.message_count["getheaders"] for peer in peers]


def assert_no_new_getheaders(peers, before):
    """No peer gets a `getheaders` beyond `before` within `QUIET_SECONDS`."""
    time.sleep(QUIET_SECONDS)
    after = getheaders_counts(peers)
    assert before == after, f"getheaders counts went from {before} to {after}"


def check_time_rules(log, nodes, peers, parent, previous_mtp):
    """Send the same wrong headers to every node, through its own peer."""
    now = int(time.time())

    log.info("time-too-old: a time equal to the previous MTP")
    too_old = make_header(parent.hash_int, previous_mtp, merkle_root=1)
    for peer in peers:
        send_headers(peer, [too_old])
    assert_same_outcome(nodes, accepted=[], rejected=[too_old])

    log.info("bad-diffbits: harder bits than regtest requires")
    bad_bits = make_header(
        parent.hash_int, parent.nTime + 1, WRONG_NBITS, merkle_root=2
    )
    for peer in peers:
        send_headers(peer, [bad_bits])
    assert_same_outcome(nodes, accepted=[], rejected=[bad_bits])

    log.info("time-too-new: a valid header, then one three hours ahead")
    valid = make_header(parent.hash_int, parent.nTime + 1, merkle_root=3)
    too_new = make_header(valid.hash_int, now + TOO_FAR_AHEAD, merkle_root=4)
    # Counted before sending: a `getheaders` answer would come before the pong
    before = getheaders_counts(peers)
    for peer in peers:
        send_headers(peer, [valid, too_new])
    assert_same_outcome(nodes, accepted=[valid], rejected=[too_new])
    assert_no_new_getheaders(peers, before)

    log.info("Manual peers are never punished, by either node")
    for peer in peers:
        assert peer.is_connected


def check_core_bans_inbound(log, bitcoind, parent, previous_mtp):
    """Core punishes a non-manual peer for time-too-old, not for time-too-new."""
    log.info("Core disconnects an inbound peer for time-too-old")
    peer = connect_inbound_peer(bitcoind)
    peer.send_without_ping(
        msg_headers([make_header(parent.hash_int, previous_mtp, merkle_root=5)])
    )
    peer.wait_for_disconnect()

    log.info("Core keeps an inbound peer after time-too-new")
    peer = connect_inbound_peer(bitcoind)
    too_new = make_header(
        parent.hash_int, int(time.time()) + TOO_FAR_AHEAD, merkle_root=6
    )
    send_headers(peer, [too_new])
    assert peer.is_connected
    assert not has_header(bitcoind, too_new)
    peer.peer_disconnect()
    peer.wait_for_disconnect()


@pytest.mark.p2p
def test_header_time_rules_running_node(
    setup_logging,
    node_manager,
    florestad_bitcoind_utreexod_with_chain,
):
    """After IBD: florestad's running node handles wrong headers like Core."""
    log = setup_logging

    log.info("Mining 20 blocks and syncing florestad through IBD")
    florestad, bitcoind, utreexod = florestad_bitcoind_utreexod_with_chain(
        blocks=20, floresta_descriptors=[]
    )
    node_manager.wait_for_sync_nodes(is_ibd_finished=True)

    # Only the test peers talk to florestad from here on: drop the added peers first,
    # or florestad would connect to them again on its own
    for node in (bitcoind, utreexod):
        florestad.connect_node(node, "remove")
        florestad.rpc.disconnectnode(node_address=node.p2p_url)
    node_manager.wait_for_peers_connections(florestad, bitcoind, is_connected=False)
    node_manager.wait_for_peers_connections(florestad, utreexod, is_connected=False)

    tip_hash = bitcoind.rpc.get_bestblockhash()
    tip = header_from_raw_hex(bitcoind.rpc.get_blockheader(tip_hash, False))
    previous_mtp = bitcoind.rpc.get_blockheader(tip_hash, True)["mediantime"]

    peers = [
        connect_manual_peer(node_manager, florestad, p2p_idx=0),
        connect_manual_peer(node_manager, bitcoind, p2p_idx=1),
    ]
    check_time_rules(log, [florestad, bitcoind], peers, tip, previous_mtp)
    check_core_bans_inbound(log, bitcoind, tip, previous_mtp)


@pytest.mark.p2p
def test_header_time_rules_chain_selector(
    setup_logging,
    node_manager,
    florestad_node,
    bitcoind_node,
):
    """Before IBD: florestad's chain selector handles wrong headers like Core."""
    log = setup_logging

    genesis_hash = bitcoind_node.rpc.get_blockhash(0)
    genesis = header_from_raw_hex(
        bitcoind_node.rpc.get_blockheader(genesis_hash, False)
    )

    peers = [
        connect_manual_peer(node_manager, florestad_node, p2p_idx=0),
        connect_manual_peer(node_manager, bitcoind_node, p2p_idx=1),
    ]

    # Both nodes start their header sync with this peer; wait for it before counting
    for peer in peers:
        peer.wait_for_getheaders()

    # The MTP of the genesis block alone is its own time
    check_time_rules(
        log, [florestad_node, bitcoind_node], peers, genesis, genesis.nTime
    )
    check_core_bans_inbound(log, bitcoind_node, genesis, genesis.nTime)
