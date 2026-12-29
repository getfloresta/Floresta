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

- `branchlen` - (numeric) The number of blocks between the tip and the point where its branch leaves the active chain. Zero for the active tip.

- `status` - (string) The status of the chain tip. One of:
  - `"active"` — The last fully validated block of the best chain, as in Bitcoin Core. During IBD, the best header tip is ahead of it and is listed as a `"headers-only"` tip on top of it.
  - `"headers-only"` — The headers of this branch are valid, but its blocks are not all validated or available. In Floresta, this is the only status used for fork tips: their blocks were never validated, except for a branch that was active before a reorg (see Notes).

Tips are sorted by height, from the highest, the active one included.

### Error Enum

- `JsonRpcError::Chain` — If there is an error accessing chain state data.

## Notes

- **Incompatibility with Bitcoin Core**: Floresta's `getchaintips` uses the same JSON response shape as Bitcoin Core, but the `status` field is limited to two values: `"active"` and `"headers-only"`. The following Bitcoin Core statuses are never returned by Floresta:
  - `"valid-fork"` — Floresta does not record which fork branches were fully validated. A branch that was active and validated before a reorg, which Bitcoin Core lists as `"valid-fork"`, is listed as `"headers-only"`.
  - `"valid-headers"` — Floresta keeps only the headers of fork branches, never their full blocks, so a fork tip is always `"headers-only"`.
  - `"invalid"` — Floresta doesn't report branches that contain an invalid block yet. A fork tip whose branch contains an invalid block is left out of the result.
