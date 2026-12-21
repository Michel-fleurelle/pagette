use pagette_core::audit::{audit, scaled_widths, score, BBox, Fragment, Layout};
use pagette_core::{parse_document, patch, validate_value};
use serde_json::json;
use std::collections::BTreeMap;

fn defective() -> serde_json::Value {
    serde_json::from_str(include_str!("../../../examples/rapport-defectueux.json")).unwrap()
}

#[test]
fn example_validates_with_legacy_schema() {
    assert!(validate_value(&defective()).is_empty());
}

#[test]
fn validation_errors_are_localized() {
    let mut doc = defective();
    doc["sections"][0]["blocks"][1]["id"] = json!("titre");
    doc["theme"] = json!("inconnu");
    let errors = validate_value(&doc);
    assert!(errors.iter().any(|e| e.path == "$.theme"));
    assert!(errors
        .iter()
        .any(|e| e.path.ends_with(".id") && e.message.contains("dupliqué")));
}

#[test]
fn scaled_widths_match_prototype() {
    let scaled = scaled_widths(&[Some(80.0), Some(55.0), Some(65.0)], 174.0).unwrap();
    assert_eq!(scaled, vec![Some(69.6), Some(47.9), Some(56.5)]);
}

#[test]
fn table_overflow_diagnostic_and_score() {
    let doc = parse_document(&defective()).unwrap();
    let mut blocks = BTreeMap::new();
    blocks.insert(
        "ventes".to_string(),
        vec![Fragment {
            page: 2,
            bbox_mm: BBox {
                x: 17.9,
                y: 38.8,
                width: 200.2,
                height: 34.1,
            },
        }],
    );
    let layout = Layout {
        pages: 3,
        page_width_mm: 210.0,
        page_height_mm: 297.0,
        blocks,
        ..Default::default()
    };
    let diagnostics = audit(&doc, &layout);
    let d = diagnostics
        .iter()
        .find(|d| d.code == "TABLE_OVERFLOW_X")
        .unwrap();
    assert_eq!(d.measure["overflow_mm"], json!(26.1));
    assert_eq!(d.page, Some(2));
    assert_eq!(score(&diagnostics), 75);
    let patch_ops = d.fixes[0].patch.clone().unwrap();
    assert_eq!(patch_ops[0]["width"], json!("69.6mm"));
    assert_eq!(patch_ops[2]["width"], json!("56.5mm"));
}

#[test]
fn patch_is_transactional_and_migrates_schema() {
    let doc = defective();
    let ops = vec![
        json!({"op": "set_table_column_width", "block": "ventes", "column": 0, "width": "69.6mm"}),
        json!({"op": "delete_block", "block": "inexistant"}),
    ];
    assert!(patch::apply_operations(&doc, &ops).is_err());
    assert_eq!(
        doc["sections"][0]["blocks"][9]["columns"][0]["width"],
        json!("80mm")
    );

    let (fixed, changes) = patch::apply_operations(&doc, &ops[..1]).unwrap();
    assert_eq!(fixed["schema"], json!("pagette/0.1"));
    assert_eq!(fixed["version"], json!(1));
    assert_eq!(changes[0]["from"], json!("80mm"));
    assert_eq!(changes[0]["to"], json!("69.6mm"));
}

#[test]
fn patch_operations_cover_spec_subset() {
    let doc = defective();
    let ops = vec![
        json!({"op": "insert_block", "after": "intro",
               "block": {"id": "note", "type": "callout", "kind": "note", "text": "Note."}}),
        json!({"op": "move_block", "block": "note", "after": "points"}),
        json!({"op": "replace_text", "block": "conclusion", "find": "Objectif 2027", "replace": "Objectif 2028"}),
        json!({"op": "add_table_row", "block": "ventes", "row": ["Nouveau", "10", "1000"]}),
        json!({"op": "set_theme", "theme": "cours"}),
        json!({"op": "delete_block", "block": "note"}),
    ];
    let (out, _) = patch::apply_operations(&doc, &ops).unwrap();
    assert!(validate_value(&out).is_empty());
}

#[test]
fn catalogue_coherent_avec_la_spec() {
    use pagette_core::{DIAGNOSTIC_CATALOGUE, DIAGNOSTIC_CODES};
    assert_eq!(DIAGNOSTIC_CATALOGUE.len(), 18);
    assert_eq!(DIAGNOSTIC_CODES.len(), 18);
    for (info, code) in DIAGNOSTIC_CATALOGUE.iter().zip(DIAGNOSTIC_CODES.iter()) {
        assert_eq!(info.code, *code);
        assert!(matches!(info.severity, "error" | "warning"));
    }
    let safe: Vec<&str> = DIAGNOSTIC_CATALOGUE
        .iter()
        .filter(|i| i.safe_fix)
        .map(|i| i.code)
        .collect();
    // Corrections sûres ★ de la spec §8.
    assert_eq!(
        safe,
        [
            "TABLE_OVERFLOW_X",
            "TEXT_OVERFLOW",
            "HEADING_ORPHAN",
            "WIDOW_ORPHAN_LINES",
            "TABLE_HEADER_NOT_REPEATED",
            "TABLE_ROW_SPLIT",
            "COLUMN_IMBALANCE",
            "IMAGE_TOO_LARGE",
            "TOC_STALE",
        ]
    );
}

