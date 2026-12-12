// SPDX-License-Identifier: MIT OR Apache-2.0

//! # floresta-cli - A command line interface for florestad
//!
//! Florestad is a lightweight Bitcoin full node, built with libfloresta. It gives
//! you complete control over your Bitcoin node with a simple json-rpc interface that
//! may be used either from command line or programmatically. This crate provides a
//! ready-to-use library for interacting with florestad's json-rpc interface in your rust
//! application.

// cargo docs customization
#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://avatars.githubusercontent.com/u/249173822")]
#![doc(
    html_favicon_url = "https://raw.githubusercontent.com/getfloresta/floresta-media/master/logo_png/Icon-Green(main).png"
)]

#[cfg(feature = "with-jsonrpc")]
pub mod jsonrpc_client;

#[cfg(not(feature = "async"))]
pub mod rpc;

pub mod rpc_interfaces;
pub mod rpc_types;

use std::io;
use std::path::Path;
use std::path::PathBuf;

use bitcoin::Network;

/// Indicates whether the `async` feature is enabled or disabled.
pub const IS_ASYNC: bool = cfg!(feature = "async");

// TODO: Use floresta_common::data_subdir once a release containing
// https://github.com/getfloresta/Floresta/pull/1348 is available.
/// Datadir subdirectory for `network`, `None` for mainnet. Core's layout.
fn data_subdir(network: Network) -> Option<&'static str> {
    match network {
        Network::Bitcoin => None,
        Network::Signet => Some("signet"),
        Network::Testnet => Some("testnet3"),
        Network::Testnet4 => Some("testnet4"),
        Network::Regtest => Some("regtest"),
    }
}

/// Cookie file name, matching Bitcoin Core.
pub const COOKIE_FILE_NAME: &str = ".cookie";

/// Network-specific data directory, `<base>/[<net>/]`; `base` defaults to
/// `~/.floresta`, or the current directory if `$HOME` is unresolvable.
pub fn net_datadir(base: Option<&Path>, network: Network) -> PathBuf {
    let mut path = base.map(Path::to_path_buf).unwrap_or_else(|| {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".floresta")
    });
    if let Some(subdir) = data_subdir(network) {
        path.push(subdir);
    }
    path
}

/// Resolve the cookie path against an already network-specific `datadir`.
/// Absolute overrides win, relative ones are joined. Shared with floresta-cli,
/// as Core shares its own.
pub fn resolve_cookie_path(datadir: &Path, cookie_file: Option<&Path>) -> PathBuf {
    match cookie_file {
        Some(path) if path.is_absolute() => path.to_path_buf(),
        Some(relative) => datadir.join(relative),
        None => datadir.join(COOKIE_FILE_NAME),
    }
}

/// Read a florestad RPC cookie file at `path` and split it into `(user, pass)`
/// on the first `:`. Returns `io::Error` on read failure or malformed content.
///
/// Only the first line is read, so a copy made with `echo`, an editor or a
/// config-management template still authenticates. `florestad` writes no
/// trailing newline, but anything that round-trips the file as text adds one,
/// and it would otherwise end up inside the password.
pub fn read_cookie_file(path: &Path) -> io::Result<(String, String)> {
    let contents = std::fs::read_to_string(path)?;
    contents
        .lines()
        .next()
        .unwrap_or_default()
        .split_once(':')
        .map(|(u, p)| (u.to_string(), p.to_string()))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("cookie file at {} is malformed", path.display()),
            )
        })
}

// Those tests doesn't work on windows
// TODO (Davidson): work on windows?

#[cfg(test)]
mod path_tests {
    use std::path::Path;
    use std::path::PathBuf;

    use bitcoin::Network;

    use super::net_datadir;
    use super::resolve_cookie_path;

    /// Mainnet sits at the datadir root; other networks nest one level.
    #[test]
    fn net_datadir_nests_only_non_mainnet() {
        let base = Path::new("/data");

        assert_eq!(
            net_datadir(Some(base), Network::Bitcoin),
            PathBuf::from("/data")
        );
        assert_eq!(
            net_datadir(Some(base), Network::Signet),
            PathBuf::from("/data/signet")
        );
        assert_eq!(
            net_datadir(Some(base), Network::Regtest),
            PathBuf::from("/data/regtest")
        );
    }

