#![allow(unsafe_code)]

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQueryEx,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};

use super::{MemoryReadResult, ProcessMemory, scan};

/// The ids of the processes named `name` (without ".exe", ignoring case).
fn processes(name: &str) -> Vec<u32> {
    let wanted = format!("{}.exe", name.to_lowercase());
    let mut ids = Vec::new();
    // SAFETY: the snapshot handle is checked and closed; the entry is initialized with its size as required.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return ids;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0);
        let mut more = Process32FirstW(snapshot, &raw mut entry) != 0;
        while more {
            let length = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let exe = String::from_utf16_lossy(&entry.szExeFile[..length]).to_lowercase();
            if exe == wanted {
                ids.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &raw mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    ids
}

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

impl ProcessMemory for Process {
    fn regions(&mut self) -> Vec<(usize, usize)> {
        let mut regions = Vec::new();
        let mut address = 0usize;
        loop {
            // SAFETY: VirtualQueryEx fills the structure for a valid process handle; the size is passed.
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            let size = std::mem::size_of::<MEMORY_BASIC_INFORMATION>();
            let written = unsafe { VirtualQueryEx(self.0, address as *const _, &raw mut info, size) };
            if written == 0 || info.RegionSize == 0 {
                break;
            }
            if info.State == MEM_COMMIT && info.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0 {
                regions.push((info.BaseAddress as usize, info.RegionSize));
            }
            let Some(next) = (info.BaseAddress as usize).checked_add(info.RegionSize) else {
                break;
            };
            address = next;
        }
        regions
    }

    fn read(&mut self, address: usize, buffer: &mut [u8]) -> usize {
        let mut read = 0usize;
        // SAFETY: the buffer is valid for its length; a failed read is reported as zero bytes.
        let ok = unsafe {
            ReadProcessMemory(
                self.0,
                address as *const _,
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &raw mut read,
            )
        };
        if ok == 0 { 0 } else { read }
    }
}

pub(super) fn read(name: &str, pattern: &[u8]) -> MemoryReadResult {
    let ids = processes(name);
    if ids.is_empty() {
        return MemoryReadResult::ProcessNotRunning;
    }
    let mut denied = false;
    for id in ids {
        // SAFETY: a null handle means the process could not be opened.
        let handle = unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_INFORMATION, 0, id) };
        if handle.is_null() {
            denied = true;
            continue;
        }
        let mut process = Process(handle);
        if let Some(hint) = scan(&mut process, pattern) {
            return MemoryReadResult::Found(hint);
        }
    }
    if denied {
        MemoryReadResult::AccessDenied { hint: None }
    } else {
        MemoryReadResult::NotFound
    }
}
