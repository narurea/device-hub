//! 公式アプリなど、同じ機器を触る別のプログラムが動いているかを見る。

/// `exe` (例: `lghub_agent.exe`) という名前のプロセスがあるか。大文字小文字は問わない。
#[cfg(windows)]
pub fn running(exe: &str) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    // SAFETY: スナップショットのハンドルはこの関数内で閉じ、構造体は dwSize を入れて渡す。
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok && !found {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            found = String::from_utf16_lossy(&e.szExeFile[..n]).eq_ignore_ascii_case(exe);
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
        found
    }
}

#[cfg(not(windows))]
pub fn running(_exe: &str) -> bool {
    false
}
