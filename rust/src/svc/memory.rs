//! Restricted memory operations used by the SID-scoped command endpoint.
use onebox::{
    transport::Handle,
    wire::{CleanResult, MemoryLists},
};
use std::{ffi::c_void, thread, time::Duration};
use windows::{
    Win32::{
        Foundation::*,
        Security::*,
        System::{
            Memory::SetSystemFileCacheSize,
            ProcessStatus::{K32EmptyWorkingSet, K32EnumProcesses},
            SystemInformation::*,
            Threading::*,
        },
    },
    core::{PCWSTR, Result, w},
};

const SYSTEM_MEMORY_LIST: u32 = 80;
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(
        class: u32,
        buffer: *mut c_void,
        length: u32,
        returned: *mut u32,
    ) -> i32;
    fn NtSetSystemInformation(class: u32, buffer: *mut c_void, length: u32) -> i32;
}
fn totals(counters: &[usize; 22], size: u64) -> Option<MemoryLists> {
    if size == 0 {
        return None;
    }
    let standby = counters[5..13]
        .iter()
        .try_fold(0u64, |sum, x| sum.checked_add(*x as u64))?;
    Some(MemoryLists {
        standby_bytes: standby.checked_mul(size)?,
        modified_bytes: (counters[2] as u64).checked_mul(size)?,
    })
}
pub fn lists() -> Option<MemoryLists> {
    static ENABLE: std::sync::Once = std::sync::Once::new();
    ENABLE.call_once(|| {
        let _ = enable(w!("SeProfileSingleProcessPrivilege"));
    });
    let mut fields = [0usize; 22];
    let mut returned = 0;
    let mut info = SYSTEM_INFO::default();
    unsafe {
        GetSystemInfo(&mut info);
        let result = NtQuerySystemInformation(
            SYSTEM_MEMORY_LIST,
            fields.as_mut_ptr().cast(),
            size_of_val(&fields) as u32,
            &mut returned,
        );
        if result < 0 || (returned != 0 && returned < size_of_val(&fields) as u32) {
            return None;
        }
    }
    totals(&fields, info.dwPageSize as u64)
}

fn available() -> Result<u64> {
    let mut info = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe {
        GlobalMemoryStatusEx(&mut info)?;
    }
    Ok(info.ullAvailPhys)
}
fn enable(name: PCWSTR) -> Result<()> {
    unsafe {
        let mut token = Handle(HANDLE::default());
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token.0,
        )?;
        let mut id = LUID::default();
        LookupPrivilegeValueW(None, name, &mut id)?;
        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: id,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        AdjustTokenPrivileges(token.0, false, Some(&privileges), 0, None, None)?;
        GetLastError().ok()
    }
}
fn set<T>(class: u32, mut value: T) -> bool {
    unsafe { NtSetSystemInformation(class, (&raw mut value).cast(), size_of::<T>() as u32) >= 0 }
}
fn trim() -> bool {
    if set(SYSTEM_MEMORY_LIST, 2u32) {
        return true;
    }
    let mut ids = vec![0u32; 16384];
    let mut count = 0;
    let mut trimmed = false;
    unsafe {
        if !K32EnumProcesses(ids.as_mut_ptr(), (ids.len() * 4) as u32, &mut count).as_bool() {
            return false;
        }
        for id in ids
            .into_iter()
            .take(count as usize / 4)
            .filter(|&id| id != 0)
        {
            if let Ok(h) = OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                id,
            ) {
                let process = Handle(h);
                trimmed |= K32EmptyWorkingSet(process.0).as_bool();
            }
        }
    }
    trimmed
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Operation {
    WorkingSet,
    Cache,
    Flush,
    Standby,
    LowPriority,
    Registry,
    Combine,
}
fn operations(flags: u8) -> impl Iterator<Item = Operation> {
    use Operation::*;
    [
        (1, WorkingSet),
        (2, Cache),
        (4 | 32, Flush),
        (8, Standby),
        (16, LowPriority),
        (64, Registry),
        (128, Combine),
    ]
    .into_iter()
    .filter_map(move |(mask, op)| (flags & mask != 0).then_some(op))
}
fn execute(flags: u8, mut perform: impl FnMut(Operation) -> bool) -> bool {
    let mut succeeded = false;
    let mut standby_cleared = false;
    for op in operations(flags) {
        // A successful full purge already includes low-priority pages.
        if op == Operation::LowPriority && standby_cleared {
            continue;
        }
        let ok = perform(op);
        standby_cleared |= op == Operation::Standby && ok;
        succeeded |= ok;
    }
    succeeded
}
pub fn clean(flags: u8) -> Option<CleanResult> {
    use Operation::*;
    if flags == 0 {
        return None;
    }
    let before = available().ok()?;
    let _ = enable(w!("SeIncreaseQuotaPrivilege"));
    let _ = enable(w!("SeProfileSingleProcessPrivilege"));
    let succeeded = execute(flags, |op| match op {
        WorkingSet => trim(),
        Cache => unsafe { SetSystemFileCacheSize(usize::MAX, usize::MAX, 0).is_ok() },
        Flush => set(SYSTEM_MEMORY_LIST, 3u32),
        Standby => set(SYSTEM_MEMORY_LIST, 4u32),
        LowPriority => set(SYSTEM_MEMORY_LIST, 5u32),
        Registry => set(155, 0u32),
        Combine => set(130, [0usize; 3]),
    });
    if !succeeded {
        return None;
    }
    thread::sleep(Duration::from_millis(500));
    Some(CleanResult {
        freed_bytes: available().ok()?.saturating_sub(before),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_totals_ignore_free_repurposed_and_bad_pages() {
        let mut fields = [100; 22];
        fields[2] = 3;
        fields[5..13].fill(2);
        let v = totals(&fields, 4096).unwrap();
        assert_eq!(v.standby_bytes, 16 * 4096);
        assert_eq!(v.modified_bytes, 3 * 4096);
        assert!(totals(&fields, 0).is_none());
        fields[5] = usize::MAX;
        assert!(totals(&fields, 4096).is_none());
    }
    #[test]
    fn low_priority_is_only_redundant_after_a_successful_full_purge() {
        use Operation::*;
        for (flags, full_ok, expected) in [
            (8 | 16 | 64, true, vec![Standby, Registry]),
            (8 | 16, false, vec![Standby, LowPriority]),
            (16, false, vec![LowPriority]),
        ] {
            let mut seen = vec![];
            assert!(execute(flags, |op| {
                seen.push(op);
                op != Standby || full_ok
            }));
            assert_eq!(seen, expected);
        }
        assert!(!execute(8, |_| false));
    }
    #[test]
    fn flags_map_to_exactly_the_requested_actions_without_executing_them() {
        use Operation::*;
        assert_eq!(operations(0).count(), 0);
        assert_eq!(operations(4 | 32).collect::<Vec<_>>(), [Flush]);
        assert_eq!(
            operations(255).collect::<Vec<_>>(),
            [
                WorkingSet,
                Cache,
                Flush,
                Standby,
                LowPriority,
                Registry,
                Combine
            ]
        );
        assert!(clean(0).is_none());
    }
}
