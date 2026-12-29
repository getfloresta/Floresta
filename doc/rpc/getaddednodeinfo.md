# `getaddednodeinfo`

Return information about nodes that were manually added.

## Usage

### Synopsis

```text
floresta-cli getaddednodeinfo [node]
```

### Examples

```bash
floresta-cli getaddednodeinfo
floresta-cli getaddednodeinfo 192.168.0.1:8333
```

## Arguments

- `node` - (string, optional) If provided, return information only about this added node. The value should be an IP address or `ip:port`. If only an IP is given, the network's default port is assumed.

## Returns

### Ok Response

A JSON array of objects, one per added node:

- `addednode` - (string) The address of the node in `ip:port` format
- `connected` - (boolean) Whether the node is currently connected
- `addresses` - (array) Connection details, empty when not connected:
  - `address` - (string) The peer address in `ip:port` format
  - `connected` - (string) The connection direction (`"outbound"`)

### Error Response

- `Node` - Failed to retrieve added node information
- `NodeNotAdded` - (code -32089) The given `node` is not an address added with `addnode`, also when it does not parse

## Notes

- Only manually nodes added will appear here; peers discovered automatically are not included.
- Unlike Bitcoin Core, which matches `node` against the exact string given to `addnode`, Floresta compares parsed addresses: after `addnode 1.2.3.4 add`, both `1.2.3.4` and `1.2.3.4:<default port>` find the node, and `addednode` is shown as `ip:port`.
- Floresta does not accept inbound connections yet, so the `connected` field in the `addresses` array is always `"outbound"`.