#[test]
fn contraste_wcag_et_themes_fournis() {
    use pagette_core::contrast_ratio;
    let black_white = contrast_ratio("#000000", "#ffffff").unwrap();
    assert!((black_white - 21.0).abs() < 0.1, "{black_white}");
    assert!(contrast_ratio("#aaaaaa", "#ffffff").unwrap() < 4.5);
    // Les thèmes fournis ne déclenchent aucun CONTRAST_TOO_LOW.
    for theme in ["rapport", "lettre", "cours"] {
        let value = json!({
            "schema": "pagette/0.1", "id": "t", "version": 1,
            "metadata": {"title": "T", "lang": "fr"},
            "theme": theme,
            "sections": [{"id": "main", "blocks": [
                {"id": "p1", "type": "paragraph", "runs": [{"text": "Texte."}]}
            ]}]
        });
        let doc = parse_document(&value).unwrap();
        let diagnostics = audit(&doc, &Layout::default());
        assert!(
            diagnostics.iter().all(|d| d.code != "CONTRAST_TOO_LOW"),
            "thème {theme} : {diagnostics:?}"
        );
    }
    // Un jeton trop clair est signalé avec un patch applicable.
    let value = json!({
        "schema": "pagette/0.1", "id": "t", "version": 1,
        "metadata": {"title": "T", "lang": "fr"},
        "theme": {"name": "rapport", "muted": "#aaaaaa"},
        "sections": [{"id": "main", "blocks": [
            {"id": "p1", "type": "paragraph", "runs": [{"text": "Texte."}]}
        ]}]
    });
    let doc = parse_document(&value).unwrap();
    let diagnostics = audit(&doc, &Layout::default());
    let contrast: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "CONTRAST_TOO_LOW")
        .collect();
    assert_eq!(contrast.len(), 1);
    assert!(contrast[0].fixes[0].patch.is_some());
}

#[test]
fn validation_nouveaux_champs_m2() {
    let value = json!({
        "schema": "pagette/0.1", "id": "t", "version": 1,
        "metadata": {"title": "T", "lang": "fr"},
        "sections": [{"id": "main", "blocks": [
            {"id": "h1", "type": "heading", "level": 1, "text": "Titre",
             "keep_with_next": "non"},
            {"id": "sommaire", "type": "toc",
             "entries": [{"block": "h1", "title": "Titre", "page": 0}]}
        ]}]
    });
    let errors = validate_value(&value);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors.iter().any(|e| e.path.contains("keep_with_next")));
    assert!(errors.iter().any(|e| e.path.contains("entries")));
}

fn typo_document() -> serde_json::Value {
    json!({
        "schema": "pagette/0.1", "id": "typo", "version": 1,
        "metadata": {"title": "Typographie", "lang": "fr"},
        "sections": [{"id": "main", "blocks": [
            {"id": "titre", "type": "heading", "level": 1, "text": "Titre"},
            {"id": "p1", "type": "paragraph", "align": "justify",
             "line_spacing": 1.5, "space_before_pt": 6, "space_after_pt": 10,
             "indent_left_mm": -4, "indent_right_mm": 12,
             "first_line_indent_mm": 8,
             "tab_stops": [
                 {"position_mm": 60, "align": "center"},
                 {"position_mm": 150, "align": "right", "leader": "dot"}
             ],
             "runs": [
                 {"text": "Souligné", "underline": true},
                 {"text": " barré", "strikethrough": true},
                 {"text": " petites capitales", "small_caps": true},
                 {"text": " couleur", "color": "#1a4d99"},
                 {"text": " surligné", "highlight": "#fff3b0"},
                 {"text": " grand", "size_pt": 14},
                 {"text": " mono", "font": "DejaVu Sans Mono"}
             ]}
        ]}]
    })
}

