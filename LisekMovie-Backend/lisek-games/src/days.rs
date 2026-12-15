//! Faza 40: days played, as the achievements count them. A day is a
//! calendar day in the server's time zone (the database turns timestamps
//! into dates with `AT TIME ZONE`, so summer time changes are handled
//! there); here a day is its number since 1970-01-01. Input may be
//! unsorted and have duplicates; the clock of the player's device never
//! matters (scores carry the server's time).

/// Year, month, day of a day number (proleptic Gregorian; H. Hinnant's algorithm).
pub fn civil(day: i32) -> (i32, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Day number of a date (inverse of [`civil`]).
pub fn day_number(y: i32, m: u32, d: u32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i32;
    let doy = (153 * mp + 2) / 5 + d as i32 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn sorted(days: &[i32]) -> Vec<i32> {
    let mut v = days.to_vec();
    v.sort_unstable();
    v.dedup();
    v
}

/// The longest run of consecutive days. `grace_per_30`: missed days that do
/// not break a run — that many at the start of a run and as many more for
/// every 30 days it lasts (0: every day counts, the default).
pub fn longest_streak(days: &[i32], grace_per_30: u32) -> i64 {
    let days = sorted(days);
    let Some(&first) = days.first() else { return 0 };
    let mut best = 1;
    let mut start = first;
    let mut prev = first;
    let mut used = 0u32;
    for &d in &days[1..] {
        let gap = (d - prev - 1) as u32;
        let earned = grace_per_30 * (1 + ((prev - start) as u32) / 30);
        if gap == 0 || (grace_per_30 > 0 && used + gap <= earned) {
            used += gap;
        } else {
            start = d;
            used = 0;
        }
        prev = d;
        // A run counts the days it covers (bridged days included: the freeze kept it alive).
        best = best.max(i64::from(prev - start + 1));
    }
    best
}

/// The most days played within one calendar year.
pub fn most_in_a_year(days: &[i32]) -> i64 {
    let mut per: std::collections::BTreeMap<i32, i64> = std::collections::BTreeMap::new();
    for d in sorted(days) {
        *per.entry(civil(d).0).or_default() += 1;
    }
    per.values().copied().max().unwrap_or(0)
}

/// Weekday: 0 Monday … 6 Sunday (1970-01-01 was a Thursday).
pub fn weekday(day: i32) -> i32 {
    (day + 3).rem_euclid(7)
}

/// The longest run of consecutive weekends with a game on Saturday or Sunday.
pub fn weekend_streak(days: &[i32]) -> i64 {
    let weeks: Vec<i32> = sorted(days).into_iter().filter(|&d| weekday(d) >= 5).map(|d| (d - weekday(d)) / 7).collect();
    longest_streak(&weeks, 0)
}

/// Days on 1 January.
pub fn new_years_days(days: &[i32]) -> i64 {
    sorted(days).into_iter().filter(|&d| matches!(civil(d), (_, 1, 1))).count() as i64
}

/// A date that reads the same backwards (YYYYMMDD: 2030-03-02 is 20300302).
pub fn is_palindrome(day: i32) -> bool {
    let (y, m, d) = civil(day);
    let s = format!("{y:04}{m:02}{d:02}");
    s.bytes().eq(s.bytes().rev())
}

pub fn palindrome_days(days: &[i32]) -> i64 {
    sorted(days).into_iter().filter(|&d| is_palindrome(d)).count() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, dd: u32) -> i32 {
        day_number(y, m, dd)
    }

    #[test]
    fn calendar_round_trip() {
        assert_eq!(d(1970, 1, 1), 0);
        assert_eq!(civil(0), (1970, 1, 1));
        for n in [-1000, 0, 59, 60, 365, 11_016, 20_000, 30_000] {
            let (y, m, dd) = civil(n);
            assert_eq!(d(y, m, dd), n);
        }
        assert_eq!(civil(d(2024, 2, 29)), (2024, 2, 29), "leap day");
        assert_eq!(weekday(d(2026, 12, 14)), 0, "a Monday");
        assert_eq!(weekday(d(2026, 12, 20)), 6, "a Sunday");
    }

    #[test]
    fn a_year_every_day() {
        let start = d(2026, 1, 1);
        let year: Vec<i32> = (0..365).map(|i| start + i).collect();
        assert_eq!(longest_streak(&year, 0), 365);
        assert_eq!(most_in_a_year(&year), 365);
        // Duplicates (several games a day) and any order change nothing.
        let mut messy = year.clone();
        messy.extend(year.iter().step_by(3));
        messy.reverse();
        assert_eq!(longest_streak(&messy, 0), 365);
    }

    #[test]
    fn gaps_break_runs_unless_a_grace_day() {
        let start = d(2026, 3, 1);
        // 200 days, then one missed day, then 165 days: no grace -> 200.
        let mut v: Vec<i32> = (0..200).map(|i| start + i).collect();
        v.extend((201..366).map(|i| start + i));
        assert_eq!(longest_streak(&v, 0), 200);
        // One grace day per 30 days: the missed day is bridged -> 366 days covered.
        assert_eq!(longest_streak(&v, 1), 366);
        // A gap longer than the grace earned still breaks it.
        let short = vec![start, start + 1, start + 5];
        assert_eq!(longest_streak(&short, 1), 2);
    }

    #[test]
    fn across_summer_time_the_dates_are_plain_days() {
        // The database already turned timestamps into local dates; the night the
        // clocks change (2026-03-29 and 2026-10-25 in Poland) is just a day.
        let v: Vec<i32> = (d(2026, 3, 27)..=d(2026, 3, 31)).chain(d(2026, 10, 24)..=d(2026, 10, 26)).collect();
        assert_eq!(longest_streak(&v, 0), 5);
    }

    #[test]
    fn calendar_year_not_rolling() {
        // 365 days from July to July: never a whole calendar year.
        let v: Vec<i32> = (0..365).map(|i| d(2026, 7, 1) + i).collect();
        assert_eq!(longest_streak(&v, 0), 365);
        assert!(most_in_a_year(&v) < 365);
    }

    #[test]
    fn weekends_and_special_days() {
        // Ten Saturdays in a row, then a missed weekend, then two more.
        let sat = d(2026, 1, 3);
        let mut v: Vec<i32> = (0..10).map(|w| sat + 7 * w).collect();
        v.extend([sat + 7 * 11, sat + 7 * 12 + 1]);
        assert_eq!(weekend_streak(&v), 10);
        // Weekdays alone are no weekend.
        assert_eq!(weekend_streak(&[d(2026, 1, 5), d(2026, 1, 12)]), 0);
        assert_eq!(new_years_days(&[d(2027, 1, 1), d(2027, 1, 2), d(2028, 1, 1)]), 2);
        assert!(is_palindrome(d(2030, 3, 2)));
        assert!(!is_palindrome(d(2026, 12, 15)));
        assert_eq!(palindrome_days(&[d(2030, 3, 2), d(2030, 3, 2), d(2031, 3, 2)]), 1);
    }
}
