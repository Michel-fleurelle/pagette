//! Tests d'intégration du binaire : contrat CLI, parité prototype, garde
//! d'export, patch strict. Le document défectueux est le contrat de parité.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_pagette")
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn run(args: &[&str]) -> (i32, serde_json::Value) {
    let output: Output = Command::new(bin()).args(args).output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value = serde_json::from_str(&stdout)
        .unwrap_or_else(|_| panic!("sortie non JSON pour {args:?} : {stdout}"));
    (output.status.code().unwrap_or(-1), value)
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pagette-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn parite_audit_document_defectueux() {
    let doc = workspace().join("examples/rapport-defectueux.json");
    let (code, payload) = run(&["audit", doc.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert_eq!(payload["pages"], 3);
    assert_eq!(payload["score"], 75);
    let diag = &payload["diagnostics"][0];
    assert_eq!(diag["code"], "TABLE_OVERFLOW_X");
    assert_eq!(diag["block"], "ventes");
    assert_eq!(diag["page"], 2);
    assert_eq!(diag["measure"]["overflow_mm"], 26.1);
    assert_eq!(diag["bbox_mm"]["x"], 17.9);
    assert_eq!(diag["bbox_mm"]["width"], 200.2);
}

#[test]
fn export_bloque_puis_fix_et_export() {
    let dir = temp_dir("export");
    let doc = workspace().join("examples/rapport-defectueux.json");
    let out = dir.join("dist");
    let (code, payload) = run(&[
        "export",
        doc.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 2);
    assert_eq!(payload["blocked"], true);
    assert_eq!(payload["reason"], "diagnostics_bloquants");

    let fixed = dir.join("corrige.json");
    let (code, payload) = run(&[
        "fix",
        doc.to_str().unwrap(),
        "--safe",
        "--out",
        fixed.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(payload["before"]["score"], 75);
    assert_eq!(payload["after"]["score"], 100);
    assert_eq!(payload["changes"][0]["to"], "69.6mm");

    let (code, payload) = run(&[
        "export",
        fixed.to_str().unwrap(),
        "--to",
        "pdf,docx",
        "--out",
        out.to_str().unwrap(),
        "--root",
        workspace().join("examples").to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{payload}");
    assert!(out.join("rapport-ventes-2026.pdf").exists());
    assert!(out.join("rapport-ventes-2026.docx").exists());
}

#[test]
fn patch_degradant_rejete_en_strict() {
    let dir = temp_dir("patch");
    let doc = workspace().join("examples/rapport-corrige-prototype.json");
    let patch = dir.join("patch.json");
    std::fs::write(
        &patch,
        r#"{"operations":[{"op":"set_table_column_width","block":"ventes","column":0,"width":"150mm"}]}"#,
    )
    .unwrap();
    let (code, payload) = run(&[
        "apply",
        doc.to_str().unwrap(),
        patch.to_str().unwrap(),
        "--dry-run",
    ]);
    assert_eq!(code, 2);
    assert_eq!(payload["applied"], false);
    assert_eq!(payload["reason"], "patch_degrade_le_score");

    let (code, payload) = run(&[
        "apply",
        doc.to_str().unwrap(),
        patch.to_str().unwrap(),
        "--dry-run",
        "--permissive",
    ]);
    assert_eq!(code, 0);
    assert_eq!(payload["dry_run"], true);
    assert!(payload["warning"].is_string());
}

#[test]
fn validation_invalide_exit_3() {
    let dir = temp_dir("invalide");
    let doc = dir.join("doc.json");
    std::fs::write(&doc, r#"{"schema":"pagette/0.1","id":"x"}"#).unwrap();
    let (code, payload) = run(&["validate", doc.to_str().unwrap()]);
    assert_eq!(code, 3);
    assert_eq!(payload["ok"], false);
    assert!(!payload["validation_errors"].as_array().unwrap().is_empty());
}

#[test]
fn exemple_complet_propre() {
    let doc = workspace().join("examples/exemple-complet.json");
    let (code, payload) = run(&["audit", doc.to_str().unwrap()]);
    assert_eq!(code, 0, "{payload}");
    assert_eq!(payload["score"], 100);
}

#[test]
fn mcp_et_serve_aide_et_refus() {
    // M4 : mcp/serve sont implémentés ; --help répond sans démarrer.
    for command in ["mcp", "serve"] {
        let output = Command::new(bin())
            .args([command, "--help"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{command} --help");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("pagette"), "{command} --help : {stdout}");
    }
    // serve hors localhost sans jeton : refus de démarrage, exit 3.
    let output = Command::new(bin())
        .args(["serve", "--host", "0.0.0.0", "--port", "0"])
        .env_remove("PAGETTE_API_TOKEN")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("PAGETTE_API_TOKEN"));
}

#[test]
fn doctor_et_schema() {
    let (code, payload) = run(&["doctor"]);
    assert_eq!(code, 0);
    assert_eq!(payload["schema"], "pagette/0.1");
    let (code, payload) = run(&["schema"]);
    assert_eq!(code, 0);
    assert_eq!(payload["$id"], "pagette/0.1");
}

#[test]
fn rapport_corrige_propre() {
    let doc = workspace().join("examples/rapport-corrige.json");
    let (code, payload) = run(&["audit", doc.to_str().unwrap()]);
    assert_eq!(code, 0, "{payload}");
    assert_eq!(payload["score"], 100);
    assert!(payload["diagnostics"].as_array().unwrap().is_empty());
}

#[test]
fn catalogue_diagnostics_complet() {
    let (code, payload) = run(&["diagnostics"]);
    assert_eq!(code, 0);
    let catalogue = payload["diagnostics"].as_array().unwrap();
    // Spec §8 : 16 codes + VARIABLE_UNRESOLVED (M4.8) + BLOCK_NOT_MEASURED (moteur).
    let expected: [(&str, &str, bool); 18] = [
        ("TABLE_OVERFLOW_X", "error", true),
        ("TEXT_OVERFLOW", "error", true),
        ("BLOCK_CLIPPED", "error", false),
        ("HEADING_ORPHAN", "error", true),
        ("WIDOW_ORPHAN_LINES", "warning", true),
        ("TABLE_HEADER_NOT_REPEATED", "warning", true),
        ("TABLE_ROW_SPLIT", "warning", true),
        ("COLUMN_IMBALANCE", "warning", true),
        ("PAGE_NEARLY_EMPTY", "warning", false),
        ("IMAGE_TOO_LARGE", "error", true),
        ("IMAGE_LOW_RESOLUTION", "warning", false),
        ("CONTRAST_TOO_LOW", "warning", false),
        ("FONT_MISSING", "error", false),
        ("GLYPH_MISSING", "error", false),
        ("TOC_STALE", "warning", true),
        ("LINK_BROKEN", "warning", false),
        ("VARIABLE_UNRESOLVED", "error", false),
        ("BLOCK_NOT_MEASURED", "warning", false),
    ];
    assert_eq!(catalogue.len(), expected.len());
    let docs = std::fs::read_to_string(workspace().join("docs/DIAGNOSTICS.md"))
        .expect("docs/DIAGNOSTICS.md");
    for (code_name, severity, safe) in expected {
        let entry = catalogue
            .iter()
            .find(|e| e["code"] == code_name)
            .unwrap_or_else(|| panic!("code absent du catalogue : {code_name}"));
        assert_eq!(entry["severity"], severity, "{code_name}");
        assert_eq!(entry["safe_fix"], safe, "{code_name}");
        assert!(
            docs.contains(code_name),
            "code absent de la doc : {code_name}"
        );
    }
}

#[test]
fn fixtures_diagnostics_defectueuses_et_corrigees() {
    let dir = workspace().join("tests/fixtures/diagnostics");
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    let fixtures = manifest["fixtures"].as_array().unwrap();
    assert_eq!(fixtures.len(), 17, "un document par code spec §8 + M4.8");
    for fixture in fixtures {
        let expected_code = fixture["code"].as_str().unwrap();
        // Défectueux : exactement le diagnostic attendu, format spec complet.
        let defective = dir.join(fixture["defective"].as_str().unwrap());
        let (code, payload) = run(&["audit", defective.to_str().unwrap()]);
        let diagnostics = payload["diagnostics"].as_array().unwrap();
        assert_eq!(
            diagnostics.len(),
            1,
            "{expected_code} défectueux : {payload}"
        );
        let diag = &diagnostics[0];
        assert_eq!(diag["code"], expected_code);
        for field in ["severity", "measure", "cause", "message", "fixes"] {
            assert!(diag.get(field).is_some(), "{expected_code} : champ {field}");
        }
        assert!(!diag["message"].as_str().unwrap().is_empty());
        let is_error = diag["severity"] == "error";
        assert_eq!(code, if is_error { 2 } else { 0 }, "{expected_code}");
        // Corrigé : score 100, zéro diagnostic (test négatif).
        let corrected = dir.join(fixture["corrected"].as_str().unwrap());
        let (code, payload) = run(&["audit", corrected.to_str().unwrap()]);
        assert_eq!(code, 0, "{expected_code} corrigé : {payload}");
        assert_eq!(payload["score"], 100, "{expected_code} corrigé");
        assert!(payload["diagnostics"].as_array().unwrap().is_empty());
        // Correction sûre ★ : fix --safe atteint 100.
        if fixture["safe_fix"].as_bool().unwrap() {
            let (code, payload) = run(&["fix", defective.to_str().unwrap(), "--safe", "--dry-run"]);
            assert_eq!(code, 0, "{expected_code} fix : {payload}");
            assert_eq!(payload["after"]["score"], 100, "{expected_code} fix");
            assert!(payload["after"]["diagnostics"]
                .as_array()
                .unwrap()
                .is_empty());
        }
    }
}

#[test]
fn corpus_combine_corrigeable_et_non_corrigeable() {
    let dir = workspace().join("tests/fixtures/diagnostics");
    let fixable = dir.join("corpus-corrigeable.json");
    let (code, payload) = run(&["fix", fixable.to_str().unwrap(), "--safe", "--dry-run"]);
    assert_eq!(code, 0, "{payload}");
    assert!(payload["before"]["score"].as_i64().unwrap() < 100);
    assert_eq!(payload["after"]["score"], 100);
    assert!(!payload["iterations"].as_array().unwrap().is_empty());
    // Sans correction sûre : erreurs restantes rapportées, exit 2.
    let unfixable = dir.join("corpus-non-corrigeable.json");
    let (code, payload) = run(&["fix", unfixable.to_str().unwrap(), "--safe", "--dry-run"]);
    assert_eq!(code, 2, "{payload}");
    assert_eq!(payload["ok"], false);
    assert!(payload["after"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["severity"] == "error"));
    // Export gardé sur erreurs.
    let out_dir = temp_dir("corpus-export");
    let (code, payload) = run(&[
        "export",
        unfixable.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_eq!(code, 2);
    assert_eq!(payload["blocked"], true);
}

#[test]
fn typographie_m45_exemple_schema_et_patches() {
    // Exemple typographie : propre, score 100, une page.
    let doc = workspace().join("examples/typographie.json");
    let (code, payload) = run(&["audit", doc.to_str().unwrap()]);
    assert_eq!(code, 0, "{payload}");
    assert_eq!(payload["score"], 100);
    assert_eq!(payload["pages"], 1);
    assert!(payload["diagnostics"].as_array().unwrap().is_empty());

    // Schéma publié : champs M4.5 et nouvelles opérations présents.
    let (code, payload) = run(&["schema"]);
    assert_eq!(code, 0);
    let block = &payload["$defs"]["block"]["properties"];
    for field in [
        "line_spacing",
        "space_before_pt",
        "space_after_pt",
        "indent_left_mm",
        "indent_right_mm",
        "first_line_indent_mm",
        "hanging_indent_mm",
        "tab_stops",
    ] {
        assert!(block.get(field).is_some(), "schéma sans {field}");
    }
    let run_props = &payload["$defs"]["run"]["properties"];
    for field in [
        "underline",
        "strikethrough",
        "small_caps",
        "color",
        "highlight",
        "size_pt",
        "font",
    ] {
        assert!(run_props.get(field).is_some(), "schéma run sans {field}");
    }
    let ops = payload["$defs"]["operation"]["properties"]["op"]["enum"]
        .as_array()
        .unwrap();
    assert!(ops.iter().any(|op| op == "set_paragraph_format"));
    assert!(ops.iter().any(|op| op == "set_run_format"));

    // Patches M4.5 via CLI : format de paragraphe et de run, puis audit.
    let dir = temp_dir("m45");
    let patch = dir.join("patch.json");
    std::fs::write(
        &patch,
        serde_json::json!({
            "operations": [
                {"op": "set_paragraph_format", "block": "gauche",
                 "format": {"align": "justify", "line_spacing": 1.15}},
                {"op": "set_run_format", "block": "gauche", "run": 0,
                 "format": {"underline": true, "color": "#17603a"}}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let out = dir.join("typographie-patchee.json");
    let (code, payload) = run(&[
        "apply",
        doc.to_str().unwrap(),
        patch.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{payload}");
    let (code, payload) = run(&["audit", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{payload}");
    assert_eq!(payload["score"], 100);
}

#[test]
fn listes_tableaux_m46_exemple_schema_et_patches() {
    // Exemple listes/tableaux pro : propre, score 100, deux pages.
    let doc = workspace().join("examples/listes-tableaux.json");
    let (code, payload) = run(&["audit", doc.to_str().unwrap()]);
    assert_eq!(code, 0, "{payload}");
    assert_eq!(payload["score"], 100);
    assert_eq!(payload["pages"], 2);
    assert!(payload["diagnostics"].as_array().unwrap().is_empty());

    // Schéma publié : champs et opérations M4.6 présents.
    let (code, payload) = run(&["schema"]);
    assert_eq!(code, 0);
    let block = &payload["$defs"]["block"]["properties"];
    for field in [
        "numbering",
        "levels",
        "multilevel",
        "start",
        "continue",
        "continue_from",
        "checklist",
        "style",
        "header_row",
        "banded_rows",
        "total_row",
        "vertical_align",
        "borders",
    ] {
        assert!(block.get(field).is_some(), "schéma sans {field}");
    }
    let cell = &payload["$defs"]["cell"]["oneOf"][1]["properties"];
    for field in ["blocks", "background", "borders", "vertical_align"] {
        assert!(cell.get(field).is_some(), "schéma cellule sans {field}");
    }
    let item = &payload["$defs"]["list_item"]["oneOf"][1]["properties"];
    assert!(item.get("checked").is_some(), "schéma item sans checked");
    let formats = payload["$defs"]["numbering_format"]["enum"]
        .as_array()
        .unwrap();
    assert_eq!(formats.len(), 10);
    let ops = payload["$defs"]["operation"]["properties"]["op"]["enum"]
        .as_array()
        .unwrap();
    assert_eq!(ops.len(), 23);
    for op in [
        "set_list_format",
        "set_table_format",
        "set_cell_format",
        "set_list_item_checked",
    ] {
        assert!(ops.iter().any(|o| o == op), "opération absente : {op}");
    }

    // Patches M4.6 via CLI, puis ré-audit propre (asset copié à côté).
    let dir = temp_dir("m46");
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::copy(
        workspace().join("examples/assets/banniere.png"),
        dir.join("assets/banniere.png"),
    )
    .unwrap();
    let patch = dir.join("patch.json");
    std::fs::write(
        &patch,
        serde_json::json!({
            "operations": [
                {"op": "set_list_format", "block": "liste-alpha",
                 "format": {"numbering": "upper_alpha"}},
                {"op": "set_table_format", "block": "tableau-principal",
                 "format": {"style": "grid", "banded_rows": false}},
                {"op": "set_cell_format", "block": "tableau-principal",
                 "row": 0, "cell": 0,
                 "format": {"background": "#eef3fa"}},
                {"op": "set_list_item_checked", "block": "liste-cocher",
                 "item": [3], "checked": true}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let out = dir.join("listes-tableaux-patche.json");
    let (code, payload) = run(&[
        "apply",
        doc.to_str().unwrap(),
        patch.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{payload}");
    let (code, payload) = run(&["audit", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{payload}");
    assert_eq!(payload["score"], 100);
}

#[test]
fn references_m47_exemple_schema_et_patches() {
    // Exemple références : propre, score 100, deux pages.
    let doc = workspace().join("examples/references.json");
    let (code, payload) = run(&["audit", doc.to_str().unwrap()]);
    assert_eq!(code, 0, "{payload}");
    assert_eq!(payload["score"], 100);
    assert_eq!(payload["pages"], 2);
    assert!(payload["diagnostics"].as_array().unwrap().is_empty());

    // Inspect : zones de notes de bas de page mesurées.
    let (code, payload) = run(&["inspect", doc.to_str().unwrap()]);
    assert_eq!(code, 0, "{payload}");
    let notes = payload["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 4);
    assert!(notes
        .iter()
        .all(|n| n["bbox_mm"]["y"].as_f64().unwrap() > 230.0));

    // Schéma publié : champs, définitions et opérations M4.7.
    let (code, payload) = run(&["schema"]);
    assert_eq!(code, 0);
    let block = &payload["$defs"]["block"]["properties"];
    for field in [
        "caption",
        "caption_numbered",
        "caption_label",
        "caption_position",
    ] {
        assert!(block.get(field).is_some(), "schéma sans {field}");
    }
    let types = block["type"]["enum"].as_array().unwrap();
    assert!(types.iter().any(|t| t == "caption_list"));
    assert!(types.iter().any(|t| t == "endnotes"));
    let run_props = &payload["$defs"]["run"]["properties"];
    for field in ["footnote", "endnote", "cross_ref"] {
        assert!(run_props.get(field).is_some(), "schéma run sans {field}");
    }
    assert!(payload["$defs"].get("note").is_some());
    assert!(payload["$defs"].get("cross_ref").is_some());
    let ops = payload["$defs"]["operation"]["properties"]["op"]["enum"]
        .as_array()
        .unwrap();
    assert_eq!(ops.len(), 23);
    for op in ["set_caption", "set_note", "set_cross_ref"] {
        assert!(ops.iter().any(|o| o == op), "opération absente : {op}");
    }

    // Patches M4.7 via CLI, puis ré-audit propre (asset copié à côté).
    let dir = temp_dir("m47");
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::copy(
        workspace().join("examples/assets/banniere.png"),
        dir.join("assets/banniere.png"),
    )
    .unwrap();
    let patch = dir.join("patch.json");
    std::fs::write(
        &patch,
        serde_json::json!({
            "operations": [
                {"op": "set_caption", "block": "tab-ventes",
                 "format": {"caption_position": "below"}},
                {"op": "set_note", "block": "para-fin", "run": 0,
                 "kind": "footnote", "note": {"text": "Note ajoutée par patch."}},
                {"op": "set_cross_ref", "block": "para-fin", "run": 2,
                 "cross_ref": {"target": "tab-ventes", "kind": "label"}}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let out = dir.join("references-patche.json");
    let (code, payload) = run(&[
        "apply",
        doc.to_str().unwrap(),
        patch.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{payload}");
    let (code, payload) = run(&["audit", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{payload}");
    assert_eq!(payload["score"], 100);
}

#[test]
fn publipostage_m48_cli() {
    let dir = temp_dir("merge-m48");
    let template = workspace().join("examples/publipostage.json");
    // Exemple propre à 100, schéma avec variables/field/condition.
    let (code, payload) = run(&["audit", template.to_str().unwrap()]);
    assert_eq!(code, 0, "{payload}");
    assert_eq!(payload["score"], 100);
    let (code, schema) = run(&["schema"]);
    assert_eq!(code, 0);
    assert!(schema["properties"].get("variables").is_some());
    assert!(schema["$defs"].get("field").is_some());
    assert!(schema["$defs"].get("condition").is_some());
    let operations = schema["$defs"]["operation"]["properties"]["op"]["enum"]
        .as_array()
        .unwrap();
    for op in ["set_variables", "set_values", "set_field"] {
        assert!(operations.iter().any(|o| o == op), "{op} absent du schéma");
    }
    // Fusion JSON separate : fichiers par enregistrement.
    let records = workspace().join("examples/publipostage-enregistrements.json");
    let out = dir.join("fusion");
    let (code, payload) = run(&[
        "merge",
        template.to_str().unwrap(),
        records.to_str().unwrap(),
        "--to",
        "pdf,json",
        "--out",
        out.to_str().unwrap(),
        "--now",
        "2026-12-20T14:30:00",
    ]);
    assert_eq!(code, 0, "{payload}");
    assert_eq!(payload["records_ok"], 3);
    assert_eq!(payload["records_exported"], 3);
    assert!(out.join("publipostage-marc-dossou.pdf").exists());
    assert!(out.join("publipostage-marc-dossou.json").exists());
    // Fusion CSV combined.
    let csv = workspace().join("examples/publipostage-enregistrements.csv");
    let (code, payload) = run(&[
        "merge",
        template.to_str().unwrap(),
        csv.to_str().unwrap(),
        "--mode",
        "combined",
        "--to",
        "json",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{payload}");
    assert_eq!(payload["records_included"], 3);
    assert_eq!(payload["combined"]["exported"], true);
    // Défectueux : un exporté, un bloqué, exit 2.
    let defective = dir.join("defectueux.json");
    std::fs::write(
        &defective,
        r#"[{"id":"ok","client":"Ok","quantite":1,"prix_unitaire":1000,"date_evenement":"2027-01-01"},
            {"id":"ko","quantite":1,"prix_unitaire":1000,"date_evenement":"2027-01-01"}]"#,
    )
    .unwrap();
    let (code, payload) = run(&[
        "merge",
        template.to_str().unwrap(),
        defective.to_str().unwrap(),
        "--to",
        "json",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 2, "{payload}");
    assert_eq!(payload["records_exported"], 1);
    assert_eq!(payload["records"][1]["exported"], false);
    assert!(payload["records"][1]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["code"] == "VARIABLE_UNRESOLVED"));
    // Export du modèle sans valeur requise : bloqué par le diagnostic.
    let bare = dir.join("modele-sans-valeurs.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&template).unwrap()).unwrap();
    value.as_object_mut().unwrap().remove("values");
    std::fs::write(&bare, value.to_string()).unwrap();
    let (code, payload) = run(&[
        "export",
        bare.to_str().unwrap(),
        "--to",
        "pdf",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 2, "{payload}");
    assert_eq!(payload["blocked"], true);
}
