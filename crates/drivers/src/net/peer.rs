//! Which program is on the other end of a loopback connection.
//!
//! The system is asked who owns the client side of the connection, and the answer must be this
//! process. The answer is read from `/proc` on Linux, from `lsof` on macOS and from `netstat` on
//! Windows, because looking it up directly needs `unsafe` code. When the answer cannot be had,
//! the connection is refused.

use std::net::SocketAddr;

/// Can this platform tell whose connection it is? Checked before a route is built, so that the
/// reason can be shown and no tunnel is opened for nothing.
pub(super) fn available() -> bool {
    imp::available()
}

/// True only when the connection from `peer` to `listener` belongs to this process alone.
pub(super) async fn is_this_process(listener: SocketAddr, peer: SocketAddr) -> bool {
    imp::is_this_process(listener, peer).await
}

#[cfg(any(test, target_os = "macos"))]
mod lsof {
    /// Reads `lsof -F pn`: `p<pid>` starts a process, `n<name>` names one of its sockets. The
    /// connection counts only when the client end is held by `own` and by nobody else.
    pub(super) fn owned_by_only(output: &str, name: &str, own: u32) -> bool {
        let mut pid = None;
        let mut mine = false;
        for line in output.lines() {
            if let Some(number) = line.strip_prefix('p') {
                pid = number.parse::<u32>().ok();
            } else if line.strip_prefix('n') == Some(name) {
                match pid {
                    Some(found) if found == own => mine = true,
                    _ => return false,
                }
            }
        }
        mine
    }
}

#[cfg(any(test, target_os = "windows"))]
mod netstat {
    /// Reads `netstat -ano`: `TCP local remote STATE pid`. The row must exist and the owner must
    /// be `own`.
    pub(super) fn owned_by_only(output: &str, local: &str, remote: &str, own: u32) -> bool {
        let mut mine = false;
        for line in output.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let [protocol, row_local, row_remote, _state, pid] = fields[..] else {
                continue;
            };
            if protocol.eq_ignore_ascii_case("TCP") && row_local == local && row_remote == remote {
                if pid.parse::<u32>().ok() == Some(own) {
                    mine = true;
                } else {
                    return false;
                }
            }
        }
        mine
    }
}

#[cfg(any(test, target_os = "linux"))]
mod proc_net {
    use std::net::{IpAddr, SocketAddr};

    fn hex(address: SocketAddr) -> Option<String> {
        match address.ip() {
            IpAddr::V4(ip) => Some(format!(
                "{:08X}:{:04X}",
                u32::from_ne_bytes(ip.octets()),
                address.port()
            )),
            IpAddr::V6(_) => None,
        }
    }

