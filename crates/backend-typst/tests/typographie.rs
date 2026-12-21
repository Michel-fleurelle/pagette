//! Tests M4.5 : typographie fine rendue par Typst et mesurée par
//! l'audit géométrique (alignements, retraits, tabulations, interligne,
//! espaces, formatage de run, contraste et police de run).
use std::path::Path;

use pagette_core::{audit, parse_document, score};
use serde_json::json;

fn compile(value: serde_json::Value) -> (pagette_core::Document, pagette_backend_typst::Compiled) {
    let doc = parse_document(&value).unwrap();
    let compiled = pagette_backend_typst::compile(&doc, Path::new(".")).unwrap();
    (doc, compiled)
}

fn doc(blocks: serde_json::Value) -> serde_json::Value {
    json!({
        "schema": "pagette/0.1", "id": "typo-test",
        "metadata": {"title": "Typographie", "lang": "fr"},
        "sections": [{"id": "main", "blocks": blocks}]
    })
}

fn bbox(compiled: &pagette_backend_typst::Compiled, id: &str) -> pagette_core::BBox {
    compiled.layout.blocks[id][0].bbox_mm
}

const LONG: &str = "Un paragraphe assez long pour se replier sur plusieurs lignes \
    complètes dans la zone de texte, afin que la justification, les retraits \
    et l'interligne soient mesurables sur le rendu.";

#[test]
fn exemple_typographie_propre_et_geometrie() {
    let value: serde_json::Value =
        serde_json::from_str(include_str!("../../../examples/typographie.json")).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let document = parse_document(&value).unwrap();
    let compiled = pagette_backend_typst::compile(&document, &root).unwrap();
    let diagnostics = audit(&document, &compiled.layout);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(score(&diagnostics), 100);
    assert_eq!(compiled.layout.pages, 1);
    // Retraits gauche/droit 12 mm : x = 18 + 12, largeur <= 174 - 24.
    let gauche = bbox(&compiled, "gauche");
    assert!((gauche.x - 30.0).abs() < 0.6, "{gauche:?}");
    assert!(gauche.width <= 150.6, "{gauche:?}");
    // Centré sur la page (105 mm), droite collée à la marge (192 mm).
    let centre = bbox(&compiled, "centre");
    assert!(
        (centre.x + centre.width / 2.0 - 105.0).abs() < 0.6,
        "{centre:?}"
    );
    let droite = bbox(&compiled, "droite");
    // 192 mm = bord droit de la zone ; dépassement italique toléré.
    assert!((droite.right() - 192.0).abs() < 1.0, "{droite:?}");
    // Retrait suspendu : première ligne à 18 + 6 = 24 mm.
    assert!((bbox(&compiled, "suspendu").x - 24.0).abs() < 0.6);
    // Taquet droit à 150 mm avec points de conduite : largeur 150 mm.
    assert!((bbox(&compiled, "tab-sommaire").width - 150.0).abs() < 0.6);
    // Taquet décimal à 90 mm : mêmes largeurs malgré les parties entières
    // différentes (la virgule est alignée).
    let d1 = bbox(&compiled, "tab-decimal-1");
    let d2 = bbox(&compiled, "tab-decimal-2");
    assert!((d1.width - d2.width).abs() < 0.3, "{d1:?} vs {d2:?}");
    assert!(d1.width > 90.0 && d1.width < 96.0, "{d1:?}");
}

#[test]
fn generation_typographie_fine() {
    let value = doc(json!([
        {"id": "p1", "type": "paragraph", "align": "center",
         "line_spacing": 1.5, "indent_left_mm": 10, "hanging_indent_mm": 8,
         "runs": [
             {"text": "souligné", "underline": true},
             {"text": " barré", "strikethrough": true},
             {"text": " petites capitales", "small_caps": true},
             {"text": " couleur", "color": "#1a4d99", "size_pt": 14,
              "font": "DejaVu Sans Mono", "highlight": "#fff3b0"}
         ]},
        {"id": "p2", "type": "paragraph", "first_line_indent_mm": 8,
         "runs": [{"text": "Première ligne retirée."}]}
    ]));
    let document = parse_document(&value).unwrap();
    let (source, _) = pagette_backend_typst::generate(&document);
    for needle in [
        "justify: false",
        "leading: 0.8em",
        "hanging-indent: 8mm",
        "pad(left: 10mm",
        "align(center)",
        "#underline[",
        "#strike[",
        "#smallcaps[",
        "#highlight(fill: rgb(\"#fff3b0\"))",
        "fill: rgb(\"#1a4d99\")",
        "size: 14pt",
        "font: \"DejaVu Sans Mono\"",
        "#h(8mm)",
    ] {
        assert!(source.contains(needle), "absent : {needle}\n{source}");
    }
}

