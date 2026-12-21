//! Tests M4.8 : variables typées, champs, formats localisés,
//! résolution, expressions, conditions, enregistrements JSON/CSV.
use pagette_core::fields::{
    coerce_csv_value, evaluate_expression, field_issues, format_value, parse_records_csv,
    parse_records_json, resolve_document, FieldMode, FormatOverride, ResolveOptions, MAX_RECORDS,
};
use pagette_core::model::VariableDef;
use pagette_core::{parse_document, patch, validate_value};
use serde_json::{json, Value};

fn def(value: Value) -> VariableDef {
    serde_json::from_value(value).unwrap()
}

fn document(extra: Value, blocks: Value) -> Value {
    let mut doc = json!({
        "schema": "pagette/0.1", "id": "test-champs",
        "metadata": {"title": "Titre {{client}}", "author": "pagette", "lang": "fr"},
        "sections": [{"id": "main", "blocks": blocks}]
    });
    if let (Some(doc_obj), Some(extra_obj)) = (doc.as_object_mut(), extra.as_object()) {
        for (key, value) in extra_obj {
            doc_obj.insert(key.clone(), value.clone());
        }
    }
    doc
}

fn paragraph(text: &str) -> Value {
    json!([{"id": "p", "type": "paragraph", "runs": [{"text": text}]}])
}

#[test]
fn formats_localises_date_nombre_monnaie() {
    let date = def(json!({"name": "d", "type": "date", "format": "long", "locale": "fr-FR"}));
    assert_eq!(
        format_value(
            Some(&date),
            &json!("2026-12-20"),
            &FormatOverride::default(),
            "fr"
        )
        .unwrap(),
        "dimanche 20 décembre 2026"
    );
    assert_eq!(
        format_value(
            Some(&date),
            &json!("2026-12-20"),
            &FormatOverride {
                format: Some("short".into()),
                locale: Some("en-US".into()),
                ..Default::default()
            },
            "fr"
        )
        .unwrap(),
        "12/20/2026"
    );
    let money = def(json!({"name": "m", "type": "currency", "currency": "XOF", "locale": "fr-BJ"}));
    assert_eq!(
        format_value(
            Some(&money),
            &json!(45000),
            &FormatOverride::default(),
            "fr"
        )
        .unwrap(),
        "45 000 FCFA"
    );
    assert_eq!(
        format_value(
            Some(&money),
            &json!(45000),
            &FormatOverride {
                locale: Some("en-US".into()),
                ..Default::default()
            },
            "fr"
        )
        .unwrap(),
        "FCFA 45,000"
    );
    let euro = def(json!({"name": "e", "type": "currency", "currency": "EUR", "locale": "fr-FR"}));
    assert_eq!(
        format_value(
            Some(&euro),
            &json!(1234.5),
            &FormatOverride::default(),
            "fr"
        )
        .unwrap(),
        "1 234,50 €"
    );
    let percent =
        def(json!({"name": "r", "type": "number", "format": "percent", "locale": "fr-FR"}));
    assert_eq!(
        format_value(
            Some(&percent),
            &json!(0.125),
            &FormatOverride::default(),
            "fr"
        )
        .unwrap(),
        "12,5 %"
    );
    let boolean = def(json!({"name": "b", "type": "boolean", "locale": "de-DE"}));
    assert_eq!(
        format_value(
            Some(&boolean),
            &json!(true),
            &FormatOverride::default(),
            "fr"
        )
        .unwrap(),
        "ja"
    );
    // Format incompatible : erreur explicite, pas de rendu silencieux.
    assert!(format_value(
        Some(&date),
        &json!("2026-12-20"),
        &FormatOverride {
            format: Some("percent".into()),
            ..Default::default()
        },
        "fr"
    )
    .is_err());
}

