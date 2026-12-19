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

// Wire flags are stable across UI reordering. Bit 32 was a second name for bit 4.
pub const CLEAN_AREAS: [(&str, &str, u8); 7] = [
    ("Clean.WorkingSet", "进程工作集", 1),
    ("Clean.SystemFileCache", "系统文件缓存", 2),
    ("Clean.StandbyListNoPrio", "低优先级备用列表", 16),
    ("Clean.StandbyList", "全部备用列表", 8),
    (prefs::FLUSH_MODIFIED, "已修改页列表", 4),
    ("Clean.RegistryCache", "注册表缓存", 64),
    ("Clean.CombineMemoryLists", "合并相同内存页", 128),
];
pub const DISRUPTIVE: u8 = 4 | 8 | 32;

pub fn disruptive_option(key: &str) -> bool {
    CLEAN_AREAS
        .iter()
        .any(|&(k, _, flag)| k == key && flag & DISRUPTIVE != 0)
}

pub fn saved_flags() -> u8 {
    CLEAN_AREAS.into_iter().fold(0, |flags, (key, _, flag)| {
        if prefs::enabled(key, flag & DISRUPTIVE == 0) {
            flags | flag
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
    fn visible_areas_keep_the_original_service_bits_without_the_flush_alias() {
        assert_eq!(
            CLEAN_AREAS.map(|(_, _, mask)| mask),
            [1, 2, 16, 8, 4, 64, 128]
        );
    }
    #[test]
    fn unattended_cleanup_preserves_user_selection_and_excludes_disruptive_flags() {
        for flags in 0u8..=255 {
            assert_eq!(auto_flags(flags, true), flags);
            assert_eq!(auto_flags(flags, false), flags & 0xd3);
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
