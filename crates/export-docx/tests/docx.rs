//! Tests structurels M3 : sommaire natif, colonnes Word, fusions de
//! tableau, numérotation, signets et renvois dans le DOCX généré.
use std::collections::BTreeMap;
use std::path::Path;

use pagette_core::Document;
use serde_json::json;

/// Extrait les parties du zip « stored » produit par l'export.
fn parts(bytes: &[u8]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut i = 0usize;
    while i + 30 <= bytes.len() && &bytes[i..i + 4] == b"PK\x03\x04" {
        let size = u32::from_le_bytes(bytes[i + 18..i + 22].try_into().unwrap()) as usize;
        let name_len = u16::from_le_bytes(bytes[i + 26..i + 28].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(bytes[i + 28..i + 30].try_into().unwrap()) as usize;
        let name_start = i + 30;
        let data_start = name_start + name_len + extra_len;
        let name = String::from_utf8_lossy(&bytes[name_start..name_start + name_len]).into_owned();
        let data = String::from_utf8_lossy(&bytes[data_start..data_start + size]).into_owned();
        out.insert(name, data);
        i = data_start + size;
    }
    out
}

fn document(value: serde_json::Value) -> Document {
    serde_json::from_value(value).unwrap()
}

fn rich_document() -> Document {
    document(json!({
        "schema": "pagette/0.1",
        "id": "doc-m3",
        "metadata": {"title": "Document M3", "lang": "fr", "author": "pagette"},
        "theme": "rapport",
        "sections": [{
            "id": "corps",
            "header": {"text": "Document M3"},
            "footer": {"text": "{page}/{pages}"},
            "blocks": [
                {"id": "sommaire", "type": "toc", "depth": 2},
                {"id": "titre", "type": "heading", "level": 1, "text": "Premier chapitre"},
                {"id": "intro", "type": "paragraph", "runs": [
                    {"text": "Renvoi "},
                    {"text": "au tableau", "link": "#tab"},
                    {"text": " et lien "},
                    {"text": "externe", "link": "https://example.org"},
                    {"text": "."}
                ]},
                {"id": "liste-1", "type": "list", "ordered": true, "items": ["Un", "Deux"]},
                {"id": "sous-titre", "type": "heading", "level": 2, "text": "Détails"},
                {"id": "liste-2", "type": "list", "ordered": true, "items": ["Alpha", "Bêta"]},
                {"id": "cols", "type": "columns", "count": 2, "gutter_mm": 10, "blocks": [
                    {"id": "col-a", "type": "paragraph", "runs": [{"text": "Colonne A."}]},
                    {"id": "saut-col", "type": "column_break"},
                    {"id": "col-b", "type": "paragraph", "runs": [{"text": "Colonne B."}]}
                ]},
                {"id": "apres", "type": "paragraph", "runs": [{"text": "Après les colonnes."}]},
                {"id": "tab", "type": "table",
                 "columns": [{"width": "50mm"}, {"width": "1fr"}, {"width": "40mm", "align": "right"}],
                 "header": ["Produit", "Description", "Prix"],
                 "rows": [
                    [{"text": "Offre groupée", "colspan": 2}, "5 500"],
                    [{"text": "Fusion verticale", "rowspan": 2}, "Ligne 1", "100"],
                    ["Ligne 2", "200"]
                 ]},
                {"id": "note", "type": "callout", "kind": "warning", "text": "Attention."}
            ]
        }]
    }))
}

#[test]
fn sommaire_natif_champ_toc_et_pageref() {
    let pages: BTreeMap<String, usize> = [("titre".into(), 1), ("sous-titre".into(), 2)]
        .into_iter()
        .collect();
    let bytes = pagette_export_docx::export_docx(&rich_document(), Path::new("."), &pages).unwrap();
    let parts = parts(&bytes);
    let doc = &parts["word/document.xml"];
    // Champ TOC natif avec profondeur du modèle, résultat pré-rempli.
    assert!(doc.contains("TOC \\o \"1-2\" \\h \\z \\u"), "{doc}");
    assert!(doc.contains("w:pStyle w:val=\"TOCHeading\""));
    assert!(doc.contains("w:pStyle w:val=\"TOC1\""));
    assert!(doc.contains("w:pStyle w:val=\"TOC2\""));
    // Chaque entrée : lien vers le signet du titre + PAGEREF pré-rempli.
    assert_eq!(doc.matches("PAGEREF _Toc").count(), 2);
    assert!(doc.contains("<w:t>1</w:t>") && doc.contains("<w:t>2</w:t>"));
    assert_eq!(doc.matches("<w:bookmarkStart").count(), 3); // 2 titres + tableau visé
                                                            // Word propose de régénérer les champs à l'ouverture.
    assert!(parts["word/settings.xml"].contains("<w:updateFields w:val=\"true\"/>"));
    assert!(parts["word/styles.xml"].contains("w:styleId=\"TOC1\""));
    assert!(parts["word/styles.xml"].contains("w:leader=\"dot\""));
    assert!(parts["[Content_Types].xml"].contains("/word/settings.xml"));
}

#[test]
fn colonnes_word_sections_continues() {
    let bytes =
        pagette_export_docx::export_docx(&rich_document(), Path::new("."), &BTreeMap::new())
            .unwrap();
    let parts = parts(&bytes);
    let doc = &parts["word/document.xml"];
    // Tronçon 2 colonnes, gouttière 10 mm = 567 twips, sauts continus,
    // retour explicite à 1 colonne ensuite, saut de colonne explicite.
    assert!(doc.contains("<w:cols w:num=\"2\" w:space=\"567\""), "{doc}");
    assert!(doc.contains("<w:cols w:num=\"1\" w:space=\"0\"/>"));
    assert_eq!(doc.matches("<w:type w:val=\"continuous\"/>").count(), 2);
    assert!(doc.contains("<w:br w:type=\"column\"/>"));
    // En-tête/pied portés par chaque tronçon.
    assert_eq!(doc.matches("headerReference").count(), 3);
    assert_eq!(doc.matches("footerReference").count(), 3);
    // Champs de pagination avec résultat pré-rempli.
    let footer = &parts["word/footer1.xml"];
    assert!(footer.contains("PAGE") && footer.contains("NUMPAGES"));
    assert!(footer.contains("w:fldCharType=\"separate\""));
}

#[test]
fn tableau_fusions_largeurs_et_en_tete_repete() {
    let bytes =
        pagette_export_docx::export_docx(&rich_document(), Path::new("."), &BTreeMap::new())
            .unwrap();
    let parts = parts(&bytes);
    let doc = &parts["word/document.xml"];
    assert!(doc.contains("<w:tblHeader w:val=\"true\"/>"));
    assert!(doc.contains("<w:gridSpan w:val=\"2\"/>"));
    assert!(doc.contains("<w:vMerge w:val=\"restart\"/>"));
    // Continuation exigée par Word pour la cellule couverte par le rowspan.
    assert!(doc.contains("<w:vMerge/>"), "{doc}");
    // Largeurs résolues : 50 + (174-90) + 40 = 174 mm, aucune colonne à 0.
    assert!(!doc.contains("<w:gridCol w:w=\"0\"/>"));
    assert!(doc.contains(&format!(
        "<w:gridCol w:w=\"{}\"/>",
        (84.0_f64 * 1440.0 / 25.4).round() as i64
    )));
    // Encadré : fond, bordure gauche, marges internes.
    assert!(doc.contains("w:fill=\"FDF3E3\""));
    assert!(doc.contains("<w:tcMar>"));
}

#[test]
fn numerotation_redemarree_et_renvois() {
    let bytes =
        pagette_export_docx::export_docx(&rich_document(), Path::new("."), &BTreeMap::new())
            .unwrap();
    let parts = parts(&bytes);
    let doc = &parts["word/document.xml"];
    let numbering = &parts["word/numbering.xml"];
    // Deux listes ordonnées = deux instances, chacune redémarrant à 1.
    assert_eq!(numbering.matches("<w:num w:numId=").count(), 2);
    assert_eq!(
        numbering.matches("<w:startOverride w:val=\"1\"/>").count(),
        2
    );
    assert!(doc.contains("<w:numId w:val=\"1\"/>") && doc.contains("<w:numId w:val=\"2\"/>"));
    // Renvoi interne en ancre de signet, lien externe en relation.
    assert!(doc.contains("<w:hyperlink w:anchor=\"_Toc"));
    assert!(
        doc.contains("TargetMode=\"External\"")
            || parts["word/_rels/document.xml.rels"].contains("https://example.org")
    );
    assert!(parts["word/styles.xml"].contains("w:styleId=\"Hyperlink\""));
    // Police du thème, pas Calibri codé en dur.
    assert!(parts["word/styles.xml"].contains("Libertinus Serif"));
    assert!(!parts["word/styles.xml"].contains("Calibri"));
}

#[test]
fn sommaire_sans_titre_et_lien_casse() {
    let doc = document(json!({
        "schema": "pagette/0.1",
        "id": "doc-vide",
        "metadata": {"title": "Vide", "lang": "fr"},
        "sections": [{"id": "corps", "blocks": [
            {"id": "sommaire", "type": "toc"},
            {"id": "p", "type": "paragraph", "runs": [
                {"text": "lien mort", "link": "#inexistant"}
            ]}
        ]}]
    }));
    let bytes = pagette_export_docx::export_docx(&doc, Path::new("."), &BTreeMap::new()).unwrap();
    let parts = parts(&bytes);
    let xml = &parts["word/document.xml"];
    assert!(xml.contains("TOC \\o \"1-2\""));
    assert!(xml.contains("Aucun titre."));
    // Lien cassé : texte conservé, aucun lien mort émis.
    assert!(xml.contains("lien mort"));
    assert!(!xml.contains("w:anchor"));
}

#[test]
fn typographie_fine_m45() {
    let doc = document(json!({
        "schema": "pagette/0.1",
        "id": "doc-m45",
        "metadata": {"title": "Typographie M4.5", "lang": "fr"},
        "sections": [{"id": "corps", "blocks": [
            {"id": "justifie", "type": "paragraph", "align": "justify",
             "line_spacing": 1.5, "space_before_pt": 6, "space_after_pt": 10,
             "indent_left_mm": -4, "indent_right_mm": 12,
             "first_line_indent_mm": 8,
             "runs": [
                 {"text": "souligné", "underline": true},
                 {"text": " barré", "strikethrough": true},
                 {"text": " petites capitales", "small_caps": true},
                 {"text": " couleur", "color": "#1a4d99", "size_pt": 14,
                  "font": "DejaVu Sans Mono", "highlight": "#fff3b0"}
             ]},
            {"id": "suspendu", "type": "paragraph", "align": "left",
             "indent_left_mm": 6, "hanging_indent_mm": 10,
             "runs": [{"text": "Retrait suspendu."}]},
            {"id": "centre", "type": "paragraph", "align": "center",
             "runs": [{"text": "Centré."}]},
            {"id": "droite", "type": "paragraph", "align": "right",
             "runs": [{"text": "À droite."}]},
            {"id": "tabs", "type": "paragraph", "align": "left",
             "tab_stops": [
                 {"position_mm": 60, "align": "center"},
                 {"position_mm": 90, "align": "decimal", "leader": "hyphen"},
                 {"position_mm": 150, "align": "right", "leader": "dot"}
             ],
             "runs": [{"text": "Nom\tCentré\t1 240,50\t12"}]}
        ]}]
    }));
    let bytes = pagette_export_docx::export_docx(&doc, Path::new("."), &BTreeMap::new()).unwrap();
    let parts = parts(&bytes);
    let xml = &parts["word/document.xml"];
    // Alignements.
    for jc in ["both", "left", "center", "right"] {
        assert!(
            xml.contains(&format!("<w:jc w:val=\"{jc}\"/>")),
            "{jc} : {xml}"
        );
    }
    // Interligne 1,5 = 360, espaces en twips de point (6 pt = 120).
    assert!(
        xml.contains("w:before=\"120\" w:after=\"200\" w:line=\"360\" w:lineRule=\"auto\""),
        "{xml}"
    );
    // Retraits en twips (mm * 1440/25,4), négatif compris.
    let twips = |mm: f64| (mm * 1440.0 / 25.4).round() as i64;
    assert!(
        xml.contains(&format!(
            "<w:ind w:left=\"{}\" w:right=\"{}\" w:firstLine=\"{}\"/>",
            twips(-4.0),
            twips(12.0),
            twips(8.0)
        )),
        "{xml}"
    );
    assert!(
        xml.contains(&format!(
            "<w:ind w:left=\"{}\" w:hanging=\"{}\"/>",
            twips(6.0),
            twips(10.0)
        )),
        "{xml}"
    );
    // Taquets et tabulations.
    assert!(xml.contains(&format!(
        "<w:tabs><w:tab w:val=\"center\" w:pos=\"{}\"/><w:tab w:val=\"decimal\" w:leader=\"hyphen\" w:pos=\"{}\"/><w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"{}\"/></w:tabs>",
        twips(60.0),
        twips(90.0),
        twips(150.0)
    )), "{xml}");
    assert_eq!(xml.matches("<w:tab/>").count(), 3);
    // Formatage de run.
    for needle in [
        "<w:u w:val=\"single\"/>",
        "<w:strike/>",
        "<w:smallCaps/>",
        "<w:color w:val=\"1A4D99\"/>",
        "<w:sz w:val=\"28\"/>",
        "w:ascii=\"DejaVu Sans Mono\"",
        "<w:shd w:val=\"clear\" w:fill=\"FFF3B0\"/>",
    ] {
        assert!(xml.contains(needle), "{needle} : {xml}");
    }
    // Ordre OOXML : tabs avant spacing avant ind avant jc dans le pPr ;
    // smallCaps/strike avant color avant sz avant u avant shd dans le rPr.
    let pos = |needle: &str| xml.find(needle).unwrap();
    assert!(pos("<w:spacing") < pos("<w:ind"));
    assert!(pos("<w:ind") < pos("<w:jc w:val=\"both\"/>"));
    let tabs_para = &xml[pos("<w:tabs>")..];
    assert!(tabs_para.find("</w:tabs>").unwrap() < tabs_para.find("<w:jc").unwrap());
    assert!(pos("<w:smallCaps/>") < pos("<w:color"));
    assert!(pos("<w:strike/>") < pos("<w:color"));
    assert!(pos("<w:color") < pos("<w:sz"));
    assert!(pos("<w:sz") < pos("<w:shd"));
}

fn num_id_of(xml: &str, text: &str) -> String {
    // numId du paragraphe contenant ce texte (dernier numId avant lui).
    let pos = xml.find(&format!(">{text}<")).unwrap();
    let before = &xml[..pos];
    let start = before.rfind("<w:numId w:val=\"").unwrap() + "<w:numId w:val=\"".len();
    before[start..].split('"').next().unwrap().to_string()
}

#[test]
fn numerotation_formats_reprise_cases_m46() {
    let doc = document(json!({
        "schema": "pagette/0.1", "id": "listes-m46",
        "metadata": {"title": "Listes M4.6", "lang": "fr"},
        "sections": [{"id": "main", "blocks": [
            {"id": "alpha", "type": "list", "numbering": "lower_alpha_paren",
             "items": ["alpha-un", "alpha-deux"]},
            {"id": "majuscules", "type": "list", "numbering": "upper_alpha",
             "items": ["maj-un"]},
            {"id": "romain-bas", "type": "list", "numbering": "lower_roman_paren",
             "items": ["romain-un"]},
            {"id": "romain-haut", "type": "list", "numbering": "upper_roman",
             "items": ["romain-deux"]},
            {"id": "depart", "type": "list", "numbering": "decimal", "start": 4,
             "items": ["quatre", "cinq", "six"]},
            {"id": "interruption", "type": "paragraph",
             "runs": [{"text": "Interruption."}]},
            {"id": "reprise", "type": "list", "continue": true,
             "items": ["sept", "huit"]},
            {"id": "multi", "type": "list",
             "levels": ["decimal", "lower_alpha_paren", "lower_roman"],
             "multilevel": true,
             "items": [{"text": "chapitre", "items": [
                 {"text": "section", "items": ["point"]}]}]},
            {"id": "cocher", "type": "list", "checklist": true,
             "items": [{"text": "fait", "checked": true}, "a-faire"]}
        ]}]
    }));
    let bytes = pagette_export_docx::export_docx(&doc, Path::new("."), &BTreeMap::new()).unwrap();
    let parts = parts(&bytes);
    let numbering = &parts["word/numbering.xml"];
    let xml = &parts["word/document.xml"];
    for needle in [
        "<w:numFmt w:val=\"lowerLetter\"/>",
        "<w:numFmt w:val=\"upperLetter\"/>",
        "<w:numFmt w:val=\"lowerRoman\"/>",
        "<w:numFmt w:val=\"upperRoman\"/>",
        "<w:numFmt w:val=\"decimal\"/>",
        "<w:lvlText w:val=\"%1)\"/>",
        "<w:lvlText w:val=\"%1.\"/>",
        // Multi-niveaux complet et redémarrage des sous-niveaux.
        "<w:lvlText w:val=\"%1.%2)\"/>",
        "<w:lvlText w:val=\"%1.%2)%3.\"/>",
        "<w:lvlRestart w:val=\"1\"/>",
        // Départ à 4 porté par startOverride.
        "<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"4\"/></w:lvlOverride>",
        // Cases à cocher : symboles de liste dédiés.
        "<w:lvlText w:val=\"\u{2611}\"/>",
        "<w:lvlText w:val=\"\u{2610}\"/>",
        "Segoe UI Symbol",
    ] {
        assert!(numbering.contains(needle), "{needle} : {numbering}");
    }
    // Reprise : même instance de numérotation que la liste de départ,
    // comme « Continuer la numérotation » dans Word.
    assert_eq!(num_id_of(xml, "quatre"), num_id_of(xml, "sept"));
    assert_ne!(num_id_of(xml, "alpha-un"), num_id_of(xml, "quatre"));
    // Coché et décoché : deux instances distinctes.
    assert_ne!(num_id_of(xml, "fait"), num_id_of(xml, "a-faire"));
}

#[test]
fn tableaux_styles_bordures_fonds_m46() {
    let doc = document(json!({
        "schema": "pagette/0.1", "id": "tableaux-m46",
        "metadata": {"title": "Tableaux M4.6", "lang": "fr"},
        "sections": [{"id": "main", "blocks": [
            {"id": "zebre", "type": "table", "style": "banded",
             "header_row": true, "banded_rows": true, "total_row": true,
             "vertical_align": "center",
             "columns": [{"width": "1fr"}, {"width": "40mm", "align": "right"}],
             "header": ["Poste", "Montant"],
             "rows": [
                 ["Conception",
                  {"text": "100", "background": "#fff3b0",
                   "borders": {"bottom": {"style": "dashed", "width_pt": 1,
                                          "color": "#1a4d99"}}}],
                 [{"blocks": [
                      {"id": "p-cellule", "type": "paragraph",
                       "runs": [{"text": "Détail en bloc."}]},
                      {"id": "liste-cellule", "type": "list",
                       "numbering": "lower_alpha_paren", "items": ["point-a"]}
                  ]},
                  {"text": "200", "vertical_align": "bottom"}],
                 ["Total", "300"]
             ]},
            {"id": "minimal", "type": "table", "style": "minimal",
             "columns": [{"width": "1fr"}],
             "header": ["Titre minimal"],
             "rows": [[{"blocks": [
                 {"id": "imbrique", "type": "table", "style": "plain",
                  "header_row": false,
                  "columns": [{"width": "1fr"}, {"width": "1fr"}],
                  "rows": [["a", "b"]]}
             ]}]]},
            {"id": "grille", "type": "table",
             "columns": [{"width": "1fr"}], "rows": [["historique"]]}
        ]}]
    }));
    let bytes = pagette_export_docx::export_docx(&doc, Path::new("."), &BTreeMap::new()).unwrap();
    let parts = parts(&bytes);
    let xml = &parts["word/document.xml"];
    let styles = &parts["word/styles.xml"];
    for needle in [
        "<w:tblStyle w:val=\"PagetteBanded\"/>",
        "<w:tblStyle w:val=\"PagetteMinimal\"/>",
        "<w:tblStyle w:val=\"PagettePlain\"/>",
        "<w:tblStyle w:val=\"TableGrid\"/>",
        "w:firstRow=\"1\"",
        "w:lastRow=\"1\"",
        "<w:tblHeader w:val=\"true\"/>",
        // Bordures et fonds directs par cellule.
        "<w:tcBorders>",
        "w:val=\"dashed\"",
        "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFF3B0\"/>",
        "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"EEF3FA\"/>",
        "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"1A4D99\"/>",
        "<w:vAlign w:val=\"center\"/>",
        "<w:vAlign w:val=\"bottom\"/>",
        "Détail en bloc.",
        "point-a",
    ] {
        assert!(xml.contains(needle), "{needle} : {xml}");
    }
    // Quatre tableaux dont l'imbriqué ; liste numérotée dans une cellule.
    assert_eq!(xml.matches("<w:tbl>").count(), 4, "{xml}");
    assert!(!xml.contains("w:val=\"#"), "couleur OOXML sans # : {xml}");
    let cell_pos = xml.find("point-a").unwrap();
    assert!(xml[..cell_pos].contains("<w:numPr>"));
    // Définitions des styles prédéfinis avec formatage conditionnel.
    for needle in [
        "w:styleId=\"PagetteBanded\"",
        "w:styleId=\"PagetteMinimal\"",
        "w:styleId=\"PagettePlain\"",
        "<w:tblStylePr w:type=\"firstRow\">",
        "<w:tblStylePr w:type=\"band1Horz\">",
        "<w:tblStylePr w:type=\"lastRow\">",
    ] {
        assert!(styles.contains(needle), "{needle} : {styles}");
    }
}

#[test]
fn exemple_listes_tableaux_docx_m46() {
    let value: serde_json::Value =
        serde_json::from_str(include_str!("../../../examples/listes-tableaux.json")).unwrap();
    let doc = document(value);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let bytes = pagette_export_docx::export_docx(&doc, &root, &BTreeMap::new()).unwrap();
    let parts = parts(&bytes);
    let xml = &parts["word/document.xml"];
    let numbering = &parts["word/numbering.xml"];
    assert!(numbering.contains("<w:startOverride w:val=\"4\"/>"));
    assert_eq!(
        num_id_of(
            xml,
            "Étape quatre : la numérotation démarre au numéro demandé."
        ),
        num_id_of(xml, "Étape sept, reprise automatique.")
    );
    for needle in [
        "<w:tblStyle w:val=\"PagetteBanded\"/>",
        "<w:tblStyle w:val=\"PagetteMinimal\"/>",
        "<w:tblStyle w:val=\"PagettePlain\"/>",
        "w:val=\"dotted\"",
        "<w:vAlign w:val=\"center\"/>",
    ] {
        assert!(xml.contains(needle), "{needle}");
    }
}

#[test]
fn references_m47_notes_seq_ref() {
    let value: serde_json::Value =
        serde_json::from_str(include_str!("../../../examples/references.json")).unwrap();
    let document = document(value);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let pages: BTreeMap<String, usize> = [
        ("fig-banniere".into(), 1),
        ("tab-ventes".into(), 1),
        ("fig-schema".into(), 2),
        ("tab-details".into(), 2),
        ("section-chiffres".into(), 1),
    ]
    .into_iter()
    .collect();
    let bytes = pagette_export_docx::export_docx(&document, &root, &pages).unwrap();
    let parts = parts(&bytes);
    let doc = &parts["word/document.xml"];
    // Légendes : style Caption, champs SEQ par étiquette.
    assert!(doc.contains("<w:pStyle w:val=\"Caption\"/>"));
    for seq in [
        "SEQ Figure \\* ARABIC",
        "SEQ Tableau \\* ARABIC",
        "SEQ Schema \\* ARABIC",
    ] {
        assert!(doc.contains(seq), "SEQ absent : {seq}");
    }
    // Renvois : REF vers signets _Ref, PAGEREF vers signets _Toc.
    assert!(doc.contains("REF _Ref"), "REF absent");
    assert!(doc.contains("PAGEREF _Toc"), "PAGEREF absent");
    assert!(doc.contains(", page </w:t>"), "label_page hors champ");
    // Tables des figures/tableaux : champ TOC \c, style dédié.
    assert!(doc.contains("TOC \\c \"Figure\""), "table des figures");
    assert!(doc.contains("TOC \\c \"Tableau\""), "table des tableaux");
    assert!(doc.contains("<w:pStyle w:val=\"TableofFigures\"/>"));
    // Références de notes dans le corps, propriétés de section.
    assert_eq!(doc.matches("<w:footnoteReference").count(), 4);
    assert_eq!(doc.matches("<w:endnoteReference").count(), 2);
    assert!(doc.contains("<w:footnotePr>"));
    assert!(doc.contains("<w:endnotePr>"));
    assert!(doc.contains("w:val=\"lowerRoman\""));
    // Parties notes natives : séparateurs + notes, styles.
    let footnotes = &parts["word/footnotes.xml"];
    assert!(footnotes.contains("w:type=\"separator\""));
    assert!(footnotes.contains("Note de bas de page réelle"));
    assert!(footnotes.contains("Note ancrée dans une cellule"));
    assert!(footnotes.contains("<w:pStyle w:val=\"FootnoteText\"/>"));
    assert!(footnotes.contains("<w:footnoteRef/>"));
    let endnotes = &parts["word/endnotes.xml"];
    assert!(endnotes.contains("Note de fin regroupée"));
    assert!(endnotes.contains("<w:endnoteRef/>"));
    // Relations et types de contenu déclarés.
    let rels = &parts["word/_rels/document.xml.rels"];
    assert!(rels.contains("relationships/footnotes"));
    assert!(rels.contains("relationships/endnotes"));
    let types = &parts["[Content_Types].xml"];
    assert!(types.contains("/word/footnotes.xml"));
    assert!(types.contains("/word/endnotes.xml"));
    // Styles de notes définis.
    let styles = &parts["word/styles.xml"];
    for style in [
        "FootnoteText",
        "FootnoteReference",
        "EndnoteText",
        "EndnoteReference",
        "TableofFigures",
    ] {
        assert!(
            styles.contains(&format!("w:styleId=\"{style}\"")),
            "{style}"
        );
    }
}

#[test]
fn champs_natifs_m48() {
    let doc = document(json!({
        "schema": "pagette/0.1", "id": "champs-docx",
        "metadata": {"title": "Confirmation {{client}}", "author": "pagette",
                     "subject": "Sujet", "keywords": ["fusion"], "lang": "fr"},
        "variables": [
            {"name": "client", "type": "text", "required": true},
            {"name": "ville", "type": "text", "default": "Cotonou"},
            {"name": "total", "type": "currency", "currency": "XOF",
             "expression": "quantite * prix"},
            {"name": "quantite", "type": "integer", "default": 3},
            {"name": "prix", "type": "currency", "currency": "XOF", "default": 15000},
            {"name": "confirme", "type": "boolean", "default": true}
        ],
        "values": {"client": "Aïcha </w:t><w:instrText>MERGEFIELD pirate</w:instrText>"},
        "sections": [{"id": "main",
            "header": {"text": "Pour {{client}}"},
            "footer": {"text": "{page}/{pages}"},
            "blocks": [
                {"id": "p", "type": "paragraph", "runs": [
                    {"text": "", "field": {"kind": "title"}},
                    {"text": " "},
                    {"text": "", "field": {"kind": "author"}},
                    {"text": " "},
                    {"text": "", "field": {"kind": "date", "format": "long", "locale": "fr-FR", "value": "2026-12-20T14:30:00"}},
                    {"text": " "},
                    {"text": "", "field": {"kind": "time", "value": "2026-12-20T14:30:00"}},
                    {"text": " "},
                    {"text": "", "field": {"kind": "variable", "name": "client"}},
                    {"text": " "},
                    {"text": "", "field": {"kind": "merge_field", "name": "ville"}},
                    {"text": " "},
                    {"text": "", "field": {"kind": "if",
                        "condition": {"variable": "confirme", "operator": "eq", "value": true},
                        "then": "confirmée", "else": "en attente"}},
                    {"text": " page "},
                    {"text": "", "field": {"kind": "page"}},
                    {"text": "/"},
                    {"text": "", "field": {"kind": "pages"}},
                    {"text": " total {{total}}"}
                ]}
            ]}]
    }));
    let bytes = pagette_export_docx::export_docx(&doc, Path::new("."), &BTreeMap::new()).unwrap();
    let parts = parts(&bytes);
    let xml = &parts["word/document.xml"];
    for instruction in [
        "TITLE",
        "AUTHOR",
        "DATE \\@ \"dddd d MMMM yyyy\"",
        "TIME \\@ \"HH:mm\"",
        "DOCVARIABLE client",
        "MERGEFIELD ville \\* MERGEFORMAT",
        "IF \"true\" = \"true\" \"confirmée\" \"en attente\"",
        "PAGE",
        "NUMPAGES",
    ] {
        assert!(
            xml.contains(instruction),
            "instruction {instruction} absente : {xml}"
        );
    }
    // Résultats pré-remplis identiques à la résolution PDF.
    assert!(xml.contains("dimanche 20 décembre 2026"), "{xml}");
    assert!(xml.contains("45 000 FCFA"), "{xml}");
    assert!(!xml.contains("{{"), "{xml}");
    // Valeur hostile échappée : aucun OOXML injecté.
    assert!(!xml.contains("<w:instrText>MERGEFIELD pirate"), "{xml}");
    assert!(xml.contains("&lt;/w:t&gt;"), "{xml}");
    // DOCVARIABLE alimentées par settings.xml, calculées comprises.
    let settings = &parts["word/settings.xml"];
    assert!(settings.contains("<w:docVars>"), "{settings}");
    assert!(
        settings.contains("w:name=\"total\" w:val=\"45 000 FCFA\""),
        "{settings}"
    );
    assert!(
        settings.contains("w:name=\"ville\" w:val=\"Cotonou\""),
        "{settings}"
    );
    // En-tête substitué et échappé.
    assert!(parts["word/header1.xml"].contains("&lt;/w:t&gt;"));
}
