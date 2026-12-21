const MAX_HOURS_HUNDREDTHS: u32 = 2400;
const MAX_MINUTES: u32 = 24 * 60;
const MAX_TIME_COMMENT_CHARS: usize = 255;
const MAX_COMMENT_CHARS: usize = 8000;

/// Parses a manual Redmine time-entry duration in hours (`> 0` and `<= 24`).
///
/// Accepts unsigned decimal values using `.` or `,` with up to two fractional digits
/// (for example `1.5`, `1,25`, `24`) and `H:MM` clock durations (`00`..=`59` minutes).
pub fn hours(input: &str) -> Result<f64, &'static str> {
    if input.chars().any(char::is_control) {
        return Err("Use digits with a colon or a decimal separator.");
    }
    let s = input.trim();
    if s.is_empty() {
        return Err("Enter the time spent on this issue.");
    }
    if let Some((h_str, m_str)) = s.split_once(':') {
        if !(1..=2).contains(&h_str.len())
            || m_str.len() != 2
            || !h_str.bytes().all(|b| b.is_ascii_digit())
            || !m_str.bytes().all(|b| b.is_ascii_digit())
        {
            return Err("Enter hours and minutes, such as 1:30.");
        }
        let h: u32 = h_str.parse().map_err(|_| "invalid hours")?;
        let m: u32 = m_str.parse().map_err(|_| "invalid minutes")?;
        if m > 59 {
            return Err("Use minutes from 00 to 59.");
        }
        let total_min = h * 60 + m;
        if total_min == 0 || total_min > MAX_MINUTES {
            return Err("Enter more than zero and at most 24 hours.");
        }
        return Ok(f64::from(total_min) / 60.0);
    }

    let (int_str, frac_str) = match s.split_once(['.', ',']) {
        Some((i, f)) => {
            if !(1..=2).contains(&f.len()) || !f.bytes().all(|b| b.is_ascii_digit()) {
                return Err("Use at most two decimal places.");
            }
            (i, f)
        }
        None => (s, ""),
    };
    if !(1..=2).contains(&int_str.len()) || !int_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Enter hours as 1:30 or 1.5.");
    }
    let whole: u32 = int_str.parse().map_err(|_| "invalid hours")?;
    let frac: u32 = match frac_str.len() {
        0 => 0,
        1 => frac_str.parse::<u32>().map_err(|_| "invalid hours")? * 10,
        2 => frac_str.parse().map_err(|_| "invalid hours")?,
        _ => return Err("Use at most two decimal places."),
    };
    let hundredths = whole * 100 + frac;
    if hundredths == 0 || hundredths > MAX_HOURS_HUNDREDTHS {
        return Err("Enter more than zero and at most 24 hours.");
    }
    Ok(f64::from(hundredths) / 100.0)
}

/// Validates a Gregorian calendar date formatted strictly as `YYYY-MM-DD`.
pub fn date(input: &str) -> Result<String, &'static str> {
    if input.chars().any(char::is_control) {
        return Err("Use a date in YYYY-MM-DD format.");
    }
    let s = input.trim();
    let b = s.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !b[0..4].iter().all(u8::is_ascii_digit)
        || !b[5..7].iter().all(u8::is_ascii_digit)
        || !b[8..10].iter().all(u8::is_ascii_digit)
    {
        return Err("Use a date in YYYY-MM-DD format.");
    }
    let year: u32 = s[0..4]
        .parse()
        .map_err(|_| "Enter a four-digit year after 0000.")?;
    let month: u32 = s[5..7].parse().map_err(|_| "Use a month from 01 to 12.")?;
    let day: u32 = s[8..10]
        .parse()
        .map_err(|_| "Enter a valid day for this month.")?;
    if year == 0 {
        return Err("Enter a four-digit year after 0000.");
    }
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err("Use a month from 01 to 12."),
    };
    if day == 0 || day > max_day {
        return Err("Enter a valid day for this month.");
    }
    Ok(s.to_owned())
}

