//! History file of the stays before the site (F018): a model the owners fill in from the
//! exports of their platforms, read whole or refused with every mistake.

use std::collections::BTreeSet;

use time::{Date, Duration, Month};

/// Technical bounds of a file.
const MAX_LINES: usize = 5_000;
const MAX_NIGHTS: i64 = 366;
const MAX_REFERENCE: usize = 100;
const MAX_GUESTS: u16 = 99;
/// Mistakes shown at once.
const MAX_ERRORS: usize = 30;

/// Columns of the model, in order.
pub const COLUMNS: [&str; 9] = [
    "Plateforme",
    "Référence",
    "Arrivée",
    "Départ",
    "Voyageurs",
    "Montant",
    "Commission",
    "Réservé le",
    "Annulé",
];

/// A stay of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryLine {
    /// Code of the channel.
    pub channel: String,
    pub reference: Option<String>,
    pub arrival: Date,
    pub departure: Date,
    pub guests: Option<u16>,
    pub amount: Option<u64>,
    pub commission: Option<u64>,
    pub booked_on: Option<Date>,
    pub cancelled: bool,
}

impl HistoryLine {
    /// What recognises the stay when the file is imported again.
    #[must_use]
    pub fn key(&self) -> String {
        self.reference.as_ref().map_or_else(
            || format!("dates:{}:{}", self.arrival, self.departure),
            |reference| format!("ref:{}", reference.to_lowercase()),
        )
    }
}

/// The text of a file saved by a spreadsheet: UTF-8, else the Windows encoding of Excel.
#[must_use]
pub fn decode(bytes: &[u8]) -> String {
    let text = std::str::from_utf8(bytes).map_or_else(
        |_| {
            bytes
                .iter()
                .map(|byte| match byte {
                    0x80 => '€',
                    0x92 => '\u{2019}',
                    other => char::from(*other),
                })
                .collect()
        },
        str::to_owned,
    );
    // One character per end of line: the reader would count the lines of Windows one too low.
    text.trim_start_matches('\u{feff}').replace("\r\n", "\n")
}

/// Letters and digits only, without accents nor case: "Réservé le" is "reservele".
fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|letter| match letter {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// "31/12/2026" or "2026-12-31".
fn parse_date(text: &str) -> Option<Date> {
    let (year, month, day) = if let Some((year, rest)) = text.split_once('-') {
        let (month, day) = rest.split_once('-')?;
        (year, month, day)
    } else {
        let (day, rest) = text.split_once('/')?;
        let (month, year) = rest.split_once('/')?;
        (year, month, day)
    };
    if year.len() != 4 {
        return None;
    }
    Date::from_calendar_date(
        year.parse().ok()?,
        Month::try_from(month.parse::<u8>().ok()?).ok()?,
        day.parse().ok()?,
    )
    .ok()
}

/// "1 234,5 €" → cents.
fn parse_amount(text: &str) -> Option<u64> {
    let digits: String = text
        .chars()
        .filter(|letter| !letter.is_whitespace() && *letter != '€')
        .map(|letter| if letter == ',' { '.' } else { letter })
        .collect();
    let (euros, cents) = digits.split_once('.').unwrap_or((&digits, ""));
    let number = |text: &str| text.chars().all(|letter| letter.is_ascii_digit());
    if euros.is_empty() || euros.len() > 7 || cents.len() > 2 || !number(euros) || !number(cents) {
        return None;
    }
    let cents: u64 = format!("{cents:0<2}").parse().ok()?;
    Some(euros.parse::<u64>().ok()? * 100 + cents)
}

fn parse_yes(text: &str) -> Option<bool> {
    match plain(text).as_str() {
        "" | "non" | "0" | "faux" => Some(false),
        "oui" | "x" | "1" | "vrai" => Some(true),
        _ => None,
    }
}

/// The separator of the first line.
fn separator(text: &str) -> u8 {
    let first = text.lines().next().unwrap_or_default();
    (*b";\t,")
        .into_iter()
        .max_by_key(|candidate| {
            let count = first.bytes().filter(|byte| byte == candidate).count();
            // At equal counts the last one wins: without any separator, the usual semicolon.
            (count, *candidate == b';')
        })
        .unwrap_or(b';')
}

/// The cells of a line, by column of the model.
struct Cells<'a> {
    record: &'a csv::StringRecord,
    /// Place in the file of each column of the model.
    places: &'a [Option<usize>; COLUMNS.len()],
}

