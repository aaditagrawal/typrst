//! Unix client for an explicitly started scripts/compat.py worker.
use std::env;
use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::{ffi::OsStrExt, net::UnixStream};
use std::path::PathBuf;
use std::time::Duration;

pub fn render(socket: &OsStr, path: &str, format: &str) -> Result<Vec<u8>, String> {
    // NUL-separated fields: format, optional timestamp, source, then font paths.
    let mut request = format.as_bytes().to_vec();
    request.push(0);
    let epoch = env::var_os("SOURCE_DATE_EPOCH").unwrap_or_default();
    request.extend_from_slice(epoch.as_bytes());
    // Typst uses its own environment variable only without explicit --font-path flags.
    let fonts = env::var_os("TYPRST_FONT_PATHS")
        .filter(|paths| env::split_paths(paths).any(|p| !p.as_os_str().is_empty()))
        .or_else(|| env::var_os("TYPST_FONT_PATHS"))
        .unwrap_or_default();
    let dirs = env::split_paths(&fonts).filter(|p| !p.as_os_str().is_empty());
    for p in std::iter::once(PathBuf::from(path)).chain(dirs) {
        let resolved = p
            .canonicalize()
            .map_err(|e| format!("cannot resolve {}: {e}", p.display()))?;
        request.push(0);
        request.extend_from_slice(resolved.as_os_str().as_bytes());
    }

    let data = exchange(socket, &request).map_err(|e| format!("TYPRST_COMPAT_SOCKET: {e}"))?;
    let valid = match format {
        "pdf" => data.starts_with(b"%PDF-") && data.trim_ascii_end().ends_with(b"%%EOF"),
        "svg" => data.starts_with(b"<svg ") && data.trim_ascii_end().ends_with(b"</svg>"),
        _ => false,
    };
    if !valid {
        return Err(format!(
            "Typst {format} export failed or returned invalid output"
        ));
    }
    Ok(data)
}

fn exchange(socket: &OsStr, request: &[u8]) -> io::Result<Vec<u8>> {
    let mut stream = UnixStream::connect(socket)?;
    let timeout = Some(Duration::from_secs(120));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    stream.write_all(request)?;
    stream.shutdown(Shutdown::Write)?;

    // Two little-endian u32 lengths, diagnostics, then output (empty on failure).
    let mut header = [0; 8];
    stream.read_exact(&mut header)?;
    let diagnostics = u32::from_le_bytes(header[..4].try_into().unwrap()) as u64;
    let size = u32::from_le_bytes(header[4..].try_into().unwrap()) as u64;
    let mut data = Vec::new();
    let len = stream.take(diagnostics + size + 1).read_to_end(&mut data)?;
    if len as u64 != diagnostics + size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "wrong response length",
        ));
    }
    if diagnostics > 0 {
        io::stderr().write_all(&data[..diagnostics as usize])?;
        data.drain(..diagnostics as usize);
    }
    Ok(data)
}
