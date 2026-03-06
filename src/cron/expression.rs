use std::fmt;

/// [day][hour], day 0=Mon..6=Sun, hour 0..23. Columns=days, Rows=hours.
pub type DotGrid = [[bool; 24]; 7];

#[derive(Debug, Clone)]
pub struct GridIncompatible;

impl fmt::Display for GridIncompatible {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cron expression is not compatible with hour-granularity dot grid")
    }
}

// cron DOW: 0=Sun,1=Mon,2=Tue,3=Wed,4=Thu,5=Fri,6=Sat,7=Sun(alias)
// grid day: 0=Mon,1=Tue,2=Wed,3=Thu,4=Fri,5=Sat,6=Sun

fn cron_dow_to_grid_day(cron_dow: u8) -> u8 {
    match cron_dow {
        0 | 7 => 6, // Sunday → grid index 6
        1 => 0,     // Monday → grid index 0
        2 => 1,
        3 => 2,
        4 => 3,
        5 => 4,
        6 => 5, // Saturday → grid index 5
        _ => 0,
    }
}

fn grid_day_to_cron_dow(grid_day: u8) -> u8 {
    match grid_day {
        0 => 1, // Mon
        1 => 2, // Tue
        2 => 3, // Wed
        3 => 4, // Thu
        4 => 5, // Fri
        5 => 6, // Sat
        6 => 0, // Sun
        _ => 0,
    }
}

/// Compatible only when minute == "0", DOM == "*", MON == "*".
pub fn is_grid_compatible(expr: &str) -> bool {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        return false;
    }
    parts[0] == "0" && parts[2] == "*" && parts[3] == "*"
}

/// Expand a single cron field (e.g. "1-5", "*/2", "1,3,5", "*") into a set of values 0..max.
fn expand_field(field: &str, max: u8) -> Option<Vec<u8>> {
    if field == "*" {
        return Some((0..=max).collect());
    }
    let mut result = Vec::new();
    for part in field.split(',') {
        if let Some(step_str) = part.strip_prefix("*/") {
            let step: u8 = step_str.parse().ok()?;
            if step == 0 { return None; }
            let mut v = 0u8;
            while v <= max {
                result.push(v);
                v = v.checked_add(step)?;
            }
        } else if let Some((start_s, end_s)) = part.split_once('-') {
            let start: u8 = start_s.parse().ok()?;
            let end: u8 = end_s.parse().ok()?;
            if start > end || end > max { return None; }
            for v in start..=end {
                result.push(v);
            }
        } else {
            let v: u8 = part.parse().ok()?;
            if v > max && v != 7 { return None; } // allow 7=Sun in DOW
            result.push(v);
        }
    }
    Some(result)
}

pub fn cron_to_grid(expr: &str) -> Result<DotGrid, GridIncompatible> {
    if !is_grid_compatible(expr) {
        return Err(GridIncompatible);
    }
    let parts: Vec<&str> = expr.split_whitespace().collect();
    let hour_field = parts[1];
    let dow_field = parts[4];

    let hours = expand_field(hour_field, 23).ok_or(GridIncompatible)?;
    // DOW max is 7 (Sun alias)
    let dows = expand_field(dow_field, 7).ok_or(GridIncompatible)?;

    let mut grid: DotGrid = [[false; 24]; 7];
    for cron_dow in dows {
        let day = cron_dow_to_grid_day(cron_dow) as usize;
        for &hour in &hours {
            grid[day][hour as usize] = true;
        }
    }
    Ok(grid)
}

pub fn grid_to_cron(grid: &DotGrid) -> String {
    // Collect active hours and days
    let active_hours: Vec<u8> = (0u8..24).filter(|&h| grid.iter().any(|d| d[h as usize])).collect();
    let active_days: Vec<u8> = (0u8..7).filter(|&d| grid[d as usize].iter().any(|&b| b)).collect();

    if active_hours.is_empty() || active_days.is_empty() {
        // Empty grid: minimal cron
        return "0 0 * * *".to_string();
    }

    let hour_field = compress_field(&active_hours, 0, 23);
    let dow_field = compress_dow_field(&active_days);

    format!("0 {} * * {}", hour_field, dow_field)
}

