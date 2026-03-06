use std::fmt;

#[derive(Debug, Clone)]
pub struct NlParseError {
    pub hint: String,
}

impl fmt::Display for NlParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.hint)
    }
}

fn err(hint: &str) -> NlParseError {
    NlParseError { hint: hint.to_string() }
}

fn dow_name_to_num(name: &str) -> Option<u8> {
    match name.to_lowercase().as_str() {
        "sunday" | "sun" => Some(0),
        "monday" | "mon" => Some(1),
        "tuesday" | "tue" => Some(2),
        "wednesday" | "wed" => Some(3),
        "thursday" | "thu" => Some(4),
        "friday" | "fri" => Some(5),
        "saturday" | "sat" => Some(6),
        _ => None,
    }
}

fn dow_num_to_name(n: u8) -> &'static str {
    match n {
        0 => "sunday",
        1 => "monday",
        2 => "tuesday",
        3 => "wednesday",
        4 => "thursday",
        5 => "friday",
        6 => "saturday",
        _ => "unknown",
    }
}

/// Parse HH or HH:MM, returning (hour, minute).
fn parse_time(s: &str) -> Option<(u8, u8)> {
    let s = s.trim();
    if let Some((h, m)) = s.split_once(':') {
        let h: u8 = h.parse().ok()?;
        let m: u8 = m.parse().ok()?;
        if h > 23 || m > 59 { return None; }
        Some((h, m))
    } else {
        let h: u8 = s.parse().ok()?;
        if h > 23 { return None; }
        Some((h, 0))
    }
}

/// Parse natural language schedule into a 5-field cron expression.
pub fn parse_nl(input: &str) -> Result<String, NlParseError> {
    let s = input.trim().to_lowercase();

    // ── Simple keywords ───────────────────────────────────────────────────────

    if s == "midnight" {
        return Ok("0 0 * * *".to_string());
    }
    if s == "noon" {
        return Ok("0 12 * * *".to_string());
    }
    if s == "hourly" {
        return Ok("0 * * * *".to_string());
    }

    // ── every N min|hour|day ──────────────────────────────────────────────────

    if let Some(rest) = s.strip_prefix("every ") {
        let rest = rest.trim();

        // Check weekday names FIRST (before unit suffixes, since "monday" ends with "day")
        if let Some(dow) = dow_name_to_num(rest) {
            return Ok(format!("0 0 * * {}", dow));
        }

        // every N min[utes]
        if let Some(unit_part) = ["minutes", "minute", "min"]
            .iter()
            .find_map(|&u| rest.strip_suffix(u))
        {
            let n: u32 = unit_part
                .trim()
                .parse()
                .map_err(|_| err("try: every 5 minutes"))?;
            if n == 0 || n > 59 {
                return Err(err("interval must be 1–59 minutes"));
            }
            return Ok(format!("*/{} * * * *", n));
        }

        if let Some(unit_part) = ["hours", "hour"].iter().find_map(|&u| rest.strip_suffix(u)) {
            let n: u32 = unit_part
                .trim()
                .parse()
                .map_err(|_| err("try: every 2 hours"))?;
            if n == 0 || n > 23 {
                return Err(err("interval must be 1–23 hours"));
            }
            return Ok(format!("0 */{} * * *", n));
        }

        if let Some(unit_part) = ["days", "day"].iter().find_map(|&u| rest.strip_suffix(u)) {
            let n: u32 = unit_part
                .trim()
                .parse()
                .map_err(|_| err("try: every 3 days"))?;
            if n == 0 || n > 31 {
                return Err(err("interval must be 1–31 days"));
            }
            return Ok(format!("0 0 */{} * *", n));
        }

        return Err(err("try: every monday, every 5 minutes, every 2 hours"));
    }

    // ── daily at HH[:MM] ─────────────────────────────────────────────────────

    if let Some(time_part) = s.strip_prefix("daily at ") {
        let (h, m) = parse_time(time_part)
            .ok_or_else(|| err("try: daily at 9 or daily at 14:30"))?;
        return Ok(format!("{} {} * * *", m, h));
    }

    // ── weekdays at HH[:MM] ──────────────────────────────────────────────────

    if let Some(time_part) = s.strip_prefix("weekdays at ") {
        let (h, m) = parse_time(time_part)
            .ok_or_else(|| err("try: weekdays at 9"))?;
        return Ok(format!("{} {} * * 1-5", m, h));
    }

    // ── weekends at HH[:MM] ──────────────────────────────────────────────────

    if let Some(time_part) = s.strip_prefix("weekends at ") {
        let (h, m) = parse_time(time_part)
            .ok_or_else(|| err("try: weekends at 10"))?;
        return Ok(format!("{} {} * * 0,6", m, h));
    }

    // ── [weekday]s at HH[:MM] ────────────────────────────────────────────────

    if let Some(at_idx) = s.find(" at ") {
        let day_part = &s[..at_idx];
        let time_part = &s[at_idx + 4..];
        // strip trailing 's'
        let day_name = day_part.strip_suffix('s').unwrap_or(day_part);
        if let Some(dow) = dow_name_to_num(day_name) {
            let (h, m) = parse_time(time_part)
                .ok_or_else(|| err("try: mondays at 9 or tuesdays at 14:30"))?;
            return Ok(format!("{} {} * * {}", m, h, dow));
        }
    }

    Err(err(
        "unrecognized schedule — try: daily at 9, every monday, every 5 minutes, weekdays at 9",
    ))
}

