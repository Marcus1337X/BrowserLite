//! Per-browser SOCKS5 authentication bridge. Chromium speaks no-auth SOCKS5
//! on loopback. Only the configured upstream receives the RFC 1929 credentials.
use super::proxy::Address;
use std::{env, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
    time::timeout,
};

const LIMIT: usize = 128;
const HANDSHAKE: Duration = Duration::from_secs(10);
const UNREACHABLE: &str = "SOCKS5 代理连接失败";
const AUTH_FAILED: &str = "SOCKS5 认证失败，请检查账号和密码";

pub(crate) struct Relay {
    pub(super) url: String,
    task: JoinHandle<()>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        // Dropping the accept loop drops its JoinSet and aborts all tunnels.
        self.task.abort();
    }
}

struct Upstream {
    endpoint: String,
    auth: Vec<u8>,
}

impl Upstream {
    fn new(address: &Address) -> Result<Self, &'static str> {
        if !address.needs_relay() {
            return Err("未指定 SOCKS5 认证信息");
        }
        let endpoint = address.server().map_err(|_| "无效的 SOCKS5 配置")?;
        let endpoint = endpoint.strip_prefix("socks5://").ok_or(UNREACHABLE)?.to_owned();
        let mut auth = vec![1];
        for field in [&address.user, &address.password] {
            // Address::server validates the RFC 1929 byte lengths.
            auth.push(u8::try_from(field.len()).map_err(|_| AUTH_FAILED)?);
            auth.extend_from_slice(field.as_bytes());
        }
        Ok(Self { endpoint, auth })
    }

    async fn connect(&self) -> Result<TcpStream, &'static str> {
        let mut stream = TcpStream::connect(self.endpoint.as_str()).await.map_err(|_| UNREACHABLE)?;
        stream.write_all(&[5, 1, 2]).await.map_err(|_| UNREACHABLE)?;
        let mut reply = [0; 2];
        stream.read_exact(&mut reply).await.map_err(|_| UNREACHABLE)?;
        if reply != [5, 2] {
            return Err("SOCKS5 代理不接受账号密码认证");
        }
        stream.write_all(&self.auth).await.map_err(|_| UNREACHABLE)?;
        stream.read_exact(&mut reply).await.map_err(|_| AUTH_FAILED)?;
        if reply != [1, 0] {
            return Err(AUTH_FAILED);
        }
        Ok(stream)
    }
}

// Read exactly the CONNECT request. Preserve ATYP and the address bytes, so
// DNS resolution stays upstream and any pipelined application data stays queued.
async fn handshake(client: &mut TcpStream, upstream: &Upstream) -> std::io::Result<TcpStream> {
    use std::io::{Error, ErrorKind};
    let invalid = || Error::from(ErrorKind::InvalidData);
    if client.read_u8().await? != 5 {
        return Err(invalid());
    }
    let mut methods = vec![0; client.read_u8().await? as usize];
    client.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        client.write_all(&[5, 255]).await?;
        return Err(invalid());
    }
    client.write_all(&[5, 0]).await?;
    let mut header = [0; 4];
    client.read_exact(&mut header).await?;
    if header[..3] != [5, 1, 0] {
        client.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Err(invalid());
    }
    let mut request = header.to_vec();
    let len = match header[3] {
        1 => 4,
        4 => 16,
        3 => {
            let n = client.read_u8().await?;
            if n == 0 {
                return Err(invalid());
            }
            request.push(n);
            usize::from(n)
        }
        _ => return Err(invalid()),
    };
    let start = request.len();
    request.resize(start + len + 2, 0);
    client.read_exact(&mut request[start..]).await?;
    let mut remote = match upstream.connect().await {
        Ok(socket) => socket,
        Err(_) => {
            client.write_all(&[5, 1, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            return Err(Error::from(ErrorKind::ConnectionRefused));
        }
    };
    remote.write_all(&request).await?;
    // Forward the upstream response verbatim, including failures and bound address.
    let mut reply = [0; 2];
    remote.read_exact(&mut reply).await?;
    client.write_all(&reply).await?;
    Ok(remote)
}

pub(super) async fn start(address: &Address) -> Result<Relay, &'static str> {
    let upstream = Arc::new(Upstream::new(address)?);
    // Report authentication failures before Chrome starts instead of a generic
    // ERR_SOCKS_CONNECTION_FAILED on the first navigation.
    drop(timeout(HANDSHAKE, upstream.connect()).await.map_err(|_| "SOCKS5 认证超时")??);
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|_| "无法启动本地代理")?;
    let url = format!("socks5://{}", listener.local_addr().map_err(|_| UNREACHABLE)?);
    let task = tokio::spawn(async move {
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                _ = connections.join_next(), if !connections.is_empty() => {}
                result = listener.accept(), if connections.len() < LIMIT => {
                    let Ok((mut client, _)) = result else { break };
                    let upstream = Arc::clone(&upstream);
                    connections.spawn(async move {
                        if let Ok(Ok(mut remote)) = timeout(HANDSHAKE, handshake(&mut client, &upstream)).await {
                            let _ = copy_bidirectional(&mut client, &mut remote).await;
                        }
                    });
                }
            }
        }
    });
    Ok(Relay { url, task })
}

