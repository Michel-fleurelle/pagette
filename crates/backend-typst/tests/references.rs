//! Tests M4.7 : références rendues par Typst et mesurées par l'audit
//! (notes de bas de page en bas de page, notes de fin, légendes
//! numérotées, tables des figures/tableaux, renvois croisés).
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
        "schema": "pagette/0.1", "id": "references-test",
        "metadata": {"title": "Références", "lang": "fr"},
        "sections": [{"id": "main", "blocks": blocks}]
    })
}

#[test]
fn exemple_references_propre_et_notes_mesurees() {
    let value: serde_json::Value =
        serde_json::from_str(include_str!("../../../examples/references.json")).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let document = parse_document(&value).unwrap();
    let compiled = pagette_backend_typst::compile(&document, &root).unwrap();
    let diagnostics = audit(&document, &compiled.layout);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(score(&diagnostics), 100);
    assert_eq!(compiled.layout.pages, 2);

    // Zones de notes de bas de page mesurées : page 1 (intro,
    // para-notes, liste) et page 2 (cellule), en bas de page
    // (y > 230 mm sur A4 marges 20), hors fragments des blocs.
    let notes = &compiled.layout.notes;
    assert_eq!(notes.len(), 4, "{notes:?}");
    for note in notes {
        assert!(note.bbox_mm.y > 230.0, "note pas en bas de page : {note:?}");
        assert!(note.bbox_mm.bottom() <= 297.0 - 20.0 + 1.0, "{note:?}");
    }
    assert!(notes.iter().any(|n| n.block == "intro" && n.page == 1));
    assert!(notes
        .iter()
        .any(|n| n.block == "tab-details" && n.page == 2));
    // Le fragment du paragraphe porteur ne descend pas jusqu'à la note.
    let intro = &compiled.layout.blocks["intro"][0];
    assert!(intro.bbox_mm.bottom() < 200.0, "{intro:?}");
    // Tables des figures/tableaux mesurées comme blocs.
    assert!(compiled.layout.blocks.contains_key("table-figures"));
    assert!(compiled.layout.blocks.contains_key("table-tableaux"));
    assert!(compiled.layout.blocks.contains_key("notes-fin"));
}

#[test]
fn generation_notes_legendes_renvois() {
    let (document, compiled) = compile(doc(json!([
        {"id": "p", "type": "paragraph", "runs": [
            {"text": "Voir "},
            {"text": "", "cross_ref": {"target": "tab", "kind": "label_page"}},
            {"text": " et note"},
            {"text": "", "footnote": {"text": "Bas de page."}},
            {"text": " fin"},
            {"text": "", "endnote": {"text": "Note de fin."}},
            {"text": "."}
        ]},
        {"id": "tab", "type": "table", "caption": "Chiffres.",
         "caption_numbered": true,
         "columns": [{"width": "1fr"}], "rows": [["a"]]},
        {"id": "tf", "type": "caption_list", "kind": "tables"}
    ])));
    let diagnostics = audit(&document, &compiled.layout);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let src = &compiled.source;
    assert!(src.contains("#footnote[Bas de page.]"), "{src}");
    assert!(src.contains("#super[i]"), "marqueur de fin : {src}");
    assert!(src.contains("*Tableau 1* — Chiffres."), "{src}");
    assert!(
        src.contains("counter(page).at(<pagette-tab>)"),
        "page du renvoi résolue par Typst : {src}"
    );
    assert!(src.contains("#link(<pagette-tab>)"), "{src}");
    // Notes de fin auto-ajoutées sans bloc endnotes.
    assert!(src.contains("Notes de fin"), "{src}");
    assert!(compiled.layout.blocks.contains_key("pagette:endnotes"));
}

#[test]
fn renvoi_casse_visible_et_signale_sans_echec_compilation() {
    let (document, compiled) = compile(doc(json!([
        {"id": "p", "type": "paragraph", "runs": [
            {"text": "Renvoi "},
            {"text": "", "cross_ref": {"target": "absent", "kind": "label_page"}},
            {"text": " et lien "},
            {"text": "vers paragraphe", "link": "#q"},
            {"text": "."}
        ]},
        {"id": "q", "type": "paragraph", "runs": [{"text": "Cible paragraphe."}]}
    ])));
    // Le lien interne vers un non-titre compile (étiquette M4.7) ;
    // seul le renvoi cassé est signalé.
    let diagnostics = audit(&document, &compiled.layout);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].code, "LINK_BROKEN");
    assert_eq!(diagnostics[0].measure["kind"], json!("cross_ref"));
}

#[test]
fn note_longue_sans_faux_positif() {
    // Note longue qui se replie sur plusieurs lignes en bas de page :
    // ni veuve/orpheline du paragraphe, ni débordement.
    let long_note = "Une note de bas de page volontairement longue qui se replie \
                     sur plusieurs lignes en bas de la page, avec assez de texte \
                     pour occuper une zone de notes conséquente sans jamais \
                     déborder de la page ni fausser la géométrie du paragraphe \
                     porteur, qui reste court.";
    let (document, compiled) = compile(doc(json!([
        {"id": "p", "type": "paragraph", "runs": [
            {"text": "Paragraphe court avec une longue note"},
            {"text": "", "footnote": {"text": long_note}},
            {"text": "."}
        ]}
    ])));
    let diagnostics = audit(&document, &compiled.layout);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(compiled.layout.notes.len(), 1);
    assert!(compiled.layout.notes[0].bbox_mm.height > 10.0);
}