    /// With no override we use the cookie file inside the datadir.
    #[test]
    fn resolve_cookie_path_defaults_into_the_datadir() {
        assert_eq!(
            resolve_cookie_path(Path::new("/data/signet"), None),
            PathBuf::from("/data/signet/.cookie")
        );
    }

    /// A relative override is prefixed by the datadir, as florestad does.
    #[test]
    fn resolve_cookie_path_joins_relative_overrides() {
        assert_eq!(
            resolve_cookie_path(Path::new("/data/signet"), Some(Path::new("alt.cookie"))),
            PathBuf::from("/data/signet/alt.cookie")
        );
    }

    /// An absolute override wins over the datadir entirely.
    #[test]
    fn resolve_cookie_path_keeps_absolute_overrides() {
        assert_eq!(
            resolve_cookie_path(Path::new("/data"), Some(Path::new("/elsewhere/x.cookie"))),
            PathBuf::from("/elsewhere/x.cookie")
        );
    }
}

#[cfg(test)]
mod cookie_file_tests {
    use std::fs;
    use std::io;

    use tempfile::TempDir;

    use super::read_cookie_file;

    /// Write `contents` to a cookie file and read it back through the public API.
    fn read(contents: &str) -> io::Result<(String, String)> {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join(".cookie");
        fs::write(&path, contents).unwrap();
        read_cookie_file(&path)
    }

    fn cookie() -> (String, String) {
        ("__cookie__".to_string(), "secret".to_string())
    }

    #[test]
    /// A copy made with `echo` or saved by an editor gains a trailing newline,
    /// which must not end up inside the password.
    fn trailing_newline_is_not_part_of_the_password() {
        assert_eq!(read("__cookie__:secret\n").unwrap(), cookie());
    }

    #[test]
    /// Same for CRLF. Core's `std::getline` stops at the `\n` and leaves the
    /// `\r` behind, so this is deliberately more lenient than Core.
    fn trailing_crlf_is_not_part_of_the_password() {
        assert_eq!(read("__cookie__:secret\r\n").unwrap(), cookie());
    }

    #[test]
    /// A file with no `:` is still rejected.
    fn a_file_without_a_colon_is_malformed() {
        let err = read("not-a-cookie\n").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}

#[cfg(all(
    test,
    feature = "with-jsonrpc",
    not(feature = "async"),
    not(target_os = "windows")
))]
mod tests {
    use core::str::FromStr;
    use std::ffi::OsString;
    use std::fs;
    use std::net::TcpListener;
    use std::path::Path;
    use std::path::PathBuf;
    use std::process::Child;
    use std::process::Command;
    use std::process::Stdio;
    use std::thread::sleep;
    use std::time::Duration;

    use bitcoin::BlockHash;
    use bitcoin::Txid;
    use rcgen::CertifiedKey;
    use rcgen::generate_simple_self_signed;

    use crate::jsonrpc_client::Client;
    use crate::jsonrpc_client::JsonRPCConfig;
    use crate::rpc_interfaces::BlockchainRpc;
    use crate::rpc_interfaces::ControlRpc;
    use crate::rpc_interfaces::NetworkRpc;
    use crate::rpc_interfaces::RawTransactionRpc;
    use crate::rpc_interfaces::WalletRpc;
    use crate::rpc_types::GetBlockHeaderRes;
    use crate::rpc_types::GetBlockRes;

    struct Florestad {
        proc: Child,
    }

    impl Drop for Florestad {
        fn drop(&mut self) {
            self.proc.kill().unwrap();
        }
    }

