//! Astronomical Vietnamese Lunar Calendar (Âm Lịch Việt Nam, UTC+7)
//! Based on Hồ Ngọc Đức's astronomical algorithm (Jean Meeus).

use chrono::{Datelike, Local, NaiveDate};
use serde::Serialize;
use std::f64::consts::PI;

const VN_TZ: f64 = 7.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LunarDate {
    pub day: i32,
    pub month: i32,
    pub year: i32,
    pub is_leap: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CalendarDayCell {
    pub solar_year: i32,
    pub solar_month: u32,
    pub solar_day: u32,
    pub lunar_day: i32,
    pub lunar_month: i32,
    pub lunar_year: i32,
    pub is_leap: bool,
    pub lunar_label: String,
    pub is_current_month: bool,
    pub is_today: bool,
    pub is_weekend: bool,
    pub is_sunday: bool,
    pub is_lunar_special: bool,
    pub zodiac_en: String,
    pub can_chi_vi: String,
    pub days_until_tet: i64,
    pub weekday_name: String,
    pub month_name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonthCalendarPayload {
    pub year: i32,
    pub month: u32,
    pub month_name: String,
    pub today: CalendarDayCell,
    pub cells: Vec<CalendarDayCell>,
}

pub fn jd_from_date(dd: i32, mm: i32, yy: i32) -> i32 {
    let a = (14 - mm) / 12;
    let y = yy + 4800 - a;
    let m = mm + 12 * a - 3;
    let mut jd = dd + (153 * m + 2) / 5 + 365 * y + y / 4 - y / 100 + y / 400 - 32045;
    if jd < 2299161 {
        jd = dd + (153 * m + 2) / 5 + 365 * y + y / 4 - 32083;
    }
    jd
}

pub fn jd_to_date(jd: i32) -> (i32, i32, i32) {
    let (a, b, c) = if jd > 2299160 {
        let a = jd + 32044;
        let b = (4 * a + 3) / 146097;
        let c = a - (b * 146097) / 4;
        (a, b, c)
    } else {
        (0, 0, jd + 32082)
    };
    let _ = a;
    let d = (4 * c + 3) / 1461;
    let e = c - (1461 * d) / 4;
    let m = (5 * e + 2) / 153;
    let day = e - (153 * m + 2) / 5 + 1;
    let month = m + 3 - 12 * (m / 10);
    let year = b * 100 + d - 4800 + m / 10;
    (day, month, year)
}

fn new_moon(k: i32) -> f64 {
    let kf = k as f64;
    let t = kf / 1236.85;
    let t2 = t * t;
    let t3 = t2 * t;
    let dr = PI / 180.0;
    let mut jd1 = 2415020.75933 + 29.53058868 * kf + 0.0001178 * t2 - 0.000000155 * t3;
    jd1 += 0.00033 * ((166.56 + 132.87 * t - 0.009173 * t2) * dr).sin();
    let m = 359.2242 + 29.10535608 * kf - 0.0000333 * t2 - 0.00000347 * t3;
    let mpr = 306.0253 + 385.81691806 * kf + 0.0107306 * t2 + 0.00001236 * t3;
    let f = 21.2964 + 390.67050646 * kf - 0.0016528 * t2 - 0.00000239 * t3;
    let mut c1 = (0.1734 - 0.000393 * t) * (m * dr).sin() + 0.0021 * (2.0 * dr * m).sin();
    c1 = c1 - 0.4068 * (mpr * dr).sin() + 0.0161 * (dr * 2.0 * mpr).sin();
    c1 -= 0.0004 * (dr * 3.0 * mpr).sin();
    c1 = c1 + 0.0104 * (dr * 2.0 * f).sin() - 0.0051 * (dr * (m + mpr)).sin();
    c1 = c1 - 0.0074 * (dr * (m - mpr)).sin() + 0.0004 * (dr * (2.0 * f + m)).sin();
    c1 = c1 - 0.0004 * (dr * (2.0 * f - m)).sin() - 0.0006 * (dr * (2.0 * f + mpr)).sin();
    c1 = c1 + 0.0010 * (dr * (2.0 * f - mpr)).sin() + 0.0005 * (dr * (2.0 * mpr + m)).sin();
    let delta_t = if t < -11.0 {
        0.001 + 0.000839 * t + 0.0002261 * t2 - 0.00000845 * t3 - 0.000000081 * t * t3
    } else {
        -0.000278 + 0.000265 * t + 0.000262 * t2
    };
    jd1 + c1 - delta_t
}

fn sun_longitude(jdn: f64) -> f64 {
    let t = (jdn - 2451545.0) / 36525.0;
    let t2 = t * t;
    let dr = PI / 180.0;
    let m = 357.52910 + 35999.05030 * t - 0.0001559 * t2 - 0.00000048 * t * t2;
    let l0 = 280.46645 + 36000.76983 * t + 0.0003032 * t2;
    let mut dl = (1.914600 - 0.004817 * t - 0.000014 * t2) * (dr * m).sin();
    dl += (0.019993 - 0.000101 * t) * (dr * 2.0 * m).sin() + 0.000290 * (dr * 3.0 * m).sin();
    let mut l = (l0 + dl) * dr;
    l -= PI * 2.0 * (l / (PI * 2.0)).floor();
    l
}

fn get_lunar_month_11(yy: i32, tz: f64) -> i32 {
    let off = jd_from_date(31, 12, yy) as f64 - 2415021.0;
    let k = (off / 29.530588853).floor() as i32;
    let mut nm = get_new_moon_day(k, tz);
    let sun_long = get_sun_longitude(nm, tz);
    if sun_long >= 9 {
        nm = get_new_moon_day(k - 1, tz);
    }
    nm
}

fn get_new_moon_day(k: i32, tz: f64) -> i32 {
    (new_moon(k) + 0.5 + tz / 24.0).floor() as i32
}

fn get_sun_longitude(day_number: i32, tz: f64) -> i32 {
    (sun_longitude(day_number as f64 - 0.5 - tz / 24.0) / PI * 6.0).floor() as i32
}

fn get_leap_month_offset(a11: i32, tz: f64) -> i32 {
    let k = ((a11 as f64 - 2415021.076998695) / 29.530588853 + 0.5).floor() as i32;
    let mut i = 1;
    let mut arc = get_sun_longitude(get_new_moon_day(k + i, tz), tz);
    loop {
        let last = arc;
        i += 1;
        arc = get_sun_longitude(get_new_moon_day(k + i, tz), tz);
        if arc == last || i >= 14 {
            break;
        }
    }
    i - 1
}

pub fn solar_to_lunar(dd: i32, mm: i32, yy: i32) -> LunarDate {
    let day_number = jd_from_date(dd, mm, yy);
    let k = ((day_number as f64 - 2415021.076998695) / 29.530588853).floor() as i32;
    let mut month_start = get_new_moon_day(k + 1, VN_TZ);
    if month_start > day_number {
        month_start = get_new_moon_day(k, VN_TZ);
    }
    let mut a11 = get_lunar_month_11(yy, VN_TZ);
    let mut b11 = a11;
    let lunar_year = if a11 >= month_start {
        a11 = get_lunar_month_11(yy - 1, VN_TZ);
        yy
    } else {
        b11 = get_lunar_month_11(yy + 1, VN_TZ);
        yy + 1
    };
    let lunar_day = day_number - month_start + 1;
    let diff = ((month_start - a11) as f64 / 29.0).floor() as i32;
    let mut lunar_leap = false;
    let mut lunar_month = diff + 11;
    if b11 - a11 > 365 {
        let leap_month_diff = get_leap_month_offset(a11, VN_TZ);
        if diff >= leap_month_diff {
            lunar_month = diff + 10;
            if diff == leap_month_diff {
                lunar_leap = true;
            }
        }
    }
    if lunar_month > 12 {
        lunar_month -= 12;
    }
    let final_year = if lunar_month >= 11 && diff < 4 {
        lunar_year - 1
    } else {
        lunar_year
    };
    LunarDate {
        day: lunar_day,
        month: lunar_month,
        year: final_year,
        is_leap: lunar_leap,
    }
}

pub fn lunar_to_solar(lunar_day: i32, lunar_month: i32, lunar_year: i32, lunar_leap: bool) -> (i32, i32, i32) {
    let (a11, b11) = if lunar_month < 11 {
        (
            get_lunar_month_11(lunar_year - 1, VN_TZ),
            get_lunar_month_11(lunar_year, VN_TZ),
        )
    } else {
        (
            get_lunar_month_11(lunar_year, VN_TZ),
            get_lunar_month_11(lunar_year + 1, VN_TZ),
        )
    };
    let k = (0.5 + (a11 as f64 - 2415021.076998695) / 29.530588853).floor() as i32;
    let mut off = lunar_month - 11;
    if off < 0 {
        off += 12;
    }
    if b11 - a11 > 365 {
        let leap_off = get_leap_month_offset(a11, VN_TZ);
        let mut leap_month = leap_off - 2;
        if leap_month < 0 {
            leap_month += 12;
        }
        if lunar_leap && lunar_month != leap_month {
            return (0, 0, 0);
        } else if lunar_leap || off >= leap_off {
            off += 1;
        }
    }
    let month_start = get_new_moon_day(k + off, VN_TZ);
    jd_to_date(month_start + lunar_day - 1)
}

pub fn zodiac_en(lunar_year: i32) -> &'static str {
    const ANIMALS: [&str; 12] = [
        "Year of the Rat",
        "Year of the Ox",
        "Year of the Tiger",
        "Year of the Cat",
        "Year of the Dragon",
        "Year of the Snake",
        "Year of the Horse",
        "Year of the Goat",
        "Year of the Monkey",
        "Year of the Rooster",
        "Year of the Dog",
        "Year of the Pig",
    ];
    let idx = ((lunar_year + 8).rem_euclid(12)) as usize;
    ANIMALS[idx]
}

pub fn can_chi_vi(lunar_year: i32) -> String {
    const CAN: [&str; 10] = [
        "Giáp", "Ất", "Bính", "Đinh", "Mậu", "Kỷ", "Canh", "Tân", "Nhâm", "Quý",
    ];
    const CHI: [&str; 12] = [
        "Tý", "Sửu", "Dần", "Mão", "Thìn", "Tỵ", "Ngọ", "Mùi", "Thân", "Dậu", "Tuất", "Hợi",
    ];
    let can = CAN[((lunar_year + 6).rem_euclid(10)) as usize];
    let chi = CHI[((lunar_year + 8).rem_euclid(12)) as usize];
    format!("Năm {} {}", can, chi)
}

pub fn days_until_lunar_new_year(dd: i32, mm: i32, yy: i32) -> i64 {
    let today_jd = jd_from_date(dd, mm, yy);
    let lunar = solar_to_lunar(dd, mm, yy);
    // If today is Lunar 1/1, days until Tet is 0
    if lunar.month == 1 && lunar.day == 1 && !lunar.is_leap {
        return 0;
    }
    let next_tet_year = lunar.year + 1;
    let (td, tm, ty) = lunar_to_solar(1, 1, next_tet_year, false);
    let tet_jd = jd_from_date(td, tm, ty);
    (tet_jd - today_jd).max(0) as i64
}

fn month_name_en(m: u32) -> &'static str {
    match m {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "",
    }
}

