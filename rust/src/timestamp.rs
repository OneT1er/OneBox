//! Compatibility with DateTime.ToString("O"), JSON DateTimeOffset and
//! Unix seconds. Local zone conversion uses Windows' historical DST rules.
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::{Foundation::*, System::Time::*};
const OFFSET: i64 = 11644473600;
pub fn secs(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64
}
pub fn now() -> i64 {
    secs(SystemTime::now())
}
fn time(t: i64, local: bool) -> SYSTEMTIME {
    let Some(ft) = t
        .checked_add(OFFSET)
        .and_then(|v| u64::try_from(v).ok())
        .and_then(|v| v.checked_mul(10_000_000))
    else {
        return SYSTEMTIME::default();
    };
    let mut dt = SYSTEMTIME::default();
    unsafe {
        let _ = FileTimeToSystemTime(
            &FILETIME {
                dwLowDateTime: ft as u32,
                dwHighDateTime: (ft >> 32) as u32,
            },
            &mut dt,
        );
        if local {
            let mut converted = SYSTEMTIME::default();
            if SystemTimeToTzSpecificLocalTime(None, &dt, &mut converted).is_ok() {
                return converted;
            }
        }
    }
    dt
}
pub fn clock(t: i64) -> String {
    let d = time(t, true);
    format!("{:02}:{:02}:{:02}", d.wHour, d.wMinute, d.wSecond)
}
pub fn iso(t: i64) -> String {
    // DateTime reads a timestamp with a numeric offset as local time.
    // UTC "Z" would leave .NET comparing a UTC clock to DateTime.Now.
    let d = time(t, true);
    let mut local = FILETIME::default();
    unsafe {
        let _ = SystemTimeToFileTime(&d, &mut local);
    }
    let wall =
        ((local.dwHighDateTime as i64) << 32 | local.dwLowDateTime as i64) / 10_000_000 - OFFSET;
    let diff = wall - t;
    let sign = if diff < 0 { '-' } else { '+' };
    let minutes = diff.unsigned_abs() / 60;
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}",
        d.wYear,
        d.wMonth,
        d.wDay,
        d.wHour,
        d.wMinute,
        d.wSecond,
        minutes / 60,
        minutes % 60
    )
}
pub fn parse(text: &str) -> Option<i64> {
    if let Ok(t) = text.parse::<i64>() {
        return (-62135596800..=253402300799).contains(&t).then_some(t);
    }
    if !text.is_ascii() || text.len() < 19 {
        return None;
    }
    let dt = SYSTEMTIME {
        wYear: text[..4].parse().ok()?,
        wMonth: text[5..7].parse().ok()?,
        wDay: text[8..10].parse().ok()?,
        wHour: text[11..13].parse().ok()?,
        wMinute: text[14..16].parse().ok()?,
        wSecond: text[17..19].parse().ok()?,
        ..Default::default()
    };
    let rest = text[19..].trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let off = match rest {
        "" | "Z" => 0,
        s if s.len() == 6 && s[3..4] == *":" => {
            let sign = match s.as_bytes()[0] {
                b'-' => -1,
                b'+' => 1,
                _ => return None,
            };
            sign * (s[1..3].parse::<i64>().ok()? * 3600 + s[4..].parse::<i64>().ok()? * 60)
        }
        _ => return None,
    };
    let mut utc = dt;
    let mut ft = FILETIME::default();
    unsafe {
        if rest.is_empty() {
            TzSpecificLocalTimeToSystemTime(None, &dt, &mut utc).ok()?
        }
        SystemTimeToFileTime(&utc, &mut ft).ok()?;
    }
    Some(((ft.dwHighDateTime as i64) << 32 | ft.dwLowDateTime as i64) / 10_000_000 - OFFSET - off)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dotnet_time_formats() {
        assert_eq!(parse("2020-01-01T08:00:00.1234567+08:00"), Some(1577836800));
        assert_eq!(parse("2019-12-31T19:00:00-05:00"), Some(1577836800));
        assert_eq!(parse(&iso(1577836800)), Some(1577836800));
        assert_eq!(parse("1577836800"), Some(1577836800));
        assert!(parse("2023-02-29T00:00:00Z").is_none());
    }
}
