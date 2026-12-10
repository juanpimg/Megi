//! Proleptic Gregorian calendar arithmetic for `Date` (ECMA-262 §21.4).
//!
//! The VM has no timezone database, so local-time getters use the same UTC
//! fields as the `getUTC*` variants — deterministic, and correct whenever
//! the host runs in UTC (CI, containers). Downgrading to "undefined method"
//! was strictly worse: PAC scripts and `weekdayRange` helpers need real
//! day/month/hour values.

/// Days from 1970-01-01 to `y`-`m`-`d` (Howard Hinnant's algorithm).
pub(super) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9).rem_euclid(12);
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Inverse of [`days_from_civil`]: `(year, month, day)`.
pub(super) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Epoch milliseconds for broken-down components, with field overflow
/// normalisation (ECMA-262 §21.4.2.1 `MakeDay`/`MakeTime`).
pub(super) fn make_epoch_ms(year: i64, month: i64, day: i64, hour: i64, min: i64, sec: i64) -> f64 {
    let total_months = year * 12 + month;
    let y = total_months.div_euclid(12);
    let m = total_months.rem_euclid(12);
    let days = days_from_civil(y, m + 1, 1) + (day - 1);
    ((days * 86_400 + hour * 3600 + min * 60 + sec) * 1000) as f64
}

/// Broken-down UTC fields of an epoch-ms instant.
pub(super) fn fields_from_epoch_ms(ms: f64) -> (i64, i64, i64, i64, i64, i64, i64, i64) {
    let total_secs = (ms / 1000.0).floor() as i64;
    let milli = (ms - total_secs as f64 * 1000.0) as i64;
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    // 1970-01-01 was a Thursday (4).
    let weekday = (days + 4).rem_euclid(7);
    (
        year,
        month - 1,
        day,
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60,
        secs_of_day % 60,
        milli,
        weekday,
    )
}

/// Parses the common ISO-ish forms (`YYYY-MM-DD`, `...Thh:mm:ss(.sss)Z?`).
/// Returns epoch ms (UTC) or `None` when the shape is not recognised.
pub(super) fn parse_iso_ms(text: &str) -> Option<f64> {
    let (date_part, time_part) = match text.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (text, None),
    };
    let mut date = date_part.split('-');
    let year: i64 = date.next()?.trim().parse().ok()?;
    let month: i64 = date.next()?.trim().parse().ok()?;
    let day: i64 = date.next()?.trim().parse().ok()?;
    if date.next().is_some() {
        return None;
    }
    let (mut hour, mut min, mut sec) = (0_i64, 0_i64, 0_i64);
    let mut millis = 0_i64;
    if let Some(time) = time_part {
        let time = time.trim_end_matches('Z');
        let mut t = time.split(':');
        hour = t.next()?.parse().ok()?;
        min = t.next().map_or(Some(0), |v| v.parse().ok())?;
        if let Some(sec_text) = t.next() {
            // Fractional seconds (".250") contribute milliseconds; digits
            // beyond the third are truncated (Date has ms precision).
            let (whole, frac) = match sec_text.split_once('.') {
                Some((whole, frac)) => (whole, frac),
                None => (sec_text, ""),
            };
            sec = whole.parse().ok()?;
            let mut digits = frac.chars().take(3).collect::<String>();
            while digits.len() < 3 {
                digits.push('0');
            }
            millis = if frac.is_empty() {
                0
            } else {
                digits.parse().ok()?
            };
        }
    }
    Some(make_epoch_ms(year, month - 1, day, hour, min, sec) + millis as f64)
}
