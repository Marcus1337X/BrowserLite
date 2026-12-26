use super::*;
use std::io::Write;
use std::process::Stdio;

#[derive(Default, Clone)]
pub struct Address {
    pub protocol: String,
    pub host: String,
    pub port: String,
    pub user: String,
    pub password: String,
}
impl Address {
    pub fn parse(raw: &str) -> Result<Self> {
        let (protocol, tail) = raw
            .trim()
            .trim_end_matches('/')
            .split_once("://")
            .unwrap_or(("socks5", raw.trim().trim_end_matches('/')));
        let split = tail.rfind(']').map_or(0, |n| n + 1);
        let mut parts = tail[split..].splitn(4, ':');
        let host = parts.next().unwrap_or_default();
        let port = parts.next().unwrap_or_default();
        let (endpoint, user, password) = match (parts.next(), parts.next()) {
            (Some(user), Some(pass))
                if port.parse::<u16>().is_ok() && !host.contains('@') && !user.contains('@') =>
            {
                (&tail[..split + host.len() + port.len() + 1], user, pass)
            }
            _ => {
                let (auth, endpoint) = tail.rsplit_once('@').unwrap_or(("", tail));
                let (user, pass) = auth.split_once(':').unwrap_or((auth, ""));
                (endpoint, user, pass)
            }
        };
        let (host, port) = endpoint
            .rsplit_once(':')
            .ok_or("请使用 地址:端口 或 用户名:密码@地址:端口")?;
        let decode =
            |s: &str| urlencoding::decode(s).map_or_else(|_| s.to_owned(), |v| v.into_owned());
        let p = Self {
            protocol: protocol.to_lowercase(),
            host: host.into(),
            port: port.into(),
            user: decode(user),
            password: decode(password),
        };
        p.server()?;
        Ok(p)
    }
    pub fn server(&self) -> Result<String> {
        if !matches!(self.protocol.as_str(), "socks5" | "http" | "https") {
            return Err("仅支持 SOCKS5、HTTP 和 HTTPS".into());
        }
        let port = self
            .port
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or("端口应为 1 至 65535")?;
        let h = self.host.trim();
        if h.is_empty()
            || h.contains(['/', '\\', '@', '#', '?', '%', '"'])
            || h.chars().any(char::is_whitespace)
        {
            return Err("请检查代理地址".into());
        }
        let h = if let Ok(ip) = h.parse::<std::net::Ipv6Addr>() {
            format!("[{ip}]")
        } else {
            h.to_string()
        };
        let host = url::Host::parse(&h).map_err(|_| "请检查代理地址")?;
        if self
            .user
            .chars()
            .chain(self.password.chars())
            .any(char::is_control)
            || (self.user.is_empty() && !self.password.is_empty())
        {
            return Err("请检查账号和密码".into());
        }
        Ok(format!("{}://{host}:{port}", self.protocol))
    }
    pub fn encoded(&self) -> Result<String> {
        let server = self.server()?;
        if self.user.is_empty() {
            return Ok(server);
        }
        Ok(server.replacen(
            "://",
            &format!(
                "://{}:{}@",
                urlencoding::encode(&self.user),
                urlencoding::encode(&self.password)
            ),
            1,
        ))
    }
    pub fn test(&self) -> Result<()> {
        // Windows ships curl. Pass credentials via stdin, never as process arguments.
        let proxy = self.encoded()?.replacen("socks5://", "socks5h://", 1);
        let mut cmd = Command::new(
            PathBuf::from(env::var_os("SystemRoot").ok_or("缺少系统路径")?)
                .join("System32/curl.exe"),
        );
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .args([
                "-q",
                "--silent",
                "--fail",
                "--max-time",
                "8",
                "--noproxy",
                "",
                "--config",
                "-",
                "https://ipwho.is/",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        writeln!(
            child.stdin.take().ok_or("无法启动连接测试")?,
            "proxy = \"{proxy}\""
        )?;
        let output = child.wait_with_output()?;
        let report = serde_json::from_slice::<Value>(&output.stdout).unwrap_or_default();
        if !output.status.success()
            || report["ip"]
                .as_str()
                .and_then(|s| s.parse::<std::net::IpAddr>().ok())
                .is_none()
        {
            return Err("连接失败，请检查代理和账号".into());
        }
        Ok(())
    }
}

#[test]
fn parses_proxy_formats() {
    for raw in ["a:b%40c@host:80", "host:80:a:b%40c"] {
        let p = Address::parse(raw).unwrap();
        assert_eq!(p.encoded().unwrap(), "socks5://a:b%40c@host:80");
    }
    assert_eq!(
        Address::parse("https://[::1]:443")
            .unwrap()
            .server()
            .unwrap(),
        "https://[::1]:443"
    );
    assert!(Address::parse("http://bad:0").is_err());
}
