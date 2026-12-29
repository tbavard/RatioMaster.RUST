#![allow(unsafe_code)]

use std::fs;

use super::{MemoryReadResult, ProcessMemory, scan};

const PTRACE_HINT: &str =
    "On Linux, reading another process needs kernel.yama.ptrace_scope set to 0 or CAP_SYS_PTRACE.";

/// Processes whose name, executable (".exe" under Wine) or command line matches the client.
fn processes(name: &str) -> Vec<i32> {
    let wanted = name.to_lowercase();
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| {
            let comm = fs::read_to_string(format!("/proc/{pid}/comm"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            let cmdline = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            let cmdline = String::from_utf8_lossy(&cmdline).to_lowercase();
            comm == wanted || comm == format!("{wanted}.exe") || cmdline.contains(&wanted)
        })
        .filter(|pid| *pid != std::process::id().cast_signed())
        .collect()
}

struct Process {
    pid: i32,
}

impl ProcessMemory for Process {
    fn regions(&mut self) -> Vec<(usize, usize)> {
        let maps = fs::read_to_string(format!("/proc/{}/maps", self.pid)).unwrap_or_default();
        maps.lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let range = fields.next()?;
                let permissions = fields.next()?;
                if !permissions.starts_with('r') {
                    return None;
                }
                let (start, end) = range.split_once('-')?;
                let start = usize::from_str_radix(start, 16).ok()?;
                let end = usize::from_str_radix(end, 16).ok()?;
                (end > start).then_some((start, end - start))
            })
            .collect()
    }

    fn read(&mut self, address: usize, buffer: &mut [u8]) -> usize {
        let local = libc::iovec {
            iov_base: buffer.as_mut_ptr().cast(),
            iov_len: buffer.len(),
        };
        let remote = libc::iovec {
            iov_base: address as *mut libc::c_void,
            iov_len: buffer.len(),
        };
        // SAFETY: both vectors describe valid lengths; the kernel checks the remote range and fails cleanly.
        let read = unsafe { libc::process_vm_readv(self.pid, &raw const local, 1, &raw const remote, 1, 0) };
        usize::try_from(read).unwrap_or(0)
    }
}

pub(super) fn read(name: &str, pattern: &[u8]) -> MemoryReadResult {
    let pids = processes(name);
    if pids.is_empty() {
        return MemoryReadResult::ProcessNotRunning;
    }
    let mut denied = false;
    for pid in pids {
        let mut process = Process { pid };
        let mut probe = [0u8; 1];
        let regions = process.regions();
        let readable = regions.iter().any(|&(start, _)| process.read(start, &mut probe) > 0);
        if !readable {
            denied = true;
            continue;
        }
        if let Some(hint) = scan(&mut process, pattern) {
            return MemoryReadResult::Found(hint);
        }
    }
    if denied {
        MemoryReadResult::AccessDenied {
            hint: Some(PTRACE_HINT),
        }
    } else {
        MemoryReadResult::NotFound
    }
}