impl Cells<'_> {
    fn text(&self, column: usize) -> &str {
        self.places[column]
            .and_then(|place| self.record.get(place))
            .unwrap_or_default()
            .trim()
    }

    /// `None`: empty cell. The mistake names the column.
    fn read<T>(
        &self,
        column: usize,
        parse: impl Fn(&str) -> Option<T>,
        errors: &mut Vec<String>,
    ) -> Option<T> {
        let text = self.text(column);
        if text.is_empty() {
            return None;
        }
        let value = parse(text);
        if value.is_none() {
            let shown: String = text.chars().take(40).collect();
            errors.push(format!(
                "« {} » illisible : {shown}",
                COLUMNS[column].to_lowercase()
            ));
        }
        value
    }

    /// `channels`: code and name.
    fn line(
        &self,
        channels: &[(String, String)],
        today: Date,
        errors: &mut Vec<String>,
    ) -> Option<HistoryLine> {
        let known = errors.len();
        let channel = channels.iter().find(|(code, name)| {
            let text = plain(self.text(0));
            text == plain(code) || text == plain(name)
        });
        if channel.is_none() {
            let names: Vec<&str> = channels.iter().map(|(_, name)| name.as_str()).collect();
            errors.push(format!(
                "plateforme inconnue (attendu : {})",
                names.join(", ")
            ));
        }
        let reference = self.text(1);
        if reference.chars().count() > MAX_REFERENCE {
            errors.push(format!("référence : {MAX_REFERENCE} caractères au maximum"));
        }
        let arrival = self.read(2, parse_date, errors);
        let departure = self.read(3, parse_date, errors);
        let dates_read = errors.len();
        let guests = self.read(
            4,
            |text| {
                let guests = text.parse().ok()?;
                (1..=MAX_GUESTS).contains(&guests).then_some(guests)
            },
            errors,
        );
        let amount = self.read(5, parse_amount, errors);
        let commission = self.read(6, parse_amount, errors);
        let booked_on = self.read(7, parse_date, errors);
        let cancelled = self.read(8, parse_yes, errors).unwrap_or(false);
        let Some((arrival, departure)) = arrival.zip(departure) else {
            if dates_read == known {
                errors.push("indiquez l'arrivée et le départ".to_owned());
            }
            return None;
        };
        if departure <= arrival || departure - arrival > Duration::days(MAX_NIGHTS) {
            errors.push("le départ doit suivre l'arrivée, d'un an au maximum".to_owned());
        } else if departure > today {
            errors.push("séjour pas encore terminé : l'historique ne ferme aucune date".to_owned());
        }
        if booked_on.is_some_and(|on| on > arrival) {
            errors.push("réservé après l'arrivée".to_owned());
        }
        if commission.is_some_and(|commission| amount.is_none_or(|amount| commission > amount)) {
            errors.push("la commission ne peut pas dépasser le montant".to_owned());
        }
        if errors.len() > known {
            return None;
        }
        channel.map(|(code, _)| HistoryLine {
            channel: code.clone(),
            reference: (!reference.is_empty()).then(|| reference.to_owned()),
            arrival,
            departure,
            guests,
            amount,
            commission,
            booked_on,
            cancelled,
        })
    }
}

/// Where each column of the model is in the file.
fn places(header: &csv::StringRecord) -> Result<[Option<usize>; COLUMNS.len()], Vec<String>> {
    let mut places = [None; COLUMNS.len()];
    let mut errors = Vec::new();
    for (place, name) in header.iter().enumerate() {
        let cell = plain(name);
        if cell.is_empty() {
            continue;
        }
        match COLUMNS.iter().position(|column| plain(column) == cell) {
            Some(column) if places[column].is_none() => places[column] = Some(place),
            Some(_) => errors.push(format!("colonne en double : {}", name.trim())),
            // Also the names of the guests: no identity is wanted.
            None => errors.push(format!(
                "colonne inconnue, à retirer : {}",
                name.trim().chars().take(40).collect::<String>()
            )),
        }
    }
    for column in [0, 2, 3] {
        if places[column].is_none() {
            errors.push(format!("colonne manquante : {}", COLUMNS[column]));
        }
    }
    if errors.is_empty() {
        Ok(places)
    } else {
        Err(errors)
    }
}