#[test]
fn validation_typographie_m45() {
    assert!(validate_value(&typo_document()).is_empty());

    // Chaque champ invalide est localisé par son chemin JSON.
    let cases: Vec<(serde_json::Value, &str)> = vec![
        (json!("middle"), "align"),
        (json!(0.2), "line_spacing"),
        (json!(-1), "space_before_pt"),
        (json!(500), "space_after_pt"),
        (json!(-40), "indent_left_mm"),
        (json!(200), "indent_right_mm"),
        (json!(-2), "first_line_indent_mm"),
    ];
    for (value, key) in cases {
        let mut doc = typo_document();
        doc["sections"][0]["blocks"][1][key] = value;
        let errors = validate_value(&doc);
        assert!(
            errors.iter().any(|e| e.path.ends_with(key)),
            "{key} : {errors:?}"
        );
    }
    // Retrait de première ligne et retrait suspendu exclusifs.
    let mut doc = typo_document();
    doc["sections"][0]["blocks"][1]["hanging_indent_mm"] = json!(10);
    assert!(validate_value(&doc)
        .iter()
        .any(|e| e.path.ends_with("hanging_indent_mm")));
    // Taquets non triés, alignement et leader inconnus, position nulle.
    let mut doc = typo_document();
    doc["sections"][0]["blocks"][1]["tab_stops"] = json!([
        {"position_mm": 100}, {"position_mm": 50}
    ]);
    assert!(validate_value(&doc)
        .iter()
        .any(|e| e.path.contains("tab_stops[1].position_mm")));
    let mut doc = typo_document();
    doc["sections"][0]["blocks"][1]["tab_stops"] =
        json!([{"position_mm": 0, "align": "bar", "leader": "wave"}]);
    let errors = validate_value(&doc);
    assert_eq!(errors.len(), 3, "{errors:?}");
    // Runs : couleur, taille, police, booléen, sup+sub.
    let mut doc = typo_document();
    doc["sections"][0]["blocks"][1]["runs"] = json!([
        {"text": "x", "color": "red", "highlight": "#fff", "size_pt": 200,
         "font": "", "underline": "oui", "sup": true, "sub": true}
    ]);
    let errors = validate_value(&doc);
    for key in ["color", "highlight", "size_pt", "font", "underline", "sub"] {
        assert!(
            errors.iter().any(|e| e.path.ends_with(key)),
            "{key} : {errors:?}"
        );
    }
}

#[test]
fn patch_formats_m45() {
    let doc = typo_document();
    let ops = vec![
        json!({"op": "set_paragraph_format", "block": "p1",
               "format": {"align": "center", "line_spacing": 2, "indent_left_mm": null}}),
        json!({"op": "set_run_format", "block": "p1", "run": 0,
               "format": {"underline": false, "color": "#17603a", "size_pt": 12}}),
        // Titre en texte simple : le run unique est matérialisé.
        json!({"op": "set_run_format", "block": "titre", "run": 0,
               "format": {"small_caps": true}}),
    ];
    let (out, changes) = patch::apply_operations(&doc, &ops).unwrap();
    assert!(validate_value(&out).is_empty(), "{out}");
    let p1 = &out["sections"][0]["blocks"][1];
    assert_eq!(p1["align"], json!("center"));
    assert_eq!(p1["line_spacing"], json!(2));
    assert!(p1.get("indent_left_mm").is_none(), "null retire le champ");
    assert!(
        p1["runs"][0].get("underline").is_none(),
        "false retire le champ"
    );
    assert_eq!(p1["runs"][0]["color"], json!("#17603a"));
    assert_eq!(
        out["sections"][0]["blocks"][0]["runs"][0]["small_caps"],
        json!(true)
    );
    assert_eq!(changes.len(), 3);
    // Erreurs : champ inconnu, bloc non-paragraphe, run hors limites.
    for op in [
        json!({"op": "set_paragraph_format", "block": "p1", "format": {"couleur": "rouge"}}),
        json!({"op": "set_paragraph_format", "block": "titre", "format": {"align": "left"}}),
        json!({"op": "set_run_format", "block": "p1", "run": 99, "format": {"bold": true}}),
        json!({"op": "set_run_format", "block": "p1", "run": 0, "format": {"text": "x"}}),
    ] {
        assert!(patch::apply_operations(&doc, &[op]).is_err());
    }
}

#[test]
fn contraste_couleurs_de_run_m45() {
    let doc_with = |runs: serde_json::Value| {
        let value = json!({
            "schema": "pagette/0.1", "id": "t", "version": 1,
            "metadata": {"title": "T", "lang": "fr"},
            "sections": [{"id": "main", "blocks": [
                {"id": "p1", "type": "paragraph", "runs": runs}
            ]}]
        });
        parse_document(&value).unwrap()
    };
    let contrast = |doc: &pagette_core::Document| {
        audit(doc, &Layout::default())
            .into_iter()
            .filter(|d| d.code == "CONTRAST_TOO_LOW")
            .collect::<Vec<_>>()
    };
    // Couleur trop claire sur blanc : localisée au bloc, patch fourni.
    let diags = contrast(&doc_with(json!([{"text": "pâle", "color": "#aaaaaa"}])));
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].block.as_deref(), Some("p1"));
    assert_eq!(diags[0].measure["pair"], json!("run"));
    assert!(diags[0].fixes[0].patch.is_some());
    // Couleur lisible et surlignage pâle sous texte foncé : rien.
    assert!(contrast(&doc_with(json!([
        {"text": "bleu", "color": "#1a4d99"},
        {"text": "surligné", "highlight": "#fff3b0"}
    ])))
    .is_empty());
    // Surlignage foncé sous le texte du thème : signalé.
    assert_eq!(
        contrast(&doc_with(json!([{"text": "x", "highlight": "#1c2430"}]))).len(),
        1
    );
    // Grand texte : seuil 3:1 (#8a8a8a ≈ 3,4:1 passe en 18 pt, échoue en 11).
    assert!(contrast(&doc_with(json!([
        {"text": "grand", "color": "#8a8a8a", "size_pt": 18}
    ])))
    .is_empty());
    assert_eq!(
        contrast(&doc_with(json!([{"text": "petit", "color": "#8a8a8a"}]))).len(),
        1
    );
}

