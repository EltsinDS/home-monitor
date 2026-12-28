//! Bounded length-prefixed messages for private Unix sockets.
use std::{
    io::{self, Read, Write},
    os::unix::{fs::PermissionsExt, net::UnixListener},
    path::Path,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
pub const MAX_FRAME: usize = 256 * 1024;
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid IPC frame length")
}
pub async fn read_async(r: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let len = r.read_u32().await? as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(invalid());
    }
    let mut b = vec![0; len];
    r.read_exact(&mut b).await?;
    Ok(b)
}
pub async fn write_async(w: &mut (impl AsyncWrite + Unpin), b: &[u8]) -> io::Result<()> {
    if b.is_empty() || b.len() > MAX_FRAME {
        return Err(invalid());
    }
    w.write_u32(b.len() as u32).await?;
    w.write_all(b).await
}
pub fn read_sync(r: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut header = [0; 4];
    r.read_exact(&mut header)?;
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(invalid());
    }
    let mut b = vec![0; len];
    r.read_exact(&mut b)?;
    Ok(b)
}
pub fn write_sync(w: &mut impl Write, b: &[u8]) -> io::Result<()> {
    if b.is_empty() || b.len() > MAX_FRAME {
        return Err(invalid());
    }
    w.write_all(&(b.len() as u32).to_be_bytes())?;
    w.write_all(b)
}
pub fn bind(path: &Path) -> io::Result<UnixListener> {
    use std::os::unix::fs::FileTypeExt;
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "IPC path is not a socket",
            ));
        }
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "IPC socket already active",
            ));
        }
        std::fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    Ok(listener)
}
