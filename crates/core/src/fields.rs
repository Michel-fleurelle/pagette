//! Champs, variables et publipostage (M4.8).
//!
//! Une seule résolution, partagée par l'audit, le PDF et le DOCX :
//! placeholders `{{nom}}` (avec surcharge `{{nom|format=long,locale=en-US}}`
//! et échappement `\{{`), champs de run (`field`), conditions de bloc,
//! variables typées avec défauts et expressions calculées. Les valeurs
//! sont du texte : elles ne sont jamais interprétées comme du code
//! Typst ou OOXML (les backends échappent le texte résolu comme tout
//! texte du modèle). Une variable requise manquante ou mal typée est
//! une erreur localisée (`FieldIssue`, diagnostic VARIABLE_UNRESOLVED),
//! jamais un `{{…}}` silencieux dans un document exporté propre.
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use serde_json::{json, Value};

use crate::model::{
    Block, BlockKind, Cell, Condition, Document, Field, ListItem, Run, VariableDef, CURRENCIES,
    FIELD_KINDS, FIELD_LOCALES, VARIABLE_TYPES,
};

/// Limites anti-abus du publipostage (documentées dans docs/ETAT.md).
pub const MAX_RECORDS: usize = 200;
pub const MAX_RECORDS_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_CSV_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_RECORD_FIELDS: usize = 200;
pub const MAX_VALUE_CHARS: usize = 10_000;
pub const MAX_VARIABLES: usize = 200;

/// Erreur de champ/variable localisée (bloc et/ou chemin JSON).
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct FieldIssue {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variable: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// missing, type_mismatch, invalid_value, invalid_format,
    /// malformed_placeholder, unknown_builtin, page_placeholder,
    /// expression_error, condition_unresolved, field_missing.
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub received: Option<String>,
    pub message: String,
}

impl FieldIssue {
    fn new(reason: &str, message: String) -> Self {
        Self {
            variable: None,
            block: None,
            path: None,
            reason: reason.into(),
            expected: None,
            received: None,
            message,
        }
    }
}

/// Mode de résolution : `Native` conserve les champs Word (DOCVARIABLE,
/// MERGEFIELD, IF, DATE…) avec résultat pré-rempli ; `Resolved`
/// (publipostage) les remplace par leur texte, document prêt à imprimer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldMode {
    Native,
    Resolved,
}

#[derive(Clone, Debug)]
pub struct ResolveOptions {
    pub mode: FieldMode,
    /// Instant figé pour date/heure (reproductibilité) ; absent =
    /// horloge système en UTC (documenté, pas de base de fuseaux).
    pub now: Option<DateTime>,
    pub record_number: Option<usize>,
    pub record_count: Option<usize>,
}

impl Default for ResolveOptions {
    fn default() -> Self {
        Self {
            mode: FieldMode::Native,
            now: None,
            // Hors publipostage, le document seul est l'enregistrement
            // 1 sur 1 : les placeholders réservés restent utilisables
            // et auditables dans le modèle autonome.
            record_number: Some(1),
            record_count: Some(1),
        }
    }
}

pub struct ResolvedDocument {
    pub document: Document,
    pub issues: Vec<FieldIssue>,
    /// Valeurs effectives (défauts + fournies + calculées), pour les
    /// rapports et les DOCVARIABLE. Le document résolu, lui, ne porte
    /// pas les calculées dans `values` (elles se recalculent, sinon
    /// un ré-audit les refuserait).
    pub values: BTreeMap<String, Value>,
}

