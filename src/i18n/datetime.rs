//! Dates in English. Invalid dates fall back to numbers.

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn valid(year: i64, month: i64, day: i64) -> bool {
    if !(1..=12).contains(&month) || day < 1 {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    day <= days
}

fn month_name(month: i64) -> &'static str {
    MONTHS[(month - 1) as usize]
}

fn numbers(year: i64, month: i64, day: i64) -> String {
    format!("{year}-{month:02}-{day:02}")
}

/// "Oct 9, 2026"
pub fn date(year: i64, month: i64, day: i64) -> String {
    if valid(year, month, day) {
        format!("{} {day}, {year}", month_name(month))
    } else {
        numbers(year, month, day)
    }
}

/// "Sep 27" (the year only picks the calendar day; it is not written)
pub fn month_day(year: i64, month: i64, day: i64) -> String {
    if valid(year, month, day) {
        format!("{} {day}", month_name(month))
    } else {
        numbers(year, month, day)
    }
}

/// "Oct 2026": the month abbreviated.
pub fn month_year_short(year: i64, month: i64) -> String {
    if valid(year, month, 1) {
        format!("{} {year}", month_name(month))
    } else {
        format!("{year}-{month:02}")
    }
}
