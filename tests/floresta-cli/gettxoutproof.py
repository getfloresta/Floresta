# SPDX-License-Identifier: MIT OR Apache-2.0

"""
gettxoutproof.py

Functional test for the `gettxoutproof` RPC command.
Compares the Merkle proof returned by Floresta against Bitcoin Core
and verifies it using Bitcoin Core's `verifytxoutproof`.

TODO: extend this with non-coinbase transactions.
TODO: implicit blockhash while requesting a proof for a cached transaction
"""

import pytest

# pylint: disable=redefined-outer-name


@pytest.fixture(scope="class")
def setup_nodes(
    shared_setup_logging,
    shared_florestad_bitcoind_utreexod_with_chain,
):
    """Set up logging and the three-node network synced to 10 blocks."""
    return shared_setup_logging, shared_florestad_bitcoind_utreexod_with_chain(10)


@pytest.mark.rpc
class TestGetTxOutProof:
    """Tests for the gettxoutproof RPC command."""

    @pytest.mark.parametrize("blockhash_key", ["block_hash", "blockhash"])
    def test_named_blockhash_matches_positional(self, florestad_node, blockhash_key):
        """Both block hash spellings must select the same block as positional params."""
        rpc = florestad_node.rpc
        block_hash = rpc.get_blockhash(0)
        txid = rpc.get_block(block_hash)["tx"][0]

        positional = rpc.noraise_raw_request(
            {
                "jsonrpc": "2.0",
                "id": "positional",
                "method": "gettxoutproof",
                "params": [[txid], block_hash],
            }
        )
        assert positional["status_code"] == 200, positional["body"]

        named = rpc.noraise_raw_request(
            {
                "jsonrpc": "2.0",
                "id": "named",
                "method": "gettxoutproof",
                "params": {"txids": [txid], blockhash_key: block_hash},
            }
        )
        assert named["body"].get("result") == positional["body"]["result"], named[
            "body"
        ]
        assert named["status_code"] == 200

    @pytest.mark.parametrize(
        "blockhash, status, error_code",
        [(None, 404, -32099), ("invalid", 400, -32602)],
    )
    def test_named_blockhash_precedence(
        self, florestad_node, blockhash, status, error_code
    ):
        """A present blockhash must not fall back to a valid block_hash alias."""
        rpc = florestad_node.rpc
        block_hash = rpc.get_blockhash(0)
        txid = rpc.get_block(block_hash)["tx"][0]

        response = rpc.noraise_raw_request(
            {
                "jsonrpc": "2.0",
                "id": "precedence",
                "method": "gettxoutproof",
                "params": {
                    "txids": [txid],
                    "blockhash": blockhash,
                    "block_hash": block_hash,
                },
            }
        )
        assert response["status_code"] == status, response["body"]
        assert response["body"]["error"]["code"] == error_code

    def test_single_tx_blocks(self, setup_nodes):
        """
        Compare Floresta's merkle proofs against Bitcoin Core for
        single-tx (coinbase) blocks, verified via verifytxoutproof.
        """
        log, (florestad, bitcoind, _) = setup_nodes

        log.info("Testing single-tx blocks with explicit blockhash...")
        for height in range(0, 10):
            block_hash = florestad.rpc.get_blockhash(height)
            block = florestad.rpc.get_block(block_hash)
            txid = block["tx"][0]

            proof_floresta = florestad.rpc.get_txout_proof([txid], block_hash)
            proof_bitcoind = bitcoind.rpc.get_txout_proof([txid], block_hash)

            assert (
                proof_floresta == proof_bitcoind
            ), f"Merkle proof mismatch for tx {txid} at height {height}"

            verified = bitcoind.rpc.verify_txout_proof(proof_floresta)
            assert (
                txid in verified
            ), f"Bitcoin Core could not verify Floresta's proof for tx {txid}"

        log.info("All single-tx proof checks passed.")

    def test_wrong_block(self, setup_nodes):
        """gettxoutproof errors when a txid is not in the specified block."""
        log, (florestad, _, _) = setup_nodes

        block_hash_2 = florestad.rpc.get_blockhash(2)
        block_2 = florestad.rpc.get_block(block_hash_2)
        txid_from_block_2 = block_2["tx"][0]

        block_hash_3 = florestad.rpc.get_blockhash(3)

        log.info("Requesting proof for tx from block 2 in block 3...")

        florestad.rpc.ensure_rpc_call_error(
            "gettxoutproof", params=[[txid_from_block_2], block_hash_3]
        )
        log.info("Correctly returned error for tx not in specified block.")

    def test_nonexistent_txid(self, setup_nodes):
        """gettxoutproof errors when given a txid not in the block."""
        log, (florestad, _, _) = setup_nodes

        fake_txid = "0000000000000000000000000000000000000000000000000000000000000001"
        block_hash = florestad.rpc.get_blockhash(2)

        log.info("Requesting proof for nonexistent txid...")

        florestad.rpc.ensure_rpc_call_error(
            "gettxoutproof", params=[[fake_txid], block_hash]
        )
        log.info("Correctly returned error for nonexistent txid.")

    def test_empty_txids(self, setup_nodes):
        """gettxoutproof rejects an empty txids list, with or without a blockhash."""
        log, (florestad, _, _) = setup_nodes

        block_hash = florestad.rpc.get_blockhash(2)

        log.info("Requesting proof for an empty txids list...")
        for params in ([[]], [[], block_hash]):
            florestad.rpc.ensure_rpc_call_error(
                "gettxoutproof",
                params=params,
                expected_status_code=400,
                expected_rpcerror_code=-32602,
                expected_message="Parameter 'txids' cannot be empty",
            )

        log.info("Checking no gettxoutproof request is left inflight...")
        active = florestad.rpc.get_rpcinfo()["active_commands"]
        assert [c["method"] for c in active] == ["getrpcinfo"]
        log.info("Correctly returned error for empty txids.")

    def test_duplicated_txid(self, setup_nodes):
        """gettxoutproof rejects a txid that appears more than once."""
        log, (florestad, _, _) = setup_nodes

        block_hash = florestad.rpc.get_blockhash(2)
        txid = florestad.rpc.get_block(block_hash)["tx"][0]

        log.info("Requesting proof with a duplicated txid...")
        for params in ([[txid, txid]], [[txid, txid], block_hash]):
            resp = florestad.rpc.ensure_rpc_call_error(
                "gettxoutproof",
                params=params,
                expected_status_code=400,
                expected_rpcerror_code=-32602,
                expected_message="Invalid parameter, duplicated txid",
            )
            assert resp["body"]["error"]["data"] == txid

        log.info("Correctly returned error for duplicated txid.")