#[test]
fn police_de_run_manquante_m45() {
    use pagette_core::audit::{FontMeasure, RunFontMissing};
    let value = json!({
        "schema": "pagette/0.1", "id": "t", "version": 1,
        "metadata": {"title": "T", "lang": "fr"},
        "sections": [{"id": "main", "blocks": [
            {"id": "p1", "type": "paragraph", "runs": [
                {"text": "x", "font": "Police Inexistante"}
            ]}
        ]}]
    });
    let doc = parse_document(&value).unwrap();
    let layout = Layout {
        fonts: FontMeasure {
            requested: "Libertinus Serif".into(),
            available: vec!["Libertinus Serif".into()],
            missing_family: false,
            glyph_missing: Vec::new(),
            missing_run_fonts: vec![RunFontMissing {
                block: "p1".into(),
                family: "Police Inexistante".into(),
            }],
        },
        ..Default::default()
    };
    let diags: Vec<_> = audit(&doc, &layout)
        .into_iter()
        .filter(|d| d.code == "FONT_MISSING")
        .collect();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].block.as_deref(), Some("p1"));
    assert_eq!(diags[0].measure["scope"], json!("run"));
    let patch_ops = diags[0].fixes[0].patch.clone().unwrap();
    assert_eq!(
        patch_ops[0]["fields"]["runs"][0]["font"],
        json!("Libertinus Serif")
    );
}

fn listes_tableaux_document() -> serde_json::Value {
    serde_json::from_str(include_str!("../../../examples/listes-tableaux.json")).unwrap()
}

#[test]
fn listes_tableaux_m46_modele_et_resolution() {
    use pagette_core::model::{cell_presentation, table_cell_positions, ListKind};
    let value = listes_tableaux_document();
    assert!(
        validate_value(&value).is_empty(),
        "{:?}",
        validate_value(&value)
    );
    let doc = parse_document(&value).unwrap();
    // Blocs de cellule visibles dans le parcours du document.
    let ids: Vec<&str> = doc.iter_blocks().iter().map(|b| b.id.as_str()).collect();
    for id in [
        "cellule-conception",
        "cellule-livrables",
        "cellule-image",
        "tableau-imbrique",
    ] {
        assert!(ids.contains(&id), "{id} absent de {ids:?}");
    }
    // Numérotation résolue : formats, départ, reprise héritée, cases.
    let lists = doc.resolved_lists();
    assert_eq!(lists["liste-alpha"].levels, vec!["lower_alpha_paren"; 3]);
    assert_eq!(lists["liste-depart"].start, 4);
    assert_eq!(lists["liste-reprise"].start, 7, "reprise après 4, 5, 6");
    assert_eq!(
        lists["liste-reprise"].continue_of.as_deref(),
        Some("liste-depart")
    );
    assert_eq!(
        lists["liste-reprise"].levels,
        vec!["decimal"; 3],
        "format hérité"
    );
    assert!(lists["liste-multiniveau"].multilevel);
    assert_eq!(
        lists["liste-multiniveau"].levels,
        vec!["decimal", "lower_alpha_paren", "lower_roman"]
    );
    assert_eq!(lists["liste-cocher"].kind, ListKind::Checklist);
    assert_eq!(lists["liste-romaine"].levels, vec!["upper_roman"; 3]);

    // Présentation de cellule partagée : ligne de titre accentuée,
    // zébrage, fond explicite, ligne de total en gras.
    let theme = doc.theme.resolve();
    let table = doc.block("tableau-principal").unwrap();
    let (columns, header, rows) = match &table.kind {
        pagette_core::model::BlockKind::Table {
            columns,
            header,
            rows,
            ..
        } => (columns, header, rows),
        _ => panic!("tableau attendu"),
    };
    let positions = table_cell_positions(columns, header, rows);
    let header_pres =
        cell_presentation(&theme, table, &positions[0][0], positions.len(), rows.len());
    assert_eq!(header_pres.fill.as_deref(), Some(theme.accent.as_str()));
    assert_eq!(header_pres.text_color.as_deref(), Some("#ffffff"));
    assert!(header_pres.bold);
    // Première ligne de données zébrée (surface), fond explicite du montant.
    let banded = cell_presentation(&theme, table, &positions[1][0], positions.len(), rows.len());
    assert_eq!(banded.fill.as_deref(), Some(theme.surface.as_str()));
    let amount = cell_presentation(&theme, table, &positions[1][2], positions.len(), rows.len());
    assert_eq!(amount.fill.as_deref(), Some("#fff3b0"));
    assert!(amount.explicit_background);
    assert_eq!(amount.borders[2].style, "dashed", "bordure basse déclarée");
    assert_eq!(amount.vertical_align, "center");
    // Ligne de total : gras et filet supérieur renforcé.
    let total = cell_presentation(
        &theme,
        table,
        positions.last().unwrap().first().unwrap(),
        positions.len(),
        rows.len(),
    );
    assert!(total.bold);
    assert_eq!(total.borders[0].width_pt, 1.0);
}

