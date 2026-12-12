use crate::prefs;
use windows::{
    Win32::{
        Foundation::*,
        System::{Power::*, SystemInformation::*},
    },
    core::{GUID, Result},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub id: GUID,
    pub name: String,
    pub active: bool,
}

fn plan_name(id: &GUID) -> Result<String> {
    let mut bytes = 0;
    unsafe {
        PowerReadFriendlyName(None, Some(id), None, None, None, &mut bytes).ok()?;
        let mut text = vec![0u16; bytes.div_ceil(2) as usize];
        PowerReadFriendlyName(
            None,
            Some(id),
            None,
            None,
            Some(text.as_mut_ptr().cast()),
            &mut bytes,
        )
        .ok()?;
        Ok(String::from_utf16_lossy(&text)
            .trim_end_matches('\0')
            .to_owned())
    }
}

pub fn plans() -> Result<Vec<Plan>> {
    let mut plans = vec![];
    unsafe {
        let mut ptr = std::ptr::null_mut();
        PowerGetActiveScheme(None, &mut ptr).ok()?;
        let active = *ptr;
        let _ = LocalFree(Some(HLOCAL(ptr.cast())));
        for index in 0.. {
            let mut id = GUID::zeroed();
            let mut len = size_of::<GUID>() as u32;
            let result = PowerEnumerate(
                None,
                None,
                None,
                ACCESS_SCHEME,
                index,
                Some((&raw mut id).cast()),
                &mut len,
            );
            if result == ERROR_NO_MORE_ITEMS {
                break;
            }
            result.ok()?;
            plans.push(Plan {
                id,
                active: id == active,
                name: plan_name(&id).unwrap_or_else(|_| format!("{id:?}")),
            });
        }
    }
    Ok(plans)
}

pub fn activate(id: &GUID) -> Result<()> {
    unsafe { PowerSetActiveScheme(None, Some(id)).ok() }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    pub percent: u32,
}

pub fn memory() -> Result<Memory> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status)? };
    Ok(Memory {
        total: status.ullTotalPhys,
        available: status.ullAvailPhys,
        percent: status.dwMemoryLoad,
    })
}

pub const CLEAN_KEYS: [(&str, &str); 8] = [
    ("WorkingSet", "进程工作集"),
    ("SystemFileCache", "系统文件缓存"),
    ("ModifiedPageList", "已修改页面"),
    ("StandbyList", "全部备用列表"),
    ("StandbyListNoPrio", "低优先级备用列表"),
    ("ModifiedFileCache", "已修改文件缓存"),
    ("RegistryCache", "注册表缓存"),
    ("CombineMemoryLists", "合并内存列表"),
];
pub const DISRUPTIVE: u8 = 0b1100;

pub fn saved_flags() -> u8 {
    CLEAN_KEYS
        .iter()
        .enumerate()
        .fold(0, |flags, (i, (key, _))| {
            if prefs::enabled(&format!("Clean.{key}"), DISRUPTIVE & (1 << i) == 0) {
                flags | (1 << i)
            } else {
                flags
            }
        })
}

pub fn auto_flags(flags: u8, allow_freezes: bool) -> u8 {
    if allow_freezes {
        flags
    } else {
        flags & !DISRUPTIVE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unattended_cleanup_preserves_user_selection_and_excludes_disruptive_flags() {
        for flags in 0u8..=255 {
            assert_eq!(auto_flags(flags, true), flags);
            assert_eq!(auto_flags(flags, false), flags & 0xf3);
        }
    }
    #[test]
    fn read_only_system_state() {
        let status = memory().unwrap();
        assert!(status.total > 0 && status.available <= status.total && status.percent <= 100);
        let schemes = plans().unwrap();
        assert_eq!(schemes.iter().filter(|x| x.active).count(), 1);
        assert!(schemes.iter().all(|x| !x.name.is_empty()));
    }
}
