use super::*;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Seek, SeekFrom};

pub const VERSION: &str = "159.0.8154.58";
const SIZE: u64 = 220992504;
const HASH: &str = "448943ebdc6ab4bcfa8b4b44330a3de37ade285bd23427c70ac8f58884e7dc23";

// Present the appended ZIP as a seekable file without making a second copy.
struct Payload {
    exe: fs::File,
    start: u64,
}
impl Read for Payload {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.exe.read(buf)
    }
}
impl Seek for Payload {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let base = match pos {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(delta) => self
                .exe
                .stream_position()?
                .checked_sub(self.start)
                .and_then(|n| n.checked_add_signed(delta)),
            SeekFrom::End(delta) => SIZE.checked_add_signed(delta),
        };
        let offset = base
            .filter(|&n| n <= SIZE)
            .ok_or(io::ErrorKind::InvalidInput)?;
        self.exe.seek(SeekFrom::Start(self.start + offset))?;
        Ok(offset)
    }
}
fn verified_payload() -> Result<Payload> {
    let mut exe = fs::File::open(env::current_exe()?)?;
    let start = exe
        .metadata()?
        .len()
        .checked_sub(SIZE)
        .ok_or("缺少内置指纹内核，请使用完整的一体版 BrowserLite.exe")?;
    exe.seek(SeekFrom::Start(start))?;
    let mut hash = Sha256::new();
    let mut block = vec![0u8; 128 * 1024];
    loop {
        let n = exe.read(&mut block)?;
        if n == 0 {
            break;
        }
        hash.update(&block[..n]);
    }
    if hex::encode(hash.finalize()) != HASH {
        return Err("内置指纹内核校验失败，请重新下载 BrowserLite.exe".into());
    }
    exe.seek(SeekFrom::Start(start))?;
    Ok(Payload { exe, start })
}

pub fn prepare() -> Result<()> {
    let dir = root();
    let mut c = db(&dir)?;
    c.busy_timeout(std::time::Duration::from_secs(120))?;
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let path = tx
        .query_row("SELECT path FROM kernels WHERE version=?", [VERSION], |r| {
            r.get::<_, String>(0)
        })
        .optional()?;
    if let Some(path) = path.filter(|_| dir.join("kernels").join(VERSION).exists()) {
        let bin = dir.join(path);
        if !bin.is_file() || !bin.with_file_name("chrome.dll").is_file() {
            return Err(
                "内核文件不完整，请先备份并移走 data/kernels 下损坏的版本目录后重试".into(),
            );
        }
    } else {
        tx.execute("DELETE FROM kernels WHERE version=?", [VERSION])?;
        install_kernel(&tx, &dir, VERSION, verified_payload()?)?;
    }
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM env WHERE cfg IS NOT NULL)",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        register(
            &tx,
            &json!({"name":"默认环境","kernel":VERSION,"mode":"random","seed":number().max(1)}),
        )?;
    }
    tx.execute("UPDATE env SET cfg=json_set(cfg,'$.kernel',?) WHERE cfg IS NOT NULL AND json_extract(cfg,'$.kernel') IS NULL",[VERSION])?;
    tx.execute("UPDATE env SET cfg=json_remove(cfg,'$.language','$.timezone','$.locale') WHERE cfg IS NOT NULL AND (json_type(cfg,'$.language') IS NOT NULL OR json_type(cfg,'$.timezone') IS NOT NULL OR json_type(cfg,'$.locale') IS NOT NULL)",[])?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS migrations(name TEXT PRIMARY KEY)")?;
    if tx.execute("INSERT OR IGNORE INTO migrations VALUES('chromix-159')", [])? == 1 {
        let previous = "150.0.7871.186";
        tx.execute("DELETE FROM exit_info WHERE env IN (SELECT id FROM env WHERE json_extract(cfg,'$.kernel')=?)",[previous])?;
        tx.execute(
            "UPDATE env SET cfg=json_set(cfg,'$.kernel',?1) WHERE json_extract(cfg,'$.kernel')=?2",
            [VERSION, previous],
        )?;
    }
    tx.commit()?;
    Ok(())
}