#[test]
fn coercion_csv_typee() {
    let money = def(json!({"name": "m", "type": "currency", "currency": "XOF"}));
    assert_eq!(
        coerce_csv_value(Some(&money), "15 000 FCFA").unwrap(),
        json!(15000.0)
    );
    assert_eq!(
        coerce_csv_value(Some(&money), "1 234,56").unwrap(),
        json!(1234.56)
    );
    let boolean = def(json!({"name": "b", "type": "boolean"}));
    assert_eq!(
        coerce_csv_value(Some(&boolean), "oui").unwrap(),
        json!(true)
    );
    assert_eq!(
        coerce_csv_value(Some(&boolean), "non").unwrap(),
        json!(false)
    );
    assert!(coerce_csv_value(Some(&boolean), "peut-être").is_err());
    let date = def(json!({"name": "d", "type": "date"}));
    assert_eq!(
        coerce_csv_value(Some(&date), "24/12/2026").unwrap(),
        json!("2026-12-24")
    );
    assert!(coerce_csv_value(Some(&date), "31/02/2026").is_err());
    let integer = def(json!({"name": "n", "type": "integer", "min": 1}));
    assert!(coerce_csv_value(Some(&integer), "0").is_err());
    assert!(coerce_csv_value(Some(&integer), "2,5").is_err());
}

#[test]
fn resolution_placeholders_et_valeur_hostile() {
    let doc = document(
        json!({
            "variables": [
                {"name": "client", "type": "text", "required": true},
                {"name": "complement", "type": "text", "required": false}
            ],
            "values": {"client": "#import \"x\"; *gras* {{complement}} <w:t>injecté</w:t>"}
        }),
        paragraph("Bonjour {{client}} ! \\{{client}} reste littéral. [{{complement}}]"),
    );
    assert!(
        validate_value(&doc).is_empty(),
        "{:?}",
        validate_value(&doc)
    );
    let parsed = parse_document(&doc).unwrap();
    let resolved = resolve_document(&parsed, &ResolveOptions::default());
    assert!(resolved.issues.is_empty(), "{:?}", resolved.issues);
    let text = resolved.document.sections[0].blocks[0].plain_text();
    // Valeur hostile conservée comme texte, non re-substituée ;
    // optionnelle absente rendue vide ; échappement \{{ respecté.
    assert_eq!(
        text,
        "Bonjour #import \"x\"; *gras* {{complement}} <w:t>injecté</w:t> ! {{client}} reste littéral. []"
    );
    assert_eq!(
        resolved.document.metadata.title,
        "Titre #import \"x\"; *gras* {{complement}} <w:t>injecté</w:t>"
    );
}

#[test]
fn variable_requise_manquante_et_type_incorrect() {
    let doc = document(
        json!({
            "variables": [
                {"name": "client", "type": "text", "required": true},
                {"name": "quantite", "type": "integer", "required": true}
            ],
            "values": {"quantite": "trois"}
        }),
        paragraph("{{client}} × {{quantite}} et {{inconnue}}"),
    );
    // La validation localise le type incorrect dans values.
    let errors = validate_value(&doc);
    assert!(
        errors.iter().any(|e| e.path == "$.values.quantite"),
        "{errors:?}"
    );
    let parsed = parse_document(&doc).unwrap();
    let issues = field_issues(&parsed);
    assert!(
        issues
            .iter()
            .any(|i| i.variable.as_deref() == Some("client") && i.reason == "missing"),
        "{issues:?}"
    );
    assert!(
        issues
            .iter()
            .any(|i| i.variable.as_deref() == Some("quantite") && i.reason == "type_mismatch"),
        "{issues:?}"
    );
    // Placeholder non déclaré sans valeur : manquante implicite.
    assert!(
        issues
            .iter()
            .any(|i| i.variable.as_deref() == Some("inconnue") && i.block.as_deref() == Some("p")),
        "{issues:?}"
    );
}

#[test]
fn variables_calculees_et_expressions() {
    assert_eq!(
        evaluate_expression("round(3 * 15000 * (1 - 0.1))", &|_| None).unwrap(),
        40500.0
    );
    assert!(evaluate_expression("1 / 0", &|_| None).is_err());
    assert!(evaluate_expression("system(\"rm\")", &|_| None).is_err());
    let doc = document(
        json!({
            "variables": [
                {"name": "quantite", "type": "integer", "required": true},
                {"name": "prix", "type": "currency", "currency": "XOF", "required": true},
                {"name": "total", "type": "currency", "currency": "XOF", "expression": "quantite * prix"},
                {"name": "boucle_a", "type": "number", "expression": "boucle_b + 1"},
                {"name": "boucle_b", "type": "number", "expression": "boucle_a + 1"}
            ],
            "values": {"client": "X", "quantite": 3, "prix": 15000}
        }),
        paragraph("Total : {{total}}"),
    );
    let parsed = parse_document(&doc).unwrap();
    let resolved = resolve_document(&parsed, &ResolveOptions::default());
    assert_eq!(resolved.values["total"], json!(45000.0));
    assert_eq!(
        resolved.document.sections[0].blocks[0].plain_text(),
        "Total : 45 000 FCFA"
    );
    // Cycle détecté, pas de boucle infinie.
    assert!(
        resolved
            .issues
            .iter()
            .any(|i| i.reason == "expression_error" && i.message.contains("circulaires")),
        "{:?}",
        resolved.issues
    );
    // La calculée n'est pas dans values du document résolu (ré-audit propre).
    assert!(!resolved.document.values.contains_key("total"));
}

