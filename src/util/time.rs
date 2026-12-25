//! Small date type: a UTC instant with the formats the app needs.

use windows::{
    Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        Globalization::{ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS},
        System::{
            SystemInformation::GetSystemTimeAsFileTime,
            Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime},
        },
    },
    core::{HSTRING, PCWSTR},
};

/// 100 ns intervals between 1601-01-01 and 1970-01-01
const EPOCH_DIFFERENCE: i64 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: i64 = 10_000_000;

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct DateTime(i64);

impl DateTime {
    pub fn now_utc() -> Self {
        let ft = unsafe { GetSystemTimeAsFileTime() };
        Self(((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64)
    }

    pub fn from_unix(seconds: i64) -> Self {
        Self(seconds * TICKS_PER_SECOND + EPOCH_DIFFERENCE)
    }

    pub fn unix_millis(self) -> i64 {
        (self.0 - EPOCH_DIFFERENCE).div_euclid(TICKS_PER_SECOND / 1000)
    }

    fn utc_parts(self) -> SYSTEMTIME {
        let ft = FILETIME { dwLowDateTime: self.0 as u32, dwHighDateTime: (self.0 >> 32) as u32 };
        let mut st = SYSTEMTIME::default();
        unsafe {
            let _ = FileTimeToSystemTime(&ft, &mut st);
        }
        st
    }

    fn local_parts(self) -> SYSTEMTIME {
        let utc = self.utc_parts();
        let mut local = SYSTEMTIME::default();
        unsafe {
            let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut local);
        }
        local
    }

    /// `yyyy-MM-ddTHH:mm:ss`, in UTC
    pub fn format_sortable(self) -> String {
        let t = self.utc_parts();
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
    }

    /// `yyyyMMddTHHmmssZ`, in UTC
    pub fn format_compact(self) -> String {
        let t = self.utc_parts();
        format!("{:04}{:02}{:02}T{:02}{:02}{:02}Z", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
    }

    /// `yyyyMMdd`, in local time
    pub fn format_date_compact_local(self) -> String {
        let t = self.local_parts();
        format!("{:04}{:02}{:02}", t.wYear, t.wMonth, t.wDay)
    }

    /// `Friday, 25 December 2026 at 3:04:05 PM`, in local time and always English
    pub fn format_friendly(self) -> String {
        let t = self.local_parts();
        let (hour, half) = match t.wHour {
            0 => (12, "AM"),
            h @ 1..=11 => (h, "AM"),
            12 => (12, "PM"),
            h => (h - 12, "PM"),
        };
        format!(
            "{}, {} {} {} at {hour}:{:02}:{:02} {half}",
            DAYS[t.wDayOfWeek as usize % 7],
            t.wDay,
            MONTHS[(t.wMonth as usize).clamp(1, 12) - 1],
            t.wYear,
            t.wMinute,
            t.wSecond
        )
    }

    /// Time without seconds, the way the user's region writes it
    pub fn format_short_time(self) -> String {
        let t = self.local_parts();
        unsafe {
            let mut buffer = [0u16; 80];
            let n = GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&t), PCWSTR::null(), Some(&mut buffer));
            String::from_utf16_lossy(&buffer[..(n.max(1) - 1) as usize])
        }
    }

    /// `d MMMM yyyy` with the month name of the user's region
    pub fn format_long_date(self) -> String {
        let t = self.local_parts();
        unsafe {
            let mut buffer = [0u16; 120];
            let n = GetDateFormatEx(
                PCWSTR::null(),
                ENUM_DATE_FORMATS_FLAGS(0),
                Some(&t),
                &HSTRING::from("d MMMM yyyy"),
                Some(&mut buffer),
                PCWSTR::null(),
            );
            String::from_utf16_lossy(&buffer[..(n.max(1) - 1) as usize])
        }
    }

    fn from_civil(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64, ticks: i64, offset_minutes: i64) -> Option<Self> {
        let st = SYSTEMTIME {
            wYear: u16::try_from(year).ok()?,
            wMonth: u16::try_from(month).ok()?,
            wDay: u16::try_from(day).ok()?,
            wHour: u16::try_from(hour).ok()?,
            wMinute: u16::try_from(minute).ok()?,
            // leap seconds
            wSecond: u16::try_from(second.min(59)).ok()?,
            ..Default::default()
        };
        let mut ft = FILETIME::default();
        unsafe { SystemTimeToFileTime(&st, &mut ft).ok()? };
        let value = ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64;
        Some(Self(value + ticks - offset_minutes * 60 * TICKS_PER_SECOND))
    }

