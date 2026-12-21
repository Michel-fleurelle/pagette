//! Tests M4.6 : listes et tableaux pro rendus par Typst et mesurés par
//! l'audit géométrique (numérotation, reprise, cases à cocher, styles
//! de tableau, bordures/fonds, alignement vertical, contenu riche).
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
        "schema": "pagette/0.1", "id": "listes-tableaux-test",
        "metadata": {"title": "Listes et tableaux", "lang": "fr"},
        "sections": [{"id": "main", "blocks": blocks}]
    })
}

#[test]
fn exemple_listes_tableaux_propre_et_geometrie() {
    let value: serde_json::Value =
        serde_json::from_str(include_str!("../../../examples/listes-tableaux.json")).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let document = parse_document(&value).unwrap();
    let compiled = pagette_backend_typst::compile(&document, &root).unwrap();
    let diagnostics = audit(&document, &compiled.layout);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(score(&diagnostics), 100);
    assert_eq!(compiled.layout.pages, 2);

    // Contenu riche mesuré dans la cellule : la liste imbriquée est
    // dans l'emprise du tableau, sur la même page.
    let table_frag = &compiled.layout.blocks["tableau-principal"][0];
    let inner_frag = &compiled.layout.blocks["cellule-livrables"][0];
    assert_eq!(inner_frag.page, table_frag.page);
    assert!(
        inner_frag.bbox_mm.x >= table_frag.bbox_mm.x - 1.0,
        "{inner_frag:?}"
    );
    assert!(
        inner_frag.bbox_mm.right() <= table_frag.bbox_mm.right() + 1.0,
        "{inner_frag:?} vs {table_frag:?}"
    );
    // Image et tableau imbriqué mesurés comme blocs.
    assert!(compiled.layout.blocks.contains_key("cellule-image"));
    assert!(compiled.layout.blocks.contains_key("tableau-imbrique"));

    // Alignement vertical centré : « Conception » (cellule courte)
    // commence sous la première ligne du détail voisin plus haut.
    let detail_y = compiled.layout.lines["cellule-conception"]
        .iter()
        .map(|l| l.bbox_mm.y)
        .fold(f64::MAX, f64::min);
    let table_lines = &compiled.layout.lines["tableau-principal"];
    let conception_y = table_lines
        .iter()
        .filter(|l| l.bbox_mm.x < 60.0 && l.bbox_mm.y > detail_y - 20.0)
        .map(|l| l.bbox_mm.y)
        .filter(|y| *y > detail_y)
        .fold(f64::MAX, f64::min);
    assert!(
        conception_y > detail_y + 1.5,
        "centré vertical : conception y={conception_y}, détail y={detail_y}"
    );

    // Liste à cocher : interlignes réguliers malgré l'alternance
    // coché/décoché et le niveau imbriqué.
    let mut ys: Vec<f64> = compiled.layout.lines["liste-cocher"]
        .iter()
        .map(|l| l.bbox_mm.y)
        .collect();
    ys.sort_by(|a, b| a.total_cmp(b));
    let diffs: Vec<f64> = ys.windows(2).map(|w| w[1] - w[0]).collect();
    let (min, max) = (
        diffs.iter().copied().fold(f64::MAX, f64::min),
        diffs.iter().copied().fold(0.0, f64::max),
    );
    assert!(max - min < 1.5, "interlignes cases : {diffs:?}");
}

#[test]
fn generation_listes_tableaux_m46() {
    let value = doc(json!([
        {"id": "alpha", "type": "list", "numbering": "lower_alpha_paren",
         "items": ["un", "deux"]},
        {"id": "depart", "type": "list", "numbering": "decimal", "start": 4,
         "items": ["quatre", "cinq"]},
        {"id": "reprise", "type": "list", "continue": true, "items": ["six"]},
        {"id": "multi", "type": "list",
         "levels": ["decimal", "lower_alpha_paren", "lower_roman"],
         "multilevel": true,
         "items": [{"text": "chapitre", "items": [
             {"text": "section", "items": ["point"]}]}]},
        {"id": "cocher", "type": "list", "checklist": true,
         "items": [{"text": "fait", "checked": true}, "à faire"]},
        {"id": "tab", "type": "table", "style": "banded",
         "header_row": true, "banded_rows": true, "total_row": true,
         "vertical_align": "center",
         "columns": [{"width": "1fr"}, {"width": "40mm", "align": "right"}],
         "header": ["Poste", "Montant"],
         "rows": [
             ["Conception",
              {"text": "100 €", "background": "#fff3b0",
               "borders": {"bottom": {"style": "dashed", "width_pt": 1,
                                      "color": "#1a4d99"}}}],
             [{"blocks": [{"id": "p-cellule", "type": "paragraph",
                           "runs": [{"text": "Détail en bloc."}]}]},
              {"text": "200 €", "vertical_align": "bottom"}],
             ["Total", "300 €"]
         ]}
    ]));
    let document = parse_document(&value).unwrap();
    let (source, _) = pagette_backend_typst::generate(&document);
    for needle in [
        // Formats par niveau et départ effectif (reprise à 6).
        "numbering: \"a)\"",
        "numbering: \"1.\", full: false, start: 4",
        "numbering: \"1.\", full: false, start: 6",
        // Multi-niveaux complet : motif par profondeur.
        "numbering: \"1.\", full: true",
        "numbering: \"1.a)\", full: true",
        "numbering: \"1.a)i.\", full: true",
        // Cases à cocher.
        "\u{2611}",
        "\u{2610}",
        // Tableau pro : fond de titre/zébrage/fond explicite, bordures
        // par côté dont pointillés, alignements verticaux.
        "stroke: none",
        "fill: rgb(\"#1a4d99\")",
        "fill: rgb(\"#eef3fa\")",
        "fill: rgb(\"#fff3b0\")",
        "dash: \"dashed\"",
        "align: horizon",
        "align: right + bottom",
        "Détail en bloc.",
    ] {
        assert!(source.contains(needle), "absent : {needle}\n{source}");
    }
}

