//! Tests M4.8 backend : champs dans le corps, substitution sûre,
//! diagnostic VARIABLE_UNRESOLVED, exemple publipostage à 100.
use pagette_backend_typst::{compile, generate};
use pagette_core::{audit, parse_document, score};
use serde_json::{json, Value};
use std::path::PathBuf;

fn workspace() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn doc(value: Value) -> pagette_core::Document {
    parse_document(&value).unwrap()
}

#[test]
fn exemple_publipostage_score_100() {
    let text = std::fs::read_to_string(workspace().join("examples/publipostage.json")).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert!(pagette_core::validate_value(&value).is_empty());
    let document = doc(value);
    let compiled = compile(&document, &workspace().join("examples")).unwrap();
    let diagnostics = audit(&document, &compiled.layout);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(score(&diagnostics), 100);
    // Le bloc conditionnel faux est retiré, le vrai est rendu.
    assert!(!compiled.source.contains("gros volume"));
    assert!(compiled.source.contains("Présentez cette confirmation"));
    assert!(compiled.source.contains("45 000 FCFA"));
    assert!(compiled.source.contains("40 500 FCFA"));
    assert!(!compiled.source.contains("{{"));
}

#[test]
fn valeur_hostile_jamais_du_code_typst() {
    let document = doc(json!({
        "schema": "pagette/0.1", "id": "hostile",
        "metadata": {"title": "Hostile", "lang": "fr"},
        "variables": [{"name": "client", "type": "text", "required": true}],
        "values": {"client": "#panic(\"boom\") *gras* $x$ [lien]"},
        "sections": [{"id": "main", "blocks": [
            {"id": "p", "type": "paragraph", "runs": [{"text": "Bonjour {{client}}."}]}
        ]}]
    }));
    let (source, _) = generate(&document);
    // Échappé en texte markup, jamais en code exécutable.
    assert!(source.contains("\\#panic"), "{source}");
    assert!(!source.contains("#panic(\"boom\") *gras*"));
    let compiled = compile(&document, &workspace()).unwrap();
    let diagnostics = audit(&document, &compiled.layout);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn variable_manquante_diagnostic_localise() {
    let document = doc(json!({
        "schema": "pagette/0.1", "id": "manquante",
        "metadata": {"title": "Manquante", "lang": "fr"},
        "variables": [{"name": "client", "type": "text", "required": true}],
        "sections": [{"id": "main", "blocks": [
            {"id": "p", "type": "paragraph", "runs": [{"text": "Bonjour {{client}}."}]}
        ]}]
    }));
    let compiled = compile(&document, &workspace()).unwrap();
    // Pas de {{client}} silencieux dans le rendu : « ? » visible.
    assert!(!compiled.source.contains("{{client}}"));
    let diagnostics = audit(&document, &compiled.layout);
    let unresolved: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "VARIABLE_UNRESOLVED")
        .collect();
    assert!(!unresolved.is_empty(), "{diagnostics:?}");
    assert!(unresolved
        .iter()
        .all(|d| d.severity == "error" && d.measure["variable"] == json!("client")));
    assert!(score(&diagnostics) < 100);
}

#[test]
fn champs_page_date_titre_dans_le_corps() {
    // Pages suffisamment remplies : le test porte sur les champs, pas
    // sur le diagnostic PAGE_NEARLY_EMPTY d'une page presque vide.
    let filler = "Le contenu de démonstration remplit la page afin de vérifier les champs dans un document propre. ".repeat(24);
    let document = doc(json!({
        "schema": "pagette/0.1", "id": "champs-corps",
        "metadata": {"title": "Mon titre", "author": "Auteure", "lang": "fr"},
        "sections": [{"id": "main", "blocks": [
            {"id": "p", "type": "paragraph", "runs": [
                {"text": "", "field": {"kind": "title"}},
                {"text": " par "},
                {"text": "", "field": {"kind": "author"}},
                {"text": ", le "},
                {"text": "", "field": {"kind": "date", "format": "short", "locale": "fr-FR", "value": "2026-12-20T14:30:00"}},
                {"text": ", page "},
                {"text": "", "field": {"kind": "page"}},
                {"text": "/"},
                {"text": "", "field": {"kind": "pages"}},
                {"text": " "},
                {"text": filler.clone()}
            ]},
            {"id": "saut", "type": "page_break"},
            {"id": "p2", "type": "paragraph", "runs": [{"text": "Seconde page. "}, {"text": filler}]}
        ]}]
    }));
    let compiled = compile(&document, &workspace()).unwrap();
    assert_eq!(compiled.layout.pages, 2);
    assert!(compiled.source.contains("Mon titre"));
    assert!(compiled.source.contains("20/12/2026"));
    assert!(compiled.source.contains("counter(page).get()"));
    assert!(compiled.source.contains("counter(page).final()"));
    let diagnostics = audit(&document, &compiled.layout);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}