fn weekday_name_en(d: NaiveDate) -> &'static str {
    match d.weekday() {
        chrono::Weekday::Mon => "MONDAY",
        chrono::Weekday::Tue => "TUESDAY",
        chrono::Weekday::Wed => "WEDNESDAY",
        chrono::Weekday::Thu => "THURSDAY",
        chrono::Weekday::Fri => "FRIDAY",
        chrono::Weekday::Sat => "SATURDAY",
        chrono::Weekday::Sun => "SUNDAY",
    }
}

fn build_cell(date: NaiveDate, current_month: u32, today: NaiveDate) -> CalendarDayCell {
    let lunar = solar_to_lunar(date.day() as i32, date.month() as i32, date.year());
    let lunar_label = if lunar.day == 1 {
        format!("{}/{}", lunar.day, lunar.month)
    } else {
        lunar.day.to_string()
    };
    let wd = date.weekday();
    CalendarDayCell {
        solar_year: date.year(),
        solar_month: date.month(),
        solar_day: date.day(),
        lunar_day: lunar.day,
        lunar_month: lunar.month,
        lunar_year: lunar.year,
        is_leap: lunar.is_leap,
        lunar_label,
        is_current_month: date.month() == current_month,
        is_today: date == today,
        is_weekend: matches!(wd, chrono::Weekday::Sat | chrono::Weekday::Sun),
        is_sunday: wd == chrono::Weekday::Sun,
        is_lunar_special: lunar.day == 1 || lunar.day == 15,
        zodiac_en: zodiac_en(lunar.year).to_string(),
        can_chi_vi: can_chi_vi(lunar.year),
        days_until_tet: days_until_lunar_new_year(date.day() as i32, date.month() as i32, date.year()),
        weekday_name: weekday_name_en(date).to_string(),
        month_name: month_name_en(date.month()).to_string(),
    }
}