    /// ISO 8601, for example `2026-11-28T10:20:30.123Z`. A missing offset means UTC.
    pub fn parse_iso(text: &str) -> Option<Self> {
        let text = text.trim();
        let (date, time) = text.split_once(['T', 't', ' ']).unwrap_or((text, "00:00:00Z"));
        let mut date = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
        let (year, month, day) = (date.next()??, date.next()??, date.next()??);

        let (clock, offset) = match time.find(['Z', 'z', '+', '-']) {
            Some(i) => (&time[..i], &time[i..]),
            None => (time, "Z"),
        };
        let mut clock = clock.splitn(3, ':');
        let hour = clock.next()?.parse().ok()?;
        let minute = clock.next()?.parse().ok()?;
        let seconds = clock.next().unwrap_or("0");
        let (second, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
        let mut ticks = 0;
        let mut unit = TICKS_PER_SECOND / 10;
        for c in fraction.chars() {
            ticks += c.to_digit(10)? as i64 * unit;
            unit /= 10;
        }

        Self::from_civil(year, month, day, hour, minute, second.parse().ok()?, ticks, parse_offset(offset)?)
    }

    /// RFC 822 dates as used by RSS, for example `Sat, 28 Nov 2026 00:00:00 GMT`
    pub fn parse_rfc822(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.split_once(',').map_or(text, |(_, rest)| rest).trim();
        let mut parts = text.split_whitespace();
        let day = parts.next()?.parse().ok()?;
        let month_name = parts.next()?.to_ascii_lowercase();
        let month = MONTHS.iter().position(|m| month_name.len() >= 3 && m.to_ascii_lowercase().starts_with(&month_name[..3]))? as i64 + 1;
        let mut year: i64 = parts.next()?.parse().ok()?;
        if year < 100 {
            year += if year < 50 { 2000 } else { 1900 };
        }
        let mut clock = parts.next().unwrap_or("00:00:00").splitn(3, ':').map(|p| p.parse::<i64>().ok());
        let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next().flatten().unwrap_or(0));
        let offset = match parts.next().unwrap_or("GMT") {
            "GMT" | "UT" | "UTC" | "Z" => 0,
            "EST" => -300,
            "EDT" => -240,
            "CST" => -360,
            "CDT" => -300,
            "MST" => -420,
            "MDT" => -360,
            "PST" => -480,
            "PDT" => -420,
            other => parse_offset(other)?,
        };
        Self::from_civil(year, month, day, hour, minute, second, 0, offset)
    }
}

fn parse_offset(text: &str) -> Option<i64> {
    if text.eq_ignore_ascii_case("z") {
        return Some(0);
    }
    let sign = match text.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let digits: String = text[1..].chars().filter(|c| *c != ':').collect();
    let hours: i64 = digits.get(..2)?.parse().ok()?;
    let minutes: i64 = digits.get(2..4).unwrap_or("0").parse().ok()?;
    Some(sign * (hours * 60 + minutes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso() {
        let t = DateTime::parse_iso("2026-11-28T10:20:30.5Z").unwrap();
        assert_eq!(t.format_sortable(), "2026-11-28T10:20:30");
        assert_eq!(t.unix_millis() % 1000, 500);
        assert_eq!(DateTime::parse_iso("2026-11-28T10:20:30+02:00").unwrap().format_sortable(), "2026-11-28T08:20:30");
        assert_eq!(DateTime::from_unix(0).format_compact(), "19700101T000000Z");
        assert!(DateTime::parse_iso("nonsense").is_none());
    }

    #[test]
    fn rfc822() {
        assert_eq!(DateTime::parse_rfc822("Sat, 28 Nov 2026 01:02:03 GMT").unwrap().format_sortable(), "2026-11-28T01:02:03");
        assert_eq!(DateTime::parse_rfc822("28 Nov 26 01:02 -0100").unwrap().format_sortable(), "2026-11-28T02:02:00");
    }
}
