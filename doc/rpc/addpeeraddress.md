# `addpeeraddress`

Add the address of a potential peer to the node's address manager, without connecting to it. This RPC is for testing only.

## Usage

### Synopsis

```text
floresta-cli addpeeraddress <address> [port] [tried]
```

### Examples

```bash
floresta-cli addpeeraddress 1.2.3.4
floresta-cli addpeeraddress 1.2.3.4 8333
floresta-cli addpeeraddress 1.2.3.4 8333 true
floresta-cli addpeeraddress 2001:db8::1 8333
floresta-cli addpeeraddress "[2001:db8::1]" 8333 false
floresta-cli addpeeraddress ejgeimjypsfuijpxzy5xpwmmjmkr4izwze6od5pw74csjglflib6nsid.onion 8333
```

## Arguments

- `address` - (string, required) The IP or onion address of the peer: IPv4 (`1.2.3.4`), IPv6 with or without brackets (`2001:db8::1` or `[2001:db8::1]`), or a Tor v3 onion address. It takes no port and no hostname.

- `port` - (numeric, optional, default=the network's default port) The port of the peer, e.g. 8333 on mainnet.

- `tried` - (boolean, optional, default=false) If `true`, add the address to the _tried_ table, as if we had connected to it before.

## Returns

### Ok Response

A JSON object:

- `success` - (boolean) Whether the address was added to the address manager.
- `error` - (string, optional) Why the address was not added: `failed-adding-to-new` when the address manager refused it, e.g. because it is already there, is not routable or belongs to a network the node does not reach.

### Error Response

- `InvalidNetAddress` - `address` is not an IP or onion address.
- `Node` - Failed to communicate with the address manager.

## Notes

- Adding an address does not open a connection to it. Use `addnode` to connect to a peer.
- Bitcoin Core requires `port`. Floresta uses the network's default port when `port` is missing.
- The address is added as seen now, with the `NETWORK`, `WITNESS` and `NETWORK_LIMITED` services.
- A tried address is added in one step, so the `failed-adding-to-tried` error of Bitcoin Core never happens.
- IPv4, IPv6 and Tor v3 onion addresses are accepted. I2P and CJDNS are not supported.
