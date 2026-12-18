//! PDF of an invoice or a credit note (F012, ADR-0029), written with `pdf-writer` and the
//! standard Helvetica font of PDF readers: no font file to embed.

use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use time::Date;
use unicode_normalization::UnicodeNormalization;

use crate::application::invoices::InvoicePrinter;
use crate::domain::invoice::{InvoiceContent, InvoiceKind};

/// A4, in points.
const WIDTH: f32 = 595.0;
const HEIGHT: f32 = 842.0;
const MARGIN: f32 = 50.0;
const REGULAR: Name<'static> = Name(b"F1");
const BOLD: Name<'static> = Name(b"F2");

/// Widths of the Helvetica letters from space to `~`, in thousandths of the size (AFM).
const ASCII_WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// The byte of a letter in the Windows encoding of PDF readers, if it has one.
fn win_ansi(letter: char) -> Option<u8> {
    let code = u32::from(letter);
    match letter {
        ' '..='~' | '\u{a0}'..='\u{ff}' => u8::try_from(code).ok(),
        '\u{202f}' => Some(0xa0),
        '€' => Some(0x80),
        '‚' => Some(0x82),
        '„' => Some(0x84),
        '…' => Some(0x85),
        'Š' => Some(0x8a),
        'Œ' => Some(0x8c),
        'Ž' => Some(0x8e),
        '‘' => Some(0x91),
        '’' => Some(0x92),
        '“' => Some(0x93),
        '”' => Some(0x94),
        '•' => Some(0x95),
        '–' => Some(0x96),
        '—' | '−' => Some(0x97),
        '™' => Some(0x99),
        'š' => Some(0x9a),
        'œ' => Some(0x9c),
        'ž' => Some(0x9e),
        'Ÿ' => Some(0x9f),
        _ => None,
    }
}

/// Text in the Windows encoding: a letter it lacks loses its accent, or becomes `?`.
fn encode(text: &str) -> Vec<u8> {
    text.chars()
        .map(|letter| {
            win_ansi(letter).unwrap_or_else(|| {
                letter
                    .to_string()
                    .nfd()
                    .next()
                    .and_then(win_ansi)
                    .unwrap_or(b'?')
            })
        })
        .collect()
}

/// Width of an encoded text at a size, in points.
fn width(bytes: &[u8], size: f32) -> f32 {
    let thousandths: u32 = bytes
        .iter()
        .map(|byte| {
            byte.checked_sub(b' ')
                .and_then(|index| ASCII_WIDTHS.get(usize::from(index)))
                .map_or(556, |width| u32::from(*width))
        })
        .sum();
    // Thousandths of an em: exact in f32 for any text of a page.
    #[allow(clippy::cast_precision_loss)]
    let thousandths = thousandths as f32;
    thousandths * size / 1000.0
}

/// "1 234,56 €", with a no-break space.
fn euros(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let cents = cents.unsigned_abs();
    let units = (cents / 100).to_string();
    let mut grouped = String::new();
    for (index, digit) in units.chars().enumerate() {
        if index > 0 && (units.len() - index).is_multiple_of(3) {
            grouped.push('\u{a0}');
        }
        grouped.push(digit);
    }
    format!("{sign}{grouped},{:02}\u{a0}€", cents % 100)
}

fn day(date: Date) -> String {
    format!(
        "{:02}/{:02}/{}",
        date.day(),
        u8::from(date.month()),
        date.year()
    )
}

/// "10 %", "5,5 %".
fn rate(rate_bp: u16) -> String {
    let whole = rate_bp / 100;
    match rate_bp % 100 {
        0 => format!("{whole} %"),
        part if part % 10 == 0 => format!("{whole},{} %", part / 10),
        part => format!("{whole},{part:02} %"),
    }
}

