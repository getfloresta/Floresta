# `getchaintips`

Return information about all known tips in the block tree, including the main chain as well as orphaned branches.

## Usage

### Synopsis

```bash
floresta-cli getchaintips
```

### Examples

```bash
# List all chain tips
floresta-cli getchaintips
```

## Returns

### Ok Response

Returns a JSON array of objects, each describing one chain tip:

- `height` - (numeric) The height of the chain tip.

- `hash` - (string) The block hash of the tip.

- `branchlen` - (numeric) The number of blocks between the tip and the fork point with the main chain. Zero for the active chain tip.

- `status` - (string) The status of the chain tip. One of:
  - `"active"` — This is the tip of the active best chain, which is certainly valid.
  - `"headers-only"` — The headers for this branch are valid, but the full blocks are not available. In Floresta, this is the only status used for fork tips: their blocks were never validated, except for a branch that was active before a reorg (see Notes).

### Error Enum

- `JsonRpcError::Chain` — If there is an error accessing chain state data.

## Notes

- **Incompatibility with Bitcoin Core**: Floresta's `getchaintips` uses the same JSON response shape as Bitcoin Core, but the `status` field is limited to two values: `"active"` and `"headers-only"`. The following Bitcoin Core statuses are never returned by Floresta:
  - `"valid-fork"` — Floresta does not record which fork branches were fully validated. A branch that was active and validated before a reorg, which Bitcoin Core lists as `"valid-fork"`, is listed as `"headers-only"`.
  - `"valid-headers"` — Floresta keeps only the headers of fork branches, never their full blocks, so a fork tip is always `"headers-only"`.
  - `"invalid"` — Floresta does not persist metadata about branches containing invalid blocks yet. A fork tip whose branch contains an invalid block is left out of the result.
- `branchlen` is computed by walking back through fork tip headers until reaching a block that belongs to the main chain.
