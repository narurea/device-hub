//! DEVHUB: ブラウザの画像のような「まだファイルになっていないもの」のドロップ
//! (`CFSTR_FILEDESCRIPTORW` + `CFSTR_FILECONTENTS`)。
//!
//! GPUI はドラッグが窓に入った時点でパスを求めるので、先に一時ファイルの名前だけを決めておき、
//! 離されたときに中身を書く。離されなければ何も書かない。

use std::path::{Path, PathBuf};
use std::ptr::{addr_of, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{E_FAIL, HGLOBAL, S_OK};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, STREAM_SEEK_SET, TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::ReleaseStgMedium;
use windows::Win32::UI::Shell::{
    CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, FILEDESCRIPTORW, FILEGROUPDESCRIPTORW,
};
use windows::core::PCWSTR;

/// 一時ファイルの置き場所 (`%TEMP%` の下)。使い終わったら受け取った側が消す。
const DIR: &str = "gpui-dropped-files";
const MAX: usize = 256 << 20;

fn format(name: PCWSTR, lindex: i32, tymed: i32) -> FORMATETC {
    FORMATETC {
        cfFormat: unsafe { RegisterClipboardFormatW(name) } as u16,
        ptd: null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex,
        tymed: tymed as u32,
    }
}

unsafe fn global_bytes(h: HGLOBAL) -> Vec<u8> {
    unsafe {
        let len = GlobalSize(h).min(MAX);
        let p = GlobalLock(h) as *const u8;
        if p.is_null() {
            return Vec::new();
        }
        let bytes = std::slice::from_raw_parts(p, len).to_vec();
        let _ = GlobalUnlock(h);
        bytes
    }
}

/// 中身つきのファイルが 1 つ以上あれば、書き込み先のパスを決めて返す。
pub(crate) fn reserve(data: &IDataObject) -> Option<PathBuf> {
    let f = format(CFSTR_FILEDESCRIPTORW, -1, TYMED_HGLOBAL.0);
    let group = unsafe {
        if data.QueryGetData(&f) != S_OK {
            return None;
        }
        let mut m = data.GetData(&f).ok()?;
        let bytes = global_bytes(m.u.hGlobal);
        ReleaseStgMedium(&mut m);
        bytes
    };
    let name = first_name(&group)?;
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let file = format!("{}-{n}{}", std::process::id(), extension(&name));
    Some(std::env::temp_dir().join(DIR).join(file))
}

fn first_name(group: &[u8]) -> Option<String> {
    if group.len() < size_of::<FILEGROUPDESCRIPTORW>() {
        return None;
    }
    // どちらも詰めた (packed) 構造体なので、参照を作らずに読む。
    let g = group.as_ptr() as *const FILEGROUPDESCRIPTORW;
    unsafe {
        if addr_of!((*g).cItems).read_unaligned() == 0 {
            return None;
        }
        let d: FILEDESCRIPTORW = (addr_of!((*g).fgd) as *const FILEDESCRIPTORW).read_unaligned();
        let name = addr_of!(d.cFileName).read_unaligned();
        let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        Some(String::from_utf16_lossy(&name[..len]))
    }
}

/// 相手が付けた名前は信用せず、短い英数字の拡張子だけを使う。
fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, e))
            if (1..=5).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            format!(".{}", e.to_lowercase())
        }
        _ => String::new(),
    }
}

/// 離されたので、`reserve` で決めたパスに中身を書く。
pub(crate) fn write(data: &IDataObject, path: &Path) -> anyhow::Result<()> {
    let f = format(CFSTR_FILECONTENTS, 0, TYMED_HGLOBAL.0 | TYMED_ISTREAM.0);
    let bytes = unsafe {
        let mut m = data.GetData(&f)?;
        let r = if m.tymed == TYMED_HGLOBAL.0 as u32 {
            Ok(global_bytes(m.u.hGlobal))
        } else if m.tymed == TYMED_ISTREAM.0 as u32 {
            read_stream(m.u.pstm.as_ref())
        } else {
            Err(E_FAIL.into())
        };
        ReleaseStgMedium(&mut m);
        r?
    };
    anyhow::ensure!(!bytes.is_empty(), "dropped file is empty");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    Ok(std::fs::write(path, bytes)?)
}

unsafe fn read_stream(
    stream: Option<&windows::Win32::System::Com::IStream>,
) -> windows::core::Result<Vec<u8>> {
    let s = stream.ok_or(E_FAIL)?;
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 << 10];
    unsafe {
        let _ = s.Seek(0, STREAM_SEEK_SET, None);
        while out.len() < MAX {
            let mut n = 0u32;
            s.Read(buf.as_mut_ptr() as _, buf.len() as u32, Some(&mut n))
                .ok()?;
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n as usize]);
        }
    }
    Ok(out)
}