/// Validates and trims a comment or optional time-entry note.
///
/// Allows Unicode and `\n`, rejects NUL and other control characters, allows empty
/// strings only when `time == true`, and enforces `255` (time) or `8000` (comment) chars.
pub fn message(input: &str, time: bool) -> Result<String, &'static str> {
    if input.chars().any(|c| c.is_control() && c != '\n') {
        return Err("Remove tabs and other control characters.");
    }
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return if time {
            Ok(String::new())
        } else {
            Err("Enter a comment to review.")
        };
    }
    let limit = if time {
        MAX_TIME_COMMENT_CHARS
    } else {
        MAX_COMMENT_CHARS
    };
    if trimmed.chars().count() > limit {
        return Err(if time {
            "Keep the description within 255 characters."
        } else {
            "Keep the comment within 8,000 characters."
        });
    }
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_decimal_and_clock() {
        assert_eq!(hours("1.5"), Ok(1.5));
        assert_eq!(hours(" 1,5 "), Ok(1.5));
        assert_eq!(hours("0.01"), Ok(0.01));
        assert_eq!(hours("0,25"), Ok(0.25));
        assert_eq!(hours("24"), Ok(24.0));
        assert_eq!(hours("24.00"), Ok(24.0));
        assert_eq!(hours("24,00"), Ok(24.0));
        assert_eq!(hours("1:30"), Ok(1.5));
        assert_eq!(hours("0:30"), Ok(0.5));
        assert_eq!(hours("00:15"), Ok(0.25));
        assert_eq!(hours("24:00"), Ok(24.0));
        assert!((hours("0:01").unwrap() - (1.0 / 60.0)).abs() < 1e-12);

        for bad in [
            "", "   ", "0", "0.0", "0.00", "0,00", "0:00", "24.01", "24,01", "25", "24:01",
            "25:00", "1.234", "1,234", "1.", "1,", ".5", ",5", "1.2.3", "1,2.3", "1:5", "1:60",
            "1:99", ":30", "1:", "1:30:00", "+1.5", "-1.5", "-0:30", "1e1", "1E0", "NaN", "inf",
            "infinity", "1.5\n", "1.5\0",
        ] {
            assert!(hours(bad).is_err(), "expected err for {bad:?}");
        }
    }

    #[test]
    fn date_gregorian_and_leap_years() {
        assert_eq!(date("2026-04-18"), Ok(String::from("2026-04-18")));
        assert_eq!(date(" 2024-02-29 "), Ok(String::from("2024-02-29")));
        assert_eq!(date("2000-02-29"), Ok(String::from("2000-02-29")));
        assert_eq!(date("1900-02-28"), Ok(String::from("1900-02-28")));
        assert_eq!(date("2026-04-30"), Ok(String::from("2026-04-30")));
        assert_eq!(date("2026-12-31"), Ok(String::from("2026-12-31")));

        for bad in [
            "",
            "0000-01-01",
            "2026-02-29",
            "1900-02-29",
            "2100-02-29",
            "2026-04-31",
            "2026-00-10",
            "2026-13-10",
            "2026-01-00",
            "2026-01-32",
            "2026-4-18",
            "2026/04/18",
            "2026-04-18T10:00:00Z",
            "2026-04-18\n",
            "2026-04-18\0",
        ] {
            assert!(date(bad).is_err(), "expected err for {bad:?}");
        }
    }

    #[test]
    fn message_trim_unicode_newlines_controls_and_limits() {
        assert_eq!(message("", true), Ok(String::new()));
        assert_eq!(message("  \n  ", true), Ok(String::new()));
        assert!(message("", false).is_err());
        assert!(message("  \n  ", false).is_err());

        assert_eq!(
            message("  Merhaba ğ ş ı İ\nSatır 2  ", false),
            Ok(String::from("Merhaba ğ ş ı İ\nSatır 2"))
        );
        assert_eq!(
            message("  Fixed redirect  ", true),
            Ok(String::from("Fixed redirect"))
        );

        let max_time = "ğ".repeat(MAX_TIME_COMMENT_CHARS);
        let over_time = "ğ".repeat(MAX_TIME_COMMENT_CHARS + 1);
        assert_eq!(message(&max_time, true), Ok(max_time));
        assert!(message(&over_time, true).is_err());

        let max_note = "a".repeat(MAX_COMMENT_CHARS);
        let over_note = "a".repeat(MAX_COMMENT_CHARS + 1);
        assert_eq!(message(&max_note, false), Ok(max_note));
        assert!(message(&over_note, false).is_err());

        for bad in [
            "a\0b",
            "\0",
            "a\x07b",
            "a\tb",
            "a\rb",
            "a\x1b[31mb",
            "a\x7fb",
            "a\u{009b}31mb",
        ] {
            assert!(message(bad, true).is_err(), "expected time err for {bad:?}");
            assert!(
                message(bad, false).is_err(),
                "expected comment err for {bad:?}"
            );
        }
    }
}
