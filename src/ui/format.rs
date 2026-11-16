//! Display formatting. Tag values and filenames are untrusted: `clean` replaces control
//! characters (an escape sequence in a title must not reach the terminal).

pub const DASH: &str = "—";

pub fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '\u{FFFD}' } else { c })
        .collect()
}

pub fn plain<T: ToString>(value: Option<T>) -> String {
    value
        .map(|v| v.to_string())
        .filter(|v| !v.is_empty())
        .map_or_else(|| DASH.into(), |v| clean(&v))
}

/// Like Python's "{:g}": no trailing zeros.
pub fn trim_number(x: f64, decimals: usize) -> String {
    let text = format!("{x:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

fn scaled(n: u64) -> (f64, &'static str) {
    let mut value = n as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if value < 1024.0 {
            return (value, unit);
        }
        value /= 1024.0;
    }
    (value, "TB")
}

pub fn short_size(n: Option<u64>) -> String {
    match n.map(|n| (n, scaled(n))) {
        None => DASH.into(),
        Some((n, (_, "B"))) => format!("{n} B"),
        Some((_, (value, unit))) => format!("{value:.1} {unit}"),
    }
}

pub fn human_size(n: Option<u64>) -> String {
    match n {
        None => DASH.into(),
        Some(n) if n < 1024 => format!("{n} B"),
        Some(n) => format!("{} ({} B)", short_size(Some(n)), thousands(n)),
    }
}

pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn duration(seconds: Option<f64>) -> String {
    let Some(s) = seconds else { return DASH.into() };
    let minutes = (s / 60.0).floor();
    let (hours, minutes) = ((minutes / 60.0).floor(), minutes % 60.0);
    let rest = s - (hours * 60.0 + minutes) * 60.0;
    if hours > 0.0 {
        format!("{hours}:{minutes:02}:{rest:05.2}")
    } else {
        format!("{minutes:02}:{rest:05.2}")
    }
}

pub fn bitrate(bps: Option<u64>) -> String {
    bps.map_or_else(|| DASH.into(), |b| format!("{:.0} kb/s", b as f64 / 1000.0))
}

pub fn hz(rate: Option<u32>) -> String {
    rate.map_or_else(
        || DASH.into(),
        |r| format!("{} kHz", trim_number(f64::from(r) / 1000.0, 3)),
    )
}

pub fn db(value: Option<f64>, unit: &str, decimals: usize) -> String {
    match value {
        None => DASH.into(),
        Some(v) if v == f64::NEG_INFINITY => format!("−∞ {unit}"),
        Some(v) if v == f64::INFINITY => format!("+∞ {unit}"),
        Some(v) => format!("{} {unit}", fixed(v, decimals)),
    }
}

/// Fixed decimals without a negative zero: -0.000001 shows as "0.00", not "-0.00".
pub fn fixed(v: f64, decimals: usize) -> String {
    let text = format!("{v:.decimals$}");
    if text.starts_with('-') && text[1..].chars().all(|c| c == '0' || c == '.') {
        text[1..].to_owned()
    } else {
        text
    }
}

/// Fixed decimals with an explicit sign, except for zero.
pub fn signed(v: f64, decimals: usize) -> String {
    let text = fixed(v, decimals);
    if text.starts_with('-') || text.chars().all(|c| c == '0' || c == '.') {
        text
    } else {
        format!("+{text}")
    }
}

pub fn yes_no(value: Option<bool>) -> String {
    value.map_or_else(|| DASH.into(), |v| if v { "yes" } else { "no" }.into())
}
