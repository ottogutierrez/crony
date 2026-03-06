use crony::cron::nl_parser::{describe_cron, parse_nl};

#[test]
fn parse_nl_all_11_patterns() {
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
    for (input, expected) in &cases {
        let result = parse_nl(input).unwrap_or_else(|e| panic!("{}: {}", input, e.hint));
        assert_eq!(&result, expected, "input: {}", input);
    }
}

#[test]
fn parse_nl_error_case() {
    assert!(parse_nl("every fortnight").is_err());
    assert!(parse_nl("run this now").is_err());
    assert!(parse_nl("").is_err());
}

#[test]
fn describe_cron_table() {
    let cases: Vec<(&str, Option<&str>)> = vec![
        ("0 3 * * *", Some("daily at 3:00")),
        ("0 9 * * 1", Some("mondays at 9:00")),
        ("*/5 * * * *", Some("every 5 minutes")),
        ("30 14 * * 1-5", Some("weekdays at 14:30")),
        ("0 0 * * 0,6", Some("weekends at 0:00")),
        ("*/7 3 * * 1,3", None),
        ("0 12 * * *", Some("daily at noon")),
        ("0 * * * *", Some("hourly")),
        ("0 0 * * *", Some("daily at midnight")),
    ];
    for (expr, expected) in &cases {
        let result = describe_cron(expr);
        assert_eq!(
            result.as_deref(),
            *expected,
            "expr: {}",
            expr
        );
    }
}

#[test]
fn round_trip_nl_to_describe() {
    let cases = vec![
        ("daily at 9", "daily at 9:00"),
        ("every 5 minutes", "every 5 minutes"),
        ("mondays at 9", "mondays at 9:00"),
        ("weekdays at 9", "weekdays at 9:00"),
        ("weekends at 10", "weekends at 10:00"),
        ("hourly", "hourly"),
        ("midnight", "daily at midnight"),
        ("noon", "daily at noon"),
    ];
    for (input, expected_desc) in &cases {
        let cron = parse_nl(input).unwrap_or_else(|e| panic!("{}: {}", input, e.hint));
        let desc = describe_cron(&cron)
            .unwrap_or_else(|| panic!("no desc for cron='{}' (input='{}')", cron, input));
        assert_eq!(&desc, expected_desc, "input: {}", input);
    }
}