// ------------------------------------------------------------------ dates

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DateTime {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

pub fn parse_date(text: &str) -> Option<(i64, u32, u32)> {
    let text = text.trim();
    let (year, month, day) = if let Some((y, rest)) = text.split_once('-') {
        let (m, d) = rest.split_once('-')?;
        (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
    } else if text.contains('/') {
        // Forme CSV française jj/mm/aaaa, documentée.
        let mut parts = text.split('/');
        let d: u32 = parts.next()?.parse().ok()?;
        let m: u32 = parts.next()?.parse().ok()?;
        let y: i64 = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        (y, m, d)
    } else {
        return None;
    };
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
    {
        return None;
    }
    Some((year, month, day))
}

pub fn parse_time(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.trim().split(':');
    let hour: u32 = parts.next()?.parse().ok()?;
    let minute: u32 = parts.next()?.parse().ok()?;
    let second: u32 = match parts.next() {
        Some(s) => s.parse().ok()?,
        None => 0,
    };
    if parts.next().is_some() || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some((hour, minute, second))
}

/// Date-heure ISO : `2026-12-20`, `2026-12-20T14:30`, avec secondes et
/// suffixe de fuseau optionnels. L'heure affichée est l'heure murale
/// fournie (aucune conversion de fuseau, documenté).
pub fn parse_datetime(text: &str) -> Option<DateTime> {
    let text = text.trim();
    let (date_part, time_part) = match text.split_once(['T', ' ']) {
        Some((d, t)) => (d, Some(t)),
        None => (text, None),
    };
    let (year, month, day) = parse_date(date_part)?;
    let (hour, minute, second) = match time_part {
        Some(t) => {
            let t = t.trim_end_matches('Z');
            // Retire un décalage +hh:mm / -hh:mm final, sans conversion.
            let t = match t.rfind(['+', '-']) {
                Some(i) if i > 0 => &t[..i],
                _ => t,
            };
            parse_time(t)?
        }
        None => (0, 0, 0),
    };
    Some(DateTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    })
}

impl DateTime {
    pub fn iso(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
    pub fn date_iso(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
    /// Jour de semaine, 0 = lundi (algorithme civil de Hinnant).
    pub fn weekday(&self) -> usize {
        let days = days_from_civil(self.year, self.month, self.day);
        // 1970-01-01 (jours = 0) était un jeudi (= 3 si lundi = 0).
        (days + 3).rem_euclid(7) as usize
    }
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Horloge système en UTC (pas de base de fuseaux embarquée).
pub fn now_utc() -> DateTime {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    DateTime {
        year,
        month,
        day,
        hour: (rest / 3600) as u32,
        minute: ((rest % 3600) / 60) as u32,
        second: (rest % 60) as u32,
    }
}

// ------------------------------------------------------------------ formats

pub fn is_valid_variable_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name.chars().count() <= 64
        && !name.starts_with('@')
        && !name
            .chars()
            .any(|c| matches!(c, '{' | '}' | '|' | '=' | ',' | ';') || c.is_control())
}

pub const RESERVED_VARIABLES: [&str; 2] = ["record_number", "record_count"];

pub fn formats_for_type(kind: &str) -> &'static [&'static str] {
    match kind {
        "text" => &["plain", "upper", "lower", "title"],
        "number" | "integer" => &["decimal", "percent", "plain"],
        "currency" => &["currency", "decimal", "plain"],
        "boolean" => &["labels", "boolean"],
        "date" => &["iso", "short", "medium", "long"],
        "time" => &["short", "medium", "iso"],
        "datetime" => &["iso", "short", "medium", "long"],
        _ => &[],
    }
}

pub fn default_format(kind: &str) -> &'static str {
    match kind {
        "currency" => "currency",
        "boolean" => "labels",
        "date" | "datetime" => "medium",
        "time" => "short",
        "text" => "plain",
        _ => "decimal",
    }
}

/// Locale effective : explicite, sinon langue du document ramenée à une
/// locale connue, sinon fr-FR.
pub fn resolve_locale(explicit: Option<&str>, doc_lang: &str) -> String {
    if let Some(locale) = explicit {
        if FIELD_LOCALES.contains(&locale) {
            return locale.to_string();
        }
    }
    match doc_lang.split(['-', '_']).next().unwrap_or("fr") {
        "en" => "en-US".into(),
        "de" => "de-DE".into(),
        "es" => "es-ES".into(),
        _ => "fr-FR".into(),
    }
}

struct LocaleRules {
    group: &'static str,
    decimal: &'static str,
    months_short: [&'static str; 12],
    months_long: [&'static str; 12],
    weekdays: [&'static str; 7],
    yes: &'static str,
    no: &'static str,
    percent_space: bool,
    currency_suffix: bool,
}

fn locale_rules(locale: &str) -> LocaleRules {
    match locale {
        "en-US" | "en-GB" => LocaleRules {
            group: ",",
            decimal: ".",
            months_short: [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ],
            months_long: [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December",
            ],
            weekdays: [
                "Monday",
                "Tuesday",
                "Wednesday",
                "Thursday",
                "Friday",
                "Saturday",
                "Sunday",
            ],
            yes: "yes",
            no: "no",
            percent_space: false,
            currency_suffix: false,
        },
        "de-DE" => LocaleRules {
            group: ".",
            decimal: ",",
            months_short: [
                "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sep.", "Okt.",
                "Nov.", "Dez.",
            ],
            months_long: [
                "Januar",
                "Februar",
                "März",
                "April",
                "Mai",
                "Juni",
                "Juli",
                "August",
                "September",
                "Oktober",
                "November",
                "Dezember",
            ],
            weekdays: [
                "Montag",
                "Dienstag",
                "Mittwoch",
                "Donnerstag",
                "Freitag",
                "Samstag",
                "Sonntag",
            ],
            yes: "ja",
            no: "nein",
            percent_space: true,
            currency_suffix: true,
        },
        "es-ES" => LocaleRules {
            group: ".",
            decimal: ",",
            months_short: [
                "ene.", "feb.", "mar.", "abr.", "may.", "jun.", "jul.", "ago.", "sept.", "oct.",
                "nov.", "dic.",
            ],
            months_long: [
                "enero",
                "febrero",
                "marzo",
                "abril",
                "mayo",
                "junio",
                "julio",
                "agosto",
                "septiembre",
                "octubre",
                "noviembre",
                "diciembre",
            ],
            weekdays: [
                "lunes",
                "martes",
                "miércoles",
                "jueves",
                "viernes",
                "sábado",
                "domingo",
            ],
            yes: "sí",
            no: "no",
            percent_space: true,
            currency_suffix: true,
        },
        // fr-FR et fr-BJ : mêmes règles d'affichage.
        _ => LocaleRules {
            group: " ",
            decimal: ",",
            months_short: [
                "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.",
                "nov.", "déc.",
            ],
            months_long: [
                "janvier",
                "février",
                "mars",
                "avril",
                "mai",
                "juin",
                "juillet",
                "août",
                "septembre",
                "octobre",
                "novembre",
                "décembre",
            ],
            weekdays: [
                "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche",
            ],
            yes: "oui",
            no: "non",
            percent_space: true,
            currency_suffix: true,
        },
    }
}

fn round_half_away(value: f64, decimals: u8) -> f64 {
    let factor = 10f64.powi(decimals as i32);
    (value * factor).round() / factor
}

/// Nombre localisé : groupement et séparateur décimal de la locale.
/// `decimals` absent = jusqu'à 6 décimales, zéros finaux retirés.
pub fn format_number(value: f64, locale: &str, decimals: Option<u8>, grouping: bool) -> String {
    let rules = locale_rules(locale);
    let fixed = match decimals {
        Some(d) => format!("{:.*}", d as usize, round_half_away(value, d)),
        None => {
            let rounded = round_half_away(value, 6);
            let text = format!("{rounded:.6}");
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    };
    let (sign, fixed) = match fixed.strip_prefix('-') {
        Some(rest) => ("-", rest.to_string()),
        None => ("", fixed),
    };
    let (int_part, frac_part) = match fixed.split_once('.') {
        Some((i, f)) => (i.to_string(), Some(f.to_string())),
        None => (fixed, None),
    };
    let grouped = if grouping {
        let mut out = String::new();
        for (i, ch) in int_part.chars().enumerate() {
            if i > 0 && (int_part.len() - i) % 3 == 0 {
                out.push_str(rules.group);
            }
            out.push(ch);
        }
        out
    } else {
        int_part
    };
    match frac_part.filter(|f| !f.is_empty()) {
        Some(frac) => format!("{sign}{grouped}{}{frac}", rules.decimal),
        None => format!("{sign}{grouped}"),
    }
}

pub fn currency_symbol(code: &str) -> &str {
    match code {
        "XOF" | "XAF" => "FCFA",
        "EUR" => "€",
        "USD" | "CAD" => "$",
        "GBP" => "£",
        "CHF" => "CHF",
        "MAD" => "DH",
        other => other,
    }
}

fn currency_decimals(code: &str) -> u8 {
    match code {
        "XOF" | "XAF" => 0,
        _ => 2,
    }
}

pub fn format_date(dt: &DateTime, format: &str, locale: &str) -> String {
    let rules = locale_rules(locale);
    let month_short = rules.months_short[(dt.month - 1) as usize];
    let month_long = rules.months_long[(dt.month - 1) as usize];
    match format {
        "iso" => dt.date_iso(),
        "short" => match locale {
            "en-US" => format!("{}/{}/{}", dt.month, dt.day, dt.year),
            "de-DE" => format!("{:02}.{:02}.{}", dt.day, dt.month, dt.year),
            _ => format!("{:02}/{:02}/{}", dt.day, dt.month, dt.year),
        },
        "long" => {
            let weekday = rules.weekdays[dt.weekday()];
            match locale {
                "en-US" | "en-GB" => {
                    format!("{weekday}, {month_long} {}, {}", dt.day, dt.year)
                }
                "de-DE" => format!("{weekday}, {}. {month_long} {}", dt.day, dt.year),
                "es-ES" => format!("{weekday}, {} de {month_long} de {}", dt.day, dt.year),
                _ => format!("{weekday} {} {month_long} {}", dt.day, dt.year),
            }
        }
        // medium
        _ => match locale {
            "en-US" => format!("{month_short} {}, {}", dt.day, dt.year),
            "de-DE" => format!("{}. {month_short} {}", dt.day, dt.year),
            "es-ES" => format!("{} {month_short} {}", dt.day, dt.year),
            _ => format!("{} {month_short} {}", dt.day, dt.year),
        },
    }
}

pub fn format_time(dt: &DateTime, format: &str, locale: &str) -> String {
    match format {
        "iso" | "medium" => format!("{:02}:{:02}:{:02}", dt.hour, dt.minute, dt.second),
        _ if locale == "en-US" => {
            let (hour12, suffix) = match dt.hour {
                0 => (12, "AM"),
                1..=11 => (dt.hour, "AM"),
                12 => (12, "PM"),
                h => (h - 12, "PM"),
            };
            format!("{hour12}:{:02} {suffix}", dt.minute)
        }
        _ => format!("{:02}:{:02}", dt.hour, dt.minute),
    }
}

pub fn format_datetime(dt: &DateTime, format: &str, locale: &str) -> String {
    match format {
        "iso" => dt.iso(),
        "short" => format!(
            "{} {}",
            format_date(dt, "short", locale),
            format_time(dt, "short", locale)
        ),
        "long" => format!(
            "{} {}",
            format_date(dt, "long", locale),
            format_time(dt, "short", locale)
        ),
        _ => format!(
            "{} {}",
            format_date(dt, "medium", locale),
            format_time(dt, "short", locale)
        ),
    }
}

// ------------------------------------------------------------------ valeurs

pub fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "text",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Vérifie et normalise une valeur JSON contre sa déclaration.
/// Renvoie la valeur normalisée ou un message localisé.
pub fn check_value(def: &VariableDef, value: &Value) -> Result<Value, String> {
    let kind = def.kind.as_str();
    let normalized = match kind {
        "text" => {
            let text = value
                .as_str()
                .ok_or_else(|| format!("texte attendu, reçu {}", json_type_name(value)))?;
            if text.chars().count() > MAX_VALUE_CHARS {
                return Err(format!(
                    "texte trop long (maximum {MAX_VALUE_CHARS} caractères)"
                ));
            }
            if let Some(min) = def.min_length {
                if text.chars().count() < min {
                    return Err(format!("texte trop court (minimum {min} caractères)"));
                }
            }
            if let Some(max) = def.max_length {
                if text.chars().count() > max {
                    return Err(format!("texte trop long (maximum {max} caractères)"));
                }
            }
            if !def.choices.is_empty() && !def.choices.iter().any(|c| c == text) {
                return Err(format!(
                    "valeur hors choix admis ({})",
                    def.choices.join(", ")
                ));
            }
            json!(text)
        }
        "number" | "currency" => {
            let number = value
                .as_f64()
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("nombre attendu, reçu {}", json_type_name(value)))?;
            check_bounds(def, number)?;
            json!(number)
        }
        "integer" => {
            let number = value
                .as_f64()
                .filter(|n| n.is_finite() && n.fract() == 0.0)
                .ok_or_else(|| format!("entier attendu, reçu {}", json_type_name(value)))?;
            check_bounds(def, number)?;
            json!(number as i64)
        }
        "boolean" => {
            let boolean = value
                .as_bool()
                .ok_or_else(|| format!("booléen attendu, reçu {}", json_type_name(value)))?;
            json!(boolean)
        }
        "date" => {
            let text = value
                .as_str()
                .ok_or_else(|| format!("date ISO attendue, reçu {}", json_type_name(value)))?;
            let (y, m, d) = parse_date(text)
                .ok_or_else(|| format!("date invalide « {text} » (aaaa-mm-jj attendu)"))?;
            json!(format!("{y:04}-{m:02}-{d:02}"))
        }
        "time" => {
            let text = value
                .as_str()
                .ok_or_else(|| format!("heure attendue, reçu {}", json_type_name(value)))?;
            let (h, m, s) =
                parse_time(text).ok_or_else(|| format!("heure invalide « {text} » (hh:mm)"))?;
            json!(format!("{h:02}:{m:02}:{s:02}"))
        }
        "datetime" => {
            let text = value.as_str().ok_or_else(|| {
                format!("date-heure ISO attendue, reçu {}", json_type_name(value))
            })?;
            let dt = parse_datetime(text)
                .ok_or_else(|| format!("date-heure invalide « {text} » (ISO attendu)"))?;
            json!(dt.iso())
        }
        other => return Err(format!("type de variable inconnu « {other} »")),
    };
    Ok(normalized)
}

fn check_bounds(def: &VariableDef, number: f64) -> Result<(), String> {
    if let Some(min) = def.min {
        if number < min {
            return Err(format!("valeur {number} sous le minimum {min}"));
        }
    }
    if let Some(max) = def.max {
        if number > max {
            return Err(format!("valeur {number} au-dessus du maximum {max}"));
        }
    }
    Ok(())
}

/// Nombre depuis une cellule CSV : accepte « 1234.56 », « 1 234,56 »,
/// « 1.234,56 » et un suffixe monnaie (« 3 000 FCFA », « 12 € »).
pub fn parse_csv_number(raw: &str) -> Option<f64> {
    let mut text = raw.trim().replace(['\u{00a0}', '\u{202f}'], " ");
    for suffix in [
        "FCFA", "XOF", "XAF", "EUR", "USD", "GBP", "CHF", "€", "$", "£",
    ] {
        if let Some(stripped) = text.strip_suffix(suffix) {
            text = stripped.trim().to_string();
            break;
        }
    }
    let text = text.replace(' ', "");
    if text.is_empty() {
        return None;
    }
    let normalized = if text.contains(',') && text.contains('.') {
        // Dernier séparateur = décimal, l'autre = groupement.
        if text.rfind(',') > text.rfind('.') {
            text.replace('.', "").replace(',', ".")
        } else {
            text.replace(',', "")
        }
    } else if text.contains(',') {
        text.replace(',', ".")
    } else {
        text
    };
    normalized.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// Convertit une cellule CSV (chaîne) dans le type déclaré ; sans
/// déclaration, la valeur reste du texte.
pub fn coerce_csv_value(def: Option<&VariableDef>, raw: &str) -> Result<Value, String> {
    let Some(def) = def else {
        return Ok(json!(raw));
    };
    let trimmed = raw.trim();
    let value = match def.kind.as_str() {
        "text" => json!(raw),
        "number" | "currency" => {
            let number =
                parse_csv_number(trimmed).ok_or_else(|| format!("nombre illisible « {raw} »"))?;
            json!(number)
        }
        "integer" => {
            let number = parse_csv_number(trimmed)
                .filter(|n| n.fract() == 0.0)
                .ok_or_else(|| format!("entier illisible « {raw} »"))?;
            json!(number as i64)
        }
        "boolean" => match trimmed.to_ascii_lowercase().as_str() {
            "true" | "oui" | "yes" | "ja" | "sí" | "si" | "1" | "vrai" => json!(true),
            "false" | "non" | "no" | "nein" | "0" | "faux" => json!(false),
            _ => return Err(format!("booléen illisible « {raw} » (oui/non, true/false)")),
        },
        "date" | "time" | "datetime" => json!(trimmed),
        other => return Err(format!("type de variable inconnu « {other} »")),
    };
    check_value(def, &value)
}

/// Surcharge d'affichage d'un placeholder ou d'un champ.
#[derive(Clone, Debug, Default)]
pub struct FormatOverride {
    pub format: Option<String>,
    pub locale: Option<String>,
    pub currency: Option<String>,
    pub decimals: Option<u8>,
}

/// Formate une valeur (déclarée ou inférée) pour l'affichage.
/// Identique en PDF, DOCX et audit : un seul code.
pub fn format_value(
    def: Option<&VariableDef>,
    value: &Value,
    over: &FormatOverride,
    doc_lang: &str,
) -> Result<String, String> {
    let kind = def.map(|d| d.kind.as_str()).unwrap_or_else(|| match value {
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.as_i64().is_some() => "integer",
        Value::Number(_) => "number",
        _ => "text",
    });
    let format = over
        .format
        .clone()
        .or_else(|| def.and_then(|d| d.format.clone()))
        .unwrap_or_else(|| default_format(kind).to_string());
    if !formats_for_type(kind).contains(&format.as_str()) {
        return Err(format!(
            "format « {format} » incompatible avec le type {kind} (admis : {})",
            formats_for_type(kind).join(", ")
        ));
    }
    let locale = resolve_locale(
        over.locale
            .as_deref()
            .or_else(|| def.and_then(|d| d.locale.as_deref())),
        doc_lang,
    );
    let decimals = over.decimals.or_else(|| def.and_then(|d| d.decimals));
    let rules = locale_rules(&locale);
    match kind {
        "text" => {
            let text = value
                .as_str()
                .ok_or_else(|| format!("texte attendu, reçu {}", json_type_name(value)))?;
            Ok(match format.as_str() {
                "upper" => text.to_uppercase(),
                "lower" => text.to_lowercase(),
                "title" => text
                    .split_whitespace()
                    .map(|word| {
                        let mut chars = word.chars();
                        match chars.next() {
                            Some(first) => {
                                first.to_uppercase().collect::<String>()
                                    + &chars.as_str().to_lowercase()
                            }
                            None => String::new(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
                _ => text.to_string(),
            })
        }
        "number" | "integer" => {
            let number = value
                .as_f64()
                .ok_or_else(|| format!("nombre attendu, reçu {}", json_type_name(value)))?;
            Ok(match format.as_str() {
                "percent" => {
                    let percent = format_number(number * 100.0, &locale, decimals, true);
                    if rules.percent_space {
                        format!("{percent} %")
                    } else {
                        format!("{percent}%")
                    }
                }
                "plain" => format_number(number, "en-US", decimals, false),
                _ => format_number(
                    number,
                    &locale,
                    decimals.or(if kind == "integer" { Some(0) } else { None }),
                    true,
                ),
            })
        }
        "currency" => {
            let number = value
                .as_f64()
                .ok_or_else(|| format!("montant attendu, reçu {}", json_type_name(value)))?;
            let code = over
                .currency
                .clone()
                .or_else(|| def.and_then(|d| d.currency.clone()))
                .unwrap_or_else(|| "XOF".into());
            if !CURRENCIES.contains(&code.as_str()) {
                return Err(format!(
                    "monnaie inconnue « {code} » (admises : {})",
                    CURRENCIES.join(", ")
                ));
            }
            let amount = format_number(
                number,
                &locale,
                Some(decimals.unwrap_or_else(|| currency_decimals(&code))),
                true,
            );
            Ok(match format.as_str() {
                "decimal" => amount,
                "plain" => format_number(number, "en-US", decimals, false),
                _ => {
                    let symbol = currency_symbol(&code);
                    if rules.currency_suffix {
                        format!("{amount} {symbol}")
                    } else if symbol.chars().count() > 1 {
                        format!("{symbol} {amount}")
                    } else {
                        format!("{symbol}{amount}")
                    }
                }
            })
        }
        "boolean" => {
            let boolean = value
                .as_bool()
                .ok_or_else(|| format!("booléen attendu, reçu {}", json_type_name(value)))?;
            Ok(match format.as_str() {
                "boolean" => boolean.to_string(),
                _ => {
                    if boolean {
                        def.and_then(|d| d.true_label.clone())
                            .unwrap_or_else(|| rules.yes.to_string())
                    } else {
                        def.and_then(|d| d.false_label.clone())
                            .unwrap_or_else(|| rules.no.to_string())
                    }
                }
            })
        }
        "date" => {
            let text = value
                .as_str()
                .ok_or_else(|| format!("date attendue, reçu {}", json_type_name(value)))?;
            let dt = parse_datetime(text).ok_or_else(|| format!("date invalide « {text} »"))?;
            Ok(format_date(&dt, &format, &locale))
        }
        "time" => {
            let text = value
                .as_str()
                .ok_or_else(|| format!("heure attendue, reçu {}", json_type_name(value)))?;
            let (h, m, s) = parse_time(text)
                .or_else(|| parse_datetime(text).map(|dt| (dt.hour, dt.minute, dt.second)))
                .ok_or_else(|| format!("heure invalide « {text} »"))?;
            let dt = DateTime {
                year: 2000,
                month: 1,
                day: 1,
                hour: h,
                minute: m,
                second: s,
            };
            Ok(format_time(&dt, &format, &locale))
        }
        "datetime" => {
            let text = value
                .as_str()
                .ok_or_else(|| format!("date-heure attendue, reçu {}", json_type_name(value)))?;
            let dt =
                parse_datetime(text).ok_or_else(|| format!("date-heure invalide « {text} »"))?;
            Ok(format_datetime(&dt, &format, &locale))
        }
        other => Err(format!("type de variable inconnu « {other} »")),
    }
}

// ------------------------------------------------------------------ expressions

/// Variables référencées par une expression calculée.
pub fn expression_variables(expression: &str) -> Result<Vec<String>, String> {
    let tokens = tokenize_expression(expression)?;
    let mut names = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        if let Token::Ident(name) = token {
            let is_function = matches!(tokens.get(i + 1), Some(Token::LParen));
            if !is_function && !names.contains(name) {
                names.push(name.clone());
            }
        }
    }
    Ok(names)
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    LParen,
    RParen,
    Comma,
}

fn tokenize_expression(expression: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = expression.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            c if c.is_whitespace() => {}
            '+' => tokens.push(Token::Plus),
            '-' => tokens.push(Token::Minus),
            '*' => tokens.push(Token::Star),
            '/' => tokens.push(Token::Slash),
            '%' => tokens.push(Token::Percent),
            '(' => tokens.push(Token::LParen),
            ')' => tokens.push(Token::RParen),
            ',' => tokens.push(Token::Comma),
            c if c.is_ascii_digit() || c == '.' => {
                let mut text = c.to_string();
                while let Some(next) = chars.peek() {
                    if next.is_ascii_digit() || *next == '.' {
                        text.push(chars.next().unwrap());
                    } else {
                        break;
                    }
                }
                let number: f64 = text
                    .parse()
                    .map_err(|_| format!("nombre illisible « {text} » dans l'expression"))?;
                tokens.push(Token::Number(number));
            }
            c if c.is_alphabetic() || c == '_' => {
                let mut name = c.to_string();
                while let Some(next) = chars.peek() {
                    if next.is_alphanumeric() || matches!(next, '_' | '-' | '.') {
                        name.push(chars.next().unwrap());
                    } else {
                        break;
                    }
                }
                tokens.push(Token::Ident(name));
            }
            other => return Err(format!("caractère « {other} » interdit dans l'expression")),
        }
    }
    if tokens.is_empty() {
        return Err("expression vide".into());
    }
    Ok(tokens)
}

struct ExprParser<'a> {
    tokens: &'a [Token],
    pos: usize,
    values: &'a dyn Fn(&str) -> Option<f64>,
}

impl ExprParser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }
    fn bump(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }
    fn parse_expr(&mut self) -> Result<f64, String> {
        let mut value = self.parse_term()?;
        loop {
            match self.peek() {
                Some(Token::Plus) => {
                    self.bump();
                    value += self.parse_term()?;
                }
                Some(Token::Minus) => {
                    self.bump();
                    value -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Ok(value)
    }
    fn parse_term(&mut self) -> Result<f64, String> {
        let mut value = self.parse_factor()?;
        loop {
            match self.peek() {
                Some(Token::Star) => {
                    self.bump();
                    value *= self.parse_factor()?;
                }
                Some(Token::Slash) => {
                    self.bump();
                    let divisor = self.parse_factor()?;
                    if divisor == 0.0 {
                        return Err("division par zéro".into());
                    }
                    value /= divisor;
                }
                Some(Token::Percent) => {
                    self.bump();
                    let divisor = self.parse_factor()?;
                    if divisor == 0.0 {
                        return Err("modulo par zéro".into());
                    }
                    value %= divisor;
                }
                _ => break,
            }
        }
        Ok(value)
    }
    fn parse_factor(&mut self) -> Result<f64, String> {
        match self.bump() {
            Some(Token::Minus) => Ok(-self.parse_factor()?),
            Some(Token::Plus) => self.parse_factor(),
            Some(Token::Number(n)) => Ok(n),
            Some(Token::LParen) => {
                let value = self.parse_expr()?;
                if self.bump() != Some(Token::RParen) {
                    return Err("parenthèse fermante attendue dans l'expression".into());
                }
                Ok(value)
            }
            Some(Token::Ident(name)) => {
                if self.peek() == Some(&Token::LParen) {
                    self.bump();
                    let mut args = Vec::new();
                    if self.peek() != Some(&Token::RParen) {
                        loop {
                            args.push(self.parse_expr()?);
                            if self.peek() == Some(&Token::Comma) {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                    }
                    if self.bump() != Some(Token::RParen) {
                        return Err("parenthèse fermante attendue dans l'expression".into());
                    }
                    apply_function(&name, &args)
                } else {
                    (self.values)(&name)
                        .ok_or_else(|| format!("variable « {name} » sans valeur numérique"))
                }
            }
            other => Err(format!("expression illisible près de {other:?}")),
        }
    }
}

fn apply_function(name: &str, args: &[f64]) -> Result<f64, String> {
    match name {
        "round" => match args {
            [value] => Ok(round_half_away(*value, 0)),
            [value, decimals] if (0.0..=6.0).contains(decimals) => {
                Ok(round_half_away(*value, *decimals as u8))
            }
            _ => Err("round(x) ou round(x, décimales 0-6) attendu".into()),
        },
        "abs" => match args {
            [value] => Ok(value.abs()),
            _ => Err("abs(x) attendu".into()),
        },
        "floor" => match args {
            [value] => Ok(value.floor()),
            _ => Err("floor(x) attendu".into()),
        },
        "ceil" => match args {
            [value] => Ok(value.ceil()),
            _ => Err("ceil(x) attendu".into()),
        },
        "min" if !args.is_empty() => Ok(args.iter().copied().fold(f64::INFINITY, f64::min)),
        "max" if !args.is_empty() => Ok(args.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
        other => Err(format!(
            "fonction inconnue « {other} » (round, abs, floor, ceil, min, max)"
        )),
    }
}

/// Évalue une expression calculée ; `values` fournit les opérandes.
pub fn evaluate_expression(
    expression: &str,
    values: &dyn Fn(&str) -> Option<f64>,
) -> Result<f64, String> {
    let tokens = tokenize_expression(expression)?;
    let mut parser = ExprParser {
        tokens: &tokens,
        pos: 0,
        values,
    };
    let value = parser.parse_expr()?;
    if parser.pos != tokens.len() {
        return Err("expression : jetons en trop après la valeur".into());
    }
    if !value.is_finite() {
        return Err("expression : résultat non fini".into());
    }
    Ok(value)
}

// ------------------------------------------------------------------ placeholders

pub const BUILTIN_PLACEHOLDERS: [&str; 11] = [
    "@date",
    "@time",
    "@datetime",
    "@title",
    "@author",
    "@subject",
    "@keywords",
    "@lang",
    "@document_id",
    "@version",
    "@page",
];

#[derive(Clone, Debug)]
struct Placeholder {
    name: String,
    over: FormatOverride,
}

fn parse_placeholder_inner(inner: &str) -> Result<Placeholder, String> {
    let inner = inner.trim();
    if inner.is_empty() {
        return Err("placeholder vide « {{}} »".into());
    }
    let (name, options) = match inner.split_once('|') {
        Some((name, options)) => (name.trim(), Some(options)),
        None => (inner, None),
    };
    if name.starts_with('@') {
        if !BUILTIN_PLACEHOLDERS.contains(&name) && name != "@pages" {
            return Err(format!(
                "champ intégré inconnu « {name} » (connus : {}, @pages)",
                BUILTIN_PLACEHOLDERS.join(", ")
            ));
        }
    } else if !is_valid_variable_name(name) {
        return Err(format!("nom de variable invalide « {name} »"));
    }
    let mut over = FormatOverride::default();
    if let Some(options) = options {
        for part in options.split(',') {
            let (key, value) = part.split_once('=').ok_or_else(|| {
                format!(
                    "option de placeholder « {} » : clé=valeur attendu",
                    part.trim()
                )
            })?;
            let (key, value) = (key.trim(), value.trim());
            match key {
                "format" => over.format = Some(value.to_string()),
                "locale" => {
                    if !FIELD_LOCALES.contains(&value) {
                        return Err(format!(
                            "locale inconnue « {value} » (admises : {})",
                            FIELD_LOCALES.join(", ")
                        ));
                    }
                    over.locale = Some(value.to_string());
                }
                "currency" => over.currency = Some(value.to_string()),
                "decimals" => {
                    over.decimals = Some(
                        value
                            .parse::<u8>()
                            .ok()
                            .filter(|d| *d <= 6)
                            .ok_or_else(|| "decimals : entier 0 à 6 attendu".to_string())?,
                    );
                }
                other => {
                    return Err(format!(
                        "option de placeholder inconnue « {other} » (format, locale, currency, decimals)"
                    ))
                }
            }
        }
    }
    Ok(Placeholder {
        name: name.to_string(),
        over,
    })
}

/// Erreurs de syntaxe des placeholders d'un texte (validation).
pub fn placeholder_syntax_errors(text: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        if start > 0 && rest.as_bytes()[start - 1] == b'\\' {
            rest = &rest[start + 2..];
            continue;
        }
        let after = &rest[start + 2..];
        match after.find("}}") {
            Some(end) => {
                if let Err(e) = parse_placeholder_inner(&after[..end]) {
                    errors.push(e);
                }
                rest = &after[end + 2..];
            }
            None => {
                errors.push("placeholder non fermé « {{ » sans « }} »".into());
                break;
            }
        }
    }
    errors
}

// ------------------------------------------------------------------ résolution

struct Resolver<'a> {
    defs: HashMap<String, &'a VariableDef>,
    /// Valeurs effectives normalisées (défauts + valeurs + calculées).
    values: BTreeMap<String, Value>,
    issues: Vec<FieldIssue>,
    doc_lang: String,
    metadata_title: String,
    metadata_author: Option<String>,
    metadata_subject: Option<String>,
    metadata_keywords: Vec<String>,
    document_id: String,
    version: u64,
    now: DateTime,
    mode: FieldMode,
}

impl Resolver<'_> {
    fn issue(&mut self, mut issue: FieldIssue, block: Option<&str>) {
        if issue.block.is_none() {
            issue.block = block.map(str::to_string);
        }
        if !self.issues.contains(&issue) {
            self.issues.push(issue);
        }
    }

    fn missing_issue(&mut self, name: &str, block: Option<&str>) {
        let mut issue = FieldIssue::new(
            "missing",
            format!(
                "Variable « {name} » sans valeur ni défaut : fournissez-la (values, enregistrement de publipostage) ou déclarez un défaut."
            ),
        );
        issue.variable = Some(name.to_string());
        issue.expected = self
            .defs
            .get(name)
            .map(|d| d.kind.clone())
            .or_else(|| Some("text".into()));
        self.issue(issue, block);
    }

    /// Texte formaté d'une variable ; `None` si non résolue (issue posée,
    /// sauf variable optionnelle déclarée qui rend vide).
    fn variable_text(
        &mut self,
        name: &str,
        over: &FormatOverride,
        block: Option<&str>,
    ) -> Option<String> {
        let def = self.defs.get(name).copied();
        match self.values.get(name) {
            Some(value) => match format_value(def, value, over, &self.doc_lang) {
                Ok(text) => Some(text),
                Err(message) => {
                    let mut issue = FieldIssue::new(
                        if message.starts_with("format ") || message.starts_with("monnaie ") {
                            "invalid_format"
                        } else {
                            "type_mismatch"
                        },
                        format!("Variable « {name} » : {message}."),
                    );
                    issue.variable = Some(name.to_string());
                    issue.expected = def.map(|d| d.kind.clone());
                    issue.received = Some(json_type_name(value).to_string());
                    self.issue(issue, block);
                    None
                }
            },
            None => {
                if def.map(|d| !d.required).unwrap_or(false) {
                    Some(String::new())
                } else {
                    self.missing_issue(name, block);
                    None
                }
            }
        }
    }

    fn builtin_text(
        &mut self,
        name: &str,
        over: &FormatOverride,
        block: Option<&str>,
        in_header_footer: bool,
    ) -> Option<String> {
        let locale = resolve_locale(over.locale.as_deref(), &self.doc_lang);
        match name {
            "@date" => Some(format_date(
                &self.now,
                over.format.as_deref().unwrap_or("medium"),
                &locale,
            )),
            "@time" => Some(format_time(
                &self.now,
                over.format.as_deref().unwrap_or("short"),
                &locale,
            )),
            "@datetime" => Some(format_datetime(
                &self.now,
                over.format.as_deref().unwrap_or("medium"),
                &locale,
            )),
            "@title" => Some(self.metadata_title.clone()),
            "@author" => Some(self.metadata_author.clone().unwrap_or_default()),
            "@subject" => Some(self.metadata_subject.clone().unwrap_or_default()),
            "@keywords" => Some(self.metadata_keywords.join(", ")),
            "@lang" => Some(self.doc_lang.clone()),
            "@document_id" => Some(self.document_id.clone()),
            "@version" => Some(self.version.to_string()),
            "@page" | "@pages" => {
                if in_header_footer {
                    Some(if name == "@pages" {
                        "{pages}".into()
                    } else {
                        "{page}".into()
                    })
                } else {
                    let mut issue = FieldIssue::new(
                        "page_placeholder",
                        format!(
                            "« {{{{{name}}}}} » dans le corps ne connaît pas la pagination : utilisez un run field kind page/pages (ou {{page}} en en-tête/pied)."
                        ),
                    );
                    issue.variable = Some(name.to_string());
                    self.issue(issue, block);
                    None
                }
            }
            _ => None,
        }
    }

    /// Substitue les placeholders d'un texte, en une passe : une valeur
    /// contenant « {{…}} » ou du code Typst/OOXML reste du texte.
    fn substitute(&mut self, text: &str, block: Option<&str>, in_header_footer: bool) -> String {
        if !text.contains("{{") {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        loop {
            let Some(start) = rest.find("{{") else {
                out.push_str(rest);
                break;
            };
            if start > 0 && rest.as_bytes()[start - 1] == b'\\' {
                out.push_str(&rest[..start - 1]);
                out.push_str("{{");
                rest = &rest[start + 2..];
                continue;
            }
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let Some(end) = after.find("}}") else {
                let mut issue = FieldIssue::new(
                    "malformed_placeholder",
                    "Placeholder non fermé « {{ » sans « }} ».".into(),
                );
                self.issue(issue.clone(), block);
                issue.block = None;
                out.push_str("{{");
                rest = after;
                continue;
            };
            match parse_placeholder_inner(&after[..end]) {
                Ok(placeholder) => {
                    let resolved = if placeholder.name.starts_with('@') {
                        self.builtin_text(
                            &placeholder.name,
                            &placeholder.over,
                            block,
                            in_header_footer,
                        )
                    } else {
                        self.variable_text(&placeholder.name, &placeholder.over, block)
                    };
                    out.push_str(resolved.as_deref().unwrap_or("?"));
                }
                Err(message) => {
                    let reason = if message.starts_with("champ intégré inconnu") {
                        "unknown_builtin"
                    } else {
                        "malformed_placeholder"
                    };
                    self.issue(FieldIssue::new(reason, message), block);
                    out.push('?');
                }
            }
            rest = &after[end + 2..];
        }
        out
    }

    /// Évalue une condition ; `None` = non résolue (issue posée sauf
    /// variable optionnelle absente, traitée comme vide).
    fn evaluate_condition(&mut self, condition: &Condition, block: Option<&str>) -> Option<bool> {
        let name = condition.variable.as_str();
        let def = self.defs.get(name).copied();
        let value = self.values.get(name).cloned();
        let operator = condition.operator();
        let is_empty = match &value {
            None => true,
            Some(Value::String(s)) => s.trim().is_empty(),
            Some(Value::Null) => true,
            _ => false,
        };
        match operator {
            "empty" => return Some(is_empty),
            "not_empty" => return Some(!is_empty),
            "truthy" => return Some(value.as_ref().map(truthy).unwrap_or(false)),
            "falsy" => return Some(!value.as_ref().map(truthy).unwrap_or(false)),
            _ => {}
        }
        let Some(value) = value else {
            if def.map(|d| !d.required).unwrap_or(false) {
                // Optionnelle absente = vide : eq faux, ne vrai, ordre faux.
                return Some(operator == "ne");
            }
            let mut issue = FieldIssue::new(
                "condition_unresolved",
                format!("Condition sur « {name} » non résolue : variable sans valeur ni défaut."),
            );
            issue.variable = Some(name.to_string());
            self.issue(issue, block);
            return None;
        };
        let Some(expected) = &condition.value else {
            let mut issue = FieldIssue::new(
                "condition_unresolved",
                format!("Condition « {operator} » sur « {name} » sans valeur de comparaison."),
            );
            issue.variable = Some(name.to_string());
            self.issue(issue, block);
            return None;
        };
        Some(compare_values(&value, expected, operator))
    }

    fn resolve_run(&mut self, run: &mut Run, block: &str) {
        run.text = self.substitute(&run.text.clone(), Some(block), false);
        for note in [&mut run.footnote, &mut run.endnote].into_iter().flatten() {
            note.text = self.substitute(&note.text.clone(), Some(block), false);
            for note_run in &mut note.runs {
                self.resolve_run(note_run, block);
            }
        }
        let Some(field) = run.field.clone() else {
            return;
        };
        let over = FormatOverride {
            format: field.format.clone(),
            locale: field.locale.clone(),
            currency: field.currency.clone(),
            decimals: field.decimals,
        };
        let locale = resolve_locale(field.locale.as_deref(), &self.doc_lang);
        let mut resolved_field = field.clone();
        // Texte d'affichage résolu, `None` si non résolu.
        let display: Option<String> = match field.kind.as_str() {
            "page" | "pages" => {
                resolved_field.value = None;
                None
            }
            "date" | "time" | "datetime" => {
                let snapshot = match field.value.as_deref() {
                    Some(value) => match parse_datetime(value) {
                        Some(dt) => dt,
                        None => {
                            let mut issue = FieldIssue::new(
                                "invalid_value",
                                format!(
                                    "Instantané de champ {} invalide « {value} » (ISO attendu).",
                                    field.kind
                                ),
                            );
                            issue.variable = Some(format!("@{}", field.kind));
                            self.issue(issue, Some(block));
                            self.now
                        }
                    },
                    None => self.now,
                };
                resolved_field.value = Some(snapshot.iso());
                Some(match field.kind.as_str() {
                    "date" => format_date(
                        &snapshot,
                        field.format.as_deref().unwrap_or("medium"),
                        &locale,
                    ),
                    "time" => format_time(
                        &snapshot,
                        field.format.as_deref().unwrap_or("short"),
                        &locale,
                    ),
                    _ => format_datetime(
                        &snapshot,
                        field.format.as_deref().unwrap_or("medium"),
                        &locale,
                    ),
                })
            }
            "title" => {
                resolved_field.value = Some(self.metadata_title.clone());
                resolved_field.value.clone()
            }
            "author" => {
                resolved_field.value = Some(self.metadata_author.clone().unwrap_or_default());
                resolved_field.value.clone()
            }
            "subject" => {
                resolved_field.value = Some(self.metadata_subject.clone().unwrap_or_default());
                resolved_field.value.clone()
            }
            "keywords" => {
                resolved_field.value = Some(self.metadata_keywords.join(", "));
                resolved_field.value.clone()
            }
            "variable" | "merge_field" => {
                let name = field.name.clone().unwrap_or_default();
                let text = self.variable_text(&name, &over, Some(block));
                resolved_field.value = text.clone();
                text
            }
            "if" => {
                let condition = field.condition.clone();
                let outcome = condition
                    .as_ref()
                    .and_then(|c| self.evaluate_condition(c, Some(block)));
                // Opérande gauche formaté pour l'instruction IF Word.
                if let Some(condition) = &condition {
                    let name = condition.variable.clone();
                    // Opérande machine (booléen/nombre/date ISO) pour
                    // que le IF Word compare comme la résolution.
                    resolved_field.operand = Some(match self.values.get(&name) {
                        Some(Value::String(text)) => text.clone(),
                        Some(Value::Bool(boolean)) => boolean.to_string(),
                        Some(Value::Number(number)) => number.to_string(),
                        _ => String::new(),
                    });
                }
                match outcome {
                    Some(true) => {
                        let text = field.then_text.clone().unwrap_or_default();
                        let text = self.substitute(&text, Some(block), false);
                        resolved_field.value = Some(text.clone());
                        Some(text)
                    }
                    Some(false) => {
                        let text = field.else_text.clone().unwrap_or_default();
                        let text = self.substitute(&text, Some(block), false);
                        resolved_field.value = Some(text.clone());
                        Some(text)
                    }
                    None => {
                        resolved_field.value = None;
                        None
                    }
                }
            }
            other => {
                let mut issue = FieldIssue::new(
                    "unknown_builtin",
                    format!(
                        "Kind de champ inconnu « {other} » (connus : {}).",
                        FIELD_KINDS.join(", ")
                    ),
                );
                self.issue(issue.clone(), Some(block));
                issue.block = None;
                None
            }
        };
        if self.mode == FieldMode::Resolved
            && matches!(field.kind.as_str(), "variable" | "merge_field" | "if")
        {
            // Publipostage : texte concret, prêt à imprimer.
            run.text = display.unwrap_or_else(|| "?".into());
            run.field = None;
        } else {
            if matches!(field.kind.as_str(), "date" | "time" | "datetime") || display.is_some() {
                // L'instantané d'affichage voyage dans `value` pour les
                // champs texte ; date/heure gardent l'instant ISO et les
                // backends formatent (même code, même résultat).
                if !matches!(
                    field.kind.as_str(),
                    "date" | "time" | "datetime" | "page" | "pages"
                ) {
                    resolved_field.value = display;
                }
            }
            run.field = Some(resolved_field);
        }
    }

    fn resolve_runs(&mut self, runs: &mut [Run], block: &str) {
        for run in runs {
            self.resolve_run(run, block);
        }
    }

    fn resolve_items(&mut self, items: &mut [ListItem], block: &str) {
        for item in items {
            match item {
                ListItem::Text(text) => {
                    *text = self.substitute(&text.clone(), Some(block), false);
                }
                ListItem::Rich {
                    text,
                    runs,
                    items: children,
                    ..
                } => {
                    *text = self.substitute(&text.clone(), Some(block), false);
                    self.resolve_runs(runs, block);
                    self.resolve_items(children, block);
                }
            }
        }
    }

    fn resolve_cell(&mut self, cell: &mut Cell, block: &str) {
        match cell {
            Cell::Text(text) => {
                *text = self.substitute(&text.clone(), Some(block), false);
            }
            Cell::Rich {
                text, runs, blocks, ..
            } => {
                *text = self.substitute(&text.clone(), Some(block), false);
                self.resolve_runs(runs, block);
                *blocks = self.resolve_blocks(std::mem::take(blocks));
            }
        }
    }

    /// Résout une liste de blocs ; les blocs dont la condition est
    /// fausse disparaissent du document résolu.
    fn resolve_blocks(&mut self, blocks: Vec<Block>) -> Vec<Block> {
        let mut out = Vec::new();
        for mut block in blocks {
            if let Some(condition) = block.condition.clone() {
                if let Some(false) = self.evaluate_condition(&condition, Some(&block.id)) {
                    continue;
                }
                if self.mode == FieldMode::Resolved {
                    block.condition = None;
                }
            }
            let id = block.id.clone();
            match &mut block.kind {
                BlockKind::Heading { text, runs, .. } | BlockKind::Callout { text, runs, .. } => {
                    *text = self.substitute(&text.clone(), Some(&id), false);
                    self.resolve_runs(runs, &id);
                }
                BlockKind::Paragraph { runs, .. } => self.resolve_runs(runs, &id),
                BlockKind::List { items, .. } => self.resolve_items(items, &id),
                BlockKind::Table {
                    header,
                    rows,
                    caption,
                    ..
                } => {
                    if let Some(caption) = caption {
                        *caption = self.substitute(&caption.clone(), Some(&id), false);
                    }
                    for cell in header.iter_mut().chain(rows.iter_mut().flatten()) {
                        self.resolve_cell(cell, &id);
                    }
                }
                BlockKind::Image { alt, caption, .. } => {
                    *alt = self.substitute(&alt.clone(), Some(&id), false);
                    if let Some(caption) = caption {
                        *caption = self.substitute(&caption.clone(), Some(&id), false);
                    }
                }
                BlockKind::Columns { blocks: inner, .. } => {
                    *inner = self.resolve_blocks(std::mem::take(inner));
                }
                BlockKind::Toc { title, entries, .. }
                | BlockKind::CaptionList { title, entries, .. } => {
                    if let Some(title) = title {
                        *title = self.substitute(&title.clone(), Some(&id), false);
                    }
                    if let Some(entries) = entries {
                        for entry in entries {
                            entry.title = self.substitute(&entry.title.clone(), Some(&id), false);
                        }
                    }
                }
                BlockKind::Endnotes { title } => {
                    if let Some(title) = title {
                        *title = self.substitute(&title.clone(), Some(&id), false);
                    }
                }
                BlockKind::PageBreak | BlockKind::ColumnBreak => {}
            }
            out.push(block);
        }
        out
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|n| n != 0.0).unwrap_or(false),
        Value::String(s) => {
            let s = s.trim().to_ascii_lowercase();
            !s.is_empty() && !matches!(s.as_str(), "false" | "non" | "no" | "0" | "faux")
        }
        Value::Null => false,
        _ => true,
    }
}

fn compare_values(value: &Value, expected: &Value, operator: &str) -> bool {
    if operator == "contains" {
        return match (value.as_str(), expected.as_str()) {
            (Some(haystack), Some(needle)) => haystack.contains(needle),
            _ => false,
        };
    }
    // Numérique si les deux côtés le sont (ou chaînes numériques).
    let numeric =
        |v: &Value| -> Option<f64> { v.as_f64().or_else(|| v.as_str().and_then(parse_csv_number)) };
    let ordering = match (numeric(value), numeric(expected)) {
        (Some(a), Some(b)) => a.partial_cmp(&b),
        _ => match (value, expected) {
            (Value::Bool(a), Value::Bool(b)) => a.partial_cmp(b),
            _ => {
                let a = value
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| value.to_string());
                let b = expected
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| expected.to_string());
                Some(a.cmp(&b))
            }
        },
    };
    match (operator, ordering) {
        ("eq", Some(std::cmp::Ordering::Equal)) => true,
        ("ne", Some(ordering)) => ordering != std::cmp::Ordering::Equal,
        ("gt", Some(std::cmp::Ordering::Greater)) => true,
        ("gte", Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)) => true,
        ("lt", Some(std::cmp::Ordering::Less)) => true,
        ("lte", Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)) => true,
        _ => false,
    }
}

/// Résout champs et variables d'un document (voir en-tête du module).
/// Idempotent : résoudre un document déjà résolu ne change rien
/// (instantanés conservés, placeholders déjà substitués).
pub fn resolve_document(doc: &Document, options: &ResolveOptions) -> ResolvedDocument {
    let defs: HashMap<String, &VariableDef> =
        doc.variables.iter().map(|d| (d.name.clone(), d)).collect();
    let mut issues: Vec<FieldIssue> = Vec::new();
    // Valeurs effectives : défauts, puis valeurs fournies (vérifiées).
    let mut values: BTreeMap<String, Value> = BTreeMap::new();
    for def in &doc.variables {
        if let Some(default) = &def.default {
            match check_value(def, default) {
                Ok(normalized) => {
                    values.insert(def.name.clone(), normalized);
                }
                Err(message) => {
                    let mut issue = FieldIssue::new(
                        "invalid_value",
                        format!("Défaut de « {} » invalide : {message}.", def.name),
                    );
                    issue.variable = Some(def.name.clone());
                    issue.path = Some(format!("$.variables[{}].default", def.name));
                    issues.push(issue);
                }
            }
        }
    }
    for (name, value) in &doc.values {
        if value.is_null() {
            continue;
        }
        match defs.get(name) {
            Some(def) if def.expression.is_some() => {
                let mut issue = FieldIssue::new(
                    "invalid_value",
                    format!(
                        "« {name} » est calculée par expression : une valeur fournie est refusée."
                    ),
                );
                issue.variable = Some(name.clone());
                issue.path = Some(format!("$.values.{name}"));
                issues.push(issue);
            }
            Some(def) => match check_value(def, value) {
                Ok(normalized) => {
                    values.insert(name.clone(), normalized);
                }
                Err(message) => {
                    let mut issue = FieldIssue::new(
                        "type_mismatch",
                        format!("Valeur de « {name} » : {message}."),
                    );
                    issue.variable = Some(name.clone());
                    issue.expected = Some(def.kind.clone());
                    issue.received = Some(json_type_name(value).to_string());
                    issue.path = Some(format!("$.values.{name}"));
                    issues.push(issue);
                }
            },
            None => {
                values.insert(name.clone(), value.clone());
            }
        }
    }
    if let Some(number) = options.record_number {
        values.insert("record_number".into(), json!(number));
    }
    if let Some(count) = options.record_count {
        values.insert("record_count".into(), json!(count));
    }
    // Variables calculées, en ordre de dépendance (itérations bornées).
    let calculated: Vec<&VariableDef> = doc
        .variables
        .iter()
        .filter(|d| d.expression.is_some())
        .collect();
    let mut pending: Vec<&VariableDef> = calculated.clone();
    for _ in 0..=calculated.len() {
        if pending.is_empty() {
            break;
        }
        let mut next = Vec::new();
        let mut progressed = false;
        for def in pending {
            let expression = def.expression.as_deref().unwrap_or_default();
            let operands = expression_variables(expression).unwrap_or_default();
            let waiting = operands.iter().any(|name| {
                defs.get(name)
                    .map(|d| d.expression.is_some())
                    .unwrap_or(false)
                    && !values.contains_key(name)
            });
            if waiting {
                next.push(def);
                continue;
            }
            progressed = true;
            let lookup = |name: &str| values.get(name).and_then(Value::as_f64);
            match evaluate_expression(expression, &lookup) {
                Ok(result) => {
                    let raw = if def.kind == "integer" {
                        json!(result.round() as i64)
                    } else {
                        json!(result)
                    };
                    match check_value(def, &raw) {
                        Ok(normalized) => {
                            values.insert(def.name.clone(), normalized);
                        }
                        Err(message) => {
                            let mut issue = FieldIssue::new(
                                "expression_error",
                                format!("Variable calculée « {} » : {message}.", def.name),
                            );
                            issue.variable = Some(def.name.clone());
                            issues.push(issue);
                        }
                    }
                }
                Err(message) => {
                    let mut issue = FieldIssue::new(
                        "expression_error",
                        format!("Variable calculée « {} » : {message}.", def.name),
                    );
                    issue.variable = Some(def.name.clone());
                    issue.expected = Some(def.kind.clone());
                    issues.push(issue);
                }
            }
        }
        if !progressed {
            for def in &next {
                let mut issue = FieldIssue::new(
                    "expression_error",
                    format!(
                        "Variable calculée « {} » : dépendances circulaires entre expressions.",
                        def.name
                    ),
                );
                issue.variable = Some(def.name.clone());
                issues.push(issue);
            }
            break;
        }
        pending = next;
    }
    // Requises absentes (même non utilisées : le contrat du modèle).
    for def in &doc.variables {
        if def.required && def.expression.is_none() && !values.contains_key(&def.name) {
            let mut issue = FieldIssue::new(
                "missing",
                format!(
                    "Variable requise « {} » ({}) sans valeur ni défaut.",
                    def.name, def.kind
                ),
            );
            issue.variable = Some(def.name.clone());
            issue.expected = Some(def.kind.clone());
            issue.path = Some(format!("$.variables[{}]", def.name));
            if !issues.contains(&issue) {
                issues.push(issue);
            }
        }
    }

    let mut document = doc.clone();
    let mut resolver = Resolver {
        defs,
        values: values.clone(),
        issues,
        doc_lang: doc.metadata.lang.clone(),
        metadata_title: doc.metadata.title.clone(),
        metadata_author: doc.metadata.author.clone(),
        metadata_subject: doc.metadata.subject.clone(),
        metadata_keywords: doc.metadata.keywords.clone(),
        document_id: doc.id.clone(),
        version: doc.version,
        now: options.now.unwrap_or_else(now_utc),
        mode: options.mode,
    };
    // Métadonnées d'abord : les champs titre/auteur voient le texte résolu.
    document.metadata.title = resolver.substitute(&doc.metadata.title, None, false);
    resolver.metadata_title = document.metadata.title.clone();
    if let Some(author) = &doc.metadata.author {
        document.metadata.author = Some(resolver.substitute(author, None, false));
        resolver.metadata_author = document.metadata.author.clone();
    }
    if let Some(subject) = &doc.metadata.subject {
        document.metadata.subject = Some(resolver.substitute(subject, None, false));
        resolver.metadata_subject = document.metadata.subject.clone();
    }
    document.metadata.keywords = doc
        .metadata
        .keywords
        .iter()
        .map(|keyword| resolver.substitute(keyword, None, false))
        .collect();
    resolver.metadata_keywords = document.metadata.keywords.clone();
    for section in &mut document.sections {
        if let Some(header) = &mut section.header {
            header.text = resolver.substitute(&header.text.clone(), None, true);
        }
        if let Some(footer) = &mut section.footer {
            footer.text = resolver.substitute(&footer.text.clone(), None, true);
        }
        section.blocks = resolver.resolve_blocks(std::mem::take(&mut section.blocks));
    }
    // Valeurs effectives dans le document résolu (calculées comprises) :
    // le DOCX y puise ses DOCVARIABLE, un ré-audit reste propre.
    let calculated_names: HashSet<&str> = doc
        .variables
        .iter()
        .filter(|d| d.expression.is_some())
        .map(|d| d.name.as_str())
        .collect();
    document.values = values
        .iter()
        .filter(|(name, _)| {
            !RESERVED_VARIABLES.contains(&name.as_str())
                && !calculated_names.contains(name.as_str())
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    // Déduplication : une requise manquante signalée au contrat
    // ($.variables) et à son usage (bloc) ne compte qu'une fois,
    // sous sa forme localisée au bloc.
    let mut issues = resolver.issues;
    let used_missing: HashSet<String> = issues
        .iter()
        .filter(|i| i.reason == "missing" && i.block.is_some())
        .filter_map(|i| i.variable.clone())
        .collect();
    issues.retain(|issue| {
        !(issue.reason == "missing"
            && issue.block.is_none()
            && issue
                .variable
                .as_ref()
                .map(|name| used_missing.contains(name))
                .unwrap_or(false))
    });
    ResolvedDocument {
        document,
        issues,
        values,
    }
}

/// Erreurs de champs d'un document, sans rendu (audit).
pub fn field_issues(doc: &Document) -> Vec<FieldIssue> {
    resolve_document(doc, &ResolveOptions::default()).issues
}

/// Le document déclare-t-il variables, valeurs, champs ou conditions ?
pub fn has_fields(doc: &Document) -> bool {
    if !doc.variables.is_empty() || !doc.values.is_empty() {
        return true;
    }
    doc.iter_blocks()
        .iter()
        .any(|block| block.condition.is_some() || block.plain_text().contains("{{"))
        || doc
            .runs_in_render_order()
            .iter()
            .any(|(_, run)| run.field.is_some())
}

// ------------------------------------------------------------------ enregistrements

/// Enregistrements JSON : liste d'objets, ou `{records: [...]}`.
/// Valeurs scalaires seulement ; `null` vaut absent.
pub fn parse_records_json(value: &Value) -> Result<Vec<BTreeMap<String, Value>>, String> {
    let list = match value {
        Value::Array(list) => list.clone(),
        Value::Object(map) => match map.get("records").and_then(Value::as_array) {
            Some(list) => list.clone(),
            None => {
                return Err(
                    "enregistrements JSON : liste d'objets ou {records: [...]} attendu.".into(),
                )
            }
        },
        _ => return Err("enregistrements JSON : liste d'objets attendue.".into()),
    };
    if list.is_empty() {
        return Err("enregistrements : au moins un enregistrement requis.".into());
    }
    if list.len() > MAX_RECORDS {
        return Err(format!(
            "trop d'enregistrements : {} (maximum {MAX_RECORDS}).",
            list.len()
        ));
    }
    let mut records = Vec::new();
    for (index, item) in list.iter().enumerate() {
        let Some(map) = item.as_object() else {
            return Err(format!("enregistrement {} : objet attendu.", index + 1));
        };
        if map.len() > MAX_RECORD_FIELDS {
            return Err(format!(
                "enregistrement {} : trop de champs (maximum {MAX_RECORD_FIELDS}).",
                index + 1
            ));
        }
        let mut record = BTreeMap::new();
        for (name, field_value) in map {
            if field_value.is_null() {
                continue;
            }
            if field_value.is_array() || field_value.is_object() {
                return Err(format!(
                    "enregistrement {}, champ « {name} » : valeur scalaire attendue (texte, nombre, booléen).",
                    index + 1
                ));
            }
            if let Some(text) = field_value.as_str() {
                if text.chars().count() > MAX_VALUE_CHARS {
                    return Err(format!(
                        "enregistrement {}, champ « {name} » : texte trop long (maximum {MAX_VALUE_CHARS} caractères).",
                        index + 1
                    ));
                }
            }
            record.insert(name.clone(), field_value.clone());
        }
        records.push(record);
    }
    Ok(records)
}

/// Enregistrements CSV (RFC 4180) : ligne d'en-tête = noms de
/// variables, délimiteur détecté (`;`, `,` ou tabulation) ou imposé.
/// Renvoie les cellules brutes ; la conversion typée se fait contre
/// les déclarations (`coerce_csv_value`).
pub fn parse_records_csv(
    text: &str,
    delimiter: Option<char>,
) -> Result<Vec<BTreeMap<String, String>>, String> {
    if text.len() > MAX_CSV_BYTES {
        return Err(format!(
            "CSV trop volumineux : {} octets (maximum {MAX_CSV_BYTES}).",
            text.len()
        ));
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let delimiter = delimiter.unwrap_or_else(|| detect_delimiter(text));
    let rows = parse_csv_rows(text, delimiter)?;
    let mut rows = rows
        .into_iter()
        .filter(|row| !(row.len() == 1 && row[0].trim().is_empty()));
    let header = rows
        .next()
        .ok_or_else(|| "CSV vide : ligne d'en-tête requise.".to_string())?;
    if header.len() > MAX_RECORD_FIELDS {
        return Err(format!(
            "CSV : trop de colonnes (maximum {MAX_RECORD_FIELDS})."
        ));
    }
    let mut seen = HashSet::new();
    for name in &header {
        let name = name.trim();
        if !is_valid_variable_name(name) {
            return Err(format!(
                "CSV : nom de colonne invalide « {name} » (nom de variable attendu)."
            ));
        }
        if !seen.insert(name.to_string()) {
            return Err(format!("CSV : colonne dupliquée « {name} »."));
        }
    }
    let header: Vec<String> = header.iter().map(|n| n.trim().to_string()).collect();
    let mut records = Vec::new();
    for (index, row) in rows.enumerate() {
        if records.len() >= MAX_RECORDS {
            return Err(format!(
                "trop d'enregistrements CSV (maximum {MAX_RECORDS})."
            ));
        }
        if row.len() != header.len() {
            return Err(format!(
                "CSV ligne {} : {} cellules pour {} colonnes.",
                index + 2,
                row.len(),
                header.len()
            ));
        }
        let mut record = BTreeMap::new();
        for (name, cell) in header.iter().zip(row.iter()) {
            if cell.chars().count() > MAX_VALUE_CHARS {
                return Err(format!(
                    "CSV ligne {}, colonne « {name} » : texte trop long (maximum {MAX_VALUE_CHARS} caractères).",
                    index + 2
                ));
            }
            // Cellule vide = valeur absente (défaut ou optionnelle).
            if !cell.is_empty() {
                record.insert(name.clone(), cell.clone());
            }
        }
        records.push(record);
    }
    if records.is_empty() {
        return Err("CSV : au moins un enregistrement requis après l'en-tête.".into());
    }
    Ok(records)
}

fn detect_delimiter(text: &str) -> char {
    let first_line = text.lines().next().unwrap_or_default();
    // Compte hors guillemets, sur la ligne d'en-tête.
    let mut counts = [0usize; 3];
    let mut in_quotes = false;
    for ch in first_line.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ';' if !in_quotes => counts[0] += 1,
            ',' if !in_quotes => counts[1] += 1,
            '\t' if !in_quotes => counts[2] += 1,
            _ => {}
        }
    }
    // Le point-virgule français prime à égalité (virgules décimales).
    if counts[0] >= counts[1] && counts[0] >= counts[2] && counts[0] > 0 {
        ';'
    } else if counts[2] > counts[1] {
        '\t'
    } else {
        ','
    }
}

fn parse_csv_rows(text: &str, delimiter: char) -> Result<Vec<Vec<String>>, String> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut chars = text.chars().peekable();
    let mut in_quotes = false;
    let mut quoted_cell = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cell.push(ch);
            }
            continue;
        }
        match ch {
            '"' if cell.is_empty() && !quoted_cell => {
                in_quotes = true;
                quoted_cell = true;
            }
            c if c == delimiter => {
                row.push(std::mem::take(&mut cell));
                quoted_cell = false;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut cell));
                quoted_cell = false;
                rows.push(std::mem::take(&mut row));
            }
            '\n' => {
                row.push(std::mem::take(&mut cell));
                quoted_cell = false;
                rows.push(std::mem::take(&mut row));
            }
            other => cell.push(other),
        }
    }
    if in_quotes {
        return Err("CSV : guillemet non fermé.".into());
    }
    if !cell.is_empty() || !row.is_empty() || quoted_cell {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}

