//! Validation du modèle avec erreurs localisées par chemin JSON (spec §5.1).
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

use crate::fields::{
    check_value, expression_variables, formats_for_type, is_valid_variable_name,
    placeholder_syntax_errors, MAX_VALUE_CHARS, MAX_VARIABLES, RESERVED_VARIABLES,
};
use crate::model::{
    is_valid_width, VariableDef, BORDER_STYLES, CONDITION_OPERATORS, CROSS_REF_KINDS, CURRENCIES,
    FIELD_KINDS, FIELD_LOCALES, LEGACY_SCHEMA_ID, NUMBERING_FORMATS, SCHEMA_ID, TABLE_STYLES,
    THEME_NAMES, VARIABLE_TYPES, VERTICAL_ALIGNS,
};

pub const BLOCK_TYPES: [&str; 12] = [
    "heading",
    "paragraph",
    "list",
    "table",
    "image",
    "callout",
    "columns",
    "toc",
    "caption_list",
    "endnotes",
    "page_break",
    "column_break",
];

/// Budgets d'entrée (spec §11) : dépassement = erreur propre, jamais de plantage.
pub const MAX_BLOCKS: usize = 5_000;
pub const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
pub struct ValidationError {
    pub path: String,
    pub message: String,
}

struct V {
    errors: Vec<ValidationError>,
    ids: HashSet<String>,
    blocks: usize,
    /// Listes déjà vues dans l'ordre du document (M4.6) : reprise de
    /// numérotation vérifiée contre la cible réelle.
    lists: Vec<ListSeen>,
    /// Déclarations de variables (M4.8), pour valider champs et valeurs.
    variables: Vec<VariableDef>,
}

struct ListSeen {
    id: String,
    ordered: bool,
    /// Formats résolus par niveau + multi-niveaux.
    signature: (Vec<String>, bool),
}

impl V {
    fn err(&mut self, path: &str, message: impl Into<String>) {
        self.errors.push(ValidationError {
            path: path.into(),
            message: message.into(),
        });
    }
}

fn is_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub fn validate_value(doc: &Value) -> Vec<ValidationError> {
    let mut v = V {
        errors: Vec::new(),
        ids: HashSet::new(),
        blocks: 0,
        lists: Vec::new(),
        variables: Vec::new(),
    };
    let Some(obj) = doc.as_object() else {
        v.err("$", "Le document doit être un objet JSON.");
        return v.errors;
    };
    match obj.get("schema").and_then(Value::as_str) {
        Some(s) if s == SCHEMA_ID || s == LEGACY_SCHEMA_ID => {}
        other => v.err(
            "$.schema",
            format!(
                "Schéma attendu « {SCHEMA_ID} » (ancien « {LEGACY_SCHEMA_ID} » accepté), reçu « {} ».",
                other.unwrap_or("<absent>")
            ),
        ),
    }
    match obj.get("id").and_then(Value::as_str) {
        Some(id) if is_id(id) => {}
        _ => v.err(
            "$.id",
            "Identifiant de document manquant ou invalide (lettres, chiffres, - _ .).",
        ),
    }
    let meta = obj.get("metadata");
    if meta
        .and_then(|m| m.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .is_empty()
    {
        v.err("$.metadata.title", "Titre manquant.");
    }
    if let Some(page) = obj.get("page") {
        if let Some(size) = page.get("size").and_then(Value::as_str) {
            if !matches!(size, "A4" | "A5" | "Letter") {
                v.err(
                    "$.page.size",
                    format!("Format inconnu « {size} » (A4, A5, Letter)."),
                );
            }
        }
        if let Some(margins) = page.get("margins_mm") {
            for side in ["top", "right", "bottom", "left"] {
                match margins.get(side).and_then(Value::as_f64) {
                    Some(x) if (5.0..=60.0).contains(&x) => {}
                    _ => v.err(
                        &format!("$.page.margins_mm.{side}"),
                        "Marge en mm attendue entre 5 et 60.",
                    ),
                }
            }
        }
    }
    match obj.get("theme") {
        None => {}
        Some(Value::String(name)) => {
            if !THEME_NAMES.contains(&name.as_str()) {
                v.err(
                    "$.theme",
                    format!(
                        "Thème inconnu « {name} » (connus : {}).",
                        THEME_NAMES.join(", ")
                    ),
                );
            }
        }
        Some(Value::Object(tok)) => {
            if let Some(name) = tok.get("name").and_then(Value::as_str) {
                if !THEME_NAMES.contains(&name) {
                    v.err("$.theme.name", format!("Thème de base inconnu « {name} »."));
                }
            }
            for key in ["text", "muted", "accent", "surface"] {
                if let Some(c) = tok.get(key).and_then(Value::as_str) {
                    if !is_hex_color(c) {
                        v.err(
                            &format!("$.theme.{key}"),
                            "Couleur hexadécimale « #rrggbb » attendue.",
                        );
                    }
                }
            }
        }
        Some(_) => v.err("$.theme", "Nom de thème ou objet de jetons attendu."),
    }
    validate_variables(&mut v, obj);
    validate_values(&mut v, obj);
    scan_placeholders(&mut v, doc, "$");
    let Some(sections) = obj.get("sections").and_then(Value::as_array) else {
        v.err("$.sections", "Au moins une section est requise.");
        return v.errors;
    };
    if sections.is_empty() {
        v.err("$.sections", "Au moins une section est requise.");
    }
    for (si, section) in sections.iter().enumerate() {
        let base = format!("$.sections[{si}]");
        match section.get("id").and_then(Value::as_str) {
            Some(id) if is_id(id) => {
                if !v.ids.insert(id.to_string()) {
                    v.err(
                        &format!("{base}.id"),
                        format!("Identifiant dupliqué « {id} »."),
                    );
                }
            }
            _ => v.err(
                &format!("{base}.id"),
                "Identifiant de section manquant ou invalide.",
            ),
        }
        if let Some(cols) = section.get("columns") {
            match cols.as_u64() {
                Some(1..=3) => {}
                _ => v.err(&format!("{base}.columns"), "Colonnes de section : 1 à 3."),
            }
        }
        for key in ["header", "footer"] {
            if let Some(align) = section
                .get(key)
                .and_then(|hf| hf.get("align"))
                .filter(|x| !x.is_null())
            {
                match align.as_str() {
                    Some("left" | "center" | "right") => {}
                    _ => v.err(
                        &format!("{base}.{key}.align"),
                        "Alignement d'en-tête/pied : left, center ou right.",
                    ),
                }
            }
        }
        match section.get("blocks").and_then(Value::as_array) {
            Some(blocks) => {
                for (bi, block) in blocks.iter().enumerate() {
                    validate_block(&mut v, block, &format!("{base}.blocks[{bi}]"), 0);
                }
            }
            None => v.err(&format!("{base}.blocks"), "Liste de blocs attendue."),
        }
    }
    if v.blocks > MAX_BLOCKS {
        v.err(
            "$",
            format!(
                "Budget dépassé : {} blocs (maximum {MAX_BLOCKS}).",
                v.blocks
            ),
        );
    }
    v.errors
}

fn is_hex_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit())
}

