//! Line icons drawn on a common 24-point grid. Names are internal to the app.
use rune::Icon;

macro_rules! line {
    ($name:literal, $path:literal) => {
        &Icon {
            name: concat!("distill-", $name),
            view: 24.0,
            body: concat!(r#"<path fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round" stroke-linecap="round" d=""#, $path, r#""/>"#),
        }
    }
}

pub fn glyph(name: &str) -> &'static Icon {
    match name {
        "overview" => line!(
            "overview",
            "M3 3h7v8H3z M14 3h7v5h-7z M3 15h7v6H3z M14 12h7v9h-7z"
        ),
        "sessions" => line!(
            "sessions",
            "M5 3h14q2 0 2 2v11q0 2-2 2H9l-6 4V5q0-2 2-2z M7.5 8h9m-9 5h6"
        ),
        "findings" | "find" => line!(
            "find",
            "M12 2l8.5 3.5V11c0 5-3.5 8.5-8.5 11C7 19.5 3.5 16 3.5 11V5.5z M12 9a1.5 1.5 0 1 1-.01 0 M12 12v2.5"
        ),
        "reveals" | "key" => line!(
            "key",
            "M14 3a6 6 0 1 1-1 11.8L10 18H7v3H3v-4l6-6A6 6 0 0 1 14 3z M16 7.5l.5.5"
        ),
        "read-log" | "log" => line!("log", "M4 6a10 10 0 1 1-1 9M3 2v6h6M12 7v5l3 2"),
        "guide" | "book" => line!("book", "M12 6Q8 3 2 5v14q6-2 10 1 4-3 10-1V5q-6-2-10 1v14"),
        "filter" | "setup" => line!(
            "setup",
            "M3 6h5m4 0h9M3 12h11m4 0h3M3 18h5m4 0h9M8 4h4v4H8zM14 10h4v4h-4zM8 16h4v4H8z"
        ),
        "machines" | "machine" => line!("machine", "M5 4h14q1 0 1 1v12H4V5q0-1 1-1z M2 20h20"),
        "refresh" => line!("refresh", "M20 11A8 8 0 1 0 18 17M20 4v7h-7"),
        "search" => line!("search", "M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0M15 15l6 6"),
        "lock" => line!(
            "lock",
            "M7 10V7a5 5 0 0 1 10 0v3M6 10h12q2 0 2 2v7q0 2-2 2H6q-2 0-2-2v-7q0-2 2-2zM12 15v2"
        ),
        "down" => line!("down", "M6 9l6 6 6-6"),
        "up" => line!("up", "M6 15l6-6 6 6"),
        "chevron-right" | "right" => line!("right", "M9 6l6 6-6 6"),
        "left" => line!("left", "M15 6l-6 6 6 6"),
        "arrow-right" | "go" => line!("go", "M4 12h16m-6-6 6 6-6 6"),
        "x" => line!("x", "M6 6l12 12M6 18L18 6"),
        "sort" => line!("sort", "M7 20V4L3 8M7 4l4 4M17 4v16l-4-4m4 4 4-4"),
        "calendar" => line!(
            "calendar",
            "M3 6q0-1 1-1h16q1 0 1 1v14H3zM3 10h18M7 3v4M17 3v4"
        ),
        "folder" => line!(
            "folder",
            "M2 6q0-2 2-2h5l3 3h8q2 0 2 2v9q0 2-2 2H4q-2 0-2-2z"
        ),
        "copy" => line!("copy", "M9 8h11v13H9zM15 5V3H4v13h2"),
        "fingerprint" | "finger" => line!(
            "finger",
            "M4 10a8 8 0 0 1 16 1M6 5a10 10 0 0 1 12 0M3 16l1-3M6 19c3-6 0-11 6-11s3 6 7 10M9 21c4-5 1-10 3-10s0 6 4 9M13 18l-1 4M20 14l1 1"
        ),
        "info" => line!(
            "info",
            "M22 12A10 10 0 1 1 2 12a10 10 0 1 1 20 0M12 11v5M12 7v.4"
        ),
        "terminal" => line!("terminal", "M4 5l7 7-7 7M13 19h8"),
        "check" => line!("check", "M4 13l5 5L20 6"),
        "harnesses" | "layers" => line!(
            "layers",
            "M2 7l10-5 10 5-10 5z M2 12l10 5 10-5M2 17l10 5 10-5"
        ),
        "cloud" => line!(
            "cloud",
            "M7 19a5 5 0 0 1-1-10 7 7 0 0 1 13 1 4.5 4.5 0 0 1-1 9z"
        ),
        "archive" | "disk" => line!("disk", "M2 15l4-10h12l4 10v5H2zM2 15h20M6 17.5h.5"),
        "user" => line!(
            "user",
            "M16 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0M4 21a8 7 0 1 1 16 0"
        ),
        "spark" => line!(
            "spark",
            "M11 2q1 9 9 10-8 1-9 10-1-9-9-10 8-1 9-10zM20 2v5M17.5 4.5h5"
        ),
        "panel" => line!("panel", "M3 4h18v16H3zM10 4v16"),
        "hash" => line!("hash", "M9 3L6 21M18 3l-3 18M4 9h17M3 15h17"),
        "mail" => line!("mail", "M2 5h20v14H2z M2 6l10 8L22 6"),
        "clock" => line!(
            "clock",
            "M22 12A10 10 0 1 1 2 12a10 10 0 1 1 20 0M12 6v6l4 2"
        ),
        "alert" => line!("alert", "M12 3L1.5 21h21zM12 9v5M12 17v.3"),
        "github" => &Icon {
            name: "distill-github",
            view: 24.0,
            body: r#"<path d="M12 1a11 11 0 0 0-3.5 21.4c.6.1.8-.2.8-.5v-2c-3.2.7-3.9-1.3-3.9-1.3-.5-1.3-1.3-1.7-1.3-1.7-1-.7.1-.7.1-.7 1.1.1 1.7 1.2 1.7 1.2 1 1.7 2.6 1.2 3.4.9 0-.7.3-1.2.7-1.5-2.6-.3-5.3-1.3-5.3-5.6 0-1.3.5-2.3 1.2-3.1-.1-.3-.5-1.5.1-3.1 0 0 1-.3 3.2 1.2a11 11 0 0 1 5.8 0C17.2 4.7 18.2 5 18.2 5c.6 1.6.2 2.8.1 3.1.8.8 1.2 1.8 1.2 3.1 0 4.3-2.7 5.3-5.3 5.6.4.4.8 1.1.8 2.2v2.9c0 .3.2.6.8.5A11 11 0 0 0 12 1Z"/>"#,
        },
        _ => unreachable!("unknown app icon: {name}"),
    }
}