#[test]
fn alignement_vertical_mesure() {
    let long = "Un texte de cellule assez long pour se replier sur \
                plusieurs lignes dans sa colonne et rendre la rangée haute.";
    let value = doc(json!([
        {"id": "tab", "type": "table", "vertical_align": "center",
         "columns": [{"width": "40mm"}, {"width": "1fr"}],
         "rows": [
             [{"blocks": [{"id": "p-centre", "type": "paragraph",
                           "runs": [{"text": "Court centré"}]}]}, long],
             [{"vertical_align": "bottom",
               "blocks": [{"id": "p-bas", "type": "paragraph",
                           "runs": [{"text": "Court en bas"}]}]}, long]
         ]}
    ]));
    let (document, compiled) = compile(value);
    let diagnostics = audit(&document, &compiled.layout);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let lines = &compiled.layout.lines["tab"];
    let left: Vec<f64> = ["p-centre", "p-bas"]
        .iter()
        .map(|id| compiled.layout.lines[*id][0].bbox_mm.y)
        .collect();
    let right: Vec<f64> = lines
        .iter()
        .filter(|l| l.bbox_mm.x >= 60.0)
        .map(|l| l.bbox_mm.y)
        .collect();
    // Centré : sous la première ligne voisine, au-dessus de la dernière
    // de la première rangée.
    let first_row_right: Vec<f64> = right.iter().copied().filter(|y| *y < left[1]).collect();
    assert!(left[0] > first_row_right[0] + 1.5, "{left:?} vs {right:?}");
    assert!(
        left[0] < *first_row_right.last().unwrap(),
        "{left:?} vs {right:?}"
    );
    // En bas : aligné sur la dernière ligne voisine.
    assert!(
        (left[1] - right.last().unwrap()).abs() < 1.0,
        "{left:?} vs {right:?}"
    );
}

#[test]
fn diagnostics_contenu_imbrique_m46() {
    // Tableau imbriqué plus large que sa cellule.
    let value = doc(json!([
        {"id": "tab", "type": "table", "columns": [{"width": "50mm"}, {"width": "1fr"}],
         "rows": [[
             {"blocks": [{"id": "imbrique", "type": "table",
                          "columns": [{"width": "40mm"}, {"width": "40mm"}],
                          "rows": [["a", "b"]]}]},
             "voisin"
         ]]}
    ]));
    let (document, compiled) = compile(value);
    let diagnostics = audit(&document, &compiled.layout);
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "TABLE_OVERFLOW_X" && d.block.as_deref() == Some("imbrique")),
        "{diagnostics:?}"
    );

    // Mot incassable plus large que sa cellule.
    let value = doc(json!([
        {"id": "tab", "type": "table", "columns": [{"width": "30mm"}, {"width": "1fr"}],
         "rows": [[
             {"blocks": [{"id": "p-cellule", "type": "paragraph",
                          "runs": [{"text": "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"}]}]},
             "voisin"
         ]]}
    ]));
    let (document, compiled) = compile(value);
    let diagnostics = audit(&document, &compiled.layout);
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "TEXT_OVERFLOW" && d.block.as_deref() == Some("p-cellule")),
        "{diagnostics:?}"
    );

    // Fond de cellule explicite illisible.
    let value = doc(json!([
        {"id": "tab", "type": "table", "columns": [{"width": "1fr"}],
         "rows": [[{"text": "illisible", "background": "#1c2430"}]]}
    ]));
    let (document, compiled) = compile(value);
    let diagnostics = audit(&document, &compiled.layout);
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "CONTRAST_TOO_LOW" && d.measure["pair"] == json!("cell_background")),
        "{diagnostics:?}"
    );
}

#[test]
fn image_en_cellule_trop_large_m46() {
    let value = doc(json!([
        {"id": "tab", "type": "table", "columns": [{"width": "40mm"}, {"width": "1fr"}],
         "rows": [[
             {"blocks": [{"id": "img-cellule", "type": "image",
                          "src": "examples/assets/banniere.png",
                          "alt": "Bannière", "width_mm": 80}]},
             "voisin"
         ]]}
    ]));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let document = parse_document(&value).unwrap();
    let compiled = pagette_backend_typst::compile(&document, &root).unwrap();
    let diagnostics = audit(&document, &compiled.layout);
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "IMAGE_TOO_LARGE" && d.block.as_deref() == Some("img-cellule")),
        "{diagnostics:?}"
    );
}