#[test]
fn validation_listes_tableaux_m46() {
    let base = listes_tableaux_document();
    let block = |doc: &serde_json::Value, id: &str| -> usize {
        doc["sections"][0]["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .position(|b| b["id"] == id)
            .unwrap()
    };
    let expect_path = |doc: &serde_json::Value, suffix: &str| {
        let errors = validate_value(doc);
        assert!(
            errors.iter().any(|e| e.path.ends_with(suffix)),
            "{suffix} : {errors:?}"
        );
    };
    // Format inconnu, levels+numbering, départ hors bornes/exclusif.
    let mut doc = base.clone();
    let i = block(&doc, "liste-alpha");
    doc["sections"][0]["blocks"][i]["numbering"] = json!("hexadecimal");
    expect_path(&doc, ".numbering");
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["levels"] = json!(["decimal"]);
    expect_path(&doc, ".levels");
    let mut doc = base.clone();
    let i = block(&doc, "liste-depart");
    doc["sections"][0]["blocks"][i]["start"] = json!(0);
    expect_path(&doc, ".start");
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["continue"] = json!(true);
    expect_path(&doc, ".start");
    // Reprise : cible absente, format différent, aucune précédente.
    let mut doc = base.clone();
    let i = block(&doc, "liste-reprise");
    doc["sections"][0]["blocks"][i]["continue"] = json!(false);
    doc["sections"][0]["blocks"][i]["continue_from"] = json!("inexistante");
    expect_path(&doc, ".continue_from");
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["numbering"] = json!("lower_alpha");
    expect_path(&doc, ".numbering");
    let mut doc = base.clone();
    let first = block(&doc, "liste-alpha");
    doc["sections"][0]["blocks"][first] = json!({
        "id": "liste-alpha", "type": "list", "continue": true, "items": ["x"]
    });
    expect_path(&doc, ".continue");
    // Liste à cocher exclusive, checked hors checklist.
    let mut doc = base.clone();
    let i = block(&doc, "liste-cocher");
    doc["sections"][0]["blocks"][i]["numbering"] = json!("decimal");
    expect_path(&doc, ".checklist");
    let mut doc = base.clone();
    let i = block(&doc, "liste-alpha");
    doc["sections"][0]["blocks"][i]["items"][0] = json!({"text": "x", "checked": true});
    expect_path(&doc, ".checked");
    // Tableau : style, alignement vertical, bordures, fond.
    let mut doc = base.clone();
    let i = block(&doc, "tableau-principal");
    doc["sections"][0]["blocks"][i]["style"] = json!("rainbow");
    expect_path(&doc, ".style");
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["vertical_align"] = json!("middle");
    expect_path(&doc, ".vertical_align");
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["borders"] =
        json!({"style": "double", "width_pt": 99, "color": "rouge"});
    let errors = validate_value(&doc);
    for suffix in [".borders.style", ".borders.width_pt", ".borders.color"] {
        assert!(
            errors.iter().any(|e| e.path.ends_with(suffix)),
            "{suffix} : {errors:?}"
        );
    }
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["rows"][0][2]["background"] = json!("#fff");
    expect_path(&doc, ".background");
    // Cellule riche : blocks exclusif, type non admis, rowspan excessif.
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["rows"][0][1]["text"] = json!("doublon");
    expect_path(&doc, ".blocks");
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["rows"][0][1]["blocks"][0] =
        json!({"id": "titre-cellule", "type": "heading", "level": 2, "text": "Non"});
    expect_path(&doc, ".type");
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["rows"][0][0] = json!({"text": "x", "rowspan": 99});
    expect_path(&doc, ".rowspan");
    // Ligne incomplète sans couverture rowspan : compte exact exigé.
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["rows"][1] = json!(["une seule cellule"]);
    let errors = validate_value(&doc);
    assert!(
        errors.iter().any(|e| e.path.ends_with("rows[1]")),
        "{errors:?}"
    );
}

#[test]
fn patch_listes_tableaux_m46() {
    let doc = listes_tableaux_document();
    let ops = vec![
        json!({"op": "set_list_format", "block": "liste-alpha",
               "format": {"numbering": "upper_alpha"}}),
        json!({"op": "set_table_format", "block": "tableau-principal",
               "format": {"style": "grid", "banded_rows": false}}),
        json!({"op": "set_cell_format", "block": "tableau-principal",
               "row": 0, "cell": 0,
               "format": {"background": "#eef3fa", "vertical_align": "bottom"}}),
        json!({"op": "set_list_item_checked", "block": "liste-cocher",
               "item": [2], "checked": true}),
        // Bloc de cellule adressable : mise à jour et insertion après.
        json!({"op": "update_block", "block": "cellule-conception",
               "fields": {"align": "left"}}),
        json!({"op": "insert_block", "after": "cellule-livrables",
               "block": {"id": "cellule-note", "type": "paragraph",
                         "runs": [{"text": "Note ajoutée en cellule."}]}}),
    ];
    let (out, changes) = patch::apply_operations(&doc, &ops).unwrap();
    assert!(
        validate_value(&out).is_empty(),
        "{:?}",
        validate_value(&out)
    );
    assert_eq!(changes.len(), 6);
    let text = serde_json::to_string(&out).unwrap();
    assert!(text.contains("\"upper_alpha\""));
    assert!(text.contains("cellule-note"));
    // Décocher retire le champ (forme canonique).
    let (out, _) = patch::apply_operations(
        &out,
        &[
            json!({"op": "set_list_item_checked", "block": "liste-cocher",
                  "item": [0], "checked": false}),
        ],
    )
    .unwrap();
    assert!(validate_value(&out).is_empty());
    // Erreurs : champ inconnu, mauvais type de bloc, chemin d'item faux.
    for op in [
        json!({"op": "set_list_format", "block": "liste-alpha", "format": {"couleur": "rouge"}}),
        json!({"op": "set_table_format", "block": "liste-alpha", "format": {"style": "plain"}}),
        json!({"op": "set_cell_format", "block": "tableau-principal", "row": 99, "cell": 0,
               "format": {"background": "#ffffff"}}),
        json!({"op": "set_list_item_checked", "block": "liste-cocher", "item": [9], "checked": true}),
    ] {
        assert!(
            patch::apply_operations(&doc, std::slice::from_ref(&op)).is_err(),
            "{op}"
        );
    }
}

#[test]
fn contraste_fond_cellule_m46() {
    let doc_with = |cell: serde_json::Value| {
        let value = json!({
            "schema": "pagette/0.1", "id": "t", "version": 1,
            "metadata": {"title": "T", "lang": "fr"},
            "sections": [{"id": "main", "blocks": [
                {"id": "tab", "type": "table",
                 "columns": [{"width": "1fr"}],
                 "rows": [[cell]]}
            ]}]
        });
        assert!(
            validate_value(&value).is_empty(),
            "{:?}",
            validate_value(&value)
        );
        parse_document(&value).unwrap()
    };
    let contrast = |doc: &pagette_core::Document| {
        audit(doc, &Layout::default())
            .into_iter()
            .filter(|d| d.code == "CONTRAST_TOO_LOW")
            .collect::<Vec<_>>()
    };
    // Fond explicite foncé sous le texte du thème : jugé même sans
    // couleur de run, paire cell_background.
    let diags = contrast(&doc_with(
        json!({"text": "illisible", "background": "#1c2430"}),
    ));
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].block.as_deref(), Some("tab"));
    assert_eq!(diags[0].measure["pair"], json!("cell_background"));
    assert_eq!(diags[0].measure["explicit_background"], json!(true));
    // Fond clair sous texte du thème, fond foncé sous texte blanc : rien.
    assert!(contrast(&doc_with(
        json!({"text": "lisible", "background": "#fff3b0"})
    ))
    .is_empty());
    assert!(contrast(&doc_with(json!({
        "runs": [{"text": "blanc", "color": "#ffffff"}], "background": "#1a4d99"
    })))
    .is_empty());
    // Bloc interne sur fond explicite de cellule : jugé aussi.
    let diags = contrast(&doc_with(json!({
        "background": "#1c2430",
        "blocks": [{"id": "p-cellule", "type": "paragraph",
                    "runs": [{"text": "illisible en bloc"}]}]
    })));
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].block.as_deref(), Some("p-cellule"));
}