    fn workspace_root() -> PathBuf {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        manifest_dir
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| manifest_dir.join("../.."))
    }

    fn current_exe_target_dir() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let deps_dir = exe.parent()?;
        if deps_dir.file_name() != Some(std::ffi::OsStr::new("deps")) {
            return None;
        }
        let profile_dir = deps_dir.parent()?;
        profile_dir.parent().map(Path::to_path_buf)
    }

    fn paths_match(a: &Path, b: &Path) -> bool {
        if a == b {
            return true;
        }
        match (fs::canonicalize(a), fs::canonicalize(b)) {
            (Ok(ca), Ok(cb)) => ca == cb,
            _ => false,
        }
    }

    fn push_unique_path(paths: &mut Vec<PathBuf>, candidate: PathBuf) {
        if !paths
            .iter()
            .any(|existing| paths_match(existing, &candidate))
        {
            paths.push(candidate);
        }
    }

    fn locate_florestad() -> PathBuf {
        let root = workspace_root();
        let current_dir = std::env::current_dir().ok();
        let exe_target_dir = current_exe_target_dir();

        let path = locate_florestad_with(
            std::env::var_os("FLORESTAD_EXE").or_else(|| std::env::var_os("FLORESTAD_PATH")),
            std::env::var_os("CARGO_TARGET_DIR"),
            &root,
            current_dir.as_deref(),
            exe_target_dir.as_deref(),
        );

        println!("Using florestad at: {}", path.display());
        path
    }

    fn locate_florestad_with(
        explicit: Option<OsString>,
        cargo_target_dir: Option<OsString>,
        root: &Path,
        current_dir: Option<&Path>,
        exe_target_dir: Option<&Path>,
    ) -> PathBuf {
        if let Some(explicit) = explicit {
            let path = PathBuf::from(explicit);

            let resolved = if path.is_file() {
                path
            } else if path.is_relative() {
                if let Some(cwd_path) = current_dir
                    .map(|cwd| cwd.join(&path))
                    .filter(|p| p.is_file())
                {
                    cwd_path
                } else if root.join(&path).is_file() {
                    root.join(path)
                } else {
                    panic!(
                        "Configured florestad binary not found: {} \
                         (FLORESTAD_EXE or FLORESTAD_PATH)",
                        path.display()
                    );
                }
            } else {
                panic!(
                    "Configured florestad binary not found: {} \
                     (FLORESTAD_EXE or FLORESTAD_PATH)",
                    path.display()
                );
            };

            return resolved;
        }

        let mut target_dirs = Vec::new();
        match cargo_target_dir {
            Some(dir) => {
                let path = PathBuf::from(dir);

                if path.is_absolute() {
                    push_unique_path(&mut target_dirs, path);
                } else {
                    let root_candidate = root.join(&path);
                    let cwd_candidate = current_dir.map(|cwd| cwd.join(&path));

                    if let Some(exe_dir) = exe_target_dir {
                        if cwd_candidate
                            .as_ref()
                            .is_some_and(|cwd| paths_match(exe_dir, cwd))
                        {
                            if let Some(cwd) = cwd_candidate.as_ref() {
                                push_unique_path(&mut target_dirs, cwd.clone());
                            }
                        } else if paths_match(exe_dir, &root_candidate) {
                            push_unique_path(&mut target_dirs, root_candidate.clone());
                        } else if exe_dir.ends_with(&path) {
                            push_unique_path(&mut target_dirs, exe_dir.to_path_buf());
                        }
                    }

                    push_unique_path(&mut target_dirs, root_candidate);
                    if let Some(cwd) = cwd_candidate {
                        push_unique_path(&mut target_dirs, cwd);
                    }
                }
            }
            None => {
                push_unique_path(&mut target_dirs, root.join("target"));
                if let Some(exe_dir) = exe_target_dir {
                    push_unique_path(&mut target_dirs, exe_dir.to_path_buf());
                }
            }
        }

        let bin_name = if cfg!(windows) {
            "florestad.exe"
        } else {
            "florestad"
        };

        let mut checked_paths = Vec::new();
        for target_dir in target_dirs {
            let debug_path = target_dir.join("debug").join(bin_name);
            if debug_path.is_file() {
                return debug_path;
            }
            checked_paths.push(debug_path);

            let release_path = target_dir.join("release").join(bin_name);
            if release_path.is_file() {
                return release_path;
            }
            checked_paths.push(release_path);
        }

        let checked = checked_paths
            .iter()
            .map(|p| format!("  - {}", p.display()))
            .collect::<Vec<_>>()
            .join("\n");

        panic!(
            "Could not locate florestad binary.\n\
             Checked paths:\n{checked}\n\
             Build it with `cargo build --bin florestad` \
             or set FLORESTAD_EXE."
        );
    }

    /// A helper function for tests.
    ///
    /// This function will start a florestad process and return a client that can be used to
    /// interact with it through RPC. It also returns a handle to the process itself, so that
    /// you can poke at the stdin and out for this process. You don't have to kill it though,
    /// once the handle goes out of scope, the process will be killed.
    ///
    /// The process created by this method will run in a random datadir and use random ports
    /// for both RPC and Electrum. The datadir will be in the current dir, under a `tmp` subdir.
    /// If you're at $HOME/floresta it will run on $HOME/floresta/tmp/<random_name>/
    fn start_florestad() -> (Florestad, Client) {
        // CARGO_MANIFEST_DIR is always floresta-cli's directory; PWD changes based on where the
        // command is executed.
        let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
        let florestad_path = locate_florestad();

        // Makes a temporary directory to store the chain db, TLS certificate, logs, etc.
        let test_code = rand::random::<u64>();
        let dirname = format!("{root}/tmp/floresta.{test_code}");
        fs::DirBuilder::new()
            .recursive(true)
            .create(&dirname)
            .unwrap();

        // Generate TLS private key and certificate using rcgen
        let CertifiedKey { cert, signing_key } =
            generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let cert_pem = cert.pem();
        let key_pem = signing_key.serialize_pem();
        fs::create_dir_all(format!("{dirname}/regtest/tls")).unwrap();
        fs::write(format!("{dirname}/regtest/tls/cert.pem"), cert_pem).unwrap();
        fs::write(format!("{dirname}/regtest/tls/key.pem"), key_pem).unwrap();

        let port = get_available_port();
        let mut fld = Command::new(&florestad_path)
            .args(["-n", "regtest"])
            .args(["--data-dir", &dirname])
            .args(["--rpc-address", &format!("127.0.0.1:{port}")])
            .args(["--electrum-address", "127.0.0.1:0"])
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap_or_else(|e| {
                panic!(
                    "Couldn't launch florestad at {}: {e}",
                    florestad_path.display()
                )
            });

        // florestad writes the cookie file before binding the RPC port, so poll
        // for it to appear and use it to authenticate the test client.
        let cookie_path = format!("{dirname}/regtest/.cookie");
        let (user, pass) = read_cookie(&cookie_path, &mut fld);

        let client = Client::new_with_config(JsonRPCConfig {
            url: format!("http://127.0.0.1:{port}"),
            user: Some(user),
            pass: Some(pass),
        });

        let mut retries = 10;
        loop {
            // Wait some time for florestad to start
            sleep(Duration::from_secs(3));

            match client.uptime() {
                Ok(_) => break,
                Err(_) if retries > 1 => retries -= 1,
                Err(e) => {
                    println!("Got error {e:?}, sending kill signal...");
                    fld.kill().unwrap();

                    panic!("Could not communicate with florestad after 30 seconds");
                }
            }
        }

        (Florestad { proc: fld }, client)
    }

    /// Poll for the RPC cookie file and split it into (user, pass) on the first
    /// `:`. Kills `fld` and panics if the cookie does not appear within 30s.
    fn read_cookie(path: &str, fld: &mut Child) -> (String, String) {
        let mut retries = 30;
        loop {
            if let Ok(creds) = super::read_cookie_file(Path::new(path)) {
                return creds;
            }
            if retries == 0 {
                fld.kill().unwrap();
                panic!("Cookie file {path} did not appear within 30 seconds");
            }
            retries -= 1;
            sleep(Duration::from_secs(1));
        }
    }

    fn get_available_port() -> u16 {
        // Limit `listener` scope to release port
        let port = {
            let listener =
                TcpListener::bind("127.0.0.1:0").expect("Failed to bind to an available port");
            listener.local_addr().unwrap().port()
        };

        // Delay to ensure port is fully released by OS
        sleep(Duration::from_millis(100));

        port
    }

    #[test]
    fn test_stop() {
        let (mut _proc, client) = start_florestad();

        let stop = client.stop().unwrap();
        assert_eq!(stop.as_str(), "Floresta stopping");
    }

    #[test]
    fn test_get_blockchaininfo() {
        let (_proc, client) = start_florestad();

        let gbi = client.get_blockchain_info().unwrap();

        assert_eq!(gbi.blocks, 0);
        assert_eq!(gbi.chain, "regtest".to_owned());
        assert!(gbi.initial_block_download);
    }

    #[test]
    fn test_get_best_block_hash() {
        let (_proc, client) = start_florestad();

        let blockhash = client.get_best_block_hash().unwrap();

        assert_eq!(
            blockhash,
            "0f9188f13cb7b2c71f2a335e3a4fc328bf5beb436012afca590b1a11466e2206"
                .parse()
                .unwrap()
        );
    }

    #[test]
    fn test_get_block() {
        let (_proc, client) = start_florestad();

        let block_hash: BlockHash =
            "0f9188f13cb7b2c71f2a335e3a4fc328bf5beb436012afca590b1a11466e2206"
                .parse()
                .unwrap();

        let block = client.get_block(block_hash, Some(1)).unwrap();
        let GetBlockRes::One(block) = block else {
            panic!("Expected verbose block");
        };

        assert_eq!(
            block.hash,
            "0f9188f13cb7b2c71f2a335e3a4fc328bf5beb436012afca590b1a11466e2206".to_owned()
        );
    }

    #[test]
    fn test_get_block_hash() {
        let (_proc, client) = start_florestad();

        let blockhash = client.get_block_hash(0).unwrap();

        assert_eq!(
            blockhash,
            "0f9188f13cb7b2c71f2a335e3a4fc328bf5beb436012afca590b1a11466e2206"
                .parse()
                .unwrap()
        );
    }

    #[test]
    fn test_get_block_header() {
        let (_proc, client) = start_florestad();

        let blockhash = client.get_block_hash(0).expect("rpc not working");
        let block_header = client
            .get_block_header(blockhash, Some(true))
            .expect("rpc not working");
        let GetBlockHeaderRes::Verbose(block_header) = block_header else {
            panic!("Expected verbose block header");
        };

        assert_eq!(block_header.hash, blockhash.to_string());
    }

    #[test]
    fn test_get_height() {
        let (_proc, client) = start_florestad();

        let height = client.get_block_count().unwrap();
        assert_eq!(height, 0);
    }

    #[test]
    fn test_send_raw_transaction() {
        let (_proc, client) = start_florestad();

        let tx = "01000000010f9188f13cb7b2c71f2a335e3a4fc328bf5beb436012afca590b1a11466e2206000000004d04ffff001d0104455468652054696d65732030332f4a616e2f32303039204368616e63656c6c6f72206f6e206272696e6b206f66207365636f6e64206261696c6f757420666f722062616e6b73ffffffff0100f2052a01000000434104678afdb0fe5548271967f1a67130b7105cd6a828e03909a67962e0ea1f61deb649f6bc3f4cef38c4f35504e51ec112de5c384df7ba0b8d578a4c702b6bf11d5fac00000000".to_string();

        let res = client.send_raw_transaction(tx).unwrap();
        assert_eq!(
            res,
            Txid::from_str("1fb5734a07ce65c509311ebc03f136904f8b39a130ca3adff93200fc7ecde6fe")
                .unwrap()
        );
    }

    #[test]
    fn test_get_network_info() {
        let (_proc, client) = start_florestad();

        let info = client.get_network_info().expect("rpc not working");

        // Floresta does not accept inbound connections, so these are always fixed.
        assert_eq!(info.connections_in, 0);
        assert!(info.local_addresses.is_empty());

        // The total connection count must equal in + out.
        assert_eq!(info.connections, info.connections_in + info.connections_out);

        // P2P networking is enabled by default.
        assert!(info.network_active);

        // Floresta's mempool has no inbound relay or fee policy yet, so relay-related fields are hardcoded.
        assert!(!info.local_relay);
        assert_eq!(info.relay_fee, 0.0);
        assert_eq!(info.incremental_fee, 0.0);

        // time_offset is hardcoded to 0.
        assert_eq!(info.time_offset, 0);

        // Protocol version is the constant from floresta-common.
        assert_eq!(info.protocol_version, 70016);

        // All five networks Floresta is aware of should be listed, in ALL order.
        let names: Vec<&str> = info.networks.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, vec!["ipv4", "ipv6", "onion", "i2p", "cjdns"]);

        // Only ipv4, ipv6 and Onion are currently SUPPORTED; the rest are limited.
        for net in &info.networks {
            let supported = matches!(net.name.as_str(), "ipv4" | "ipv6" | "onion");
            assert_eq!(net.reachable, supported);
            assert_eq!(net.limited, !supported);
        }
    }

    #[test]
    fn test_uptime() {
        let (_proc, client) = start_florestad();

        client.uptime().unwrap();
    }

    #[test]
    fn test_get_connection_count() {
        let (_proc, client) = start_florestad();

        let count = client.get_connection_count().unwrap();
        assert!(count == 0);
    }

    #[test]
    fn test_get_peer_info() {
        let (_proc, client) = start_florestad();

        let peers = client.get_peer_info().unwrap();
        // Should not panic, peers might be empty since we're in regtest
        assert!(peers.is_empty() || !peers.is_empty());
    }

    #[test]
    fn test_list_descriptors() {
        let (_proc, client) = start_florestad();

        let descriptors = client.list_descriptors().unwrap();
        // Should not panic, descriptors might be empty
        assert!(descriptors.is_empty() || !descriptors.is_empty());
    }

    #[test]
    fn test_get_memory_info() {
        let (_proc, client) = start_florestad();

        let mem_info = client.get_memory_info(Some("stats")).unwrap();
        // Just check it returns something without error
        let _ = mem_info;
    }

    #[test]
    fn test_get_rpc_info() {
        let (_proc, client) = start_florestad();

        let rpc_info = client.get_rpc_info().unwrap();
        // Just check it returns something without error
        let _ = rpc_info;
    }

    #[test]
    fn test_locate_florestad_explicit_override() {
        let test_code = rand::random::<u64>();
        let temp_dir = std::env::temp_dir().join(format!("floresta_test_{test_code}"));
        fs::create_dir_all(&temp_dir).unwrap();

        let fake_bin = temp_dir.join("fake_florestad");
        fs::write(&fake_bin, b"#!/bin/sh\nexit 0\n").unwrap();

        let root = temp_dir.join("workspace");
        let resolved = locate_florestad_with(
            Some(fake_bin.as_os_str().to_os_string()),
            None,
            &root,
            None,
            None,
        );
        assert_eq!(resolved, fake_bin);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_locate_florestad_explicit_override_relative_to_root() {
        let test_code = rand::random::<u64>();
        let temp_dir = std::env::temp_dir().join(format!("floresta_test_{test_code}"));
        let root = temp_dir.join("workspace");
        let custom_bin_dir = root.join("custom_bin");
        fs::create_dir_all(&custom_bin_dir).unwrap();

        let fake_bin = custom_bin_dir.join("florestad");
        fs::write(&fake_bin, b"#!/bin/sh\nexit 0\n").unwrap();

        let resolved = locate_florestad_with(
            Some(std::ffi::OsString::from("custom_bin/florestad")),
            None,
            &root,
            None,
            None,
        );
        assert_eq!(resolved, fake_bin);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    #[should_panic(expected = "Configured florestad binary not found")]
    fn test_locate_florestad_explicit_override_nonexistent() {
        let test_code = rand::random::<u64>();
        let temp_dir = std::env::temp_dir().join(format!("floresta_test_{test_code}"));
        let missing_bin = temp_dir.join("nonexistent_florestad");

        let root = temp_dir.join("workspace");
        locate_florestad_with(
            Some(missing_bin.as_os_str().to_os_string()),
            None,
            &root,
            None,
            None,
        );
    }

    #[test]
    fn test_locate_florestad_cargo_target_dir() {
        let test_code = rand::random::<u64>();
        let temp_dir = std::env::temp_dir().join(format!("floresta_test_{test_code}"));
        let custom_target = temp_dir.join("custom_target");
        let debug_dir = custom_target.join("debug");
        fs::create_dir_all(&debug_dir).unwrap();

        let bin_name = if cfg!(windows) {
            "florestad.exe"
        } else {
            "florestad"
        };
        let fake_debug_bin = debug_dir.join(bin_name);
        fs::write(&fake_debug_bin, b"#!/bin/sh\nexit 0\n").unwrap();

        let root = temp_dir.join("workspace");
        let resolved = locate_florestad_with(
            None,
            Some(custom_target.as_os_str().to_os_string()),
            &root,
            None,
            None,
        );
        assert_eq!(resolved, fake_debug_bin);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_locate_florestad_workspace_root_relative_cargo_target_dir() {
        let test_code = rand::random::<u64>();
        let temp_dir = std::env::temp_dir().join(format!("floresta_test_{test_code}"));
        let root = temp_dir.join("workspace");
        let member_dir = root.join("crates/floresta-rpc");
        let target_dir = root.join("target");
        let debug_dir = target_dir.join("debug");
        fs::create_dir_all(&member_dir).unwrap();
        fs::create_dir_all(&debug_dir).unwrap();

        let bin_name = if cfg!(windows) {
            "florestad.exe"
        } else {
            "florestad"
        };
        let built_bin = debug_dir.join(bin_name);
        fs::write(&built_bin, b"#!/bin/sh\nexit 0\n").unwrap();

        let resolved = locate_florestad_with(
            None,
            Some(OsString::from("target")),
            &root,
            Some(&member_dir),
            Some(&target_dir),
        );
        assert_eq!(resolved, built_bin);

        let resolved_without_exe_hint = locate_florestad_with(
            None,
            Some(OsString::from("target")),
            &root,
            Some(&member_dir),
            None,
        );
        assert_eq!(resolved_without_exe_hint, built_bin);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_locate_florestad_member_dir_relative_cargo_target_dir() {
        let test_code = rand::random::<u64>();
        let temp_dir = std::env::temp_dir().join(format!("floresta_test_{test_code}"));
        let root = temp_dir.join("workspace");
        let member_dir = root.join("crates/floresta-rpc");
        let root_target = root.join("custom_target");
        let member_target = member_dir.join("custom_target");
        fs::create_dir_all(root_target.join("debug")).unwrap();
        fs::create_dir_all(member_target.join("debug")).unwrap();

        let bin_name = if cfg!(windows) {
            "florestad.exe"
        } else {
            "florestad"
        };
        let root_bin = root_target.join("debug").join(bin_name);
        let member_bin = member_target.join("debug").join(bin_name);
        fs::write(&root_bin, b"root").unwrap();
        fs::write(&member_bin, b"member").unwrap();

        // When invoked from the member directory, exe_target_dir selects its target directory.
        let resolved = locate_florestad_with(
            None,
            Some(OsString::from("custom_target")),
            &root,
            Some(&member_dir),
            Some(&member_target),
        );
        assert_eq!(resolved, member_bin);

        // Without a root-level binary or exe_target_dir hint, member-relative fallback still works.
        fs::remove_file(&root_bin).unwrap();
        let resolved_fallback = locate_florestad_with(
            None,
            Some(OsString::from("custom_target")),
            &root,
            Some(&member_dir),
            None,
        );
        assert_eq!(resolved_fallback, member_bin);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_locate_florestad_prefers_debug_over_release() {
        let test_code = rand::random::<u64>();
        let temp_dir = std::env::temp_dir().join(format!("floresta_test_{test_code}"));
        let target_dir = temp_dir.join("target");
        let debug_dir = target_dir.join("debug");
        let release_dir = target_dir.join("release");
        fs::create_dir_all(&debug_dir).unwrap();
        fs::create_dir_all(&release_dir).unwrap();

        let bin_name = if cfg!(windows) {
            "florestad.exe"
        } else {
            "florestad"
        };
        let debug_bin = debug_dir.join(bin_name);
        let release_bin = release_dir.join(bin_name);

        fs::write(&release_bin, b"release").unwrap();
        fs::write(&debug_bin, b"debug").unwrap();

        // When both exist, debug is preferred
        let resolved = locate_florestad_with(None, None, &temp_dir, None, None);
        assert_eq!(resolved, debug_bin);

        // When only release exists, release is returned
        fs::remove_file(&debug_bin).unwrap();
        let resolved = locate_florestad_with(None, None, &temp_dir, None, None);
        assert_eq!(resolved, release_bin);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    #[should_panic(expected = "Could not locate florestad binary.")]
    fn test_locate_florestad_missing_panics_with_paths() {
        let test_code = rand::random::<u64>();
        let temp_dir = std::env::temp_dir().join(format!("floresta_test_{test_code}"));
        let root = temp_dir.join("workspace");
        locate_florestad_with(None, None, &root, None, None);
    }
}

#[cfg(test)]
mod data_subdir_tests {
    use super::*;

    #[test]
    fn maps_each_network_to_its_datadir_subdir() {
        assert_eq!(data_subdir(Network::Bitcoin), None);
        assert_eq!(data_subdir(Network::Signet), Some("signet"));
        assert_eq!(data_subdir(Network::Testnet), Some("testnet3"));
        assert_eq!(data_subdir(Network::Testnet4), Some("testnet4"));
        assert_eq!(data_subdir(Network::Regtest), Some("regtest"));
    }
}