    /// The socket inode of the connection from `local` to `remote`, from `/proc/net/tcp`.
    pub(super) fn inode(table: &str, local: SocketAddr, remote: SocketAddr) -> Option<u64> {
        let (local, remote) = (hex(local)?, hex(remote)?);
        table.lines().skip(1).find_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.get(1) == Some(&local.as_str()) && fields.get(2) == Some(&remote.as_str()) {
                fields.get(9)?.parse().ok().filter(|inode| *inode != 0)
            } else {
                None
            }
        })
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::proc_net;
    use std::{fs, net::SocketAddr};

    pub(super) fn available() -> bool {
        fs::metadata("/proc/net/tcp").is_ok() && fs::metadata("/proc/self/fd").is_ok()
    }

    pub(super) async fn is_this_process(listener: SocketAddr, peer: SocketAddr) -> bool {
        tokio::task::spawn_blocking(move || {
            let Ok(table) = fs::read_to_string("/proc/net/tcp") else {
                return false;
            };
            let Some(inode) = proc_net::inode(&table, peer, listener) else {
                return false;
            };
            let wanted = format!("socket:[{inode}]");
            fs::read_dir("/proc/self/fd").is_ok_and(|entries| {
                entries.flatten().any(|entry| {
                    fs::read_link(entry.path()).is_ok_and(|t| t.to_string_lossy() == wanted)
                })
            })
        })
        .await
        .unwrap_or(false)
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod run {
    use super::super::limits::{PEER_LOOKUP_MAX_BYTES, PEER_LOOKUP_TIMEOUT};
    use std::process::Stdio;
    use tokio::{io::AsyncReadExt, process::Command};

    /// Runs a program that lists connections and returns what it printed, bounded in time and size.
    pub(super) async fn output(mut command: Command) -> Option<String> {
        command
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().ok()?;
        let mut stdout = child.stdout.take()?;
        let read = async {
            let mut bytes = Vec::new();
            (&mut stdout)
                .take(PEER_LOOKUP_MAX_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .await
                .ok()?;
            (bytes.len() <= PEER_LOOKUP_MAX_BYTES).then_some(bytes)
        };
        let bytes = tokio::time::timeout(PEER_LOOKUP_TIMEOUT, read)
            .await
            .ok()??;
        let _ = child.wait().await;
        String::from_utf8(bytes).ok()
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{lsof, run};
    use std::{net::SocketAddr, path::Path};
    use tokio::process::Command;

    const LSOF: &str = "/usr/sbin/lsof";

    pub(super) fn available() -> bool {
        Path::new(LSOF).is_file()
    }

    pub(super) async fn is_this_process(listener: SocketAddr, peer: SocketAddr) -> bool {
        let mut command = Command::new(LSOF);
        command.args(["-nP", "-w", "-F", "pn", &format!("-iTCP:{}", peer.port())]);
        let Some(output) = run::output(command).await else {
            return false;
        };
        lsof::owned_by_only(&output, &format!("{peer}->{listener}"), std::process::id())
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{netstat, run};
    use std::{net::SocketAddr, path::PathBuf};
    use tokio::process::Command;

    /// The app has no console, so this would open a window for a moment.
    const NO_WINDOW: u32 = 0x0800_0000;

    fn netstat_path() -> Option<PathBuf> {
        let root = std::env::var_os("SystemRoot")?;
        Some(PathBuf::from(root).join("System32").join("netstat.exe"))
    }

    pub(super) fn available() -> bool {
        netstat_path().is_some_and(|path| path.is_file())
    }

    pub(super) async fn is_this_process(listener: SocketAddr, peer: SocketAddr) -> bool {
        let Some(path) = netstat_path() else {
            return false;
        };
        let mut command = Command::new(path);
        command
            .args(["-ano", "-p", "TCP"])
            .creation_flags(NO_WINDOW);
        let Some(output) = run::output(command).await else {
            return false;
        };
        netstat::owned_by_only(
            &output,
            &peer.to_string(),
            &listener.to_string(),
            std::process::id(),
        )
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod imp {
    use std::net::SocketAddr;

    pub(super) fn available() -> bool {
        false
    }

    pub(super) async fn is_this_process(_listener: SocketAddr, _peer: SocketAddr) -> bool {
        false
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    #[test]
    fn lsof_output_must_show_this_process_and_no_other_holding_the_client_end() {
        let name = "127.0.0.1:50000->127.0.0.1:40000";
        let mine = "p100\nf9\nn127.0.0.1:50000->127.0.0.1:40000\np200\nn127.0.0.1:40000->127.0.0.1:50000\n";
        assert!(lsof::owned_by_only(mine, name, 100));
        assert!(!lsof::owned_by_only(mine, name, 200));
        let shared = format!("{mine}p300\nn{name}\n");
        assert!(!lsof::owned_by_only(&shared, name, 100));
        let not_listed = "p200\nn127.0.0.1:40000->127.0.0.1:50000\n";
        assert!(!lsof::owned_by_only(not_listed, name, 100));
        assert!(!lsof::owned_by_only("", name, 100));
        assert!(!lsof::owned_by_only(
            "n127.0.0.1:50000->127.0.0.1:40000\n",
            name,
            100
        ));
    }

    #[test]
    fn netstat_rows_must_show_this_process_as_the_owner() {
        let table = "Active Connections\n\n  Proto  Local Address          Foreign Address        State           PID\n  TCP    127.0.0.1:40000        127.0.0.1:50000        ESTABLISHED     100\n  TCP    127.0.0.1:50000        127.0.0.1:40000        ESTABLISHED     200\n";
        assert!(netstat::owned_by_only(
            table,
            "127.0.0.1:50000",
            "127.0.0.1:40000",
            200
        ));
        assert!(!netstat::owned_by_only(
            table,
            "127.0.0.1:50000",
            "127.0.0.1:40000",
            100
        ));
        assert!(!netstat::owned_by_only(
            table,
            "127.0.0.1:50001",
            "127.0.0.1:40000",
            200
        ));
        assert!(!netstat::owned_by_only(
            "",
            "127.0.0.1:50000",
            "127.0.0.1:40000",
            200
        ));
    }

    #[test]
    fn proc_net_tcp_gives_the_inode_of_the_client_end() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:C350 0100007F:9C40 01 00000000:00000000 00:00000000 00000000  1000        0 12345 1 0000000000000000 100 0 0 10 0\n   1: 0100007F:9C40 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 12346 1 0000000000000000 100 0 0 10 0\n";
        let client: SocketAddr = "127.0.0.1:50000".parse().expect("address");
        let server: SocketAddr = "127.0.0.1:40000".parse().expect("address");
        assert_eq!(proc_net::inode(table, client, server), Some(12345));
        assert_eq!(proc_net::inode(table, server, client), Some(12346));
        assert_eq!(proc_net::inode("", client, server), None);
    }
}