pub fn build_month_calendar(year: i32, month: u32) -> MonthCalendarPayload {
    let today = Local::now().date_naive();
    let clamped_month = month.clamp(1, 12);
    let first_of_month = NaiveDate::from_ymd_opt(year, clamped_month, 1).unwrap_or(today);
    let offset = first_of_month.weekday().num_days_from_monday() as i64;
    let start_date = first_of_month - chrono::Duration::days(offset);

    let mut cells = Vec::with_capacity(42);
    for i in 0..42 {
        let d = start_date + chrono::Duration::days(i);
        cells.push(build_cell(d, clamped_month, today));
    }

    MonthCalendarPayload {
        year,
        month: clamped_month,
        month_name: month_name_en(clamped_month).to_string(),
        today: build_cell(today, today.month(), today),
        cells,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_dec_18_2026_matches_reference_image() {
        // Reference screenshot shows:
        // FRIDAY 18 December 2026 -> Lunar 10/11, Year of the Horse, 50 days until Lunar New Year
        let l = solar_to_lunar(18, 12, 2026);
        assert_eq!(l.day, 10);
        assert_eq!(l.month, 11);
        assert_eq!(l.year, 2026);
        assert!(!l.is_leap);
        assert_eq!(zodiac_en(l.year), "Year of the Horse");
        assert_eq!(can_chi_vi(l.year), "Năm Bính Ngọ");
        assert_eq!(days_until_lunar_new_year(18, 12, 2026), 50);
    }

    #[test]
    fn verify_tet_2027_is_feb_6() {
        let (d, m, y) = lunar_to_solar(1, 1, 2027, false);
        assert_eq!((d, m, y), (6, 2, 2027));
        assert_eq!(days_until_lunar_new_year(6, 2, 2027), 0);
    }

    #[test]
    fn month_calendar_has_42_cells() {
        let cal = build_month_calendar(2026, 12);
        assert_eq!(cal.cells.len(), 42);
        assert_eq!(cal.month_name, "December");
    }
}