fn references_document() -> serde_json::Value {
    serde_json::from_str(include_str!("../../../examples/references.json")).unwrap()
}

#[test]
fn references_m47_modele_et_resolution() {
    use pagette_core::model::roman_lower;
    let value = references_document();
    assert!(
        validate_value(&value).is_empty(),
        "{:?}",
        validate_value(&value)
    );
    let doc = parse_document(&value).unwrap();
    // Compteurs par étiquette : Figure, Tableau, Schéma séparés.
    let captions = doc.resolved_captions();
    assert_eq!(captions["fig-banniere"].label_text(), "Figure 1");
    assert_eq!(captions["fig-banniere"].position, "below");
    assert_eq!(captions["tab-ventes"].label_text(), "Tableau 1");
    assert_eq!(captions["tab-ventes"].position, "above");
    assert_eq!(captions["tab-details"].label_text(), "Tableau 2");
    assert_eq!(captions["fig-schema"].label_text(), "Schéma 1");
    assert_eq!(
        captions["fig-banniere"].full_text(),
        "Figure 1 — Bannière de démonstration, légende numérotée automatiquement."
    );
    // Tables des figures/tableaux : ordre du document.
    let figures: Vec<String> = doc
        .caption_entries("figures")
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(figures, ["fig-banniere", "fig-schema"]);
    let tables: Vec<String> = doc
        .caption_entries("tables")
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(tables, ["tab-ventes", "tab-details"]);
    // Notes dans l'ordre de rendu, cellule de tableau comprise.
    assert_eq!(doc.footnotes().len(), 4);
    assert_eq!(doc.footnotes()[3].0, "tab-details");
    assert_eq!(doc.endnotes().len(), 2);
    assert_eq!(roman_lower(1), "i");
    assert_eq!(roman_lower(4), "iv");
    assert_eq!(roman_lower(9), "ix");
    assert_eq!(roman_lower(14), "xiv");
}