#[test]
fn alignements_et_retrait_negatif_mesures() {
    let value = doc(json!([
        {"id": "gauche", "type": "paragraph", "align": "left",
         "runs": [{"text": "Court."}]},
        {"id": "justifie", "type": "paragraph", "align": "justify",
         "runs": [{"text": LONG}]},
        {"id": "negatif", "type": "paragraph", "align": "left",
         "indent_left_mm": -6, "runs": [{"text": "Dans la marge, volontairement."}]}
    ]));
    let (document, compiled) = compile(value);
    assert!((bbox(&compiled, "gauche").x - 18.0).abs() < 0.6);
    // Justifié : lignes pleines sur toute la zone de texte (174 mm).
    assert!(bbox(&compiled, "justifie").width > 172.0);
    // Retrait négatif : x = 18 - 6, sans diagnostic (choix d'auteur).
    assert!((bbox(&compiled, "negatif").x - 12.0).abs() < 0.6);
    let diagnostics = audit(&document, &compiled.layout);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn interligne_et_espaces_mesures() {
    let value = doc(json!([
        {"id": "simple", "type": "paragraph", "align": "left",
         "line_spacing": 1, "runs": [{"text": LONG}]},
        {"id": "double", "type": "paragraph", "align": "left",
         "line_spacing": 2, "runs": [{"text": LONG}]},
        {"id": "avant", "type": "paragraph", "align": "left",
         "space_before_pt": 36, "runs": [{"text": "Après un grand espace."}]},
        {"id": "apres", "type": "paragraph", "align": "left",
         "space_after_pt": 36, "runs": [{"text": "Avant un grand espace."}]},
        {"id": "fin", "type": "paragraph", "align": "left",
         "runs": [{"text": "Fin."}]}
    ]));
    let (_, compiled) = compile(value);
    // Même texte, interligne double : nettement plus haut.
    assert!(
        bbox(&compiled, "double").height > bbox(&compiled, "simple").height * 1.4,
        "simple {:?} double {:?}",
        bbox(&compiled, "simple"),
        bbox(&compiled, "double")
    );
    // Espace avant 36 pt : écart de lignes de base = hauteur de ligne
    // par défaut (~18,9 pt) + 36 pt, mesuré en mm.
    let gap_before = bbox(&compiled, "avant").y - bbox(&compiled, "double").bottom();
    assert!(gap_before > 10.0, "gap_before {gap_before} mm");
    let gap_after = bbox(&compiled, "fin").y - bbox(&compiled, "apres").bottom();
    assert!(gap_after > 10.0, "gap_after {gap_after} mm");
}

#[test]
fn tabulations_taquets_mesures() {
    let value = doc(json!([
        {"id": "droite", "type": "paragraph", "align": "left",
         "tab_stops": [{"position_mm": 100, "align": "right"}],
         "runs": [{"text": "Libellé\t12"}]},
        {"id": "centre", "type": "paragraph", "align": "left",
         "tab_stops": [{"position_mm": 80, "align": "center"}],
         "runs": [{"text": "Nom\tCentré"}]},
        {"id": "defaut", "type": "paragraph", "align": "left",
         "runs": [{"text": "A\tB"}]},
        {"id": "leader", "type": "paragraph", "align": "left",
         "tab_stops": [{"position_mm": 120, "align": "left", "leader": "underscore"}],
         "runs": [{"text": "Signature\t"}]}
    ]));
    let (document, compiled) = compile(value);
    // Taquet droit 100 mm : le segment finit exactement au taquet.
    assert!((bbox(&compiled, "droite").width - 100.0).abs() < 0.6);
    // Taquet centré 80 mm : le segment dépasse le taquet de sa demi-largeur.
    let centre = bbox(&compiled, "centre");
    assert!(centre.width > 82.0 && centre.width < 92.0, "{centre:?}");
    // Sans taquet : saut au prochain multiple de 12,7 mm (A ~3 mm -> 12,7).
    let defaut = bbox(&compiled, "defaut");
    assert!(defaut.width > 12.7 && defaut.width < 17.0, "{defaut:?}");
    // Points de conduite soulignés jusqu'au taquet de 120 mm.
    assert!((bbox(&compiled, "leader").width - 120.0).abs() < 1.5);
    let diagnostics = audit(&document, &compiled.layout);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn diagnostics_run_contraste_police_et_retrait() {
    // Contraste de run et police de run absente, localisés au bloc.
    let value = doc(json!([
        {"id": "pale", "type": "paragraph",
         "runs": [{"text": "Trop pâle", "color": "#bbbbbb"}]},
        {"id": "police", "type": "paragraph",
         "runs": [{"text": "Police absente", "font": "Police Inexistante XYZ"}]},
        {"id": "ok", "type": "paragraph",
         "runs": [{"text": "Police embarquée", "font": "DejaVu Sans Mono",
                   "color": "#1a4d99"}]}
    ]));
    let (document, compiled) = compile(value);
    let diagnostics = audit(&document, &compiled.layout);
    let contrast: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "CONTRAST_TOO_LOW")
        .collect();
    assert_eq!(contrast.len(), 1, "{diagnostics:?}");
    assert_eq!(contrast[0].block.as_deref(), Some("pale"));
    let fonts: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "FONT_MISSING")
        .collect();
    assert_eq!(fonts.len(), 1, "{diagnostics:?}");
    assert_eq!(fonts[0].block.as_deref(), Some("police"));
    assert_eq!(fonts[0].measure["scope"], json!("run"));

    // Retrait droit + mot incassable : TEXT_OVERFLOW tient compte du retrait.
    let value = doc(json!([
        {"id": "serre", "type": "paragraph", "align": "left",
         "indent_right_mm": 100,
         "runs": [{"text": "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
                   "code": true}]}
    ]));
    let (document, compiled) = compile(value);
    let diagnostics = audit(&document, &compiled.layout);
    assert!(
        diagnostics.iter().any(|d| d.code == "TEXT_OVERFLOW"),
        "{diagnostics:?}"
    );
}