/// Lines of text cut at the words so that each fits in `max` points.
fn wrap(text: &str, size: f32, max: f32) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    let mut line: Vec<u8> = Vec::new();
    for word in text.split_whitespace() {
        let word = encode(word);
        let mut candidate = line.clone();
        if !candidate.is_empty() {
            candidate.push(b' ');
        }
        candidate.extend_from_slice(&word);
        if line.is_empty() || width(&candidate, size) <= max {
            line = candidate;
        } else {
            lines.push(std::mem::replace(&mut line, word));
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// The text of a page, written from top to bottom.
struct Page {
    content: Content,
    /// Baseline of the next line, from the bottom.
    y: f32,
}

impl Page {
    fn text(&mut self, font: Name, size: f32, x: f32, y: f32, bytes: &[u8]) {
        self.content
            .begin_text()
            .set_font(font, size)
            .next_line(x, y)
            .show(Str(bytes))
            .end_text();
    }

    fn left(&mut self, font: Name, size: f32, x: f32, y: f32, text: &str) {
        self.text(font, size, x, y, &encode(text));
    }

    /// Text ending at `right`.
    fn right(&mut self, font: Name, size: f32, right: f32, y: f32, text: &str) {
        let bytes = encode(text);
        self.text(font, size, right - width(&bytes, size), y, &bytes);
    }

    fn rule(&mut self, y: f32) {
        self.content
            .set_stroke_gray(0.7)
            .set_line_width(0.5)
            .move_to(MARGIN, y)
            .line_to(WIDTH - MARGIN, y)
            .stroke();
    }
}

/// Columns of the amounts: right edges of excluded VAT, VAT and included.
const COLUMNS: [f32; 3] = [
    WIDTH - MARGIN - 160.0,
    WIDTH - MARGIN - 85.0,
    WIDTH - MARGIN,
];

/// The PDF of an invoice or a credit note.
#[must_use]
pub fn invoice_pdf(
    kind: InvoiceKind,
    number: &str,
    issued_on: Date,
    content: &InvoiceContent,
) -> Vec<u8> {
    let mut page = Page {
        content: Content::new(),
        y: HEIGHT - MARGIN - 14.0,
    };
    page.heading(kind, number, issued_on, content);
    page.parties(content);
    page.lines(content);
    page.totals(content);
    page.footer(content);
    document(page.content, &format!("{} {number}", kind.name()))
}

impl Page {
    /// Issuer, top left; kind, number and date, top right.
    fn heading(
        &mut self,
        kind: InvoiceKind,
        number: &str,
        issued_on: Date,
        content: &InvoiceContent,
    ) {
        let right = WIDTH - MARGIN;
        let top = self.y;
        self.left(BOLD, 14.0, MARGIN, top, &content.issuer.name);
        self.right(BOLD, 20.0, right, top, kind.name());
        self.right(REGULAR, 10.0, right, top - 18.0, &format!("N° {number}"));
        let date = format!("Date : {}", day(issued_on));
        self.right(REGULAR, 10.0, right, top - 32.0, &date);
        let issuer = &content.issuer;
        let mut lines: Vec<String> = issuer.address.lines().map(str::to_owned).collect();
        if !issuer.siret.is_empty() {
            lines.push(format!("SIRET : {}", issuer.siret));
        }
        if !issuer.email.is_empty() {
            lines.push(issuer.email.clone());
        }
        for line in &lines {
            self.y -= 13.0;
            self.left(REGULAR, 10.0, MARGIN, self.y, line);
        }
    }

    /// Guest, on the right, then the booking.
    fn parties(&mut self, content: &InvoiceContent) {
        self.y = self.y.min(HEIGHT - MARGIN - 70.0) - 30.0;
        let guest_x = WIDTH / 2.0 + 20.0;
        self.left(BOLD, 10.0, guest_x, self.y, "Client");
        for line in std::iter::once(&content.guest_name).chain(&content.guest_address) {
            self.y -= 13.0;
            self.left(REGULAR, 10.0, guest_x, self.y, line);
        }
        self.y -= 30.0;
        let stay = format!(
            "Réservation {} : séjour du {} au {}",
            content.booking,
            day(content.arrival),
            day(content.departure)
        );
        self.left(REGULAR, 10.0, MARGIN, self.y, &stay);
        if let Some(invoice) = &content.cancels {
            self.y -= 14.0;
            let cancels = format!("Annule la facture {invoice}");
            self.left(BOLD, 10.0, MARGIN, self.y, &cancels);
        }
    }

    fn lines(&mut self, content: &InvoiceContent) {
        self.y -= 28.0;
        let y = self.y;
        self.left(BOLD, 9.0, MARGIN, y, "Désignation");
        if content.liable {
            self.right(BOLD, 9.0, COLUMNS[0], y, "HT");
            self.right(
                BOLD,
                9.0,
                COLUMNS[1],
                y,
                &format!("TVA {}", rate(content.rate_bp)),
            );
            self.right(BOLD, 9.0, COLUMNS[2], y, "TTC");
        } else {
            self.right(BOLD, 9.0, COLUMNS[2], y, "Montant");
        }
        self.y -= 6.0;
        self.rule(self.y);
        let label_width = if content.liable {
            COLUMNS[0] - 70.0 - MARGIN
        } else {
            COLUMNS[2] - 80.0 - MARGIN
        };
        for line in &content.lines {
            self.y -= 15.0;
            let y = self.y;
            if let (Some(excluded), Some(vat)) = (line.excluded, line.vat) {
                self.right(REGULAR, 10.0, COLUMNS[0], y, &euros(excluded));
                self.right(REGULAR, 10.0, COLUMNS[1], y, &euros(vat));
            }
            self.right(REGULAR, 10.0, COLUMNS[2], y, &euros(line.included));
            for (index, label) in wrap(&line.label, 10.0, label_width).iter().enumerate() {
                if index > 0 {
                    self.y -= 12.0;
                }
                self.text(REGULAR, 10.0, MARGIN, self.y, label);
            }
        }
        self.y -= 8.0;
        self.rule(self.y);
    }

    fn total(&mut self, font: Name, label: &str, amount: i64) {
        self.y -= 15.0;
        self.right(font, 10.0, COLUMNS[1], self.y, label);
        self.right(font, 10.0, COLUMNS[2], self.y, &euros(amount));
    }

    fn totals(&mut self, content: &InvoiceContent) {
        if content.liable {
            self.total(REGULAR, "Total HT", content.excluded);
            self.total(
                REGULAR,
                &format!("TVA {}", rate(content.rate_bp)),
                content.vat,
            );
            self.total(BOLD, "Total TTC", content.included);
        } else {
            self.total(BOLD, "Total du séjour", content.included);
        }
        if content.cancels.is_none() {
            self.total(REGULAR, "Déjà réglé", content.paid);
            let left = (content.included - content.paid).max(0);
            self.total(BOLD, "Reste à payer", left);
        }
        if content.tourist_tax != 0 {
            self.y -= 8.0;
            self.total(REGULAR, "Taxe de séjour (hors TVA)", content.tourist_tax);
        }
    }

    /// VAT number or mention, at the bottom.
    fn footer(&mut self, content: &InvoiceContent) {
        let note = if content.liable {
            format!("N° de TVA intracommunautaire : {}", content.vat_number)
        } else {
            content.mention.clone()
        };
        let mut lines = wrap(&note, 9.0, WIDTH - 2.0 * MARGIN);
        lines.push(encode(
            "La taxe de séjour est collectée pour la commune et reversée par le loueur.",
        ));
        let mut y = MARGIN + 10.0;
        for line in lines.iter().rev() {
            self.text(REGULAR, 9.0, MARGIN, y, line);
            y += 12.0;
        }
    }
}

/// A one-page A4 document with the two Helvetica fonts.
fn document(content: Content, title: &str) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let (catalog, tree, page_id, regular, bold, stream, info) = (
        Ref::new(1),
        Ref::new(2),
        Ref::new(3),
        Ref::new(4),
        Ref::new(5),
        Ref::new(6),
        Ref::new(7),
    );
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree).kids([page_id]).count(1);
    let mut writer = pdf.page(page_id);
    writer.media_box(Rect::new(0.0, 0.0, WIDTH, HEIGHT));
    writer.parent(tree);
    writer.contents(stream);
    let mut resources = writer.resources();
    let mut fonts = resources.fonts();
    fonts.pair(REGULAR, regular);
    fonts.pair(BOLD, bold);
    fonts.finish();
    resources.finish();
    writer.finish();
    for (id, name) in [
        (regular, b"Helvetica".as_slice()),
        (bold, b"Helvetica-Bold"),
    ] {
        pdf.type1_font(id)
            .base_font(Name(name))
            .encoding_predefined(Name(b"WinAnsiEncoding"));
    }
    pdf.stream(stream, &content.finish());
    pdf.document_info(info)
        .title(TextStr(title))
        .producer(TextStr("gite-api"));
    pdf.finish()
}

