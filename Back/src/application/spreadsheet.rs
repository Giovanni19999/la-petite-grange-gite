//! CSV files for a French spreadsheet: semicolons, decimal commas, UTF-8 with BOM (F011, F018).

use time::Date;

/// "03/04/2027".
#[must_use]
pub fn day(date: Date) -> String {
    format!(
        "{:02}/{:02}/{}",
        date.day(),
        date.month() as u8,
        date.year()
    )
}

/// Cents → "11,22".
#[must_use]
pub fn decimal(cents: u64) -> String {
    format!("{},{:02}", cents / 100, cents % 100)
}

/// A quoted cell that a spreadsheet never reads as a formula.
#[must_use]
pub fn cell(text: &str) -> String {
    let guard = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        "'"
    } else {
        ""
    };
    format!("\"{guard}{}\"", text.replace('"', "\"\""))
}

/// The whole file; the cells of `rows` are ready ([`cell`] for any text).
#[must_use]
pub fn file<const N: usize>(headers: [&str; N], rows: impl Iterator<Item = [String; N]>) -> String {
    let mut out = "\u{feff}".to_owned();
    out.push_str(&headers.map(cell).join(";"));
    out.push_str("\r\n");
    for row in rows {
        out.push_str(&row.join(";"));
        out.push_str("\r\n");
    }
    out
}
