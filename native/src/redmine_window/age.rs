/// Formats a saved UTC Unix timestamp relative to `now` as a concise import-age label.
pub(super) fn last_import(checked: i64, now: i64) -> String {
    if checked <= 0 {
        return String::from("Last import unknown");
    }
    if now <= 0 {
        return String::from("Check system clock");
    }
    let diff = i128::from(now) - i128::from(checked);
    if diff < -60 {
        return String::from("Check system clock");
    }
    if diff < 60 {
        return String::from("Last import just now");
    }
    if diff < 3600 {
        return format!("Last import {} min ago", diff / 60);
    }
    if diff < 86_400 {
        let hours = diff / 3600;
        let unit = if hours == 1 { "hour" } else { "hours" };
        return format!("Last import {hours} {unit} ago");
    }
    let days = diff / 86_400;
    let unit = if days == 1 { "day" } else { "days" };
    format!("Last import {days} {unit} ago")
}

#[cfg(test)]
mod tests {
    use super::last_import;

    #[test]
    fn formats_units_pluralization_clock_skew_and_bounds() {
        assert_eq!(last_import(0, 1000), "Last import unknown");
        assert_eq!(last_import(-5, 1000), "Last import unknown");
        assert_eq!(last_import(i64::MIN, i64::MAX), "Last import unknown");
        assert_eq!(last_import(1000, 0), "Check system clock");
        assert_eq!(last_import(1000, -1), "Check system clock");
        assert_eq!(last_import(1061, 1000), "Check system clock");
        assert_eq!(last_import(i64::MAX, 1), "Check system clock");
        assert_eq!(last_import(1060, 1000), "Last import just now");
        assert_eq!(last_import(1000, 1000), "Last import just now");
        assert_eq!(last_import(1000, 1059), "Last import just now");
        assert_eq!(last_import(1000, 1060), "Last import 1 min ago");
        assert_eq!(last_import(1000, 4599), "Last import 59 min ago");
        assert_eq!(last_import(1000, 4600), "Last import 1 hour ago");
        assert_eq!(last_import(1000, 8200), "Last import 2 hours ago");
        assert_eq!(last_import(1000, 87_399), "Last import 23 hours ago");
        assert_eq!(last_import(1000, 87_400), "Last import 1 day ago");
        assert_eq!(last_import(1000, 173_800), "Last import 2 days ago");
        assert!(last_import(1, i64::MAX).ends_with("days ago"));
    }
}