#[test]
fn validation_references_m47() {
    let base = references_document();
    let block = |doc: &serde_json::Value, id: &str| -> usize {
        doc["sections"][0]["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .position(|b| b["id"] == id)
            .unwrap()
    };
    // Note vide, note imbriquée, lien dans une note.
    let mut doc = base.clone();
    let i = block(&doc, "intro");
    doc["sections"][0]["blocks"][i]["runs"][1]["footnote"] = json!({"text": "  "});
    assert!(validate_value(&doc)
        .iter()
        .any(|e| e.path.ends_with(".footnote")));
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["runs"][1]["footnote"] =
        json!({"runs": [{"text": "x", "footnote": {"text": "y"}}]});
    assert!(validate_value(&doc)
        .iter()
        .any(|e| e.message.contains("imbriquée")));
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["runs"][1]["footnote"] =
        json!({"runs": [{"text": "x", "link": "https://example.org"}]});
    assert!(validate_value(&doc)
        .iter()
        .any(|e| e.message.contains("Lien dans une note")));
    // Renvoi : kind inconnu, texte non vide, lien exclusif.
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["runs"][7]["cross_ref"]["kind"] = json!("numero");
    assert!(validate_value(&doc)
        .iter()
        .any(|e| e.path.ends_with(".cross_ref.kind")));
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["runs"][7]["text"] = json!("Figure 1");
    assert!(validate_value(&doc)
        .iter()
        .any(|e| e.message.contains("texte d'un renvoi")));
    let mut doc = base.clone();
    doc["sections"][0]["blocks"][i]["runs"][7]["link"] = json!("#fig-banniere");
    assert!(validate_value(&doc)
        .iter()
        .any(|e| e.message.contains("exclusifs")));
    // Légende : position inconnue, label + numbered false.
    let mut doc = base.clone();
    let f = block(&doc, "fig-banniere");
    doc["sections"][0]["blocks"][f]["caption_position"] = json!("dessous");
    assert!(validate_value(&doc)
        .iter()
        .any(|e| e.path.ends_with(".caption_position")));
    let mut doc = base.clone();
    let f = block(&doc, "fig-schema");
    doc["sections"][0]["blocks"][f]["caption_numbered"] = json!(false);
    assert!(validate_value(&doc)
        .iter()
        .any(|e| e.message.contains("implique une légende numérotée")));
    // Table des légendes : kind inconnu.
    let mut doc = base.clone();
    let t = block(&doc, "table-figures");
    doc["sections"][0]["blocks"][t]["kind"] = json!("illustrations");
    assert!(validate_value(&doc)
        .iter()
        .any(|e| e.path.ends_with(".kind")));
}

#[test]
fn patch_references_m47() {
    let doc = references_document();
    let ops = vec![
        json!({"op": "set_caption", "block": "tab-ventes",
               "format": {"caption_position": "below"}}),
        json!({"op": "set_note", "block": "para-fin", "run": 0,
               "kind": "footnote", "note": {"text": "Note ajoutée par patch."}}),
        json!({"op": "set_cross_ref", "block": "para-fin", "run": 2,
               "cross_ref": {"target": "tab-ventes", "kind": "label"}}),
        json!({"op": "set_note", "block": "intro", "run": 3,
               "kind": "endnote", "note": null}),
    ];
    let (out, changes) = patch::apply_operations(&doc, &ops).unwrap();
    assert_eq!(changes.len(), 4);
    assert!(
        validate_value(&out).is_empty(),
        "{:?}",
        validate_value(&out)
    );
    let parsed = parse_document(&out).unwrap();
    assert_eq!(parsed.resolved_captions()["tab-ventes"].position, "below");
    assert_eq!(parsed.footnotes().len(), 5);
    assert_eq!(parsed.endnotes().len(), 1);
    // set_caption sur un paragraphe : refusé.
    let bad = vec![json!({"op": "set_caption", "block": "intro",
                          "format": {"caption": "x"}})];
    assert!(patch::apply_operations(&doc, &bad).is_err());
    // set_note kind inconnu : refusé.
    let bad = vec![json!({"op": "set_note", "block": "intro", "run": 0,
                          "kind": "marge", "note": {"text": "x"}})];
    assert!(patch::apply_operations(&doc, &bad).is_err());
}

#[test]
fn audit_renvois_casses_et_table_perimee_m47() {
    // Renvois cassés : cible absente, cible non numérotée, cible sans texte.
    let value = json!({
        "schema": "pagette/0.1", "id": "renvois",
        "metadata": {"title": "Renvois"},
        "sections": [{"id": "main", "blocks": [
            {"id": "p", "type": "paragraph", "runs": [
                {"text": "a "},
                {"text": "", "cross_ref": {"target": "absent", "kind": "label"}},
                {"text": " b "},
                {"text": "", "cross_ref": {"target": "img", "kind": "label"}},
                {"text": " c "},
                {"text": "", "cross_ref": {"target": "p", "kind": "text"}},
                {"text": " d "},
                {"text": "", "cross_ref": {"target": "img", "kind": "page"}}
            ]},
            {"id": "img", "type": "image", "src": "assets/banniere.png",
             "alt": "bannière", "caption": "Libre, non numérotée."},
            {"id": "tf", "type": "caption_list", "kind": "figures",
             "entries": [{"block": "img", "title": "Figure 1 — Libre", "page": 1}]}
        ]}]
    });
    assert!(validate_value(&value).is_empty());
    let doc = parse_document(&value).unwrap();
    let mut blocks = BTreeMap::new();
    for id in ["p", "img", "tf"] {
        blocks.insert(
            id.to_string(),
            vec![Fragment {
                page: 1,
                bbox_mm: BBox {
                    x: 18.0,
                    y: 20.0,
                    width: 100.0,
                    height: 10.0,
                },
            }],
        );
    }
    let layout = Layout {
        pages: 1,
        page_width_mm: 210.0,
        page_height_mm: 297.0,
        blocks,
        ..Default::default()
    };
    let diagnostics = audit(&doc, &layout);
    let broken: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d.code == "LINK_BROKEN")
        .map(|d| d.measure["reason"].as_str().unwrap())
        .collect();
    assert_eq!(
        broken,
        [
            "cross_ref_target_missing",
            "cross_ref_target_not_numbered",
            "cross_ref_target_without_text"
        ],
        "le renvoi page vers un bloc existant est valide"
    );
    // Table des figures périmée : aucune légende numérotée, instantané faux.
    let stale = diagnostics
        .iter()
        .find(|d| d.code == "TOC_STALE")
        .expect("TOC_STALE attendu");
    assert_eq!(stale.measure["list_kind"], json!("figures"));
    assert_eq!(stale.measure["actual_entries"], json!([]));
    assert!(stale.fixes[0].safe);
}