/// Déclarations du document, par nom.
pub fn variable_defs(doc: &Document) -> HashMap<String, &VariableDef> {
    doc.variables.iter().map(|d| (d.name.clone(), d)).collect()
}

/// Types admis (réexport pour la validation et les adaptateurs).
pub fn variable_types() -> &'static [&'static str] {
    &VARIABLE_TYPES
}

pub fn field_kinds() -> &'static [&'static str] {
    &FIELD_KINDS
}

/// Champ de run tel que déclaré, pour les backends (instruction Word).
pub fn field_instruction(field: &Field, doc: &Document) -> Option<String> {
    let locale = resolve_locale(field.locale.as_deref(), &doc.metadata.lang);
    let word_date_format = |format: &str| -> &'static str {
        match (format, locale.as_str()) {
            ("iso", _) => "yyyy-MM-dd",
            ("short", "en-US") => "M/d/yyyy",
            ("short", "de-DE") => "dd.MM.yyyy",
            ("short", _) => "dd/MM/yyyy",
            ("long", "en-US") | ("long", "en-GB") => "dddd, MMMM d, yyyy",
            ("long", _) => "dddd d MMMM yyyy",
            ("medium", "en-US") => "MMM d, yyyy",
            ("medium", _) => "d MMM yyyy",
            _ => "d MMM yyyy",
        }
    };
    let quoted = |name: &str| -> String {
        if name.chars().any(|c| c.is_whitespace()) {
            format!("\"{}\"", name.replace('"', ""))
        } else {
            name.to_string()
        }
    };
    Some(match field.kind.as_str() {
        "page" => "PAGE".into(),
        "pages" => "NUMPAGES".into(),
        "date" => format!(
            "DATE \\@ \"{}\"",
            word_date_format(field.format.as_deref().unwrap_or("medium"))
        ),
        "time" => format!(
            "TIME \\@ \"{}\"",
            match field.format.as_deref() {
                Some("medium") | Some("iso") => "HH:mm:ss",
                _ if locale == "en-US" => "h:mm AM/PM",
                _ => "HH:mm",
            }
        ),
        "datetime" => format!(
            "DATE \\@ \"{} HH:mm\"",
            word_date_format(field.format.as_deref().unwrap_or("medium"))
        ),
        "title" => "TITLE".into(),
        "author" => "AUTHOR".into(),
        "subject" => "SUBJECT".into(),
        "keywords" => "KEYWORDS".into(),
        "variable" => format!(
            "DOCVARIABLE {}",
            quoted(field.name.as_deref().unwrap_or_default())
        ),
        "merge_field" => {
            format!(
                "MERGEFIELD {} \\* MERGEFORMAT",
                quoted(field.name.as_deref().unwrap_or_default())
            )
        }
        "if" => {
            let condition = field.condition.as_ref()?;
            let operator = match condition.operator() {
                "eq" => "=",
                "ne" => "<>",
                "gt" => ">",
                "gte" => ">=",
                "lt" => "<",
                "lte" => "<=",
                // contains/truthy/falsy/empty : pas d'équivalent IF
                // direct, le résultat pré-rempli fait foi (documenté).
                _ => return None,
            };
            let operand = field.operand.clone().unwrap_or_default();
            let expected = condition
                .value
                .as_ref()
                .map(|v| match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            let escape = |s: &str| s.replace('"', "'");
            format!(
                "IF \"{}\" {operator} \"{}\" \"{}\" \"{}\"",
                escape(&operand),
                escape(&expected),
                escape(field.then_text.as_deref().unwrap_or_default()),
                escape(field.else_text.as_deref().unwrap_or_default())
            )
        }
        _ => return None,
    })
}

/// Texte d'affichage d'un champ résolu (résultat pré-rempli DOCX,
/// rendu PDF hors page/pages qui dépendent de la pagination).
pub fn field_display_text(field: &Field, doc: &Document) -> String {
    let locale = resolve_locale(field.locale.as_deref(), &doc.metadata.lang);
    match field.kind.as_str() {
        "date" | "time" | "datetime" => match field.value.as_deref().and_then(parse_datetime) {
            Some(dt) => match field.kind.as_str() {
                "date" => format_date(&dt, field.format.as_deref().unwrap_or("medium"), &locale),
                "time" => format_time(&dt, field.format.as_deref().unwrap_or("short"), &locale),
                _ => format_datetime(&dt, field.format.as_deref().unwrap_or("medium"), &locale),
            },
            None => "?".into(),
        },
        _ => field.value.clone().unwrap_or_else(|| "?".into()),
    }
}