/// Compress a sorted list of values into a compact cron field string.
fn compress_field(vals: &[u8], min: u8, max: u8) -> String {
    if vals.len() as u8 == max - min + 1 {
        return "*".to_string();
    }
    // Check for step pattern (*/N)
    if vals.len() >= 2 {
        let step = vals[1] - vals[0];
        if step > 0 && vals.windows(2).all(|w| w[1] - w[0] == step) {
            let expected_count = ((max - min) / step) + 1;
            if vals.len() as u8 == expected_count && vals[0] == min {
                return format!("*/{}", step);
            }
        }
    }
    vals.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")
}

fn compress_dow_field(grid_days: &[u8]) -> String {
    if grid_days.len() == 7 {
        return "*".to_string();
    }
    // Convert grid days to cron DOW values
    let mut cron_dows: Vec<u8> = grid_days.iter().map(|&d| grid_day_to_cron_dow(d)).collect();
    cron_dows.sort();
    // Check for weekdays (1-5)
    if cron_dows == vec![1, 2, 3, 4, 5] {
        return "1-5".to_string();
    }
    // Check for weekends (0,6)
    if cron_dows == vec![0, 6] {
        return "0,6".to_string();
    }
    cron_dows.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatible_check() {
        assert!(is_grid_compatible("0 9 * * 1"));
        assert!(is_grid_compatible("0 * * * *"));
        assert!(!is_grid_compatible("30 9 * * 1")); // minute != 0
        assert!(!is_grid_compatible("0 9 1 * 1")); // DOM != *
        assert!(!is_grid_compatible("0 9 * 1 1")); // MON != *
        assert!(!is_grid_compatible("bad expr"));
    }

    #[test]
    fn round_trip_simple() {
        let grid = cron_to_grid("0 9 * * 1").unwrap(); // Monday at 9
        assert!(grid[0][9]); // Mon = grid[0]
        let cron = grid_to_cron(&grid);
        let grid2 = cron_to_grid(&cron).unwrap();
        assert_eq!(grid, grid2);
    }

    #[test]
    fn round_trip_all_days() {
        let grid = cron_to_grid("0 * * * *").unwrap();
        for d in 0..7 {
            for h in 0..24 {
                assert!(grid[d][h]);
            }
        }
        let cron = grid_to_cron(&grid);
        assert_eq!(cron, "0 * * * *");
    }

    #[test]
    fn dow_mapping() {
        // cron DOW 0 = Sun = grid day 6
        assert_eq!(cron_dow_to_grid_day(0), 6);
        // cron DOW 1 = Mon = grid day 0
        assert_eq!(cron_dow_to_grid_day(1), 0);
        // grid day 6 = Sun → cron DOW 0
        assert_eq!(grid_day_to_cron_dow(6), 0);
        // grid day 0 = Mon → cron DOW 1
        assert_eq!(grid_day_to_cron_dow(0), 1);
    }

    #[test]
    fn weekdays_pattern() {
        let grid = cron_to_grid("0 9 * * 1-5").unwrap();
        // Mon-Fri (grid 0-4) at hour 9 should be true
        for d in 0..5usize {
            assert!(grid[d][9], "day {} should be active", d);
        }
        // Sat(5) and Sun(6) should be false
        assert!(!grid[5][9]);
        assert!(!grid[6][9]);
        let cron = grid_to_cron(&grid);
        assert_eq!(cron, "0 9 * * 1-5");
    }

    #[test]
    fn incompatible_returns_err() {
        assert!(cron_to_grid("30 9 * * 1").is_err());
        assert!(cron_to_grid("0 9 1 * 1").is_err());
    }
}