/// The stays of the file, or its mistakes with their line; `channels`: code and name.
///
/// # Errors
///
/// Unknown or missing column, unreadable cell, impossible stay, stay written twice.
pub fn parse(
    text: &str,
    channels: &[(String, String)],
    today: Date,
) -> Result<Vec<HistoryLine>, Vec<String>> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(separator(text))
        .flexible(true)
        .from_reader(text.as_bytes());
    let unreadable = |error: csv::Error| vec![format!("fichier illisible : {error}")];
    let places = places(reader.headers().map_err(unreadable)?)?;
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    let mut keys = BTreeSet::new();
    for record in reader.records() {
        let record = record.map_err(unreadable)?;
        if record.iter().all(|cell| cell.trim().is_empty()) {
            continue;
        }
        let number = record.position().map_or(0, csv::Position::line);
        let cells = Cells {
            record: &record,
            places: &places,
        };
        let mut found = Vec::new();
        if let Some(line) = cells.line(channels, today, &mut found) {
            if keys.insert((line.channel.clone(), line.key())) {
                lines.push(line);
            } else {
                found.push("séjour déjà présent plus haut dans le fichier".to_owned());
            }
        }
        errors.extend(
            found
                .into_iter()
                .map(|error| format!("ligne {number} : {error}")),
        );
        if errors.len() >= MAX_ERRORS {
            errors.truncate(MAX_ERRORS);
            errors.push("… corrigez déjà ces lignes".to_owned());
            return Err(errors);
        }
        if lines.len() > MAX_LINES {
            return Err(vec![format!("{MAX_LINES} séjours au maximum par fichier")]);
        }
    }
    if errors.is_empty() && lines.is_empty() {
        errors.push("aucun séjour dans ce fichier".to_owned());
    }
    if errors.is_empty() {
        Ok(lines)
    } else {
        Err(errors)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use time::macros::date;

    use super::*;

    const TODAY: Date = date!(2027 - 01 - 15);

    fn channels() -> Vec<(String, String)> {
        [
            ("direct", "Site"),
            ("airbnb", "Airbnb"),
            ("booking", "Booking"),
        ]
        .map(|(code, name)| (code.to_owned(), name.to_owned()))
        .to_vec()
    }

    #[test]
    fn f018_s06_a_file_of_a_french_spreadsheet_is_read() {
        let text = "\u{feff}Plateforme;Référence;Arrivée;Départ;Voyageurs;Montant (€);Commission;Réservé le;Annulé\r\n\
                    Airbnb;HM1;03/07/2025;10/07/2025;4;\"1 234,50 €\";191,35;12/01/2025;\r\n\
                    ;;;;;;;;\r\n\
                    booking;;2025-08-01;2025-08-03;;;;;oui\r\n";
        let lines = parse(&decode(text.as_bytes()), &channels(), TODAY).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines[0],
            HistoryLine {
                channel: "airbnb".to_owned(),
                reference: Some("HM1".to_owned()),
                arrival: date!(2025 - 07 - 03),
                departure: date!(2025 - 07 - 10),
                guests: Some(4),
                amount: Some(123_450),
                commission: Some(19_135),
                booked_on: Some(date!(2025 - 01 - 12)),
                cancelled: false,
            }
        );
        assert_eq!(lines[0].key(), "ref:hm1");
        assert_eq!(lines[1].key(), "dates:2025-08-01:2025-08-03");
        assert!(lines[1].cancelled);
    }

    #[test]
    fn f018_s06_windows_encoding_and_commas() {
        let text =
            b"Plateforme,Arriv\xe9e,D\xe9part,Montant\nAirbnb,03/07/2025,04/07/2025,80 \x80\n";
        let lines = parse(&decode(text), &channels(), TODAY).unwrap();
        assert_eq!(lines[0].amount, Some(8_000));
    }

    #[test]
    fn f018_s11_every_mistake_has_its_line() {
        let text = "Plateforme;Arrivée;Départ;Montant;Commission\n\
                    Airbnb;03/07/2025;04/07/2025;100;10\n\
                    Airbnb;03/07/2025;01/07/2025;100;10\n\
                    Vrbo;03/07/2025;31/02/2025;12.345;\n\
                    Airbnb;01/01/2027;20/01/2027;10;20\n\
                    Airbnb;03/07/2025;04/07/2025;;\n";
        let of_windows = decode(text.replace('\n', "\r\n").as_bytes());
        assert_eq!(
            parse(&of_windows, &channels(), TODAY).unwrap_err(),
            parse(text, &channels(), TODAY).unwrap_err()
        );
        assert_eq!(
            parse(text, &channels(), TODAY).unwrap_err(),
            [
                "ligne 3 : le départ doit suivre l'arrivée, d'un an au maximum",
                "ligne 4 : plateforme inconnue (attendu : Site, Airbnb, Booking)",
                "ligne 4 : « départ » illisible : 31/02/2025",
                "ligne 4 : « montant » illisible : 12.345",
                "ligne 5 : séjour pas encore terminé : l'historique ne ferme aucune date",
                "ligne 5 : la commission ne peut pas dépasser le montant",
                "ligne 6 : séjour déjà présent plus haut dans le fichier",
            ]
        );
    }

    #[test]
    fn f018_s11_no_identity_is_accepted() {
        assert_eq!(
            parse(
                "Plateforme;Arrivée;Nom du voyageur\nAirbnb;03/07/2025;X\n",
                &channels(),
                TODAY
            )
            .unwrap_err(),
            [
                "colonne inconnue, à retirer : Nom du voyageur",
                "colonne manquante : Départ"
            ]
        );
        assert_eq!(
            parse("", &channels(), TODAY).unwrap_err().len(),
            3,
            "an empty file misses every required column"
        );
    }
}