/// Inverse of `parse_nl` — maps known cron patterns to English descriptions.
/// Returns `None` for unrecognized patterns.
pub fn describe_cron(expr: &str) -> Option<String> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        return None;
    }
    let (min, hour, dom, mon, dow) = (parts[0], parts[1], parts[2], parts[3], parts[4]);

    // Only handle DOM=* MON=* cases
    if dom != "*" || mon != "*" {
        return None;
    }

    // Exact keywords
    if min == "0" && hour == "0" && dow == "*" {
        return Some("daily at midnight".to_string());
    }
    if min == "0" && hour == "12" && dow == "*" {
        return Some("daily at noon".to_string());
    }
    if min == "0" && hour == "*" && dow == "*" {
        return Some("hourly".to_string());
    }

    // */N * * * *  →  every N minutes
    if let Some(n_str) = min.strip_prefix("*/") {
        if hour == "*" && dow == "*" {
            let n: u32 = n_str.parse().ok()?;
            return Some(format!("every {} minutes", n));
        }
    }

    // 0 */N * * *  →  every N hours
    if min == "0" {
        if let Some(n_str) = hour.strip_prefix("*/") {
            if dow == "*" {
                let n: u32 = n_str.parse().ok()?;
                return Some(format!("every {} hours", n));
            }
        }
    }

    // 0 H * * D  or  M H * * D  (single DOW digit, 0-6)
    let single_dow: Option<u8> = if dow.len() == 1 { dow.parse().ok() } else { None };

    // 0 H * * * or M H * * *  →  daily at H:MM
    if dow == "*" {
        let h: u8 = hour.parse().ok()?;
        let m: u8 = min.parse().ok()?;
        if h <= 23 && m <= 59 {
            if m == 0 {
                return Some(format!("daily at {}:00", h));
            } else {
                return Some(format!("daily at {}:{:02}", h, m));
            }
        }
        return None;
    }

    // weekdays / weekends
    if dow == "1-5" {
        let h: u8 = hour.parse().ok()?;
        let m: u8 = min.parse().ok()?;
        if m == 0 {
            return Some(format!("weekdays at {}:00", h));
        } else {
            return Some(format!("weekdays at {}:{:02}", h, m));
        }
    }
    if dow == "0,6" {
        let h: u8 = hour.parse().ok()?;
        let m: u8 = min.parse().ok()?;
        if m == 0 {
            return Some(format!("weekends at {}:00", h));
        } else {
            return Some(format!("weekends at {}:{:02}", h, m));
        }
    }

    // Single DOW:  0 H * * D  or  M H * * D
    if let Some(d) = single_dow {
        if d > 6 {
            return None;
        }
        let h: u8 = hour.parse().ok()?;
        let m: u8 = min.parse().ok()?;
        let name = dow_num_to_name(d);
        if m == 0 {
            return Some(format!("{}s at {}:00", name, h));
        } else {
            return Some(format!("{}s at {}:{:02}", name, h, m));
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_nl_all_patterns() {
        let cases = vec![
            ("every 5 minutes", "*/5 * * * *"),
            ("every 2 hours", "0 */2 * * *"),
            ("every 3 days", "0 0 */3 * *"),
            ("every monday", "0 0 * * 1"),
            ("mondays at 9", "0 9 * * 1"),
            ("tuesdays at 14:30", "30 14 * * 2"),
            ("daily at 3", "0 3 * * *"),
            ("daily at 14:30", "30 14 * * *"),
            ("weekdays at 9", "0 9 * * 1-5"),
            ("weekends at 10", "0 10 * * 0,6"),
            ("midnight", "0 0 * * *"),
            ("noon", "0 12 * * *"),
            ("hourly", "0 * * * *"),
        ];
        for (input, expected) in cases {
            let result = parse_nl(input).unwrap_or_else(|e| panic!("{}: {}", input, e.hint));
            assert_eq!(result, expected, "input: {}", input);
        }
    }

    #[test]
    fn parse_nl_error() {
        assert!(parse_nl("every fortnight").is_err());
        assert!(parse_nl("run now").is_err());
    }

    #[test]
    fn describe_cron_table() {
        let cases = vec![
            ("0 3 * * *", Some("daily at 3:00")),
            ("0 9 * * 1", Some("mondays at 9:00")),
            ("*/5 * * * *", Some("every 5 minutes")),
            ("30 14 * * 1-5", Some("weekdays at 14:30")),
            ("0 0 * * 0,6", Some("weekends at 0:00")),
            ("*/7 3 * * 1,3", None),
        ];
        for (expr, expected) in cases {
            let result = describe_cron(expr);
            assert_eq!(
                result.as_deref(),
                expected,
                "expr: {}",
                expr
            );
        }
    }

    #[test]
    fn round_trip_describe() {
        let cases = vec![
            ("daily at 9", "daily at 9:00"),
            ("every 5 minutes", "every 5 minutes"),
            ("mondays at 9", "mondays at 9:00"),
            ("weekdays at 9", "weekdays at 9:00"),
            ("weekends at 10", "weekends at 10:00"),
        ];
        for (input, expected_desc) in cases {
            let cron = parse_nl(input).unwrap();
            let desc = describe_cron(&cron).unwrap_or_else(|| panic!("no desc for {}", cron));
            assert_eq!(desc, expected_desc, "input: {}", input);
        }
    }
}
