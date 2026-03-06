use anyhow::Result;
use std::process::Command;

pub fn sanitize_for_applescript(s: &str) -> String {
    // Truncate to 100 chars at a valid char boundary
    let truncated = if s.chars().count() > 100 {
        let end = s
            .char_indices()
            .nth(100)
            .map(|(i, _)| i)
            .unwrap_or(s.len());
        &s[..end]
    } else {
        s
    };

    // Replace \ with \\, " with \", strip control chars (bytes < 0x20)
    truncated
        .chars()
        .filter(|&c| c as u32 >= 0x20)
        .fold(String::new(), |mut acc, c| {
            match c {
                '\\' => acc.push_str("\\\\"),
                '"' => acc.push_str("\\\""),
                _ => acc.push(c),
            }
            acc
        })
}

pub fn send_notification(job_name: &str, success: bool, exit_code: i32) -> Result<()> {
    let sanitized_name = sanitize_for_applescript(job_name);
    let msg = if success {
        "Completed successfully".to_string()
    } else {
        format!("Failed with exit code {}", exit_code)
    };

    let script = format!(
        r#"display notification "{}" with title "crony" subtitle "{}""#,
        msg, sanitized_name
    );

    match Command::new("osascript").arg("-e").arg(&script).spawn() {
        Ok(_) => {}
        Err(e) => eprintln!("crony: notification spawn failed: {}", e),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_quotes_and_backslash() {
        let input = r#"foo "bar" \baz"#;
        let result = sanitize_for_applescript(input);
        assert_eq!(result, r#"foo \"bar\" \\baz"#);
    }

    #[test]
    fn sanitize_strips_control_chars() {
        let input = "hello\nworld\ttab\x00nul";
        let result = sanitize_for_applescript(input);
        assert_eq!(result, "helloworldtabnul");
    }

    #[test]
    fn sanitize_truncates_200_char_input() {
        let long = "a".repeat(200);
        let result = sanitize_for_applescript(&long);
        assert_eq!(result.len(), 100);
    }

    #[test]
    fn sanitize_short_unchanged() {
        let s = "my job";
        assert_eq!(sanitize_for_applescript(s), s);
    }
}