// Only the daemon reads the active environment's credentials. No secrets in
// Chromium's argv, environment, proxy authentication callbacks, or URL.
pub(crate) async fn for_browser(
    options: &mut crate::native::cdp::chrome::LaunchOptions,
) -> Result<Option<Relay>, String> {
    let Ok(id) = env::var("BROWSERLITE_SOCKS_ENV") else {
        return Ok(None);
    };
    let fail = "SOCKS5 环境配置不匹配，请重启环境";
    if env::var("BROWSERLITE_ENV").ok().as_deref() != Some(id.as_str()) {
        return Err(fail.into());
    }
    let owner = env::var("BROWSERLITE_OWNER").map_err(|_| fail)?;
    let raw: String = {
        let conn = rusqlite::Connection::open_with_flags(
            super::root().join("browser.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        ).map_err(|_| fail)?;
        conn.query_row(
            "SELECT json_extract(active,'$.proxy') FROM env WHERE id=?1 AND owner=?2",
            rusqlite::params![id, owner],
            |row| row.get(0),
        ).map_err(|_| fail)?
    };
    let address = Address::parse(&raw).map_err(|_| fail)?;
    let expected = address.server().map_err(|_| fail)?;
    if !address.needs_relay() || options.proxy.as_deref() != Some(expected.as_str()) {
        return Err(fail.into());
    }
    let relay = start(&address).await?;
    options.proxy = Some(relay.url.clone());
    options.proxy_bypass = None;
    Ok(Some(relay))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn accept_auth(listener: &TcpListener, status: u8) -> TcpStream {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut greeting = [0; 3];
        socket.read_exact(&mut greeting).await.unwrap();
        assert_eq!(greeting, [5, 1, 2]);
        socket.write_all(&[5, 2]).await.unwrap();
        let mut auth = [0; 7];
        socket.read_exact(&mut auth).await.unwrap();
        assert_eq!(&auth, b"\x01\x01u\x03p@x");
        socket.write_all(&[1, status]).await.unwrap();
        socket
    }

    #[tokio::test]
    async fn relay_authenticates_and_shuts_down_with_owner() {
        timeout(Duration::from_secs(5), async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = Address::parse(&format!(
                "socks5://u:p%40x@{}", listener.local_addr().unwrap()
            )).unwrap();
            let (failed, _) = tokio::join!(start(&addr), accept_auth(&listener, 1));
            assert!(matches!(failed, Err(AUTH_FAILED)));
            let (relay, _) = tokio::join!(start(&addr), accept_auth(&listener, 0));
            let relay = relay.unwrap();
            let endpoint = relay.url.trim_start_matches("socks5://").to_string();
            let mut client = TcpStream::connect(endpoint.as_str()).await.unwrap();
            client.write_all(b"\x05\x01\x00").await.unwrap();
            assert_eq!(client.read_u16().await.unwrap(), 0x0500);
            let request = b"\x05\x01\x00\x03\x06a.test\x01\xbbhello";
            client.write_all(request).await.unwrap();
            let mut remote = accept_auth(&listener, 0).await;
            let mut bytes = vec![0; request.len()];
            remote.read_exact(&mut bytes).await.unwrap();
            assert_eq!(bytes.as_slice(), request);
            let reply = b"\x05\x00\x00\x01\x7f\x00\x00\x01\x00\x50world";
            remote.write_all(reply).await.unwrap();
            let mut bytes = vec![0; reply.len()];
            client.read_exact(&mut bytes).await.unwrap();
            assert_eq!(bytes.as_slice(), reply);
            drop(relay);
            assert!(client.read_u8().await.is_err());
            assert!(TcpStream::connect(endpoint.as_str()).await.is_err());
        }).await.unwrap();
    }
}