/// M5 : l'énumération `diagnostic.code` du schéma publié doit être
/// exactement le catalogue émis par le moteur (même ordre). Régression
/// du ré-audit M4.8 : VARIABLE_UNRESOLVED émis mais absent du schéma.
#[test]
fn schema_diagnostic_codes_match_catalogue() {
    let schema: serde_json::Value = serde_json::from_str(pagette_core::SCHEMA_JSON).unwrap();
    let codes: Vec<&str> = schema["$defs"]["diagnostic"]["properties"]["code"]["enum"]
        .as_array()
        .expect("diagnostic.code.enum absent du schéma")
        .iter()
        .map(|v| v.as_str().expect("code non textuel dans le schéma"))
        .collect();
    assert_eq!(
        codes,
        pagette_core::DIAGNOSTIC_CODES.to_vec(),
        "schéma pagette/0.1 et catalogue moteur divergent"
    );
    // Le catalogue détaillé (pagette diagnostics) suit le même ordre.
    let catalogue: Vec<&str> = pagette_core::DIAGNOSTIC_CATALOGUE
        .iter()
        .map(|d| d.code)
        .collect();
    assert_eq!(catalogue, pagette_core::DIAGNOSTIC_CODES.to_vec());
    assert_eq!(codes.len(), 18);
    assert!(codes.contains(&"VARIABLE_UNRESOLVED"));
}

/// Même verrou pour les opérations de patch du schéma vs le moteur.
#[test]
fn schema_patch_operations_match_engine() {
    let schema: serde_json::Value = serde_json::from_str(pagette_core::SCHEMA_JSON).unwrap();
    let ops: Vec<&str> = schema["$defs"]["operation"]["properties"]["op"]["enum"]
        .as_array()
        .expect("operation.op.enum absent du schéma")
        .iter()
        .map(|v| v.as_str().expect("op non textuelle dans le schéma"))
        .collect();
    assert_eq!(ops, pagette_core::PATCH_OPERATIONS.to_vec());
}