/// Déclarations de variables (M4.8) : noms uniques, types, formats,
/// locales, monnaie explicite, contraintes, expressions.
fn validate_variables(v: &mut V, obj: &serde_json::Map<String, Value>) {
    let Some(variables) = obj.get("variables").filter(|x| !x.is_null()) else {
        return;
    };
    let Some(list) = variables.as_array() else {
        v.err(
            "$.variables",
            "Liste de déclarations de variables attendue.",
        );
        return;
    };
    if list.len() > MAX_VARIABLES {
        v.err(
            "$.variables",
            format!("Trop de variables (maximum {MAX_VARIABLES})."),
        );
    }
    let mut names: HashSet<String> = HashSet::new();
    for (i, item) in list.iter().enumerate() {
        let base = format!("$.variables[{i}]");
        let def: VariableDef = match serde_json::from_value(item.clone()) {
            Ok(def) => def,
            Err(e) => {
                v.err(&base, format!("Déclaration de variable illisible : {e}."));
                continue;
            }
        };
        if !is_valid_variable_name(&def.name) {
            v.err(
                &format!("{base}.name"),
                "Nom de variable invalide (64 caractères maximum, sans {{ }} | = , ;).",
            );
        }
        if RESERVED_VARIABLES.contains(&def.name.as_str()) {
            v.err(
                &format!("{base}.name"),
                format!(
                    "« {} » est réservé au publipostage (record_number, record_count).",
                    def.name
                ),
            );
        }
        if !names.insert(def.name.clone()) {
            v.err(
                &format!("{base}.name"),
                format!("Variable dupliquée « {} ».", def.name),
            );
        }
        if !VARIABLE_TYPES.contains(&def.kind.as_str()) {
            v.err(
                &format!("{base}.type"),
                format!("Type attendu : {}.", VARIABLE_TYPES.join(", ")),
            );
            v.variables.push(def);
            continue;
        }
        if let Some(format) = &def.format {
            if !formats_for_type(&def.kind).contains(&format.as_str()) {
                v.err(
                    &format!("{base}.format"),
                    format!(
                        "Format « {format} » incompatible avec {} (admis : {}).",
                        def.kind,
                        formats_for_type(&def.kind).join(", ")
                    ),
                );
            }
        }
        if let Some(locale) = &def.locale {
            if !FIELD_LOCALES.contains(&locale.as_str()) {
                v.err(
                    &format!("{base}.locale"),
                    format!("Locale attendue : {}.", FIELD_LOCALES.join(", ")),
                );
            }
        }
        match (&def.currency, def.kind.as_str()) {
            (Some(code), "currency") => {
                if !CURRENCIES.contains(&code.as_str()) {
                    v.err(
                        &format!("{base}.currency"),
                        format!("Monnaie attendue : {}.", CURRENCIES.join(", ")),
                    );
                }
            }
            (None, "currency") => v.err(
                &format!("{base}.currency"),
                "Monnaie explicite requise pour le type currency (XOF, EUR…).",
            ),
            (Some(_), _) => v.err(
                &format!("{base}.currency"),
                "« currency » ne concerne que le type currency.",
            ),
            _ => {}
        }
        if let Some(decimals) = def.decimals {
            if decimals > 6 {
                v.err(&format!("{base}.decimals"), "Décimales : 0 à 6.");
            }
            if !matches!(def.kind.as_str(), "number" | "integer" | "currency") {
                v.err(
                    &format!("{base}.decimals"),
                    "« decimals » ne concerne que les types numériques.",
                );
            }
        }
        if let (Some(min), Some(max)) = (def.min, def.max) {
            if min > max {
                v.err(&format!("{base}.min"), "Minimum supérieur au maximum.");
            }
        }
        if (def.min.is_some() || def.max.is_some())
            && !matches!(def.kind.as_str(), "number" | "integer" | "currency")
        {
            v.err(
                &format!("{base}.min"),
                "Bornes min/max réservées aux types numériques.",
            );
        }
        if let (Some(min), Some(max)) = (def.min_length, def.max_length) {
            if min > max {
                v.err(
                    &format!("{base}.min_length"),
                    "Longueur minimale supérieure à la maximale.",
                );
            }
        }
        if !def.choices.is_empty() && def.kind != "text" {
            v.err(
                &format!("{base}.choices"),
                "« choices » ne concerne que le type text.",
            );
        }
        if (def.true_label.is_some() || def.false_label.is_some()) && def.kind != "boolean" {
            v.err(
                &format!("{base}.true_label"),
                "Étiquettes vrai/faux réservées au type boolean.",
            );
        }
        if let Some(expression) = &def.expression {
            if !matches!(def.kind.as_str(), "number" | "integer" | "currency") {
                v.err(
                    &format!("{base}.expression"),
                    "Expression calculée réservée aux types numériques.",
                );
            }
            if def.default.is_some() {
                v.err(
                    &format!("{base}.default"),
                    "Variable calculée : pas de défaut (l'expression fait foi).",
                );
            }
            match expression_variables(expression) {
                Ok(referenced) => {
                    for name in referenced {
                        if name == def.name {
                            v.err(
                                &format!("{base}.expression"),
                                "Expression auto-référente interdite.",
                            );
                        }
                    }
                }
                Err(e) => v.err(&format!("{base}.expression"), e),
            }
        }
        if let Some(default) = &def.default {
            if let Err(message) = check_value(&def, default) {
                v.err(
                    &format!("{base}.default"),
                    format!("Défaut invalide : {message}."),
                );
            }
        }
        v.variables.push(def);
    }
    // Références d'expressions : opérandes déclarés et numériques.
    let declared: Vec<(String, String, bool)> = v
        .variables
        .iter()
        .map(|d| (d.name.clone(), d.kind.clone(), d.expression.is_some()))
        .collect();
    for (i, def) in v.variables.clone().iter().enumerate() {
        let Some(expression) = &def.expression else {
            continue;
        };
        if let Ok(referenced) = expression_variables(expression) {
            for name in referenced {
                match declared.iter().find(|(n, _, _)| *n == name) {
                    None => v.err(
                        &format!("$.variables[{i}].expression"),
                        format!(
                            "Opérande « {name} » non déclaré : déclarez la variable (type numérique)."
                        ),
                    ),
                    Some((_, kind, _))
                        if !matches!(kind.as_str(), "number" | "integer" | "currency") =>
                    {
                        v.err(
                            &format!("$.variables[{i}].expression"),
                            format!("Opérande « {name} » de type {kind} : numérique attendu."),
                        )
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Valeurs courantes (M4.8) : scalaires, typées selon les déclarations.
fn validate_values(v: &mut V, obj: &serde_json::Map<String, Value>) {
    let Some(values) = obj.get("values").filter(|x| !x.is_null()) else {
        return;
    };
    let Some(map) = values.as_object() else {
        v.err("$.values", "Objet de valeurs attendu.");
        return;
    };
    for (name, value) in map {
        let path = format!("$.values.{name}");
        if !is_valid_variable_name(name) {
            v.err(&path, "Nom de variable invalide.");
            continue;
        }
        if value.is_null() {
            continue;
        }
        if value.is_array() || value.is_object() {
            v.err(&path, "Valeur scalaire attendue (texte, nombre, booléen).");
            continue;
        }
        if let Some(text) = value.as_str() {
            if text.chars().count() > MAX_VALUE_CHARS {
                v.err(
                    &path,
                    format!("Texte trop long (maximum {MAX_VALUE_CHARS} caractères)."),
                );
            }
        }
        if let Some(def) = v.variables.iter().find(|d| &d.name == name) {
            if def.expression.is_some() {
                v.err(
                    &path,
                    format!("« {name} » est calculée par expression : valeur refusée."),
                );
            } else if let Err(message) = check_value(def, value) {
                v.err(&path, format!("Valeur invalide : {message}."));
            }
        }
    }
}

/// Syntaxe des placeholders dans tous les textes porteurs ; les champs
/// littéraux (identifiants, liens, déclarations…) sont exclus.
fn scan_placeholders(v: &mut V, value: &Value, path: &str) {
    const EXCLUDED: [&str; 30] = [
        "id",
        "type",
        "src",
        "link",
        "width",
        "style",
        "numbering",
        "levels",
        "background",
        "color",
        "highlight",
        "align",
        "vertical_align",
        "continue_from",
        "target",
        "kind",
        "caption_label",
        "caption_position",
        "name",
        "format",
        "locale",
        "currency",
        "expression",
        "operator",
        "variable",
        "value",
        "operand",
        "default",
        "description",
        "font",
    ];
    match value {
        Value::String(text) => {
            if text.contains("{{") {
                for error in placeholder_syntax_errors(text) {
                    v.err(path, error);
                }
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                scan_placeholders(v, item, &format!("{path}[{i}]"));
            }
        }
        Value::Object(map) => {
            for (key, child) in map {
                if EXCLUDED.contains(&key.as_str())
                    || key == "variables"
                    || key == "values"
                    || key == "choices"
                    || key == "true_label"
                    || key == "false_label"
                {
                    continue;
                }
                scan_placeholders(v, child, &format!("{path}.{key}"));
            }
        }
        _ => {}
    }
}

/// Condition de bloc ou de champ `if` (M4.8).
fn validate_condition(v: &mut V, condition: &Value, base: &str) {
    match condition.get("variable").and_then(Value::as_str) {
        Some(name) if is_valid_variable_name(name) => {}
        _ => v.err(
            &format!("{base}.variable"),
            "Variable de la condition attendue.",
        ),
    }
    let operator = condition
        .get("operator")
        .and_then(Value::as_str)
        .unwrap_or("truthy");
    if !CONDITION_OPERATORS.contains(&operator) {
        v.err(
            &format!("{base}.operator"),
            format!("Opérateur attendu : {}.", CONDITION_OPERATORS.join(", ")),
        );
    }
    let needs_value = matches!(
        operator,
        "eq" | "ne" | "gt" | "gte" | "lt" | "lte" | "contains"
    );
    if needs_value
        && condition
            .get("value")
            .map(|x| x.is_null() || x.is_array() || x.is_object())
            .unwrap_or(true)
    {
        v.err(
            &format!("{base}.value"),
            format!("Valeur de comparaison scalaire requise pour « {operator} »."),
        );
    }
}

/// Champ de run (M4.8).
fn validate_field(v: &mut V, run: &Value, rbase: &str) {
    let Some(field) = run.get("field").filter(|x| !x.is_null()) else {
        return;
    };
    let base = format!("{rbase}.field");
    let kind = field
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !FIELD_KINDS.contains(&kind) {
        v.err(
            &format!("{base}.kind"),
            format!("Kind de champ attendu : {}.", FIELD_KINDS.join(", ")),
        );
        return;
    }
    if run
        .get("text")
        .and_then(Value::as_str)
        .map(|t| !t.is_empty())
        .unwrap_or(false)
    {
        v.err(
            &format!("{rbase}.text"),
            "Le texte d'un champ est généré : « text » doit être vide.",
        );
    }
    if run.get("link").filter(|x| !x.is_null()).is_some() {
        v.err(&base, "Champ et lien sont exclusifs sur un même run.");
    }
    if run.get("cross_ref").filter(|x| !x.is_null()).is_some() {
        v.err(
            &base,
            "Champ et renvoi croisé sont exclusifs sur un même run.",
        );
    }
    let name = field.get("name").and_then(Value::as_str);
    match kind {
        "variable" | "merge_field" => match name {
            Some(name) if is_valid_variable_name(name) => {}
            _ => v.err(&format!("{base}.name"), "Nom de variable du champ attendu."),
        },
        _ => {
            if name.is_some() {
                v.err(
                    &format!("{base}.name"),
                    format!("« name » ne concerne que variable/merge_field, pas {kind}."),
                );
            }
        }
    }
    if let Some(locale) = field.get("locale").filter(|x| !x.is_null()) {
        match locale.as_str() {
            Some(locale) if FIELD_LOCALES.contains(&locale) => {}
            _ => v.err(
                &format!("{base}.locale"),
                format!("Locale attendue : {}.", FIELD_LOCALES.join(", ")),
            ),
        }
    }
    if let Some(decimals) = field.get("decimals").filter(|x| !x.is_null()) {
        match decimals.as_u64() {
            Some(0..=6) => {}
            _ => v.err(&format!("{base}.decimals"), "Décimales : 0 à 6."),
        }
    }
    if let Some(format) = field.get("format").and_then(Value::as_str) {
        // Type de référence du format selon le kind (variable déclarée
        // si connue, sinon format libre vérifié à la résolution).
        let reference_type = match kind {
            "date" => Some("date"),
            "time" => Some("time"),
            "datetime" => Some("datetime"),
            "variable" | "merge_field" => name.and_then(|name| {
                v.variables
                    .iter()
                    .find(|d| d.name == name)
                    .map(|d| d.kind.as_str())
            }),
            _ => None,
        };
        if let Some(reference_type) = reference_type {
            if !formats_for_type(reference_type).contains(&format) {
                v.err(
                    &format!("{base}.format"),
                    format!(
                        "Format « {format} » incompatible avec {reference_type} (admis : {}).",
                        formats_for_type(reference_type).join(", ")
                    ),
                );
            }
        } else if matches!(
            kind,
            "page" | "pages" | "title" | "author" | "subject" | "keywords" | "if"
        ) {
            v.err(
                &format!("{base}.format"),
                format!("« format » ne concerne pas le champ {kind}."),
            );
        }
    }
    if kind == "if" {
        match field.get("condition").filter(|x| !x.is_null()) {
            Some(condition) => validate_condition(v, condition, &format!("{base}.condition")),
            None => v.err(
                &format!("{base}.condition"),
                "Condition requise pour un champ if.",
            ),
        }
        if field.get("then").and_then(Value::as_str).is_none() {
            v.err(
                &format!("{base}.then"),
                "Texte « then » requis pour un champ if.",
            );
        }
    } else if field.get("condition").filter(|x| !x.is_null()).is_some() {
        v.err(
            &format!("{base}.condition"),
            "« condition » ne concerne que le champ if.",
        );
    }
    if let Some(value) = field.get("value").filter(|x| !x.is_null()) {
        if !value.is_string() {
            v.err(
                &format!("{base}.value"),
                "Instantané de champ : chaîne attendue.",
            );
        } else if matches!(kind, "date" | "time" | "datetime")
            && crate::fields::parse_datetime(value.as_str().unwrap_or_default()).is_none()
        {
            v.err(
                &format!("{base}.value"),
                "Instantané date/heure ISO attendu.",
            );
        }
    }
}

fn validate_runs(v: &mut V, runs: &Value, base: &str) {
    validate_runs_ctx(v, runs, base, false);
}

/// Runs du corps ou d'une note (M4.7). Dans une note : pas de lien,
/// pas de renvoi, pas de note imbriquée (le DOCX l'exige : les
/// relations de footnotes.xml ne portent pas les liens du corps).
fn validate_runs_ctx(v: &mut V, runs: &Value, base: &str, in_note: bool) {
    let Some(runs) = runs.as_array() else {
        v.err(base, "Liste de runs attendue.");
        return;
    };
    if runs.is_empty() {
        v.err(base, "Au moins un run de texte est requis.");
    }
    for (ri, run) in runs.iter().enumerate() {
        let rbase = format!("{base}[{ri}]");
        if run.get("text").and_then(Value::as_str).is_none() {
            v.err(&format!("{rbase}.text"), "Texte du run manquant.");
        }
        if let Some(link) = run.get("link").and_then(Value::as_str) {
            if !(link.starts_with("https://")
                || link.starts_with("http://")
                || link.starts_with("mailto:")
                || link.starts_with('#'))
            {
                v.err(
                    &format!("{rbase}.link"),
                    "Lien attendu : https://, http://, mailto: ou #bloc.",
                );
            }
        }
        // Formatage direct par run (M4.5).
        for key in [
            "bold",
            "italic",
            "code",
            "sup",
            "sub",
            "underline",
            "strikethrough",
            "small_caps",
        ] {
            if let Some(value) = run.get(key).filter(|x| !x.is_null()) {
                if !value.is_boolean() {
                    v.err(
                        &format!("{rbase}.{key}"),
                        "Booléen attendu (true ou false).",
                    );
                }
            }
        }
        if run.get("sup").and_then(Value::as_bool) == Some(true)
            && run.get("sub").and_then(Value::as_bool) == Some(true)
        {
            v.err(
                &format!("{rbase}.sub"),
                "Exposant (sup) et indice (sub) sont exclusifs.",
            );
        }
        for key in ["color", "highlight"] {
            if let Some(value) = run.get(key).filter(|x| !x.is_null()) {
                match value.as_str() {
                    Some(c) if is_hex_color(c) => {}
                    _ => v.err(
                        &format!("{rbase}.{key}"),
                        "Couleur hexadécimale « #rrggbb » attendue.",
                    ),
                }
            }
        }
        if let Some(value) = run.get("size_pt").filter(|x| !x.is_null()) {
            match value.as_f64() {
                Some(n) if (4.0..=96.0).contains(&n) => {}
                _ => v.err(
                    &format!("{rbase}.size_pt"),
                    "Taille de police en points entre 4 et 96 attendue.",
                ),
            }
        }
        if let Some(value) = run.get("font").filter(|x| !x.is_null()) {
            match value.as_str() {
                Some(f)
                    if !f.trim().is_empty()
                        && f.chars().count() <= 100
                        && !f.chars().any(char::is_control) => {}
                _ => v.err(
                    &format!("{rbase}.font"),
                    "Nom de famille de police non vide (100 caractères maximum) attendu.",
                ),
            }
        }
        // Références (M4.7) : notes et renvoi croisé.
        for key in ["footnote", "endnote"] {
            if let Some(note) = run.get(key).filter(|x| !x.is_null()) {
                if in_note {
                    v.err(
                        &format!("{rbase}.{key}"),
                        "Note imbriquée dans une note interdite.",
                    );
                    continue;
                }
                validate_note(v, note, &format!("{rbase}.{key}"));
            }
        }
        if let Some(cross_ref) = run.get("cross_ref").filter(|x| !x.is_null()) {
            if in_note {
                v.err(
                    &format!("{rbase}.cross_ref"),
                    "Renvoi croisé dans une note interdit.",
                );
            } else {
                match cross_ref.get("target").and_then(Value::as_str) {
                    Some(target) if is_id(target) => {}
                    _ => v.err(
                        &format!("{rbase}.cross_ref.target"),
                        "Cible du renvoi : identifiant de bloc attendu.",
                    ),
                }
                if let Some(kind) = cross_ref.get("kind").filter(|x| !x.is_null()) {
                    match kind.as_str() {
                        Some(kind) if CROSS_REF_KINDS.contains(&kind) => {}
                        _ => v.err(
                            &format!("{rbase}.cross_ref.kind"),
                            format!("Kind de renvoi attendu : {}.", CROSS_REF_KINDS.join(", ")),
                        ),
                    }
                }
                if run.get("link").filter(|x| !x.is_null()).is_some() {
                    v.err(
                        &format!("{rbase}.cross_ref"),
                        "Renvoi croisé et lien sont exclusifs sur un même run.",
                    );
                }
                if run
                    .get("text")
                    .and_then(Value::as_str)
                    .map(|t| !t.is_empty())
                    .unwrap_or(false)
                {
                    v.err(
                        &format!("{rbase}.text"),
                        "Le texte d'un renvoi croisé est généré : « text » doit être vide.",
                    );
                }
            }
        }
        validate_field(v, run, &rbase);
        if in_note && run.get("link").filter(|x| !x.is_null()).is_some() {
            v.err(
                &format!("{rbase}.link"),
                "Lien dans une note interdit (relations DOCX des notes).",
            );
        }
    }
}

/// Note de bas de page / de fin (M4.7) : texte ou runs non vides.
fn validate_note(v: &mut V, note: &Value, base: &str) {
    let has_text = note
        .get("text")
        .and_then(Value::as_str)
        .map(|t| !t.trim().is_empty())
        .unwrap_or(false);
    let has_runs = note
        .get("runs")
        .and_then(Value::as_array)
        .map(|r| {
            r.iter().any(|run| {
                run.get("text")
                    .and_then(Value::as_str)
                    .map(|t| !t.trim().is_empty())
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);
    if !has_text && !has_runs {
        v.err(base, "Note vide : « text » ou « runs » non vide attendu.");
    }
    if let Some(runs) = note.get("runs") {
        validate_runs_ctx(v, runs, &format!("{base}.runs"), true);
    }
}

/// Champs de légende image/tableau (M4.7).
fn validate_caption_fields(v: &mut V, block: &Value, base: &str) {
    if let Some(caption) = block.get("caption").filter(|x| !x.is_null()) {
        if !caption.is_string() {
            v.err(&format!("{base}.caption"), "Légende : chaîne attendue.");
        }
    }
    if let Some(label) = block.get("caption_label").filter(|x| !x.is_null()) {
        match label.as_str() {
            Some(label)
                if !label.trim().is_empty()
                    && label.chars().count() <= 40
                    && !label.chars().any(char::is_control) => {}
            _ => v.err(
                &format!("{base}.caption_label"),
                "Étiquette de légende non vide (40 caractères maximum) attendue.",
            ),
        }
        if block.get("caption_numbered").and_then(Value::as_bool) == Some(false) {
            v.err(
                &format!("{base}.caption_numbered"),
                "« caption_label » implique une légende numérotée : retirer caption_numbered: false.",
            );
        }
    }
    if let Some(position) = block.get("caption_position").filter(|x| !x.is_null()) {
        match position.as_str() {
            Some("above" | "below") => {}
            _ => v.err(
                &format!("{base}.caption_position"),
                "Position de légende : above ou below.",
            ),
        }
    }
}

/// Champ numérique optionnel borné ; `null` vaut absent (patch de retrait).
fn validate_number(
    v: &mut V,
    block: &Value,
    base: &str,
    key: &str,
    min: f64,
    max: f64,
    unit: &str,
) {
    if let Some(value) = block.get(key).filter(|x| !x.is_null()) {
        match value.as_f64() {
            Some(n) if n.is_finite() && (min..=max).contains(&n) => {}
            _ => v.err(
                &format!("{base}.{key}"),
                format!("Valeur {unit} entre {min} et {max} attendue."),
            ),
        }
    }
}

/// Typographie fine du paragraphe (M4.5) : alignement, interligne,
/// espaces, retraits, taquets de tabulation.
fn validate_paragraph_format(v: &mut V, block: &Value, base: &str) {
    if let Some(align) = block.get("align").filter(|x| !x.is_null()) {
        match align.as_str() {
            Some("left" | "center" | "right" | "justify") => {}
            _ => v.err(
                &format!("{base}.align"),
                "Alignement : left, center, right ou justify.",
            ),
        }
    }
    validate_number(v, block, base, "line_spacing", 0.5, 4.0, "multiple");
    validate_number(v, block, base, "space_before_pt", 0.0, 200.0, "en points");
    validate_number(v, block, base, "space_after_pt", 0.0, 200.0, "en points");
    validate_number(v, block, base, "indent_left_mm", -30.0, 120.0, "en mm");
    validate_number(v, block, base, "indent_right_mm", -30.0, 120.0, "en mm");
    validate_number(v, block, base, "first_line_indent_mm", 0.0, 60.0, "en mm");
    validate_number(v, block, base, "hanging_indent_mm", 0.0, 60.0, "en mm");
    let first = block
        .get("first_line_indent_mm")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let hanging = block
        .get("hanging_indent_mm")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    if first > 0.0 && hanging > 0.0 {
        v.err(
            &format!("{base}.hanging_indent_mm"),
            "Retrait de première ligne et retrait suspendu sont exclusifs.",
        );
    }
    if let Some(stops) = block.get("tab_stops").filter(|x| !x.is_null()) {
        let Some(stops) = stops.as_array() else {
            v.err(
                &format!("{base}.tab_stops"),
                "Liste de taquets de tabulation attendue.",
            );
            return;
        };
        if stops.len() > 16 {
            v.err(
                &format!("{base}.tab_stops"),
                "16 taquets de tabulation maximum.",
            );
        }
        let mut previous = 0.0_f64;
        for (ti, stop) in stops.iter().enumerate() {
            let tbase = format!("{base}.tab_stops[{ti}]");
            match stop.get("position_mm").and_then(Value::as_f64) {
                Some(pos) if pos.is_finite() && pos > 0.0 && pos <= 250.0 => {
                    if pos <= previous {
                        v.err(
                            &format!("{tbase}.position_mm"),
                            "Taquets triés par position strictement croissante attendus.",
                        );
                    }
                    previous = pos;
                }
                _ => v.err(
                    &format!("{tbase}.position_mm"),
                    "Position du taquet en mm entre 0 (exclu) et 250 attendue.",
                ),
            }
            if let Some(align) = stop.get("align").filter(|x| !x.is_null()) {
                match align.as_str() {
                    Some("left" | "center" | "right" | "decimal") => {}
                    _ => v.err(
                        &format!("{tbase}.align"),
                        "Alignement du taquet : left, center, right ou decimal.",
                    ),
                }
            }
            if let Some(leader) = stop.get("leader").filter(|x| !x.is_null()) {
                match leader.as_str() {
                    Some("none" | "dot" | "hyphen" | "underscore") => {}
                    _ => v.err(
                        &format!("{tbase}.leader"),
                        "Points de conduite : none, dot, hyphen ou underscore.",
                    ),
                }
            }
        }
    }
}

fn validate_block(v: &mut V, block: &Value, base: &str, depth: usize) {
    v.blocks += 1;
    if depth > 4 {
        v.err(base, "Imbrication de blocs trop profonde (maximum 4).");
        return;
    }
    match block.get("id").and_then(Value::as_str) {
        Some(id) if is_id(id) => {
            if !v.ids.insert(id.to_string()) {
                v.err(
                    &format!("{base}.id"),
                    format!("Identifiant dupliqué « {id} »."),
                );
            }
        }
        _ => v.err(
            &format!("{base}.id"),
            "Identifiant de bloc stable manquant ou invalide.",
        ),
    }
    let Some(btype) = block.get("type").and_then(Value::as_str) else {
        v.err(&format!("{base}.type"), "Type de bloc manquant.");
        return;
    };
    if !BLOCK_TYPES.contains(&btype) {
        v.err(
            &format!("{base}.type"),
            format!("Type de bloc inconnu « {btype} »."),
        );
        return;
    }
    for key in [
        "keep_with_next",
        "allow_breaks",
        "widow_orphan_control",
        "keep_together",
        "row_breakable",
        "repeat_header",
        "ordered",
        "checklist",
        "continue",
        "multilevel",
        "header_row",
        "banded_rows",
        "total_row",
        "caption_numbered",
    ] {
        if let Some(value) = block.get(key) {
            if !value.is_boolean() {
                v.err(&format!("{base}.{key}"), "Booléen attendu (true ou false).");
            }
        }
    }
    if let Some(condition) = block.get("condition").filter(|x| !x.is_null()) {
        validate_condition(v, condition, &format!("{base}.condition"));
    }
    match btype {
        "heading" => {
            match block.get("level").and_then(Value::as_u64) {
                Some(1..=4) => {}
                _ => v.err(
                    &format!("{base}.level"),
                    "Niveau de titre entre 1 et 4 attendu.",
                ),
            }
            let has_text = block
                .get("text")
                .and_then(Value::as_str)
                .map(|t| !t.is_empty())
                .unwrap_or(false);
            let has_runs = block
                .get("runs")
                .and_then(Value::as_array)
                .map(|r| !r.is_empty())
                .unwrap_or(false);
            if !has_text && !has_runs {
                v.err(&format!("{base}.text"), "Texte du titre manquant.");
            }
            if let Some(runs) = block.get("runs") {
                validate_runs(v, runs, &format!("{base}.runs"));
            }
        }
        "paragraph" => {
            validate_paragraph_format(v, block, base);
            match block.get("runs") {
                Some(runs) => validate_runs(v, runs, &format!("{base}.runs")),
                None => v.err(
                    &format!("{base}.runs"),
                    "Au moins un run de texte est requis.",
                ),
            }
        }
        "list" => {
            let checklist = validate_list_format(v, block, base);
            match block.get("items").and_then(Value::as_array) {
                Some(items) if !items.is_empty() => {
                    for (ii, item) in items.iter().enumerate() {
                        validate_item(v, item, &format!("{base}.items[{ii}]"), 0, checklist);
                    }
                }
                _ => v.err(&format!("{base}.items"), "Liste d'items non vide requise."),
            }
        }
        "table" => {
            validate_caption_fields(v, block, base);
            validate_table(v, block, base, depth);
        }
        "image" => {
            match block.get("src").and_then(Value::as_str) {
                Some(src) if !src.is_empty() => {
                    if src.contains("://")
                        || src.starts_with('/')
                        || src.split('/').any(|p| p == "..")
                    {
                        v.err(
                            &format!("{base}.src"),
                            "Chemin d'image relatif à l'espace de travail attendu (pas d'URL, pas de ..).",
                        );
                    }
                }
                _ => v.err(&format!("{base}.src"), "Source d'image manquante."),
            }
            if block
                .get("alt")
                .and_then(Value::as_str)
                .unwrap_or("")
                .is_empty()
            {
                v.err(&format!("{base}.alt"), "Texte alternatif d'image requis.");
            }
            validate_caption_fields(v, block, base);
            for key in ["width_mm", "height_mm"] {
                if let Some(x) = block.get(key).filter(|x| !x.is_null()) {
                    match x.as_f64() {
                        Some(n) if n > 0.0 && n <= 1000.0 => {}
                        _ => v.err(
                            &format!("{base}.{key}"),
                            "Dimension en mm entre 0 et 1000 attendue.",
                        ),
                    }
                }
            }
        }
        "callout" => {
            if let Some(kind) = block.get("kind").and_then(Value::as_str) {
                if !matches!(kind, "note" | "warning" | "quote") {
                    v.err(
                        &format!("{base}.kind"),
                        "Kind d'encadré : note, warning ou quote.",
                    );
                }
            }
            let has_text = block
                .get("text")
                .and_then(Value::as_str)
                .map(|t| !t.is_empty())
                .unwrap_or(false);
            let has_runs = block
                .get("runs")
                .and_then(Value::as_array)
                .map(|r| !r.is_empty())
                .unwrap_or(false);
            if !has_text && !has_runs {
                v.err(&format!("{base}.text"), "Texte de l'encadré manquant.");
            }
            if let Some(runs) = block.get("runs") {
                validate_runs(v, runs, &format!("{base}.runs"));
            }
        }
        "columns" => {
            match block.get("count").and_then(Value::as_u64) {
                Some(2..=3) => {}
                _ => v.err(&format!("{base}.count"), "Nombre de colonnes : 2 ou 3."),
            }
            match block.get("blocks").and_then(Value::as_array) {
                Some(inner) if !inner.is_empty() => {
                    for (bi, b) in inner.iter().enumerate() {
                        validate_block(v, b, &format!("{base}.blocks[{bi}]"), depth + 1);
                    }
                }
                _ => v.err(&format!("{base}.blocks"), "Blocs des colonnes requis."),
            }
        }
        "toc" => {
            if let Some(entries) = block.get("entries") {
                match entries.as_array() {
                    Some(list) => {
                        for (ei, entry) in list.iter().enumerate() {
                            let ok = entry.get("block").and_then(Value::as_str).is_some()
                                && entry.get("title").and_then(Value::as_str).is_some()
                                && entry
                                    .get("page")
                                    .and_then(Value::as_u64)
                                    .map(|p| p >= 1)
                                    .unwrap_or(false);
                            if !ok {
                                v.err(
                                    &format!("{base}.entries[{ei}]"),
                                    "Entrée de sommaire attendue : {block, title, page >= 1}.",
                                );
                            }
                        }
                    }
                    None => v.err(
                        &format!("{base}.entries"),
                        "Liste d'entrées de sommaire attendue.",
                    ),
                }
            }
            if let Some(depth) = block.get("depth") {
                match depth.as_u64() {
                    Some(1..=4) => {}
                    _ => v.err(&format!("{base}.depth"), "Profondeur de sommaire : 1 à 4."),
                }
            }
        }
        "caption_list" => {
            if let Some(kind) = block.get("kind").filter(|x| !x.is_null()) {
                match kind.as_str() {
                    Some("figures" | "tables") => {}
                    _ => v.err(
                        &format!("{base}.kind"),
                        "Kind de table des légendes : figures ou tables.",
                    ),
                }
            }
            if let Some(entries) = block.get("entries").filter(|x| !x.is_null()) {
                match entries.as_array() {
                    Some(list) => {
                        for (ei, entry) in list.iter().enumerate() {
                            let ok = entry.get("block").and_then(Value::as_str).is_some()
                                && entry.get("title").and_then(Value::as_str).is_some()
                                && entry
                                    .get("page")
                                    .and_then(Value::as_u64)
                                    .map(|p| p >= 1)
                                    .unwrap_or(false);
                            if !ok {
                                v.err(
                                    &format!("{base}.entries[{ei}]"),
                                    "Entrée de table des légendes attendue : {block, title, page >= 1}.",
                                );
                            }
                        }
                    }
                    None => v.err(
                        &format!("{base}.entries"),
                        "Liste d'entrées de table des légendes attendue.",
                    ),
                }
            }
        }
        "endnotes" => {
            if let Some(title) = block.get("title").filter(|x| !x.is_null()) {
                if !title.is_string() {
                    v.err(
                        &format!("{base}.title"),
                        "Titre des notes de fin : chaîne attendue.",
                    );
                }
            }
        }
        _ => {}
    }
}

/// Format de liste (M4.6) : numérotation, départ, reprise, liste à
/// cocher. Renvoie vrai si la liste est à cocher. Enregistre la liste
/// pour vérifier les reprises des listes suivantes.
fn validate_list_format(v: &mut V, block: &Value, base: &str) -> bool {
    let ordered = block.get("ordered").and_then(Value::as_bool);
    let checklist = block.get("checklist").and_then(Value::as_bool) == Some(true);
    let numbering = block.get("numbering").filter(|x| !x.is_null());
    let levels = block.get("levels").filter(|x| !x.is_null());
    let start = block.get("start").filter(|x| !x.is_null());
    let continue_flag = block.get("continue").and_then(Value::as_bool) == Some(true);
    let continue_from = block.get("continue_from").filter(|x| !x.is_null());
    let multilevel = block.get("multilevel").filter(|x| !x.is_null());

    if let Some(numbering) = numbering {
        match numbering.as_str() {
            Some(format) if NUMBERING_FORMATS.contains(&format) => {}
            _ => v.err(
                &format!("{base}.numbering"),
                format!(
                    "Format de numérotation attendu : {}.",
                    NUMBERING_FORMATS.join(", ")
                ),
            ),
        }
    }
    let mut declared_levels: Option<Vec<String>> = None;
    if let Some(levels) = levels {
        match levels.as_array() {
            Some(list) if !list.is_empty() && list.len() <= 3 => {
                let mut formats = Vec::new();
                for (li, level) in list.iter().enumerate() {
                    match level.as_str() {
                        Some(format) if NUMBERING_FORMATS.contains(&format) => {
                            formats.push(format.to_string())
                        }
                        _ => v.err(
                            &format!("{base}.levels[{li}]"),
                            format!(
                                "Format de niveau attendu : {}.",
                                NUMBERING_FORMATS.join(", ")
                            ),
                        ),
                    }
                }
                while formats.len() < 3 {
                    let last = formats.last().cloned().unwrap_or_else(|| "decimal".into());
                    formats.push(last);
                }
                declared_levels = Some(formats);
            }
            _ => v.err(
                &format!("{base}.levels"),
                "Formats par niveau : liste de 1 à 3 formats de numérotation attendue.",
            ),
        }
        if numbering.is_some() {
            v.err(
                &format!("{base}.levels"),
                "« levels » et « numbering » sont exclusifs : choisir l'un des deux.",
            );
        }
    }
    if declared_levels.is_none() {
        if let Some(format) = numbering.and_then(Value::as_str) {
            declared_levels = Some(vec![format.to_string(); 3]);
        }
    }
    if let Some(start) = start {
        match start.as_u64() {
            Some(1..=999) => {}
            _ => v.err(
                &format!("{base}.start"),
                "Numéro de départ entier entre 1 et 999 attendu.",
            ),
        }
    }
    let numbered = ordered == Some(true)
        || numbering.is_some()
        || levels.is_some()
        || start.is_some()
        || continue_flag
        || continue_from.is_some();
    if checklist && numbered {
        v.err(
            &format!("{base}.checklist"),
            "Liste à cocher exclusive avec la numérotation (ordered, numbering, levels, start, continue, continue_from).",
        );
    }
    if ordered == Some(false)
        && (numbering.is_some()
            || levels.is_some()
            || start.is_some()
            || continue_flag
            || continue_from.is_some())
    {
        v.err(
            &format!("{base}.ordered"),
            "Un format, un départ ou une reprise de numérotation implique ordered: true (ou retirer ordered).",
        );
    }
    if multilevel.is_some() && !numbered {
        v.err(
            &format!("{base}.multilevel"),
            "« multilevel » ne concerne que les listes numérotées.",
        );
    }
    if start.is_some() && (continue_flag || continue_from.is_some()) {
        v.err(
            &format!("{base}.start"),
            "« start » et la reprise de numérotation (continue, continue_from) sont exclusifs.",
        );
    }
    if continue_flag && continue_from.is_some() {
        v.err(
            &format!("{base}.continue_from"),
            "« continue » et « continue_from » sont exclusifs.",
        );
    }

    // Cible de reprise : elle doit précéder, être numérotée, et le
    // format redéclaré doit être identique (sinon la reprise Word par
    // même instance de numérotation serait mensongère).
    let mut target_signature: Option<(Vec<String>, bool)> = None;
    if continue_flag || continue_from.is_some() {
        let target = if let Some(from) = continue_from {
            match from.as_str() {
                Some(id) if is_id(id) => match v.lists.iter().find(|l| l.id == id) {
                    Some(seen) if seen.ordered => Some(seen.signature.clone()),
                    Some(_) => {
                        v.err(
                            &format!("{base}.continue_from"),
                            format!("La liste « {id} » n'est pas numérotée : reprise impossible."),
                        );
                        None
                    }
                    None => {
                        v.err(
                            &format!("{base}.continue_from"),
                            format!(
                                "Liste « {id} » introuvable avant celle-ci : reprise impossible."
                            ),
                        );
                        None
                    }
                },
                _ => {
                    v.err(
                        &format!("{base}.continue_from"),
                        "Identifiant de la liste à reprendre attendu.",
                    );
                    None
                }
            }
        } else {
            match v.lists.iter().rev().find(|l| l.ordered) {
                Some(seen) => Some(seen.signature.clone()),
                None => {
                    v.err(
                        &format!("{base}.continue"),
                        "Aucune liste numérotée précédente à reprendre.",
                    );
                    None
                }
            }
        };
        if let Some(signature) = target {
            target_signature = Some(signature.clone());
            if let Some(declared) = &declared_levels {
                if *declared != signature.0 {
                    v.err(
                        &format!("{base}.{}", if levels.is_some() { "levels" } else { "numbering" }),
                        "Format différent de la liste reprise : la reprise exige le même format (ou aucun format, hérité).",
                    );
                }
            }
            if let Some(multilevel) = multilevel.and_then(Value::as_bool) {
                if multilevel != signature.1 {
                    v.err(
                        &format!("{base}.multilevel"),
                        "« multilevel » différent de la liste reprise : la reprise exige le même réglage (ou aucun, hérité).",
                    );
                }
            }
        }
    }

    let signature = (
        declared_levels
            .or_else(|| target_signature.as_ref().map(|s| s.0.clone()))
            .unwrap_or_else(|| vec!["decimal".to_string(); 3]),
        multilevel
            .and_then(Value::as_bool)
            .or_else(|| target_signature.as_ref().map(|s| s.1))
            .unwrap_or(false),
    );
    if let Some(id) = block.get("id").and_then(Value::as_str) {
        v.lists.push(ListSeen {
            id: id.to_string(),
            ordered: numbered && !checklist,
            signature,
        });
    }
    checklist
}

fn validate_item(v: &mut V, item: &Value, base: &str, depth: usize, checklist: bool) {
    if depth > 3 {
        v.err(base, "Imbrication de liste trop profonde (maximum 3).");
        return;
    }
    if item.is_string() {
        return;
    }
    let has_text = item
        .get("text")
        .and_then(Value::as_str)
        .map(|t| !t.is_empty())
        .unwrap_or(false);
    let has_runs = item
        .get("runs")
        .and_then(Value::as_array)
        .map(|r| !r.is_empty())
        .unwrap_or(false);
    if !has_text && !has_runs {
        v.err(&format!("{base}.text"), "Texte d'item manquant.");
    }
    if let Some(checked) = item.get("checked").filter(|x| !x.is_null()) {
        if !checked.is_boolean() {
            v.err(
                &format!("{base}.checked"),
                "Booléen attendu (true ou false).",
            );
        } else if !checklist {
            v.err(
                &format!("{base}.checked"),
                "« checked » ne concerne que les listes à cocher (checklist: true sur la liste).",
            );
        }
    }
    if let Some(runs) = item.get("runs") {
        validate_runs(v, runs, &format!("{base}.runs"));
    }
    if let Some(children) = item.get("items").and_then(Value::as_array) {
        for (ii, child) in children.iter().enumerate() {
            validate_item(
                v,
                child,
                &format!("{base}.items[{ii}]"),
                depth + 1,
                checklist,
            );
        }
    }
}

/// Une bordure unique (M4.6) : style requis, épaisseur et couleur bornées.
fn validate_border(v: &mut V, border: &Value, path: &str) {
    match border.get("style").and_then(Value::as_str) {
        Some(style) if BORDER_STYLES.contains(&style) => {}
        _ => v.err(
            &format!("{path}.style"),
            format!("Style de bordure attendu : {}.", BORDER_STYLES.join(", ")),
        ),
    }
    if let Some(width) = border.get("width_pt").filter(|x| !x.is_null()) {
        match width.as_f64() {
            Some(n) if n.is_finite() && (0.25..=6.0).contains(&n) => {}
            _ => v.err(
                &format!("{path}.width_pt"),
                "Épaisseur de bordure en points entre 0,25 et 6 attendue.",
            ),
        }
    }
    if let Some(color) = border.get("color").filter(|x| !x.is_null()) {
        match color.as_str() {
            Some(c) if is_hex_color(c) => {}
            _ => v.err(
                &format!("{path}.color"),
                "Couleur hexadécimale « #rrggbb » attendue.",
            ),
        }
    }
}

/// Bordures déclarées (M4.6) : bordure unique (avec `style`) ou objet
/// par côté. `inside_h`/`inside_v` réservés au tableau.
fn validate_borders(v: &mut V, borders: &Value, path: &str, allow_inside: bool) {
    let Some(obj) = borders.as_object() else {
        v.err(path, "Objet de bordures attendu.");
        return;
    };
    if obj.contains_key("style") {
        validate_border(v, borders, path);
        return;
    }
    for (side, border) in obj {
        let known = matches!(side.as_str(), "top" | "right" | "bottom" | "left")
            || (allow_inside && matches!(side.as_str(), "inside_h" | "inside_v"));
        if !known {
            v.err(
                &format!("{path}.{side}"),
                if allow_inside {
                    "Côté de bordure attendu : top, right, bottom, left, inside_h, inside_v."
                } else {
                    "Côté de bordure de cellule attendu : top, right, bottom, left."
                },
            );
        } else if !border.is_null() {
            validate_border(v, border, &format!("{path}.{side}"));
        }
    }
}

fn validate_vertical_align(v: &mut V, value: &Value, path: &str) {
    match value.as_str() {
        Some(align) if VERTICAL_ALIGNS.contains(&align) => {}
        _ => v.err(path, "Alignement vertical : top, center ou bottom."),
    }
}

fn cell_span(cell: &Value, key: &str) -> u64 {
    cell.get(key).and_then(Value::as_u64).unwrap_or(1)
}

/// Types de blocs admis en cellule (M4.6) : pas de titre (sommaire),
/// pas de sommaire, colonnes ni sauts dans une cellule.
const CELL_BLOCK_TYPES: [&str; 5] = ["paragraph", "list", "image", "table", "callout"];

fn validate_table(v: &mut V, block: &Value, base: &str, depth: usize) {
    // Style et options de tableau (M4.6).
    if let Some(style) = block.get("style").filter(|x| !x.is_null()) {
        match style.as_str() {
            Some(style) if TABLE_STYLES.contains(&style) => {}
            _ => v.err(
                &format!("{base}.style"),
                format!("Style de tableau attendu : {}.", TABLE_STYLES.join(", ")),
            ),
        }
    }
    if let Some(align) = block.get("vertical_align").filter(|x| !x.is_null()) {
        validate_vertical_align(v, align, &format!("{base}.vertical_align"));
    }
    if let Some(borders) = block.get("borders").filter(|x| !x.is_null()) {
        validate_borders(v, borders, &format!("{base}.borders"), true);
    }
    let cols = block.get("columns").and_then(Value::as_array);
    let Some(cols) = cols.filter(|c| !c.is_empty()) else {
        v.err(
            &format!("{base}.columns"),
            "Au moins une colonne est requise.",
        );
        return;
    };
    for (ci, col) in cols.iter().enumerate() {
        match col.get("width").and_then(Value::as_str) {
            Some(w) if is_valid_width(w) => {}
            _ => v.err(
                &format!("{base}.columns[{ci}].width"),
                "Largeur attendue au format « 32mm », « 1fr » ou « auto ».",
            ),
        }
        if let Some(align) = col.get("align").and_then(Value::as_str) {
            if !matches!(align, "left" | "center" | "right" | "justify") {
                v.err(
                    &format!("{base}.columns[{ci}].align"),
                    "Alignement : left, center, right ou justify.",
                );
            }
        }
        if let Some(align) = col.get("vertical_align").filter(|x| !x.is_null()) {
            validate_vertical_align(v, align, &format!("{base}.columns[{ci}].vertical_align"));
        }
        if let Some(background) = col.get("background").filter(|x| !x.is_null()) {
            match background.as_str() {
                Some(c) if is_hex_color(c) => {}
                _ => v.err(
                    &format!("{base}.columns[{ci}].background"),
                    "Couleur hexadécimale « #rrggbb » attendue.",
                ),
            }
        }
    }
    let rows_len = block
        .get("rows")
        .and_then(Value::as_array)
        .map(|r| r.len())
        .unwrap_or(0);
    // Couverture par colonne des rowspan venus d'au-dessus : une ligne
    // couverte liste moins de cellules, le compte doit rester exact.
    let mut pending: Vec<u64> = vec![0; cols.len()];
    // `remaining` : lignes encore disponibles pour un rowspan.
    let check_row = |v: &mut V,
                     row: &Value,
                     path: &str,
                     is_header: bool,
                     remaining: usize,
                     pending: &mut Vec<u64>| {
        let Some(cells) = row.as_array() else {
            v.err(path, "Ligne de tableau : liste de cellules attendue.");
            return;
        };
        let covered = pending.iter().filter(|n| **n > 0).count();
        let span: u64 = cells.iter().map(|c| cell_span(c, "colspan")).sum();
        if span as usize + covered != cols.len() {
            v.err(
                path,
                format!(
                    "Ligne de {span} colonnes (colspan compris, {covered} couverte(s) par rowspan) pour {} colonnes.",
                    cols.len()
                ),
            );
        }
        // Avance la couverture et pose celle des nouveaux rowspan, en
        // suivant les positions réelles des cellules listées.
        {
            let mut next = 0usize;
            let mut col = 0usize;
            while col < cols.len() {
                if pending[col] > 0 {
                    pending[col] -= 1;
                    col += 1;
                    continue;
                }
                let Some(cell) = cells.get(next) else {
                    break;
                };
                next += 1;
                let span = (cell_span(cell, "colspan") as usize)
                    .min(cols.len() - col)
                    .max(1);
                let rowspan = cell_span(cell, "rowspan");
                if rowspan > 1 && !is_header {
                    for slot in pending.iter_mut().skip(col).take(span) {
                        *slot = rowspan - 1;
                    }
                }
                col += span;
            }
        }
        for (ci, cell) in cells.iter().enumerate() {
            let cbase = format!("{path}[{ci}]");
            if cell.is_string() {
                continue;
            }
            if !cell.is_object() {
                v.err(&cbase, "Cellule attendue : texte ou objet.");
                continue;
            }
            for key in ["colspan", "rowspan"] {
                if let Some(value) = cell.get(key).filter(|x| !x.is_null()) {
                    match value.as_u64() {
                        Some(1..=64) => {}
                        _ => v.err(
                            &format!("{cbase}.{key}"),
                            "Fusion de cellules : entier entre 1 et 64 attendu.",
                        ),
                    }
                }
            }
            let rowspan = cell_span(cell, "rowspan");
            if is_header && rowspan > 1 {
                v.err(
                    &format!("{cbase}.rowspan"),
                    "Une cellule d'en-tête ne peut pas fusionner vers les lignes de données (rowspan d'en-tête : 1).",
                );
            } else if !is_header && rowspan as usize > remaining.max(1) {
                v.err(
                    &format!("{cbase}.rowspan"),
                    format!(
                        "Rowspan de {rowspan} pour {remaining} ligne(s) restante(s) dans le tableau."
                    ),
                );
            }
            if let Some(align) = cell.get("align").and_then(Value::as_str) {
                if !matches!(align, "left" | "center" | "right" | "justify") {
                    v.err(
                        &format!("{cbase}.align"),
                        "Alignement : left, center, right ou justify.",
                    );
                }
            }
            if let Some(align) = cell.get("vertical_align").filter(|x| !x.is_null()) {
                validate_vertical_align(v, align, &format!("{cbase}.vertical_align"));
            }
            if let Some(background) = cell.get("background").filter(|x| !x.is_null()) {
                match background.as_str() {
                    Some(c) if is_hex_color(c) => {}
                    _ => v.err(
                        &format!("{cbase}.background"),
                        "Couleur hexadécimale « #rrggbb » attendue.",
                    ),
                }
            }
            if let Some(borders) = cell.get("borders").filter(|x| !x.is_null()) {
                validate_borders(v, borders, &format!("{cbase}.borders"), false);
            }
            let has_blocks = cell
                .get("blocks")
                .and_then(Value::as_array)
                .map(|b| !b.is_empty())
                .unwrap_or(false);
            if has_blocks {
                let has_text = cell
                    .get("text")
                    .and_then(Value::as_str)
                    .map(|t| !t.is_empty())
                    .unwrap_or(false);
                let has_runs = cell
                    .get("runs")
                    .and_then(Value::as_array)
                    .map(|r| !r.is_empty())
                    .unwrap_or(false);
                if has_text || has_runs {
                    v.err(
                        &format!("{cbase}.blocks"),
                        "Contenu de cellule : « blocks » est exclusif avec « text » et « runs ».",
                    );
                }
                let blocks = cell.get("blocks").and_then(Value::as_array).unwrap();
                for (bi, inner) in blocks.iter().enumerate() {
                    let ibase = format!("{cbase}.blocks[{bi}]");
                    match inner.get("type").and_then(Value::as_str) {
                        Some(kind) if CELL_BLOCK_TYPES.contains(&kind) => {}
                        Some(kind) => v.err(
                            &format!("{ibase}.type"),
                            format!(
                                "Bloc « {kind} » non admis en cellule (admis : {}).",
                                CELL_BLOCK_TYPES.join(", ")
                            ),
                        ),
                        None => {}
                    }
                    validate_block(v, inner, &ibase, depth + 1);
                }
            } else if let Some(blocks) = cell.get("blocks").filter(|x| !x.is_null()) {
                if !blocks.is_array() {
                    v.err(
                        &format!("{cbase}.blocks"),
                        "Liste de blocs de cellule attendue.",
                    );
                }
            }
            if let Some(runs) = cell.get("runs") {
                validate_runs(v, runs, &format!("{cbase}.runs"));
            }
        }
    };
    if let Some(header) = block.get("header") {
        if !header.as_array().map(|a| a.is_empty()).unwrap_or(false) {
            check_row(v, header, &format!("{base}.header"), true, 1, &mut pending);
        }
    }
    if let Some(rows) = block.get("rows").and_then(Value::as_array) {
        for (ri, row) in rows.iter().enumerate() {
            check_row(
                v,
                row,
                &format!("{base}.rows[{ri}]"),
                false,
                rows_len - ri,
                &mut pending,
            );
        }
    }
}