#[test]
fn conditions_bloc_et_champ_if() {
    let doc = document(
        json!({
            "variables": [
                {"name": "client", "type": "text", "default": "X"},
                {"name": "confirme", "type": "boolean", "default": false},
                {"name": "quantite", "type": "integer", "default": 12}
            ]
        }),
        json!([
            {"id": "oui", "type": "paragraph",
             "condition": {"variable": "confirme", "operator": "truthy"},
             "runs": [{"text": "Confirmé."}]},
            {"id": "gros", "type": "paragraph",
             "condition": {"variable": "quantite", "operator": "gt", "value": 10},
             "runs": [{"text": "Gros volume."}]},
            {"id": "etat", "type": "paragraph", "runs": [
                {"text": "État : "},
                {"text": "", "field": {"kind": "if",
                    "condition": {"variable": "confirme", "operator": "eq", "value": true},
                    "then": "confirmée", "else": "en attente"}}
            ]}
        ]),
    );
    assert!(
        validate_value(&doc).is_empty(),
        "{:?}",
        validate_value(&doc)
    );
    let parsed = parse_document(&doc).unwrap();
    let resolved = resolve_document(
        &parsed,
        &ResolveOptions {
            mode: FieldMode::Resolved,
            ..Default::default()
        },
    );
    assert!(resolved.issues.is_empty(), "{:?}", resolved.issues);
    let ids: Vec<&str> = resolved.document.sections[0]
        .blocks
        .iter()
        .map(|b| b.id.as_str())
        .collect();
    assert_eq!(ids, ["gros", "etat"]);
    assert_eq!(
        resolved.document.sections[0].blocks[1].plain_text(),
        "État : en attente"
    );
}

#[test]
fn champs_instantanes_et_modes() {
    let doc = document(
        json!({
            "variables": [
                {"name": "client", "type": "text", "default": "Aïcha"},
                {"name": "ville", "type": "text", "default": "Cotonou"}
            ]
        }),
        json!([{"id": "p", "type": "paragraph", "runs": [
            {"text": "", "field": {"kind": "date", "format": "short", "locale": "fr-FR", "value": "2026-12-20T14:30:00"}},
            {"text": " "},
            {"text": "", "field": {"kind": "variable", "name": "client"}},
            {"text": " "},
            {"text": "", "field": {"kind": "merge_field", "name": "ville"}},
            {"text": " page "},
            {"text": "", "field": {"kind": "page"}}
        ]}]),
    );
    let parsed = parse_document(&doc).unwrap();
    // Mode natif : champs conservés avec instantanés.
    let native = resolve_document(&parsed, &ResolveOptions::default());
    assert!(native.issues.is_empty(), "{:?}", native.issues);
    let runs = match &native.document.sections[0].blocks[0].kind {
        pagette_core::BlockKind::Paragraph { runs, .. } => runs.clone(),
        _ => panic!("paragraphe attendu"),
    };
    assert_eq!(
        runs[0].field.as_ref().unwrap().value.as_deref(),
        Some("2026-12-20T14:30:00")
    );
    assert_eq!(
        runs[2].field.as_ref().unwrap().value.as_deref(),
        Some("Aïcha")
    );
    assert_eq!(runs[4].field.as_ref().unwrap().kind, "merge_field");
    // Mode résolu (publipostage) : variable/merge_field deviennent texte,
    // date et page restent des champs.
    let resolved = resolve_document(
        &parsed,
        &ResolveOptions {
            mode: FieldMode::Resolved,
            ..Default::default()
        },
    );
    let runs = match &resolved.document.sections[0].blocks[0].kind {
        pagette_core::BlockKind::Paragraph { runs, .. } => runs.clone(),
        _ => panic!("paragraphe attendu"),
    };
    assert_eq!(runs[2].text, "Aïcha");
    assert!(runs[2].field.is_none());
    assert_eq!(runs[4].text, "Cotonou");
    assert!(runs[0].field.is_some() && runs[6].field.is_some());
}

