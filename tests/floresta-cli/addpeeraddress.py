# SPDX-License-Identifier: MIT OR Apache-2.0

"""
addpeeraddress.py

Differential test for the `addpeeraddress` RPC: florestad and bitcoind get the
same calls, in the same order, and must give the same answers.

For each call the test compares `success`, `error`, and how many `new` and
`tried` entries each network gained in `getaddrmaninfo`. An address that one
node refuses with an RPC error must be refused by the other one too. Only the
error codes differ: Floresta keeps its own range.

Oracle: Bitcoin Core `addpeeraddress`, src/rpc/net.cpp, a hidden RPC.
"""

import pytest
from requests.exceptions import HTTPError

from test_framework.rpc.exceptions import JSONRPCError

ONION = "ejgeimjypsfuijpxzy5xpwmmjmkr4izwze6od5pw74csjglflib6nsid.onion"

NETWORKS = ["ipv4", "ipv6", "onion", "i2p", "cjdns", "all_networks"]

# (address, port, tried), in order: later calls see the entries of earlier ones.
ACCEPTED_OR_REFUSED = [
    ("8.8.8.8", 8333, False),
    # Duplicate of a new entry.
    ("8.8.8.8", 8333, False),
    ("8.8.4.4", 8333, True),
    # Duplicate of a tried entry.
    ("8.8.4.4", 8333, False),
    ("[1.1.1.1]", 8333, False),
    # Not routable.
    ("192.168.0.1", 8333, False),
    ("127.0.0.1", 8333, False),
    # IPv6, bare and bracketed.
    ("2001:4860:4860::8888", 8333, False),
    ("[2001:4860:4860::8844]", 8333, True),
    (ONION, 8333, False),
]

# Not an IP or onion literal: both nodes answer with an RPC error.
INVALID = [
    "",
    "[]",
    "1.2.3.4:8333",
    "[2001:4860:4860::8888]:8333",
    "localhost",
    "example.com",
]


@pytest.mark.rpc
def test_addpeeraddress_like_bitcoind(florestad_node, bitcoind_node, setup_logging):
    """
    Test that florestad answers `addpeeraddress` like bitcoind does.
    """
    log = setup_logging
    nodes = {"florestad": florestad_node, "bitcoind": bitcoind_node}

    for address, port, tried in ACCEPTED_OR_REFUSED:
        answers = {}
        for name, node in nodes.items():
            before = addrman_counts(node)
            result = node.rpc.addpeeraddress(address, port, tried)
            after = addrman_counts(node)
            log.info(f"{name}: addpeeraddress {address!r} {port} {tried} -> {result}")
            answers[name] = (
                result["success"],
                result.get("error"),
                {net: diff(after[net], before[net]) for net in NETWORKS},
            )

        assert answers["florestad"] == answers["bitcoind"], (address, port, tried)

    for address in INVALID:
        for name, node in nodes.items():
            log.info(f"{name}: addpeeraddress {address!r} 8333")
            with pytest.raises((JSONRPCError, HTTPError)):
                node.rpc.addpeeraddress(address, 8333)


@pytest.mark.rpc
def test_addpeeraddress_default_port(florestad_node):
    """
    Test that florestad uses the network's default port when `port` is
    missing, where bitcoind requires it.
    """
    before = addrman_counts(florestad_node)
    result = florestad_node.rpc.addpeeraddress("9.9.9.9")
    after = addrman_counts(florestad_node)

    assert result == {"success": True}
    assert diff(after["ipv4"], before["ipv4"]) == (1, 0)


def addrman_counts(node) -> dict:
    """
    The `new` and `tried` counts of each network in `getaddrmaninfo`.
    """
    info = node.rpc.get_addrman_info()
    return {net: (info[net]["new"], info[net]["tried"]) for net in NETWORKS}


def diff(after: tuple, before: tuple) -> tuple:
    """
    How many `new` and `tried` entries a network gained.
    """
    return (after[0] - before[0], after[1] - before[1])