/// The printer of the application.
#[derive(Debug, Clone, Copy, Default)]
pub struct PdfInvoicePrinter;

impl InvoicePrinter for PdfInvoicePrinter {
    fn print(
        &self,
        kind: InvoiceKind,
        number: &str,
        issued_on: Date,
        content: &InvoiceContent,
    ) -> Vec<u8> {
        invoice_pdf(kind, number, issued_on, content)
    }
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use std::fmt::Write as _;

    use super::*;
    use crate::domain::invoice::{InvoiceLine, Issuer};

    fn content(liable: bool) -> InvoiceContent {
        InvoiceContent {
            issuer: Issuer {
                name: "Gîte La Petite Grange".into(),
                address: "1 rue du Moulin\n12345 Bourg".into(),
                siret: "12345678900012".into(),
                email: String::new(),
            },
            guest_name: "Łukasz Kowalski".into(),
            guest_address: vec!["2 place".into(), "75001 Paris".into()],
            booking: "LPG-2027-0001".into(),
            arrival: date!(2027 - 07 - 03),
            departure: date!(2027 - 07 - 07),
            lines: vec![InvoiceLine {
                label: "Hébergement du 03/07/2027 au 07/07/2027 (4 nuits)".into(),
                included: 123_456,
                excluded: liable.then_some(112_233),
                vat: liable.then_some(11_223),
            }],
            tourist_tax: 1_360,
            liable,
            rate_bp: 550,
            vat_number: "FR12345678901".into(),
            mention: "TVA non applicable, art. 293 B du CGI".into(),
            excluded: 112_233,
            vat: 11_223,
            included: 123_456,
            total: 124_816,
            paid: 50_000,
            cancels: None,
        }
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    /// A shown text, written as a literal string when ASCII, in hexadecimal otherwise.
    fn shows(pdf: &[u8], text: &str) -> bool {
        let bytes = encode(text);
        let hex: String = bytes.iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02X}");
            hex
        });
        contains(pdf, &bytes)
            || contains(pdf, hex.as_bytes())
            || contains(pdf, hex.to_lowercase().as_bytes())
    }

    #[test]
    fn f012_s01_a_pdf_with_the_french_letters_and_the_mention() {
        let pdf = invoice_pdf(
            InvoiceKind::Invoice,
            "F-2027-0001",
            date!(2027 - 07 - 08),
            &content(false),
        );
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(contains(&pdf, b"/WinAnsiEncoding"));
        assert!(shows(
            &pdf,
            "Hébergement du 03/07/2027 au 07/07/2027 (4 nuits)"
        ));
        assert!(shows(&pdf, "1\u{a0}234,56\u{a0}€"));
        assert!(shows(&pdf, "TVA non applicable, art. 293 B du CGI"));
        assert!(shows(&pdf, "N° F-2027-0001"));
        // A letter the font lacks loses its accent, or becomes `?`.
        assert!(shows(&pdf, "?ukasz Kowalski"));
        assert!(!shows(&pdf, "TVA 5,5 %"));
    }

    #[test]
    fn f012_s02_liable_shows_the_vat_columns() {
        let pdf = invoice_pdf(
            InvoiceKind::CreditNote,
            "A-2027-0001",
            date!(2027 - 07 - 08),
            &content(true),
        );
        assert!(shows(&pdf, "TVA 5,5 %"));
        assert!(shows(&pdf, "Total HT"));
        assert!(shows(&pdf, "N° de TVA intracommunautaire : FR12345678901"));
        assert!(shows(&pdf, "Avoir"));
    }

    #[test]
    fn encoding_widths_and_amounts() {
        assert_eq!(encode("Ça coûte 5 €"), b"\xc7a co\xfbte 5 \x80");
        assert_eq!(encode("Ăă"), b"Aa");
        assert_eq!(encode("日"), b"?");
        assert!((width(b"0", 10.0) - 5.56).abs() < 0.001);
        assert_eq!(euros(-123_456_789), "-1\u{a0}234\u{a0}567,89\u{a0}€");
        assert_eq!(euros(5), "0,05\u{a0}€");
        assert_eq!(rate(1000), "10 %");
        assert_eq!(rate(2050), "20,5 %");
        assert_eq!(
            wrap("un deux trois", 10.0, width(b"un deux", 10.0)),
            vec![b"un deux".to_vec(), b"trois".to_vec()]
        );
    }
}