#[test]
fn enregistrements_json_et_csv_bornes() {
    let records =
        parse_records_json(&json!([{"client": "A"}, {"client": "B", "n": null}])).unwrap();
    assert_eq!(records.len(), 2);
    assert!(!records[1].contains_key("n"));
    assert!(parse_records_json(&json!([{"client": ["A"]}])).is_err());
    let too_many: Vec<Value> = (0..=MAX_RECORDS).map(|_| json!({"a": 1})).collect();
    assert!(parse_records_json(&Value::Array(too_many)).is_err());

    let csv =
        "client;ville;note\n\"Bello; Aïcha\";Cotonou;\"dit \"\"bonjour\"\"\"\nMarc;Porto-Novo;\n";
    let records = parse_records_csv(csv, None).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["client"], "Bello; Aïcha");
    assert_eq!(records[0]["note"], "dit \"bonjour\"");
    assert!(!records[1].contains_key("note"));
    // Délimiteur virgule détecté, ligne irrégulière localisée.
    assert!(parse_records_csv("a,b\n1\n", None)
        .unwrap_err()
        .contains("ligne 2"));
    assert!(parse_records_csv("a;a\n1;2\n", None).is_err());
    assert!(parse_records_csv("a\n\"non fermé\n", None).is_err());
}

#[test]
fn validation_localisee_m48() {
    let doc = document(
        json!({
            "variables": [
                {"name": "montant", "type": "currency"},
                {"name": "montant", "type": "text"},
                {"name": "record_number", "type": "integer"},
                {"name": "d", "type": "date", "format": "percent", "locale": "xx-YY"},
                {"name": "calc", "type": "number", "expression": "inconnue * 2"}
            ]
        }),
        json!([{"id": "p", "type": "paragraph", "runs": [
            {"text": "x", "field": {"kind": "variable"}},
            {"text": "", "field": {"kind": "inconnu"}},
            {"text": "{{mal fermé"}
        ]}]),
    );
    let errors = validate_value(&doc);
    let paths: Vec<&str> = errors.iter().map(|e| e.path.as_str()).collect();
    for expected in [
        "$.variables[0].currency",
        "$.variables[1].name",
        "$.variables[2].name",
        "$.variables[3].format",
        "$.variables[3].locale",
        "$.variables[4].expression",
        "$.sections[0].blocks[0].runs[0].field.name",
        "$.sections[0].blocks[0].runs[1].field.kind",
    ] {
        assert!(paths.contains(&expected), "{expected} absent de {paths:?}");
    }
    assert!(
        errors.iter().any(|e| e.message.contains("non fermé")),
        "{errors:?}"
    );
}

#[test]
fn patches_variables_valeurs_champ() {
    let doc = document(json!({}), paragraph("Bonjour."));
    let operations = vec![
        json!({"op": "set_variables", "variables": [
            {"name": "client", "type": "text", "required": true}
        ]}),
        json!({"op": "set_values", "values": {"client": "Aïcha"}}),
        json!({"op": "set_field", "block": "p", "run": 0,
               "field": {"kind": "variable", "name": "client"}}),
    ];
    let (patched, changes) = patch::apply_operations(&doc, &operations).unwrap();
    assert_eq!(changes.len(), 3);
    assert!(
        validate_value(&patched).is_empty(),
        "{:?}",
        validate_value(&patched)
    );
    let parsed = parse_document(&patched).unwrap();
    assert!(field_issues(&parsed).is_empty());
    // Retrait valeur + champ.
    let (patched, _) = patch::apply_operations(
        &patched,
        &[
            json!({"op": "set_values", "values": {"client": null}}),
            json!({"op": "set_field", "block": "p", "run": 0, "field": null}),
        ],
    )
    .unwrap();
    assert!(patched.get("values").is_none());
}
