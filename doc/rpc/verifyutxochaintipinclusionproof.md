# `verifyutxochaintipinclusionproof`

Verifies a Utreexo accumulator inclusion proof for the chain tip, or for a given block.

## Usage

### Synopsis

```bash
floresta-cli verifyutxochaintipinclusionproof <proof> [verbosity] [blockhash]
```

### Examples

```bash
# Verify a valid proof
floresta-cli verifyutxochaintipinclusionproof "7be8d37f896c5679fc370f78618352758f8313267f1ad3348e32fa7d7fdb411501000678463e22379a90e33854981d711045382f5a897d578944a32625a4676472b87ea7b27aa09d99d88888dc70af5cf032afd4d3b92a77db2501ff133a46bf11780afe345534cc16c23330a6eb00f8bcc8fef9c2c48237bf6ce35cb9474a6ca93556e6b07d99729145a9eff0b40ab0401c0b38136b20498753e109fcdc869587b4565236f49e081ba525b9e100d0a73d6c734a4b7c89dcff97646f5f30f95974aaefdef19c978c859a62f3885a22424c34e657fd8170a63b13a72e3202b044d65399010000006e6d53328389a2ebf90239ee0a9884fd46fa03c471bebf37cde90f6dd49812c9"

# Verify an invalid proof (returns false)
floresta-cli verifyutxochaintipinclusionproof "7be8d37f896c5679fc370f78618352758f8313267f1ad3348e32fa7d7fdb411501000678463e22379a90e33854981d711045382f5a897d578944a32625a4676472b87ea7b27aa09d99d88888dc70af5cf032afd4d3b92a77db2501ff133a46bf11780afe345534cc16c23330a6eb00f8bcc8fef9c2c48237bf6ce35cb9474a6ca93556e6b07d99729145a9eff0b40ab0401c0b38136b20498753e109fcdc869587b4565236f49e081ba525b9e100d0a73d6c734a4b7c89dcff97646f5f30f95974aaefdef19c978c859a62f3885a22424c34e657fd8170a63b13a72e3202b044d65399010000006e6d53328389a2ebf90239ee0a9884fd46fa03c471bebf37cde90f6dd4981210"

# Verify with detailed output (verbosity 1 — returns JSON object)
floresta-cli verifyutxochaintipinclusionproof "7be8d37f...c9" 1
```

## Arguments

`proof` - (String, required) Hex-encoded Utreexo chain-tip inclusion proof. The binary format is:

- **proved_at_hash** (32 bytes): The block hash at which the proof was generated (little-endian).
- **targets** (varint count + varint[]): Accumulator leaf positions being proven.
- **proof_hashes** (varint count + 32-byte hashes): Sibling hashes needed to reconstruct the path to the roots.
- **hashes_proven** (u32 LE count + 32-byte hashes): The leaf hashes whose inclusion is being proven.

`verbosity` - (u8, optional, default=0) Level of detail in the response:

- `0`: Returns `true` or `false`.
- `1`: Returns a JSON object with `valid`, `provedathash`, `prooftargets`, `proofhashes`, `hashesproven` and `stale`.

`blockhash` - (String, optional) Block hash to check the proof against. Defaults to the current chain tip. Must be a block of the best chain.

## Returns

### Ok Response

### Verbosity 0 (default)

- `true|false` - (boolean) `true` if the proof is valid against the accumulator of the checked block, `false` if it is well-formed but does not verify.

### Verbosity 1

```json
{
  "valid": true,
  "provedathash": "6d11188b...",
  "prooftargets": [0],
  "proofhashes": ["a6b5a202...", "4bc79324...", "590d644e..."],
  "hashesproven": ["e1e92857..."],
  "stale": false
}
```

- `stale` - (boolean) `true` if the proof was made at a block other than the checked one.

### Error Enum

- `JsonRpcError::InvalidParameterType` - The proof is not valid hex, or does not decode: too large, truncated, invalid varints or trailing bytes.
- `JsonRpcError::StaleProof` (code -32088) - Verbosity 0 with no `blockhash`, and the proof was not made at the current tip. Same message as utreexod.
- `JsonRpcError::InvalidProof` - The proof could not be checked against the accumulator.
- `JsonRpcError::InvalidVerbosityLevel` - Verbosity value is not 0 or 1.
- `JsonRpcError::BlockNotFound` - `blockhash` is unknown.
- `JsonRpcError::UnknownUtreexoAcc` - There is no accumulator for `blockhash`, e.g. it is not in the best chain.

## Notes

- A proof only verifies against the accumulator of the block it was made at (`provedathash`). New blocks change the accumulator, so against a later block the same proof may or may not verify, even if the UTXO is unspent.
- With verbosity 0 and no `blockhash`, this RPC behaves like utreexod's `verifyutxochaintipinclusionproof`: a proof not made at the tip is refused as stale.
- With verbosity 1 or a `blockhash`, a stale proof is checked anyway and the answer says so (`stale: true`). A `false` with `stale: true` does not mean the UTXO was spent.
- To check whether the UTXOs were in the set when the proof was made, pass `blockhash` = `provedathash`. To check whether they are still unspent, get a new proof at the current tip.
- To generate a proof, use the `proveutxochaintipinclusion` RPC from `utreexod` with transaction IDs and output index.
- Related RPCs: `getbestblockhash` (to verify current chain tip hash).
